//! What the bar is open for: a shot, the name of a note, or its text.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use plc_bar::event::{Event, KeyCode, KeyEventKind};
use plc_bar::input::{latin, Asked, Input, Spot};
use plc_bar::search::Search;
use plc_bar::style::Stylize as _;
use plc_bar::{Bar, Span, View};
use plc_plugin::{wrap, Context, Open};

use crate::details;
use crate::stash::Stash;
use crate::Cli;

const STASHED: &str = "1 stashed (ctrl-shift-s)";
const SEARCHING: &[&str] = &["enter stay", "esc back"];
/// How long to wait for a key; the bar only changes on one.
const WAIT: Duration = Duration::from_secs(3600);

pub trait Page {
    /// Said when leaving would lose something.
    const AGAIN: &str = "esc again to discard the text";

    /// What the text is for.
    fn status(&self) -> Vec<Vec<Span>>;

    fn keys(&self) -> &'static [&'static str] {
        &["enter save", "shift-enter line", "esc cancel"]
    }

    /// Which part of the status is the note's name.
    fn name(&self) -> Option<usize> {
        None
    }

    /// What there is to say of the note, under the status.
    fn details(&self) -> &[String] {
        &[]
    }

    /// Take note of the `text` after each event.
    fn on_text(&mut self, _text: &str) {}

    fn tab(&mut self) {}

    /// Whether leaving `text` would lose something.
    fn is_dirty(&self, text: &str) -> bool {
        !text.trim().is_empty()
    }

    /// Whether Enter is done with `text`; if not, why, when there is more
    /// to say than that it is blank.
    fn enter(&mut self, text: &str) -> Result<bool, String> {
        Ok(!text.trim().is_empty())
    }

    fn stash(&mut self, _: &mut Input) -> Result<(), String> {
        Ok(())
    }
}

/// Have `page` typed in `input`, until Enter; false when it was cancelled.
pub fn typed<P: Page>(
    bar: &mut Bar,
    input: &mut Input,
    page: &mut P,
) -> io::Result<bool> {
    let mut leaving = false;
    let mut alert = None;
    let done = loop {
        show(bar, input, page, alert.take())?;
        let Some(event) = bar.event(WAIT)? else { continue };
        if is_tab(&event) {
            page.tab();
        }
        let width = plc_bar::text_width()?;
        let asked = input.on(&event, width);
        page.on_text(input.text());
        let dirty = page.is_dirty(input.text());
        match asked {
            Some(Asked::Enter) => match page.enter(input.text()) {
                Ok(true) => break true,
                Ok(false) => {}
                Err(why) => alert = Some(why),
            },
            Some(Asked::Cancel) if !dirty || leaving => break false,
            Some(Asked::Cancel) => alert = Some(P::AGAIN.to_string()),
            Some(Asked::Stash) => alert = page.stash(input).err(),
            Some(Asked::Clear) => bar.clear()?,
            Some(Asked::Window(spot)) => {
                let rows = bar.rows();
                let row = match spot {
                    Spot::Middle => rows.start + rows.len() / 2,
                    Spot::Top => rows.start,
                    Spot::Bottom => rows.end.saturating_sub(1),
                };
                input.go_to_row(row, width);
            }
            None => {}
        }
        leaving = asked == Some(Asked::Cancel);
    };
    show(bar, input, page, None)?;
    Ok(done)
}

/// Draw the bar, with `alert` in place of all there is under the text.
fn show<P: Page>(
    bar: &mut Bar,
    input: &Input,
    page: &P,
    alert: Option<String>,
) -> io::Result<()> {
    let search = input.search();
    let name = page.name().filter(|_| alert.is_none() && search.is_none());
    let (status, keys, details) = match (alert, search) {
        (Some(alert), _) => {
            (vec![vec![alert.yellow()]], &[][..], &[][..])
        }
        (_, Some(search)) => {
            (parts([search.label()]), SEARCHING, page.details())
        }
        _ => (page.status(), page.keys(), page.details()),
    };
    bar.draw(&View {
        text: input.text(),
        cursor: Some(input.cursor()),
        mark: search.and_then(Search::found),
        status,
        name,
        keys,
        details,
        ..View::default()
    })
}

/// A new shot. Tab moves it between the daily and the weekly note, but not
/// out of a named one.
pub struct NewShot<'a> {
    pub cli: &'a mut Cli,
    pub stash: Stash,
    pub to: To,
}

/// What a shot does to the note it goes to.
pub enum To {
    /// Today's or this week's.
    Dated,
    New,
    /// One there already, and what there is to say of it.
    There(Vec<String>),
}

