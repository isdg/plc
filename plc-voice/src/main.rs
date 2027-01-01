//! `plc voice` — a plugin that leaves what you say in the daily note.
//!
//!   `plc voice`           record until Enter, showing the text so far
//!   `plc voice -f FILE`   transcribe a recording
//!   `plc voice -i`        transcribe those synced to the inbox
//!   `… | plc voice`       take the text on stdin
//!
//! With a NAME it goes in that note, with `-n` in a file of its own, else in
//! the day's as a block. It is signed `voice` where `plc shot` signs as the
//! user does, so what was spoken can be told from what was typed.

mod audio;
mod engine;
mod inbox;
mod live;
mod status;

use std::fs;
use std::io::{self, IsTerminal as _, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use chrono::Local;
use clap::Parser;
use plc_bar::{Bar, Look, View};
use plc_plugin::{wrap, Context, Shot};

use audio::{Ffmpeg, Recording, Temp, RATE};
use engine::Engine;
use inbox::{Inbox, Recording as Memo};
use live::Live;
use status::{Key, Stage};

/// What signs a dictated block.
const SIGN: &str = "voice";
const HELP: &str = include_str!("help/voice.txt");
/// How often the bar is drawn while recording.
const FRAME: Duration = Duration::from_millis(80);

/// Leave what you say in today's note or the note NAME, signed `voice`:
/// recorded, from a file, or the text on stdin when it is piped.
#[derive(Parser)]
#[command(
    name = "plc-voice",
    bin_name = "plc voice",
    version,
    override_help = HELP
)]
struct Cli {
    /// Go to the note NAME, found or made as plc note does.
    #[arg(value_name = "NAME", conflicts_with_all = ["weekly", "new"])]
    note: Option<String>,
    /// Go to this week's note rather than today's.
    #[arg(short = 'w', long = "weekly")]
    weekly: bool,
    /// Make a file of the text, `…+voice.md`, beside the note.
    #[arg(short = 'n', long = "new")]
    new: bool,
    /// Transcribe a recording, in any format ffmpeg reads.
    #[arg(short = 'f', long = "file", value_name = "FILE")]
    file: Option<PathBuf>,
    /// Transcribe every recording in `voice.inbox`, each into the note of
    /// the day it was made, and move it to `done` there.
    #[arg(short = 'i', long = "inbox", conflicts_with = "file")]
    inbox: bool,
    /// Add to the signature: `-x call` signs the text `voice+call`.
    #[arg(short = 'x', long = "postfix", value_name = "TEXT")]
    postfix: Option<String>,
    /// Put a `@TAG` line above the text.
    #[arg(short = 't', long = "tag", value_name = "TAG")]
    tag: Option<String>,
}

