//! `plc voice` — a plugin that leaves what you say in the daily note.
//!
//!   `plc voice rec`         record until Enter, showing the text so far
//!   `plc voice file PATH`   transcribe a recording
//!   `… | plc voice`         take the text on stdin
//!
//! The text is a block of its own, signed `voice` where `plc shot` signs
//! `isg`, so what was spoken can be told from what was typed.

mod audio;
mod engine;
mod live;
mod status;

use std::fs;
use std::io::{self, IsTerminal as _, Read as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use chrono::Local;
use clap::{Args, CommandFactory as _, Parser, Subcommand};
use plc_bar::{Bar, View};
use plc_plugin::{Context, Shot};

use audio::{Ffmpeg, Recording, Temp, RATE};
use engine::Engine;
use live::Live;
use status::{Key, Stage};

/// What signs a dictated block.
const SIGN: &str = "voice";
/// The help of every command: they share its flags.
const HELP: &str = include_str!("help/voice.txt");
/// How often the bar is drawn while recording.
const FRAME: Duration = Duration::from_millis(80);

/// Leave what you say in today's note, signed `voice`: recorded, from a
/// file, or with no command the text on stdin.
#[derive(Parser)]
#[command(
    name = "plc-voice",
    bin_name = "plc voice",
    version,
    override_help = HELP
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
    #[command(flatten)]
    into: Into,
}

#[derive(Subcommand)]
enum Cmd {
    /// Record from the microphone until Enter, and transcribe it.
    #[command(override_help = HELP)]
    Rec,
    /// Transcribe a recording, in any format ffmpeg reads.
    #[command(override_help = HELP)]
    File { path: PathBuf },
}

/// Where the text goes, and under what.
#[derive(Args)]
struct Into {
    /// Go to this week's note rather than today's.
    #[arg(short = 'w', long = "weekly", global = true)]
    weekly: bool,
    /// Add to the signature: `-x call` signs the text `voice+call`.
    #[arg(
        short = 'x',
        long = "postfix",
        value_name = "TEXT",
        global = true
    )]
    postfix: Option<String>,
    /// Put a `[[TAG]]` line above the text.
    #[arg(short = 't', long = "tag", value_name = "TAG", global = true)]
    tag: Option<String>,
}

impl Into {
    fn shot(&self) -> Result<Shot, String> {
        let shot = if self.weekly { Shot::weekly() } else { Shot::daily() };
        let shot = match self.postfix.as_deref().map(str::trim) {
            None => shot.postfix(SIGN),
            Some("") => return Err("--postfix must not be blank".into()),
            Some(postfix) => shot.postfix(format!("{SIGN}+{postfix}")),
        };
        Ok(match &self.tag {
            Some(tag) => shot.tag(tag),
            None => shot,
        })
    }

    /// The same for people: `daily · voice+call`.
    fn label(&self) -> String {
        let note = if self.weekly { "weekly" } else { "daily" };
        match self.postfix.as_deref().map(str::trim) {
            None => format!("{note} · {SIGN}"),
            Some(postfix) => format!("{note} · {SIGN}+{postfix}"),
        }
    }
}

fn main() -> ExitCode {
    plc_plugin::run("voice", |ctx| {
        let cli = Cli::parse();
        let shot = cli.into.shot()?;
        match cli.cmd {
            None => leave(ctx, shot, &piped()?),
            Some(Cmd::Rec) => record(ctx, shot, &cli.into.label()),
            Some(Cmd::File { path }) => transcribe(ctx, shot, &path),
        }
    })
}

/// Record, and leave what was said as `shot`. All that can be wrong with
/// the shot or the model is found before a word is spoken.
fn record(ctx: &Context, shot: Shot, into: &str) -> Result<String, String> {
    if !cfg!(target_os = "macos") {
        return Err("rec is for macOS only; plc voice file is not".into());
    }
    ctx.check(&shot)?;
    let engine = Engine::of(ctx)?;
    if !io::stdin().is_terminal() {
        return Err("rec needs a terminal: Enter stops it".into());
    }
    let input = ctx.setting("input")?.unwrap_or(":0".to_string());
    let name = Local::now().format("%Y-%m-%dT%H.%M.%S.wav").to_string();
    let wav = state_dir(ctx)?.join(name);
    let mut screen = Screen::open(into)?;
    keep(&wav, || {
        let said = screen.listen(engine, &input, &wav);
        let left = said.and_then(|text| leave(ctx, shot, &text));
        screen.end(left.is_ok());
        left
    })
}

/// The bar over one recording, and what it last showed.
struct Screen<'a> {
    bar: Bar,
    into: &'a str,
    seconds: usize,
    text: String,
}

