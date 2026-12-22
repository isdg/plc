//! Speech in and out of files, by way of `ffmpeg`: 16 kHz mono WAV, which
//! the engine hears.

use std::fs;
use std::io::{self, BufRead as _, BufReader, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::thread;
use std::time::Duration;

/// The rate the engine hears, in samples a second.
pub const RATE: u32 = 16_000;

/// The `ffmpeg` to run.
pub struct Ffmpeg(pub PathBuf);

impl Default for Ffmpeg {
    fn default() -> Ffmpeg {
        Ffmpeg("ffmpeg".into())
    }
}

/// A file deleted once it is out of use.
pub struct Temp(pub PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Ffmpeg {
    /// Record the device `input` into `wav` until `stop` has a line, or
    /// ends. `ready` is called once sound comes in: a microphone takes a
    /// moment to open, and what is said before that is lost.
    pub fn record<S, R>(
        &self,
        input: &str,
        wav: &Path,
        stop: S,
        ready: R,
    ) -> Result<(), String>
    where
        S: Read + Send + 'static,
        R: FnOnce() + Send + 'static,
    {
        let mut command = self.command();
        command
            .args(["-f", "avfoundation", "-i", input])
            .args(["-progress", "pipe:1", "-stats_period", "0.1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = self.spawn(into_wav(&mut command, wav))?;
        let progress = child.stdout.take().expect("piped");
        thread::spawn(move || watch(progress, ready));
        let status = until(&mut child, stop)
            .map_err(|e| format!("recording: {e}"))?;
        done(status, "record")
    }

    /// Convert the sound of `from` into `wav`.
    pub fn convert(&self, from: &Path, wav: &Path) -> Result<(), String> {
        if !from.is_file() {
            return Err(format!("{}: no such file", from.display()));
        }
        // A name may hold a `:`, which ffmpeg would read as a protocol.
        let mut file = std::ffi::OsString::from("file:");
        file.push(from);
        let mut command = self.command();
        command.arg("-i").arg(file).arg("-vn").stdin(Stdio::null());
        let mut child = self.spawn(into_wav(&mut command, wav))?;
        let status = child.wait().map_err(|e| format!("ffmpeg: {e}"))?;
        done(status, &format!("read {}", from.display()))
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.0);
        command.args(["-hide_banner", "-loglevel", "error", "-nostats", "-y"]);
        command
    }

    fn spawn(&self, command: &mut Command) -> Result<Child, String> {
        command.spawn().map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => {
                "no ffmpeg: install it, with brew install ffmpeg".to_string()
            }
            _ => format!("ffmpeg: {e}"),
        })
    }
}

fn into_wav<'a>(command: &'a mut Command, wav: &Path) -> &'a mut Command {
    let rate = RATE.to_string();
    command
        .args(["-ac", "1", "-ar", &rate, "-c:a", "pcm_s16le", "-f", "wav"])
        .arg(wav)
}

/// Read ffmpeg's `key=value` progress to its end, calling `ready` at the
/// first sound written.
fn watch(progress: impl Read, ready: impl FnOnce()) {
    let mut ready = Some(ready);
    for line in BufReader::new(progress).lines().map_while(Result::ok) {
        let time = line.strip_prefix("out_time_us=");
        if time.and_then(|t| t.parse().ok()).is_some_and(|t: i64| t > 0) {
            if let Some(ready) = ready.take() {
                ready();
            }
        }
    }
}

/// Wait for `stop` and have `child` finish its file, or for `child` to end
/// by itself, as it does when it can't open the device.
fn until(
    child: &mut Child,
    stop: impl Read + Send + 'static,
) -> io::Result<ExitStatus> {
    let (tell, told) = channel();
    thread::spawn(move || {
        let _ = BufReader::new(stop).read_line(&mut String::new());
        let _ = tell.send(());
    });
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        match told.recv_timeout(Duration::from_millis(50)) {
            Err(RecvTimeoutError::Timeout) => continue,
            _ => break,
        }
    }
    if let Some(mut stdin) = child.stdin.take() {
        // It may have ended meanwhile; its status tells.
        let _ = stdin.write_all(b"q");
    }
    child.wait()
}

fn done(status: ExitStatus, what: &str) -> Result<(), String> {
    if status.success() {
        Ok(())
    } else {
        Err(format!("ffmpeg could not {what}"))
    }
}

