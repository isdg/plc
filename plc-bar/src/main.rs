//! `plc bar` — a plugin that takes a shot typed in a bar, in place in the
//! terminal, where `plc shot` prints a path for an editor to open. It
//! changes the text of a note there too.

mod details;
mod page;
mod stash;

use std::io::{self, IsTerminal as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{ArgGroup, Parser};
use page::{typed, Edit, Name, NewShot, Page as _, To};
use plc_bar::input::Input;
use plc_bar::{Bar, Look};
use plc_plugin::{link, wrap, Context, Open, Shot};
use stash::Stash;

/// Type a shot in a bar, into today's note, this week's or a named one, or
/// change the text of a note.
#[derive(Parser)]
#[command(
    name = "plc-bar",
    bin_name = "plc bar",
    version,
    override_help = include_str!("help/bar.txt"),
    group = ArgGroup::new("named").args(["note", "murmur"])
)]
struct Cli {
    /// Go to this week's note rather than today's.
    #[arg(short = 'w', long = "weekly")]
    weekly: bool,
    /// Go to the note NAME, asked for when not given, found or made as plc
    /// add does.
    #[arg(
        short = 'n',
        long = "note",
        value_name = "NAME",
        conflicts_with = "weekly"
    )]
    note: Option<Option<String>>,
    /// Change the text of a note there already: a NAME, asked for when not
    /// given and found as plc add does, or a PATH.
    #[arg(
        short = 'e',
        long = "edit",
        value_name = "NAME|PATH",
        conflicts_with_all = ["weekly", "note", "murmur", "postfix", "tag"]
    )]
    edit: Option<Option<PathBuf>>,
    /// Write the murmur note NAME, asked for when not given, or change its
    /// text when plc murmur finds one.
    #[arg(
        short = 'm',
        long = "murmur",
        value_name = "NAME",
        conflicts_with_all = ["weekly", "note", "postfix", "tag"]
    )]
    murmur: Option<Option<String>>,
    /// Sign the shot TEXT rather than isg.
    #[arg(short = 'x', long = "postfix", value_name = "TEXT")]
    postfix: Option<String>,
    /// Put a `@TAG` line above the text.
    #[arg(short = 't', long = "tag", value_name = "TAG")]
    tag: Option<String>,
    /// The NAME of -n or -m, when flags come between.
    #[arg(value_name = "NAME", requires = "named")]
    name: Option<String>,
}

impl Cli {
    /// Give -n or -m the NAME that came after other flags.
    fn join_name(&mut self) -> Result<(), String> {
        let Some(name) = self.name.take() else { return Ok(()) };
        let slot = match self.note {
            Some(_) => &mut self.note,
            None => &mut self.murmur,
        };
        if let Some(Some(first)) = slot {
            return Err(format!("one NAME, not {first:?} and {name:?}"));
        }
        *slot = Some(Some(name));
        Ok(())
    }

