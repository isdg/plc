//! What the bar is open for: a shot, the name of a note, or its text.

use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use plc_bar::input::{Asked, Input, Spot};
use plc_bar::jump::Jump;
use plc_bar::menu::Menu;
use plc_bar::search::Search;
use plc_bar::style::Stylize as _;
use plc_bar::{Bar, Prompt, Span, View};
use plc_plugin::{wrap, Context, Linked, Open, Shot};

use crate::details;
use crate::stash::Stash;
use crate::Cli;

const STASHED: &str = "1 stashed (ctrl-shift-s)";
const SEARCHING: &[&str] = &["enter stay", "esc back"];
const JUMPING: &[&str] = &["enter nearest", "esc back"];
const CHOOSING: &[&str] = &["enter accept", "tab next", "esc close"];
const ASKING: &[&str] = &["enter set", "esc back"];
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

    /// What a link in the text can name, if it can have links.
    fn links(&self) -> Option<Result<Vec<Linked>, String>> {
        None
    }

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

    /// What is asked for and the text it is for, when the answer is typed
    /// in the status line under that text.
    fn under(&self) -> Option<(&str, &Input)> {
        None
    }

    /// Turn on or off the flag of this letter, asking in `bar` for what it
    /// takes, under `text`; why, when it can't be.
    fn flag(
        &mut self,
        _letter: char,
        _bar: &mut Bar,
        _text: &Input,
    ) -> io::Result<Result<(), String>> {
        Ok(Ok(()))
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
    let mut names: Option<Rc<[Linked]>> = None;
    page.on_text(input.text());
    let done = loop {
        show(bar, input, page, alert.take())?;
        let Some(event) = bar.event(WAIT)? else { continue };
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
            Some(Asked::Alt(c)) => alert = page.flag(c, bar, input)?.err(),
            // The rows in view are not those of what is typed.
            Some(Asked::Window(_) | Asked::Jump)
                if page.under().is_some() => {}
            Some(Asked::Tab) => page.tab(),
            Some(Asked::Complete) => {
                let found = match &names {
                    Some(names) => Some(Ok(names.clone())),
                    None => page.links().map(|l| l.map(Rc::from)),
                };
                match found {
                    Some(Ok(found)) => {
                        names = Some(found.clone());
                        alert = input.complete(found).err();
                        page.on_text(input.text());
                    }
                    Some(Err(why)) => alert = Some(why),
                    None => page.tab(),
                }
            }
            Some(Asked::Jump) => input.jump_in(bar.rows(), width),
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

/// Draw the bar, with `alert` in place of all there is under the text but
/// a prompt.
fn show<P: Page>(
    bar: &mut Bar,
    input: &Input,
    page: &P,
    alert: Option<String>,
) -> io::Result<()> {
    let search = input.search();
    let jump = input.jump();
    let labels = jump.map(Jump::labels).unwrap_or_default();
    let finding = search.map(|search| (search.label(), SEARCHING));
    let finding = finding.or(jump.map(|jump| (jump.label(), JUMPING)));
    let menu = input.menu();
    let choosing = menu.map(|menu| (Menu::label(menu), CHOOSING));
    let finding = finding.or(choosing);
    let under = page.under();
    let prompt = under.map(|(label, _)| {
        Prompt { label, text: input.text(), cursor: input.cursor() }
    });
    let name = match prompt {
        Some(_) => Some(0),
        None => page.name().filter(|_| alert.is_none() && finding.is_none()),
    };
    let (status, keys, details) = match (alert, finding) {
        (Some(alert), _) => {
            (vec![vec![alert.yellow()]], &[][..], &[][..])
        }
        (_, Some((label, keys))) => (parts([label]), keys, page.details()),
        _ => (page.status(), page.keys(), page.details()),
    };
    let details = if menu.is_some() { &[] } else { details };
    let text = under.map_or(input, |(_, text)| text);
    bar.draw(&View {
        text: text.text(),
        cursor: Some(text.cursor()),
        mark: search.and_then(Search::found).filter(|_| prompt.is_none()),
        labels: &labels,
        menu,
        prompt,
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
    ctx: &'a Context,
    cli: &'a mut Cli,
    stash: Stash,
    to: To,
    last: Last,
}

/// What the flags turned off had last, to begin with when asked again.
#[derive(Default)]
struct Last {
    note: String,
    postfix: String,
    tag: String,
}

impl<'a> NewShot<'a> {
    pub fn new(
        ctx: &'a Context,
        cli: &'a mut Cli,
    ) -> Result<NewShot<'a>, String> {
        let to = To::of(ctx, cli)?;
        let (stash, last) = (Stash::of(ctx), Last::default());
        Ok(NewShot { ctx, cli, stash, to, last })
    }

    fn value<'b>(
        &self,
        of: &'static str,
        set: fn(Shot, &str) -> Shot,
        text: &'b Input,
    ) -> Value<'b>
    where
        'a: 'b,
    {
        Value { ctx: self.ctx, of, shot: self.cli.shot(), set, text }
    }
}

/// What a shot does to the note it goes to.
pub enum To {
    /// Today's or this week's.
    Dated,
    New,
    /// One there already, and what there is to say of it.
    There(Vec<String>),
}

impl To {
    fn of(ctx: &Context, cli: &Cli) -> Result<To, String> {
        Ok(match &cli.note {
            Some(Some(name)) => match ctx.note(name)? {
                Some(path) => To::There(details::of(ctx, &path)),
                None => To::New,
            },
            // One there already is edited, not shot into.
            _ if cli.named.is_some() => To::New,
            _ => To::Dated,
        })
    }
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
        let after_kind = usize::from(self.cli.named.is_some());
        self.cli.is_named().then_some(after_kind)
    }

    fn tab(&mut self) {
        self.cli.weekly ^= !self.cli.is_named();
    }

    /// Where it goes may have changed since the bar opened.
    fn enter(&mut self, text: &str) -> Result<bool, String> {
        if text.trim().is_empty() {
            return Ok(false);
        }
        self.ctx.check(&self.cli.shot()).map(|()| true)
    }

    fn links(&self) -> Option<Result<Vec<Linked>, String>> {
        Some(self.ctx.links())
    }

    fn stash(&mut self, input: &mut Input) -> Result<(), String> {
        self.stash.trade(input)
    }

    fn flag(
        &mut self,
        letter: char,
        bar: &mut Bar,
        text: &Input,
    ) -> io::Result<Result<(), String>> {
        // As on the command line, -k goes with none of them.
        if self.cli.named.is_some() {
            return Ok(Ok(()));
        }
        match letter {
            'x' => {
                let set = |shot: Shot, value: &str| shot.postfix(value);
                let page = self.value("postfix", set, text);
                let last = &mut self.last.postfix;
                toggle(bar, page, &mut self.cli.postfix, last)?;
            }
            't' => {
                let set = |shot: Shot, value: &str| shot.tag(value);
                let page = self.value("tag", set, text);
                let last = &mut self.last.tag;
                toggle(bar, page, &mut self.cli.tag, last)?;
            }
            'n' => {
                let page = Name::new(self.ctx, "note", Context::note);
                let (page, last) = (page.under(text), &mut self.last.note);
                let mut note = self.cli.note.take().flatten();
                toggle(bar, page, &mut note, last)?;
                self.cli.note = note.map(Some);
            }
            'w' => match self.cli.note.take().flatten() {
                Some(note) => {
                    self.last.note = note;
                    self.cli.weekly = true;
                }
                None => self.cli.weekly = !self.cli.weekly,
            },
            _ => {}
        }
        let to = To::of(self.ctx, self.cli);
        Ok(to.map(|to| self.to = to))
    }
}

/// Turn a flag off, or on with what is typed in `page`; `last` keeps what it
/// had. A blank answer leaves it off, and Esc as it was.
fn toggle<P: Page>(
    bar: &mut Bar,
    mut page: P,
    on: &mut Option<String>,
    last: &mut String,
) -> io::Result<()> {
    if let Some(value) = on.take() {
        *last = value;
        return Ok(());
    }
    let mut input = Input::default();
    input.replace(last);
    if typed(bar, &mut input, &mut page)? {
        *last = input.text().trim().to_string();
        *on = Some(last.clone()).filter(|value| !value.is_empty());
    }
    Ok(())
}

/// What -x or -t takes, typed under the `text` of the shot it is for.
struct Value<'a> {
    ctx: &'a Context,
    of: &'static str,
    shot: Shot,
    set: fn(Shot, &str) -> Shot,
    text: &'a Input,
}