impl Cli {
    fn shot(&self) -> Result<Shot, String> {
        let shot = match &self.note {
            Some(name) => Shot::note(named(name)?),
            None if self.weekly => Shot::weekly(),
            None => Shot::daily(),
        };
        let shot = if self.new { shot.new_file() } else { shot };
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

    /// The same for people: `daily` and `voice+call`.
    fn label(&self) -> [String; 2] {
        let note = match &self.note {
            Some(name) => name.trim(),
            None if self.weekly => "weekly",
            None => "daily",
        };
        let new = if self.new { "new " } else { "" };
        let sign = match self.postfix.as_deref().map(str::trim) {
            None => SIGN.to_string(),
            Some(postfix) => format!("{SIGN}+{postfix}"),
        };
        [format!("{new}{note}"), sign]
    }
}

/// The note's `name`, unless it is a recording's, meant for `-f`.
fn named(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    match [name, trimmed].into_iter().find(|name| is_recording(name)) {
        Some(file) => {
            Err(format!("{file} is a file: {}", again(Path::new(file))))
        }
        None => Ok(trimmed),
    }
}

/// Whether `name` is a file here that is no note's. One with no extension
/// may well share a note's name, but not when it is a path.
fn is_recording(name: &str) -> bool {
    let path = Path::new(name);
    let foreign = match path.extension() {
        Some(extension) => extension != "md",
        None => name.contains('/'),
    };
    foreign && path.is_file()
}

/// The command that transcribes `recording`, to paste in a shell.
fn again(recording: &Path) -> String {
    let path = recording.display().to_string().replace('\'', r"'\''");
    let here = if path.starts_with('-') { "./" } else { "" };
    format!("plc voice -f '{here}{path}'")
}

fn main() -> ExitCode {
    plc_plugin::run("voice", |ctx| {
        let cli = Cli::parse();
        let shot = cli.shot()?;
        match &cli.file {
            Some(path) => transcribe(ctx, shot, path),
            None if cli.inbox => import(ctx, &shot),
            None if io::stdin().is_terminal() => {
                record(ctx, shot, &cli.label())
            }
            None => {
                ctx.check(&shot)?;
                leave(ctx, shot, &piped()?)
            }
        }
    })
}

/// Record, and leave what was said as `shot`. All that can be wrong with
/// the shot or the model is found before a word is spoken.
fn record(
    ctx: &Context,
    shot: Shot,
    into: &[String],
) -> Result<String, String> {
    if !cfg!(target_os = "macos") {
        return Err("recording is for macOS only; plc voice -f is not".into());
    }
    ctx.check(&shot)?;
    let engine = Engine::of(ctx)?;
    let look = Look::of(ctx)?;
    let input = ctx.setting("input")?.unwrap_or(":0".to_string());
    let name = Local::now().format("%Y-%m-%dT%H.%M.%S.wav").to_string();
    let wav = state_dir(ctx)?.join(name);
    let mut screen = Screen::open(look, into)?;
    keep(&wav, || {
        let said = screen.listen(engine, &input, &wav);
        leave(ctx, shot, &said?)
    })
}

/// The bar over one recording, and what it last showed.
struct Screen<'a> {
    bar: Bar,
    into: &'a [String],
    seconds: usize,
    text: String,
}

impl Screen<'_> {
    fn open(look: Look, into: &[String]) -> Result<Screen<'_>, String> {
        let bar = Bar::open(look).map_err(terminal)?;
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
        let text = ears.hear(&audio::samples(wav)?)?;
        self.show(Stage::Done, &text, "", &[])?;
        Ok(text)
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
            name: stage.name(),
            keys: stage.keys(),
            ..View::default()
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
    let samples = sound(ctx, path)?;
    leave(ctx, shot, &engine.load()?.hear(&samples)?)
}

/// The sound of the file at `path`, as the engine hears it.
fn sound(ctx: &Context, path: &Path) -> Result<Vec<f32>, String> {
    let name = format!("file-{}.wav", std::process::id());
    let wav = Temp(state_dir(ctx)?.join(name));
    Ffmpeg::default().convert(path, &wav.0)?;
    audio::samples(&wav.0)
}

/// Leave the speech in each recording of the inbox as `shot`, taken when it
/// was made, and return the paths of the notes.
fn import(ctx: &Context, shot: &Shot) -> Result<String, String> {
    ctx.check(shot)?;
    let inbox = Inbox::of(ctx)?;
    let engine = Engine::of(ctx)?;
    let memos = inbox.recordings(&Ffmpeg::default())?;
    if memos.is_empty() {
        eprintln!("voice: nothing new in {}", inbox.shown);
        return Ok(String::new());
    }
    inbox.prepare()?;
    let mut ears = engine.load()?;
    import_each(&inbox, &memos, |memo| {
        let text = ears.hear(&sound(ctx, &memo.path)?)?;
        leave(ctx, shot.clone().at(memo.made.into()), &text)
    })
}

/// Make a note of each of `memos` with `note`, which returns its path, and
/// put it away. One that fails stays, said on stderr, and the rest go on.
fn import_each<F>(
    inbox: &Inbox,
    memos: &[Memo],
    mut note: F,
) -> Result<String, String>
where
    F: FnMut(&Memo) -> Result<String, String>,
{
    let (mut notes, mut failed) = (Vec::new(), 0);
    for memo in memos {
        let made = note(memo).and_then(|path| {
            if !notes.contains(&path) {
                notes.push(path);
            }
            inbox.put_away(&memo.path)
        });
        if let Err(e) = made {
            eprintln!("voice: {}: {e}", memo.name());
            failed += 1;
        }
    }
    let notes = notes.join("\n");
    if failed == 0 {
        return Ok(notes);
    }
    if !notes.is_empty() {
        let _ = writeln!(io::stdout(), "{notes}");
    }
    let (n, dir) = (memos.len(), &inbox.shown);
    Err(format!("{failed} of {n} recordings stay in {dir}"))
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
        let again = again(wav);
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
    Ok(ctx.shot(&shot.text(wrap::text(text)))?.display().to_string())
}

