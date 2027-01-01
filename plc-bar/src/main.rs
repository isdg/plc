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
use page::{typed, Edit, Name, NewShot, Page as _};
use plc_bar::input::Input;
use plc_bar::{Bar, Look};
use plc_plugin::{link, wrap, Context, Open, Shot};

/// Type a shot in a bar, into today's note, this week's or a named one, or
/// change the text of a note.
#[derive(Parser)]
#[command(
    name = "plc-bar",
    bin_name = "plc bar",
    version,
    override_help = include_str!("help/bar.txt"),
    group = ArgGroup::new("named").args(["note", "kind", "murmur"])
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
    /// given and found as plc note does, or a PATH.
    #[arg(
        short = 'e',
        long = "edit",
        value_name = "NAME|PATH",
        conflicts_with_all = [
            "weekly", "note", "kind", "murmur", "postfix", "tag",
        ]
    )]
    edit: Option<Option<PathBuf>>,
    /// Write the note NAME of this KIND, one whose notes are named by hand,
    /// or change its text when plc KIND finds one. NAME comes after it, and
    /// is asked for when not given.
    #[arg(
        short = 'k',
        long = "kind",
        value_name = "KIND",
        conflicts_with_all = ["weekly", "postfix", "tag"]
    )]
    kind: Option<String>,
    /// The same as -k murmur NAME.
    #[arg(
        short = 'm',
        long = "murmur",
        value_name = "NAME",
        conflicts_with_all = ["weekly", "postfix", "tag"]
    )]
    murmur: Option<Option<String>>,
    /// What -k or -m say: the kind, and the name when it is known.
    #[arg(skip)]
    named: Option<(String, Option<String>)>,
    /// Sign the shot TEXT rather than as the user does.
    #[arg(short = 'x', long = "postfix", value_name = "TEXT")]
    postfix: Option<String>,
    /// Put a `@TAG` line above the text.
    #[arg(short = 't', long = "tag", value_name = "TAG")]
    tag: Option<String>,
    /// The NAME of -k, or of -n or -m when flags come between.
    #[arg(value_name = "NAME", requires = "named")]
    name: Option<String>,
}

impl Cli {
    /// Give -k, -n or -m the NAME that came after it or other flags.
    fn join_name(&mut self) -> Result<(), String> {
        let murmur = self.murmur.take().map(|name| ("murmur".into(), name));
        self.named = self.kind.take().map(|kind| (kind, None)).or(murmur);
        let Some(name) = self.name.take() else { return Ok(()) };
        let slot = match &mut self.named {
            Some((_, slot)) => slot,
            None => self.note.get_or_insert_default(),
        };
        if let Some(first) = slot {
            return Err(format!("one NAME, not {first:?} and {name:?}"));
        }
        *slot = Some(name);
        Ok(())
    }

    fn shot(&self) -> Shot {
        let shot = match (&self.note, &self.named) {
            (Some(Some(name)), _) => Shot::note(name),
            (_, Some((kind, Some(name)))) => Shot::named(kind, name),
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
        self.note.is_some() || self.named.is_some()
    }

    /// Where the shot goes and under what, for people: `daily`, `call` and
    /// `@pr`.
    fn label(&self) -> Vec<String> {
        if let Some((kind, Some(name))) = &self.named {
            return vec![kind.clone(), name.trim().to_string()];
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
    let mut note = match (&cli.edit, &cli.named) {
        (Some(Some(at)), _) => Some(open(ctx, at)?),
        (_, Some((kind, Some(name)))) => named(ctx, kind, name)?,
        (_, Some((kind, None))) => ctx.check_kind(kind).map(|()| None)?,
        _ => None,
    };
    if note.is_none() && cli.edit.is_none() {
        // With a name still to be asked, the shot is to no note yet.
        match (&cli.note, &cli.named) {
            (Some(None), _) | (_, Some((_, None))) => {
                ctx.check_marks(&cli.shot())?;
            }
            _ => ctx.check(&cli.shot())?,
        }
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
    if let Some((kind, slot @ None)) = &mut cli.named {
        let find = |ctx: &Context, name: &str| ctx.named(kind, name);
        let page = Name::new(ctx, kind, find).opened();
        let name = ask(&mut bar, page)?;
        note = named(ctx, kind, &name)?;
        *slot = Some(name);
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

/// The note `name` of `kind`, opened, if there is one.
fn named(
    ctx: &Context,
    kind: &str,
    name: &str,
) -> Result<Option<Open>, String> {
    ctx.named(kind, name)?.map(|path| ctx.open(&path)).transpose()
}

fn shoot(
    ctx: &Context,
    mut bar: Bar,
    mut cli: Cli,
) -> Result<String, String> {
    let mut input = Input::default();
    let mut page = NewShot::new(ctx, &mut cli)?;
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
    let wraps = !ctx.is_own(&note)?;
    let mut page = Edit { ctx, note, details, wraps, refused: None };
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