/// The samples of `wav`, each in [-1, 1].
pub fn samples(wav: &Path) -> Result<Vec<f32>, String> {
    let err = |e: hound::Error| format!("{}: {e}", wav.display());
    let mut reader = hound::WavReader::open(wav).map_err(err)?;
    let spec = reader.spec();
    let heard = (spec.channels, spec.sample_rate, spec.bits_per_sample);
    if heard != (1, RATE, 16) {
        let what = "not a 16-bit mono WAV at 16 kHz";
        return Err(format!("{}: {what}", wav.display()));
    }
    let samples = reader.samples::<i16>();
    samples.map(|s| s.map(|s| f32::from(s) / 32768.0).map_err(err)).collect()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;

    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(tag: &str) -> Dir {
            let name = format!("plc-voice-audio-{tag}-{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }

        /// An `ffmpeg` that is the shell script `body`; `$out` is its last
        /// argument, the file to write.
        fn ffmpeg(&self, body: &str) -> Ffmpeg {
            let path = self.0.join("ffmpeg");
            let head = "#!/bin/sh\nfor out in \"$@\"; do :; done\n";
            fs::write(&path, format!("{head}{body}\n")).unwrap();
            let mode = fs::Permissions::from_mode(0o755);
            fs::set_permissions(&path, mode).unwrap();
            Ffmpeg(path)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_line_stops_the_recording_once_ready() {
        let dir = Dir::new("record");
        let wav = dir.0.join("a.wav");
        let ffmpeg = dir.ffmpeg(
            "echo out_time_us=N/A; echo out_time_us=0\n\
             echo out_time_us=100; echo out_time_us=200\n\
             echo \"$*\" > \"$out\"; head -c 1 >> \"$out\"",
        );
        let (stop, enter) = io::pipe().unwrap();
        let ready = move || {
            let mut enter = enter;
            enter.write_all(b"\n").unwrap();
        };
        ffmpeg.record(":0", &wav, stop, ready).unwrap();
        let wrote = fs::read_to_string(&wav).unwrap();
        assert!(wrote.contains("-f avfoundation -i :0 "), "{wrote}");
        assert!(wrote.contains("-ac 1 -ar 16000 "), "{wrote}");
        assert!(wrote.ends_with("a.wav\nq"), "{wrote}");
    }

    #[test]
    fn a_recorder_that_ends_is_not_waited_for() {
        let dir = Dir::new("ends");
        let ffmpeg = dir.ffmpeg("exit 1");
        let (stop, _enter) = io::pipe().unwrap();
        let wav = dir.0.join("a.wav");
        let start = Instant::now();
        let ready = || panic!("no sound came in");
        let err = ffmpeg.record(":0", &wav, stop, ready).unwrap_err();
        assert_eq!(err, "ffmpeg could not record");
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn what_cannot_be_converted_is_an_error() {
        let dir = Dir::new("convert");
        let (from, wav) = (dir.0.join("a:b.m4a"), dir.0.join("a.wav"));
        let ffmpeg = dir.ffmpeg("echo \"$*\" > \"$out\"");
        let err = ffmpeg.convert(&from, &wav).unwrap_err();
        assert!(err.ends_with("a:b.m4a: no such file"), "{err}");

        fs::write(&from, "sound").unwrap();
        ffmpeg.convert(&from, &wav).unwrap();
        let wrote = fs::read_to_string(&wav).unwrap();
        let want = format!("-i file:{} -vn", from.display());
        assert!(wrote.contains(&want), "{wrote}");
        assert_eq!(fs::read_to_string(&from).unwrap(), "sound");

        let err = dir.ffmpeg("exit 1").convert(&from, &wav).unwrap_err();
        assert!(err.starts_with("ffmpeg could not read "), "{err}");
        let none = Ffmpeg(dir.0.join("none"));
        let err = none.convert(&from, &wav).unwrap_err();
        assert_eq!(err, "no ffmpeg: install it, with brew install ffmpeg");
    }

    #[test]
    fn samples_are_read_from_the_one_format() {
        let dir = Dir::new("samples");
        let wav = dir.0.join("a.wav");
        let write = |rate: u32| {
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: rate,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut writer = hound::WavWriter::create(&wav, spec).unwrap();
            for s in [0_i16, 16384, i16::MIN] {
                writer.write_sample(s).unwrap();
            }
            writer.finalize().unwrap();
        };
        write(RATE);
        assert_eq!(samples(&wav).unwrap(), [0.0, 0.5, -1.0]);
        write(8000);
        assert!(samples(&wav).unwrap_err().contains("at 16 kHz"));
    }
}