impl Page for NewShot<'_> {
    fn status(&self) -> Vec<Vec<Span>> {
        let stashed = self.stash.is_full();
        let stashed = stashed.then(|| STASHED.to_string());
        let state = match self.to {
            To::Dated => None,
            To::New => Some("new".to_string()),
            To::There(_) => Some("append".to_string()),
        };
        parts(self.cli.label().into_iter().chain(state).chain(stashed))
    }

    fn keys(&self) -> &'static [&'static str] {
        match self.to {
            To::Dated => &["enter save", "shift-enter line", "esc cancel"],
            To::New => &["enter create", "shift-enter line", "esc cancel"],
            To::There(_) => {
                &["enter append", "shift-enter line", "esc cancel"]
            }
        }
    }

    fn details(&self) -> &[String] {
        match &self.to {
            To::There(details) => details,
            To::Dated | To::New => &[],
        }
    }

    fn name(&self) -> Option<usize> {
        let after_murmur = usize::from(self.cli.murmur.is_some());
        self.cli.is_named().then_some(after_murmur)
    }

    fn tab(&mut self) {
        self.cli.weekly ^= !self.cli.is_named();
    }

    fn stash(&mut self, input: &mut Input) -> Result<(), String> {
        self.stash.trade(input)
    }
}

/// The name of a note.
pub struct Name<'a> {
    ctx: &'a Context,
    /// What kind of note, for people.
    of: &'static str,
    /// The note there already of a name, if there is one.
    find: Find,
    /// Whether there must be one.
    there: bool,
    /// Whether one there is opened next.
    opened: bool,
    seen: Seen,
}

type Find = fn(&Context, &str) -> Result<Option<PathBuf>, String>;

/// What the name typed so far stands for.
#[derive(Default)]
struct Seen {
    name: String,
    state: Option<&'static str>,
    details: Vec<String>,
}

impl<'a> Name<'a> {
    pub fn new(ctx: &'a Context, of: &'static str, find: Find) -> Name<'a> {
        let seen = Seen::default();
        Name { ctx, of, find, there: false, opened: false, seen }
    }

    /// Refuse the name of no note.
    pub fn there(self) -> Name<'a> {
        Name { there: true, ..self }
    }

    /// Refuse the name of one that can't be opened.
    pub fn opened(self) -> Name<'a> {
        Name { opened: true, ..self }
    }
}

pub fn no_note(name: &str) -> String {
    format!("no note named {}", name.trim())
}

impl Page for Name<'_> {
    const AGAIN: &str = "esc again to leave";

    fn status(&self) -> Vec<Vec<Span>> {
        let state = self.seen.state.map(str::to_string);
        parts([format!("{} name", self.of)].into_iter().chain(state))
    }

    fn keys(&self) -> &'static [&'static str] {
        &["enter next", "esc cancel"]
    }

    fn details(&self) -> &[String] {
        &self.seen.details
    }

    fn on_text(&mut self, name: &str) {
        let name = name.trim();
        if name == self.seen.name {
            return;
        }
        let found = match name.is_empty() || name.contains('\n') {
            true => None,
            false => Some((self.find)(self.ctx, name)),
        };
        let (state, details) = match found {
            None => (None, vec![]),
            Some(Ok(None)) if self.there => (Some("no such note"), vec![]),
            Some(Ok(None)) => (Some("new"), vec![]),
            Some(Ok(Some(path))) => {
                (Some("exists"), details::of(self.ctx, &path))
            }
            Some(Err(why)) => (None, vec![why]),
        };
        self.seen = Seen { name: name.to_string(), state, details };
    }

    fn enter(&mut self, name: &str) -> Result<bool, String> {
        if name.trim().contains('\n') {
            return Err("a name is one line".to_string());
        }
        if name.trim().is_empty() {
            return Ok(false);
        }
        match (self.find)(self.ctx, name)? {
            None if self.there => Err(no_note(name)),
            Some(path) if self.opened => {
                // The details had the path, which would hide the reason.
                let led = format!("{}: ", path.display());
                let open = self.ctx.open(&path).map(|_| true);
                open.map_err(|e| e.trim_start_matches(&led).to_string())
            }
            _ => Ok(true),
        }
    }
}

/// The text of a note there already, saved on Enter.
pub struct Edit {
    pub note: Open,
    pub details: Vec<String>,
    /// Why the last save was refused, if it was.
    pub refused: Option<String>,
}

impl Page for Edit {
    const AGAIN: &str = "esc again to discard the changes";

    fn status(&self) -> Vec<Vec<Span>> {
        let name = self.note.path().file_stem().unwrap_or_default();
        parts([name.to_string_lossy().into_owned(), "editing".into()])
    }

    fn details(&self) -> &[String] {
        &self.details
    }

    fn name(&self) -> Option<usize> {
        Some(0)
    }

    fn is_dirty(&self, text: &str) -> bool {
        text != self.note.text()
    }

    fn enter(&mut self, text: &str) -> Result<bool, String> {
        if !self.is_dirty(text) {
            return Ok(true);
        }
        if text.trim().is_empty() {
            return Ok(false);
        }
        let saved = match self.note.is_ledger() {
            true => self.note.save(text),
            false => self.note.save(&wrap::text(text)),
        };
        self.refused = saved.clone().err();
        saved.map(|()| true)
    }
}

fn parts(of: impl IntoIterator<Item = String>) -> Vec<Vec<Span>> {
    of.into_iter().map(|part| vec![part.dim()]).collect()
}

fn is_tab(event: &Event) -> bool {
    matches!(event, Event::Key(key)
        if latin(key) == KeyCode::Tab && key.kind == KeyEventKind::Press)
}
