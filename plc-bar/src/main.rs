//! `plc bar` — a plugin that takes a shot typed in a bar, in place in the
//! terminal, where `plc shot` prints a path for an editor to open.

use std::io::{self, IsTerminal as _};
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use plc_bar::event::{Event, KeyCode, KeyEventKind};
use plc_bar::input::{Asked, Input};
use plc_bar::style::Stylize as _;
use plc_bar::{Bar, Look, View};
use plc_plugin::{Context, Shot};

const KEYS: [&str; 3] = ["enter save", "shift-enter line", "esc cancel"];
const AGAIN: &str = "esc again to discard the text";
/// How long to wait for a key; the bar only changes on one.
const WAIT: Duration = Duration::from_secs(3600);

/// Type a shot in a bar, into today's note, this week's or a named one.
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
    /// Go to the note NAME, found or made as plc add does.
    #[arg(
        short = 'n',
        long = "note",
        value_name = "NAME",
        conflicts_with = "weekly"
    )]
    note: Option<String>,
    /// Sign the shot TEXT rather than isg.
    #[arg(short = 'x', long = "postfix", value_name = "TEXT")]
    postfix: Option<String>,
    /// Put a `[[TAG]]` line above the text.
    #[arg(short = 't', long = "tag", value_name = "TAG")]
    tag: Option<String>,
}

impl Cli {
    fn shot(&self) -> Shot {
        let shot = match &self.note {
            Some(name) => Shot::note(name),
            None if self.weekly => Shot::weekly(),
            None => Shot::daily(),
        };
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
        let note = match &self.note {
            Some(name) => name.trim(),
            None if self.weekly => "weekly",
            None => "daily",
        };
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
    let look = Look::of(ctx)?;
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err("needs a terminal; plc shot -i TEXT does not".into());
    }
    let mut bar = Bar::open(look).map_err(terminal)?;
    let text = typed(&mut bar, &mut cli).map_err(terminal)?;
    drop(bar);
    let text = text.ok_or("cancelled")?;
    let left = ctx.shot(&cli.shot().text(&text));
    // The bar may show only the end of a long text.
    let note = left.map_err(|e| format!("{e}\n\n{text}"))?;
    Ok(note.display().to_string())
}

/// The text typed until Enter; none when it was cancelled. Tab moves the
/// shot between the daily and the weekly note, but not out of a named one.
fn typed(bar: &mut Bar, cli: &mut Cli) -> io::Result<Option<String>> {
    let mut input = Input::default();
    let mut leaving = false;
    let saved = loop {
        show(bar, &input, cli, leaving)?;
        let Some(event) = bar.event(WAIT)? else { continue };
        cli.weekly ^= cli.note.is_none() && is_tab(&event);
        let asked = input.on(&event, plc_bar::text_width()?);
        let blank = input.text().trim().is_empty();
        match asked {
            Some(Asked::Enter) if !blank => break true,
            Some(Asked::Cancel) if blank || leaving => break false,
            _ => leaving = asked == Some(Asked::Cancel),
        }
    };
    show(bar, &input, cli, false)?;
    let text = input.text().trim_end().trim_start_matches('\n');
    Ok(saved.then(|| text.to_string()))
}

fn show(
    bar: &mut Bar,
    input: &Input,
    cli: &Cli,
    leaving: bool,
) -> io::Result<()> {
    let status = match leaving {
        true => vec![AGAIN.to_string().yellow()],
        false => vec![cli.label().dim()],
    };
    bar.draw(&View {
        text: input.text(),
        cursor: Some(input.cursor()),
        status: vec![status],
        keys: if leaving { &[] } else { &KEYS },
        ..View::default()
    })
}

fn is_tab(event: &Event) -> bool {
    matches!(event, Event::Key(key)
        if key.code == KeyCode::Tab && key.kind == KeyEventKind::Press)
}

fn terminal(e: io::Error) -> String {
    format!("terminal: {e}")
}
