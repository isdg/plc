//! `plc bar` — a plugin that takes a shot typed in a bar, in place in the
//! terminal, where `plc shot` prints a path for an editor to open.

use std::io::{self, IsTerminal as _};
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use plc_bar::event::{Event, KeyCode, KeyEventKind};
use plc_bar::input::{Asked, Input};
use plc_bar::style::Stylize as _;
use plc_bar::{Bar, Span, View};
use plc_plugin::{Context, Shot};

const KEYS: &str = "enter save · shift-enter line · esc cancel";
const AGAIN: &str = "  esc again to discard the text";
/// How long to wait for a key; the bar only changes on one.
const WAIT: Duration = Duration::from_secs(3600);

/// Type a shot in a bar, into today's note.
#[derive(Parser)]
#[command(
    name = "plc-bar",
    bin_name = "plc bar",
    version,
    override_help = include_str!("help/bar.txt")
)]
struct Cli {
    /// Go to this week's note rather than today's.
    #[arg(short = 'w', long = "weekly")]
    weekly: bool,
    /// Sign the shot TEXT rather than isg.
    #[arg(short = 'x', long = "postfix", value_name = "TEXT")]
    postfix: Option<String>,
    /// Put a `[[TAG]]` line above the text.
    #[arg(short = 't', long = "tag", value_name = "TAG")]
    tag: Option<String>,
}

impl Cli {
    fn shot(&self) -> Shot {
        let shot = if self.weekly { Shot::weekly() } else { Shot::daily() };
        let shot = match &self.postfix {
            Some(postfix) => shot.postfix(postfix),
            None => shot,
        };
        match &self.tag {
            Some(tag) => shot.tag(tag),
            None => shot,
        }
    }

    /// Where the shot goes, for people: `daily · call`.
    fn label(&self) -> String {
        let note = if self.weekly { "weekly" } else { "daily" };
        match &self.postfix {
            Some(postfix) => format!("{note} · {postfix}"),
            None => note.to_string(),
        }
    }
}

fn main() -> ExitCode {
    plc_plugin::run("bar", |ctx| take(ctx, Cli::parse()))
}

/// Have the shot typed, and leave it. All that can be wrong with it is
/// found before it is.
fn take(ctx: &Context, mut cli: Cli) -> Result<String, String> {
    ctx.check(&cli.shot())?;
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err("needs a terminal; plc shot -i TEXT does not".into());
    }
    let mut bar = Bar::open().map_err(terminal)?;
    let text = typed(&mut bar, &mut cli).map_err(terminal)?;
    let text = text.ok_or("cancelled")?;
    let left = ctx.shot(&cli.shot().text(&text));
    let into = cli.label();
    let status = match left {
        Ok(_) => vec!["  ✓".to_string().green(), dim(" saved to", &into)],
        Err(_) => vec!["  ✗".to_string().red(), dim(" not", "saved")],
    };
    let _ = bar.draw(&View { text: &text, status, ..View::default() });
    // The bar may have shown only the end of a long text.
    let note = left.map_err(|e| format!("{e}\n\n{text}"))?;
    Ok(note.display().to_string())
}

/// The text typed until Enter; none when it was cancelled. Tab moves the
/// shot between the daily and the weekly note.
fn typed(bar: &mut Bar, cli: &mut Cli) -> io::Result<Option<String>> {
    let mut input = Input::default();
    let mut leaving = false;
    loop {
        let status = match leaving {
            true => vec![AGAIN.to_string().yellow()],
            false => vec![dim(" ", &cli.label())],
        };
        bar.draw(&View {
            text: input.text(),
            cursor: Some(input.cursor()),
            status,
            keys: if leaving { "" } else { KEYS },
            ..View::default()
        })?;
        let Some(event) = bar.event(WAIT)? else { continue };
        cli.weekly ^= is_tab(&event);
        let asked = input.on(&event, plc_bar::text_width()?);
        let blank = input.text().trim().is_empty();
        match asked {
            Some(Asked::Enter) if !blank => break,
            Some(Asked::Cancel) if blank || leaving => {
                bar.draw(&View {
                    text: input.text(),
                    status: vec!["  ✗".to_string().red(), dim(" not", "saved")],
                    ..View::default()
                })?;
                return Ok(None);
            }
            _ => leaving = asked == Some(Asked::Cancel),
        }
    }
    let text = input.text().trim_end().trim_start_matches('\n');
    Ok(Some(text.to_string()))
}

fn is_tab(event: &Event) -> bool {
    matches!(event, Event::Key(key)
        if key.code == KeyCode::Tab && key.kind == KeyEventKind::Press)
}

fn dim(what: &str, into: &str) -> Span {
    format!("{what} {into}").dim()
}

fn terminal(e: io::Error) -> String {
    format!("terminal: {e}")
}