impl Page for Value<'_> {
    fn status(&self) -> Vec<Vec<Span>> {
        vec![]
    }

    fn keys(&self) -> &'static [&'static str] {
        ASKING
    }

    fn is_dirty(&self, _: &str) -> bool {
        false
    }

    fn enter(&mut self, value: &str) -> Result<bool, String> {
        if value.trim().is_empty() {
            return Ok(true);
        }
        if value.trim().contains('\n') {
            return Err(format!("a {} is one line", self.of));
        }
        let shot = (self.set)(self.shot.clone(), value);
        self.ctx.check_marks(&shot).map(|()| true)
    }

    fn under(&self) -> Option<(&str, &Input)> {
        Some((self.of, self.text))
    }
}

/// The name of a note.
pub struct Name<'a> {
    ctx: &'a Context,
    /// What kind of note, for people.
    of: &'a str,
    /// The note there already of a name, if there is one.
    find: Find<'a>,
    /// Whether there must be one.
    there: bool,
    /// Whether one there is opened next.
    opened: bool,
    /// The text it is for, when typed already.
    text: Option<&'a Input>,
    seen: Seen,
}

type Find<'a> =
    Box<dyn Fn(&Context, &str) -> Result<Option<PathBuf>, String> + 'a>;

/// What the name typed so far stands for.
#[derive(Default)]
struct Seen {
    name: String,
    state: Option<&'static str>,
    details: Vec<String>,
}

