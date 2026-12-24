//! Speech in and out of files, by way of `ffmpeg`: 16 kHz mono WAV, which
//! the engine hears.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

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
    /// Start recording the device `input` into `wav`. The same sound is
    /// heard as it comes in, for whoever can't wait for the file.
    pub fn record(
        &self,
        input: &str,
        wav: &Path,
    ) -> Result<Recording, String> {
        let rate = RATE.to_string();
        let mut command = self.command();
        command
            .args(["-f", "avfoundation", "-i", input])
            .args(["-ac", "1", "-ar", &rate, "-f", "s16le"])
            .args(["-flush_packets", "1", "pipe:1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = self.spawn(into_wav(&mut command, wav))?;
        let sound = child.stdout.take().expect("piped");
        let errors = child.stderr.take();
        let heard = Heard::default();
        let into = heard.clone();
        thread::spawn(move || into.fill(sound));
        Ok(Recording { child, errors, heard })
    }

    /// Convert the sound of `from` into `wav`.
    pub fn convert(&self, from: &Path, wav: &Path) -> Result<(), String> {
        if !from.is_file() {
            return Err(format!("{}: no such file", from.display()));
        }
        let mut command = self.command();
        command.arg("-i").arg(url(from)).arg("-vn").stdin(Stdio::null());
        let mut child = self.spawn(into_wav(&mut command, wav))?;
        let status = child.wait().map_err(|e| format!("ffmpeg: {e}"))?;
        done(status, &format!("read {}", from.display()))
    }

    /// What `from` says of itself, a `key=value` line each; nothing when it
    /// can't be read.
    pub fn tags(&self, from: &Path) -> Result<String, String> {
        let mut command = self.command();
        command
            .arg("-i")
            .arg(url(from))
            // Ogg has them on the stream, other formats on the file.
            .args(["-map_metadata", "0", "-map_metadata", "0:s:a:0"])
            .args(["-f", "ffmetadata", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let out = self.spawn(&mut command)?.wait_with_output();
        let out = out.map_err(|e| format!("ffmpeg: {e}"))?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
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

/// `path` for ffmpeg, which would read a `:` in a bare one as a protocol.
fn url(path: &Path) -> OsString {
    let mut url = OsString::from("file:");
    url.push(path);
    url
}

fn into_wav<'a>(command: &'a mut Command, wav: &Path) -> &'a mut Command {
    let rate = RATE.to_string();
    command
        .args(["-ac", "1", "-ar", &rate, "-c:a", "pcm_s16le", "-f", "wav"])
        .arg(wav)
}

/// The sound that has come in so far, shared with the thread reading it.
#[derive(Clone, Default)]
pub struct Heard(Arc<Mutex<Vec<f32>>>);

impl Heard {
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn all(&self) -> Vec<f32> {
        self.lock().clone()
    }

    /// How loud each of the last `N` tenths of a second was, in [0, 1].
    pub fn levels<const N: usize>(&self) -> [f32; N] {
        const TENTH: usize = RATE as usize / 10;
        let samples = self.lock();
        let mut levels = [0.0; N];
        let ends = levels.iter_mut().rev();
        for (level, tenth) in ends.zip(samples.rchunks_exact(TENTH)) {
            *level = loudness(tenth);
        }
        levels
    }

    fn fill(&self, mut sound: impl Read) {
        let mut buf = [0; 4096];
        let mut odd = None;
        loop {
            let n = match sound.read(&mut buf) {
                Ok(0) => return,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            };
            let mut samples = self.lock();
            for &byte in &buf[..n] {
                match odd.take() {
                    None => odd = Some(byte),
                    Some(low) => {
                        let s = i16::from_le_bytes([low, byte]);
                        samples.push(f32::from(s) / 32768.0);
                    }
                }
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<f32>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// From 0 at -60 dB, a quiet room, to 1 at -15 dB, speech up close.
fn loudness(samples: &[f32]) -> f32 {
    let power = samples.iter().map(|s| s * s).sum::<f32>();
    let db = 10.0 * (power / samples.len() as f32).log10();
    ((db + 60.0) / 45.0).clamp(0.0, 1.0)
}

/// A recording under way; dropped before `stop`, it is cut off.
pub struct Recording {
    child: Child,
    errors: Option<ChildStderr>,
    pub heard: Heard,
}

impl Recording {
    /// Whether it ended by itself, as when the device can't be opened.
    pub fn ended(&mut self) -> Result<bool, String> {
        let status = self.child.try_wait();
        Ok(status.map_err(|e| format!("recording: {e}"))?.is_some())
    }

    /// Have the file finished, and wait for it.
    pub fn stop(mut self) -> Result<(), String> {
        if let Some(mut stdin) = self.child.stdin.take() {
            // It may have ended meanwhile; its status tells.
            let _ = stdin.write_all(b"q");
        }
        let mut why = String::new();
        if let Some(mut errors) = self.errors.take() {
            let _ = errors.read_to_string(&mut why);
        }
        let status =
            self.child.wait().map_err(|e| format!("recording: {e}"))?;
        done(status, "record").map_err(|e| match why.trim() {
            "" => e,
            why => format!("{e}: {why}"),
        })
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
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
    use std::time::{Duration, Instant};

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
    fn a_recording_is_heard_and_written_until_stopped() {
        let dir = Dir::new("record");
        let wav = dir.0.join("a.wav");
        let ffmpeg = dir.ffmpeg(
            "printf '\\000\\100\\000\\200'\n\
             echo \"$*\" > \"$out\"; head -c 1 >> \"$out\"",
        );
        let mut recording = ffmpeg.record(":0", &wav).unwrap();
        let start = Instant::now();
        while recording.heard.len() < 2 {
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(recording.heard.all(), [0.5, -1.0]);
        assert_eq!(recording.ended(), Ok(false));
        recording.stop().unwrap();
        let wrote = fs::read_to_string(&wav).unwrap();
        assert!(wrote.contains("-f avfoundation -i :0 "), "{wrote}");
        assert!(wrote.contains("-f s16le -flush_packets 1 pipe:1 "));
        assert!(wrote.ends_with("a.wav\nq"), "{wrote}");
    }

    #[test]
    fn a_recorder_that_ends_says_why() {
        let dir = Dir::new("ends");
        let ffmpeg = dir.ffmpeg("echo no such device >&2; exit 1");
        let wav = dir.0.join("a.wav");
        let mut recording = ffmpeg.record(":0", &wav).unwrap();
        let start = Instant::now();
        while !recording.ended().unwrap() {
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(5));
        }
        let err = recording.stop().unwrap_err();
        assert_eq!(err, "ffmpeg could not record: no such device");
    }

    #[test]
    fn levels_are_of_the_last_moments() {
        let heard = Heard::default();
        assert_eq!(heard.levels(), [0.0; 3]);
        let loud = [0xff, 0x3f].repeat(1600);
        heard.fill(&[vec![0; 3200], loud].concat()[..]);
        assert_eq!(heard.levels(), [0.0, 0.0, 1.0]);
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