impl Screen<'_> {
    fn open(into: &str) -> Result<Screen<'_>, String> {
        let bar = Bar::open().map_err(terminal)?;
        Ok(Screen { bar, into, seconds: 0, text: String::new() })
    }

    /// Record `input` into `wav`, and return what the whole of it says: the
    /// text shown meanwhile is a guess, never what is kept.
    fn listen(
        &mut self,
        engine: Engine,
        input: &str,
        wav: &Path,
    ) -> Result<String, String> {
        let mut recording = Ffmpeg::default().record(input, wav)?;
        let live = Live::start(engine, recording.heard.clone());
        let key = self.watch(&mut recording, &live)?;
        recording.stop()?;
        if key == Some(Key::Cancel) {
            return Err("cancelled".into());
        }
        self.show(Stage::Transcribing, "", &self.text.clone(), &[])?;
        let mut ears = live.finish()?;
        self.text = ears.hear(&audio::samples(wav)?)?;
        Ok(self.text.clone())
    }

    /// Show what is heard until a key, or until the recorder ends.
    fn watch(
        &mut self,
        recording: &mut Recording,
        live: &Live,
    ) -> Result<Option<Key>, String> {
        loop {
            let heard = &recording.heard;
            let (settled, tail) = live.guess().parts();
            self.text = format!("{settled} {tail}");
            self.seconds = heard.len() / RATE as usize;
            let stage = match heard.len() {
                0 => Stage::Opening,
                _ => Stage::Recording,
            };
            self.show(stage, &settled, &tail, &heard.levels::<8>())?;
            let event = self.bar.event(FRAME).map_err(terminal)?;
            let key = event.as_ref().and_then(Key::of);
            if key.is_some() || recording.ended()? {
                return Ok(key);
            }
        }
    }

    fn end(&mut self, saved: bool) {
        let stage = if saved { Stage::Saved } else { Stage::Failed };
        // The note is what counts, and it is settled by now.
        let _ = self.show(stage, &self.text.clone(), "", &[]);
    }

    fn show(
        &mut self,
        stage: Stage,
        settled: &str,
        tail: &str,
        levels: &[f32],
    ) -> Result<(), String> {
        let silent = stage == Stage::Recording
            && settled.is_empty()
            && tail.is_empty();
        let view = View {
            text: settled,
            dim: if silent { "speak…" } else { tail },
            status: status::line(stage, self.seconds, levels, self.into),
            keys: stage.keys(),
            cursor: None,
        };
        self.bar.draw(&view).map_err(terminal)
    }
}

fn terminal(e: io::Error) -> String {
    format!("terminal: {e}")
}

/// Leave the speech in the file at `path`, which stays as it is, as `shot`.
fn transcribe(
    ctx: &Context,
    shot: Shot,
    path: &Path,
) -> Result<String, String> {
    ctx.check(&shot)?;
    let engine = Engine::of(ctx)?;
    let name = format!("file-{}.wav", std::process::id());
    let wav = Temp(state_dir(ctx)?.join(name));
    Ffmpeg::default().convert(path, &wav.0)?;
    let samples = audio::samples(&wav.0)?;
    leave(ctx, shot, &engine.load()?.hear(&samples)?)
}

fn state_dir(ctx: &Context) -> Result<PathBuf, String> {
    let dir = ctx.state_dir()?;
    fs::create_dir_all(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// Delete the recording `wav` once `f` has made its note; when it fails,
/// keep what was said, and say how to try again.
fn keep<F>(wav: &Path, f: F) -> Result<String, String>
where
    F: FnOnce() -> Result<String, String>,
{
    let result = f();
    if result.is_ok() {
        let _ = fs::remove_file(wav);
    } else if wav.exists() {
        let again = format!("plc voice file '{}'", wav.display());
        return result.map_err(|e| format!("{e}\nIt is kept: {again}"));
    }
    result
}

/// Leave `text` as `shot`, and return the path of the note it went to.
fn leave(ctx: &Context, shot: Shot, text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("no text".into());
    }
    Ok(ctx.shot(&shot.text(text))?.display().to_string())
}

/// The text on stdin, which must be piped: a terminal would just wait.
fn piped() -> Result<String, String> {
    if io::stdin().is_terminal() {
        let usage = Cli::command().render_usage();
        return Err(format!("no text on stdin\n\n{usage}"));
    }
    let mut bytes = Vec::new();
    io::stdin().read_to_end(&mut bytes).map_err(|e| format!("stdin: {e}"))?;
    String::from_utf8(bytes).map_err(|_| "stdin is not UTF-8 text".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_help_lists_every_command_and_flag_there_is() {
        let cli = Cli::command();
        let flags = cli.get_arguments().map(|a| {
            let long = a.get_long().unwrap();
            format!("-{}, --{long}", a.get_short().unwrap())
        });
        let commands = cli.get_subcommands().map(|c| c.get_name().into());
        let mut want: Vec<String> = flags.chain(commands).collect();
        want.extend(["-h, --help".into(), "-V, --version".into()]);
        let listed = |line: &str| {
            let entry = line.strip_prefix("    ")?.split("  ").next()?;
            let flag = entry.starts_with('-');
            let name = if flag { entry } else { entry.split(' ').next()? };
            let shown = !name.is_empty() && !name.starts_with(['>', '.'])
                && !name.starts_with("voice.");
            shown.then(|| name.to_string())
        };
        let mut have: Vec<String> = HELP.lines().filter_map(listed).collect();
        want.sort();
        have.sort();
        assert_eq!(have, want);
        assert!(HELP.lines().all(|l| l.chars().count() <= 80));
    }

    #[test]
    fn a_recording_is_kept_until_it_is_a_note() {
        let name = format!("plc-voice-keep-{}.wav", std::process::id());
        let wav = Temp(std::env::temp_dir().join(name));
        let fail = || Err("no text".to_string());
        assert_eq!(keep(&wav.0, fail), Err("no text".into()));

        fs::write(&wav.0, "sound").unwrap();
        let err = keep(&wav.0, fail).unwrap_err();
        let again = format!("plc voice file '{}'", wav.0.display());
        assert_eq!(err, format!("no text\nIt is kept: {again}"));
        assert!(wav.0.exists());

        assert_eq!(keep(&wav.0, || Ok("note".into())), Ok("note".into()));
        assert!(!wav.0.exists());
    }
}