impl<'a> Name<'a> {
    pub fn new(
        ctx: &'a Context,
        of: &'a str,
        find: impl Fn(&Context, &str) -> Result<Option<PathBuf>, String> + 'a,
    ) -> Name<'a> {
        let (find, seen) = (Box::new(find), Seen::default());
        Name { ctx, of, find, there: false, opened: false, text: None, seen }
    }

    /// Ask for it in the status line, under `text`; it can be left blank.
    fn under(self, text: &'a Input) -> Name<'a> {
        Name { text: Some(text), ..self }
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
        let what = format!("{} name", self.of);
        let what = self.text.is_none().then_some(what);
        parts(what.into_iter().chain(state))
    }

    fn keys(&self) -> &'static [&'static str] {
        match self.text {
            Some(_) => ASKING,
            None => &["enter next", "esc cancel"],
        }
    }

    fn is_dirty(&self, name: &str) -> bool {
        self.text.is_none() && !name.trim().is_empty()
    }

    fn under(&self) -> Option<(&str, &Input)> {
        self.text.map(|text| (self.of, text))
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
            return Ok(self.text.is_some());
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
pub struct Edit<'a> {
    pub ctx: &'a Context,
    pub note: Open,
    pub details: Vec<String>,
    /// Whether long lines are broken: not in a note of a plugin's own.
    pub wraps: bool,
    /// Why the last save was refused, if it was.
    pub refused: Option<String>,
}

impl Page for Edit<'_> {
    const AGAIN: &str = "esc again to discard the changes";

    fn links(&self) -> Option<Result<Vec<Linked>, String>> {
        Some(self.ctx.links())
    }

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
        let saved = match self.wraps {
            true => self.note.save(&wrap::text(text)),
            false => self.note.save(text),
        };
        self.refused = saved.clone().err();
        saved.map(|()| true)
    }
}

fn parts(of: impl IntoIterator<Item = String>) -> Vec<Vec<Span>> {
    of.into_iter().map(|part| vec![part.dim()]).collect()
}