    fn shot(&self) -> Shot {
        let shot = match (&self.note, &self.murmur) {
            (Some(Some(name)), _) => Shot::note(name),
            (_, Some(Some(name))) => Shot::murmur(name),
            _ if self.weekly => Shot::weekly(),
            _ => Shot::daily(),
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

    /// Whether it goes to a note of its own name, not a day's or a week's.
    fn is_named(&self) -> bool {
        self.note.is_some() || self.murmur.is_some()
    }

    /// Where the shot goes and under what, for people: `daily`, `call` and
    /// `@pr`.
    fn label(&self) -> Vec<String> {
        if let Some(Some(name)) = &self.murmur {
            return vec!["murmur".into(), name.trim().to_string()];
        }
        let note = match &self.note {
            Some(Some(name)) => name.trim(),
            _ if self.weekly => "weekly",
            _ => "daily",
        };
        let tag = self.tag.as_deref().map(|tag| link(tag.trim()));
        [note].into_iter().chain(self.postfix.as_deref())
            .map(str::to_string)
            .chain(tag)
            .collect()
    }
}

fn main() -> ExitCode {
    plc_plugin::run("bar", |ctx| take(ctx, Cli::parse()))
}

/// Have a shot or the text of a note typed, and save it. All that can be
/// wrong with it is found before it is.
fn take(ctx: &Context, mut cli: Cli) -> Result<String, String> {
    let look = Look::of(ctx)?;
    cli.join_name()?;
    let mut note = match (&cli.edit, &cli.murmur) {
        (Some(Some(at)), _) => Some(open(ctx, at)?),
        (_, Some(Some(name))) => murmur(ctx, name)?,
        _ => None,
    };
    if note.is_none() && cli.edit.is_none() {
        ctx.check(&cli.shot())?;
    }
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err("needs a terminal; plc shot -i TEXT does not".into());
    }
    let mut bar = Bar::open(look).map_err(terminal)?;
    if let Some(None) = cli.edit {
        let page = Name::new(ctx, "note", Context::find).there().opened();
        note = Some(ctx.open(&existing(ctx, &ask(&mut bar, page)?)?)?);
    }
    if let Some(None) = cli.note {
        let page = Name::new(ctx, "note", Context::note);
        cli.note = Some(Some(ask(&mut bar, page)?));
    }
    if let Some(None) = cli.murmur {
        let page = Name::new(ctx, "murmur", Context::murmur).opened();
        let name = ask(&mut bar, page)?;
        note = murmur(ctx, &name)?;
        cli.murmur = Some(Some(name));
    }
    match note {
        Some(note) => edit(ctx, bar, note),
        None => shoot(ctx, bar, cli),
    }
}

/// Have the name of a note typed.
fn ask(bar: &mut Bar, mut page: Name) -> Result<String, String> {
    let mut name = Input::default();
    if !typed(bar, &mut name, &mut page).map_err(terminal)? {
        return Err("cancelled".into());
    }
    Ok(name.text().trim().to_string())
}

/// Open the note `at` a path, or of that name: a word that is no note in
/// the current directory.
fn open(ctx: &Context, at: &Path) -> Result<Open, String> {
    let name = at.to_str().filter(|name| !name.contains('/'));
    let here = at.extension().is_some_and(|e| e == "md") && at.is_file();
    match name.filter(|_| !here) {
        Some(name) => ctx.open(&existing(ctx, name)?),
        None => ctx.open(at),
    }
}

fn existing(ctx: &Context, name: &str) -> Result<PathBuf, String> {
    ctx.find(name)?.ok_or_else(|| page::no_note(name))
}

/// The murmur note `name`, opened, if there is one.
fn murmur(ctx: &Context, name: &str) -> Result<Option<Open>, String> {
    ctx.murmur(name)?.map(|path| ctx.open(&path)).transpose()
}

fn shoot(
    ctx: &Context,
    mut bar: Bar,
    mut cli: Cli,
) -> Result<String, String> {
    let mut input = Input::default();
    let to = match &cli.note {
        Some(Some(name)) => match ctx.note(name)? {
            Some(path) => To::There(details::of(ctx, &path)),
            None => To::New,
        },
        // One there already is edited, not shot into.
        _ if cli.murmur.is_some() => To::New,
        _ => To::Dated,
    };
    let mut page = NewShot { cli: &mut cli, stash: Stash::of(ctx), to };
    let done = typed(&mut bar, &mut input, &mut page).map_err(terminal)?;
    drop(bar);
    if !done {
        return Err("cancelled".into());
    }
    let text = input.text().trim_end().trim_start_matches('\n');
    let left = ctx.shot(&cli.shot().text(wrap::text(text)));
    // The bar may show only the end of a long text.
    let note = left.map_err(|e| format!("{e}\n\n{text}"))?;
    Ok(note.display().to_string())
}

fn edit(
    ctx: &Context,
    mut bar: Bar,
    note: Open,
) -> Result<String, String> {
    let mut input = Input::holding(note.text());
    let details = details::of(ctx, note.path());
    let mut page = Edit { note, details, refused: None };
    let done = typed(&mut bar, &mut input, &mut page).map_err(terminal)?;
    drop(bar);
    if done {
        return Ok(page.note.path().display().to_string());
    }
    // What could not be saved is there to be copied.
    let dirty = page.is_dirty(input.text());
    Err(match page.refused.filter(|_| dirty) {
        Some(why) => format!("{why}\n\n{}", input.text()),
        None => "cancelled".to_string(),
    })
}

fn terminal(e: io::Error) -> String {
    format!("terminal: {e}")
}
