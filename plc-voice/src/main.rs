//! `plc voice` — a plugin that leaves dictated text in the daily note.
//!
//! The text is a block of its own, signed `voice` where `plc shot` signs
//! `isg`, so what was spoken can be told from what was typed.

use std::io::{self, IsTerminal as _, Read as _};
use std::process::ExitCode;

use clap::{Args, CommandFactory as _, Parser};
use plc_plugin::{Context, Shot};

/// What signs a dictated block.
const SIGN: &str = "voice";

/// Leave the text on stdin in today's note, signed `voice`.
#[derive(Parser)]
#[command(name = "plc-voice", bin_name = "plc voice", version)]
struct Cli {
    #[command(flatten)]
    into: Into,
}

/// Where the text goes, and under what.
#[derive(Args)]
struct Into {
    /// Go to this week's note rather than today's.
    #[arg(short = 'w', long = "weekly")]
    weekly: bool,
    /// Add to the signature: `-x call` signs the text `voice+call`.
    #[arg(short = 'x', long = "postfix", value_name = "TEXT")]
    postfix: Option<String>,
    /// Put a `[[TAG]]` line above the text.
    #[arg(short = 't', long = "tag", value_name = "TAG")]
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
}

fn main() -> ExitCode {
    plc_plugin::run("voice", |ctx| {
        let cli = Cli::parse();
        let shot = cli.into.shot()?;
        leave(ctx, shot, &piped()?)
    })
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