/// The text on stdin.
fn piped() -> Result<String, String> {
    let mut bytes = Vec::new();
    io::stdin().read_to_end(&mut bytes).map_err(|e| format!("stdin: {e}"))?;
    String::from_utf8(bytes).map_err(|_| "stdin is not UTF-8 text".into())
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory as _;

    use super::*;

    #[test]
    fn the_help_lists_the_name_and_every_flag_there_is() {
        let cli = Cli::command();
        let args = cli.get_arguments().map(|a| match a.get_long() {
            Some(long) => format!("-{}, --{long}", a.get_short().unwrap()),
            None => a.get_value_names().unwrap()[0].to_string(),
        });
        let mut want: Vec<String> = args.collect();
        want.extend(["-h, --help".into(), "-V, --version".into()]);
        let listed = |line: &str| {
            let entry = line.strip_prefix("    ")?.split("  ").next()?;
            let shown = !entry.is_empty() && !entry.starts_with(['>', '.'])
                && !entry.starts_with("voice.");
            shown.then(|| entry.to_string())
        };
        let mut have: Vec<String> = HELP.lines().filter_map(listed).collect();
        want.sort();
        have.sort();
        assert_eq!(have, want);
        assert!(HELP.lines().all(|l| l.chars().count() <= 80));
    }

    #[test]
    fn a_quote_or_a_dash_in_a_path_can_be_pasted() {
        let quote = again(Path::new("it's.m4a"));
        assert_eq!(quote, r"plc voice -f 'it'\''s.m4a'");
        let dash = again(Path::new("-a.m4a"));
        assert_eq!(dash, "plc voice -f './-a.m4a'");
    }

    #[test]
    fn a_recording_that_fails_stays_in_the_inbox() {
        let name = format!("plc-voice-import-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(&dir).unwrap();
        for name in ["a 2026-12-20", "b 2026-12-21", "c 2026-12-19"] {
            fs::write(dir.join(name), "no sound").unwrap();
        }
        fs::write(dir.join(".hidden"), "").unwrap();
        let inbox = Inbox::new(dir.clone(), "~/in".into());
        inbox.prepare().unwrap();
        let memos = inbox.recordings(&Ffmpeg("true".into())).unwrap();
        let mut heard = Vec::new();
        let result = import_each(&inbox, &memos, |memo| {
            heard.push(memo.name());
            match memo.name().starts_with('a') {
                true => Err("no text".into()),
                false => Ok("note".into()),
            }
        });
        let there = |name| dir.join(name).is_file();
        let stays = [there("a 2026-12-20"), there("b 2026-12-21")];
        let done = [there("done/b 2026-12-21"), there("done/c 2026-12-19")];
        let rest = inbox.recordings(&Ffmpeg("true".into())).unwrap();
        let again = import_each(&inbox, &rest, |_| Ok("note".into()));
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(heard, ["c 2026-12-19", "a 2026-12-20", "b 2026-12-21"]);
        assert_eq!(result, Err("1 of 3 recordings stay in ~/in".into()));
        assert_eq!((stays, done), ([true, false], [true, true]));
        assert_eq!(again, Ok("note".into()));
    }

    #[test]
    fn a_recording_is_kept_until_it_is_a_note() {
        let name = format!("plc-voice-keep-{}.wav", std::process::id());
        let wav = Temp(std::env::temp_dir().join(name));
        let fail = || Err("no text".to_string());
        assert_eq!(keep(&wav.0, fail), Err("no text".into()));

        fs::write(&wav.0, "sound").unwrap();
        let err = keep(&wav.0, fail).unwrap_err();
        let again = format!("plc voice -f '{}'", wav.0.display());
        assert_eq!(err, format!("no text\nIt is kept: {again}"));
        assert!(wav.0.exists());

        assert_eq!(keep(&wav.0, || Ok("note".into())), Ok("note".into()));
        assert!(!wav.0.exists());
    }
}
