//! A bar in place in the terminal: a text, and a status line below, in one
//! of two styles. It is drawn on stderr, so stdout has only what a command
//! returns.

pub mod input;
pub mod jump;
pub mod menu;
pub mod search;

use std::fs::File;
use std::io::{self, IsTerminal as _, Write};
use std::os::fd::{AsFd as _, OwnedFd};
use std::ops::Range;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

pub use crossterm::event;
pub use crossterm::style;

use crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::style::{Print, StyledContent, Stylize as _};
use crossterm::{cursor, execute, queue, terminal};
use plc_plugin::wrap::{columns, TAB};
use plc_plugin::{Context, Linked};
use rustix::event::{PollFd, PollFlags, Timespec};
use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr as _;

use crate::menu::Menu;

/// plc's own too: the workspace has one version.
const VERSION: &str = concat!(" v", env!("CARGO_PKG_VERSION"));
/// The terminal rows under which the version would crowd out the text.
const SHORT: usize = 10;
/// The longest wait for a key at once: a resize is seen after it at most.
const SLICE: Duration = Duration::from_millis(250);
/// The width of what leads each row of the text, in either style.
const LEAD: usize = 2;
/// What sets apart the parts of a line under the text.
const BETWEEN: &str = "   ";
/// What a long name in the status is cut to at least, to show the first key.
const NAME: usize = 12;
/// The most names of a menu shown at once.
const NAMES: usize = 5;
/// The widest the text gets: that of its lines once saved.
const TEXT: usize = plc_plugin::wrap::WIDTH;

/// Has xterm, and tmux, which knows no keyboard flags, tell Shift-Enter from
/// Enter; and the way back.
const OTHER_KEYS: Print<&str> = Print("\x1b[>4;1m");
/// Has tmux tell Ctrl-Shift-s from Ctrl-s too, but send every Ctrl key as an
/// escape: one crossterm reads only in tmux's csi-u format.
const ALL_OTHER_KEYS: Print<&str> = Print("\x1b[>4;2m");
const NO_OTHER_KEYS: Print<&str> = Print("\x1b[>4m");

/// A row and a column.
type Place = (usize, usize);

/// A piece of a line, in one style.
pub type Span = StyledContent<String>;

/// How the bar looks: `bar.style` in `.plcrc`, for every plugin with one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Look {
    /// The text between two rules, the keys at the right.
    #[default]
    Claude,
    /// A line down the left of the text, the keys after the status.
    Fx,
}

impl Look {
    /// What leads the lines under the text.
    fn indent(self) -> &'static str {
        match self {
            Look::Claude => "  ",
            Look::Fx => "",
        }
    }

    pub fn of(ctx: &Context) -> Result<Look, String> {
        match ctx.setting_of("bar", "style")?.as_deref() {
            None | Some("claude") => Ok(Look::Claude),
            Some("fx") => Ok(Look::Fx),
            Some(other) => {
                Err(format!("bar.style: no style {other}: claude or fx"))
            }
        }
    }

    /// What leads row `i` of the text.
    fn lead(self, i: usize) -> Span {
        match self {
            Look::Claude if i == 0 => "> ".to_string().bold(),
            Look::Claude => " ".repeat(LEAD).stylize(),
            Look::Fx => "┃ ".to_string().blue(),
        }
    }

    /// The lines above the text, and those between it and the status.
    fn frame(
        self,
        width: usize,
        height: usize,
    ) -> (Vec<Vec<Span>>, Vec<Vec<Span>>) {
        let rule = || vec![vec!["─".repeat(width).dark_grey()]];
        match self {
            Look::Claude => (rule(), rule()),
            Look::Fx if height < SHORT => (vec![], vec![vec![]]),
            Look::Fx => {
                let name = "plc".to_string().bold();
                let version = vec![name, VERSION.to_string().dim()];
                (vec![version, vec![]], vec![vec![]])
            }
        }
    }
}

/// A line typed at the start of the status, under the text.
#[derive(Clone, Copy)]
pub struct Prompt<'a> {
    pub label: &'a str,
    pub text: &'a str,
    /// Where in this `text` the cursor is, in bytes.
    pub cursor: usize,
}

/// All the bar shows at one moment.
#[derive(Default)]
pub struct View<'a> {
    pub text: &'a str,
    /// Where in `text` the cursor is, in bytes; hidden when there is none.
    pub cursor: Option<usize>,
    /// What of `text` to show in reverse, in bytes: a match.
    pub mark: Option<Range<usize>>,
    /// Letters drawn over the text, in its place, each at a byte of `text`.
    pub labels: &'a [(usize, char)],
    /// Shown dim after `text`: a guess, or what to do when there is none.
    pub dim: &'a str,
    /// The names to choose from, over the status.
    pub menu: Option<&'a Menu>,
    /// Has the cursor when there is one; that of `text` only keeps its row
    /// in view.
    pub prompt: Option<Prompt<'a>>,
    /// The parts of the status, set apart by spaces.
    pub status: Vec<Vec<Span>>,
    /// Which part of the status is a name, cut before others are left out.
    pub name: Option<usize>,
    /// Shown dim after the status, as many as there is room for.
    pub keys: &'a [&'a str],
    /// The parts of a dim line under the status, which a low terminal has
    /// no room for.
    pub details: &'a [String],
}

/// The terminal in raw mode, until dropped; what was drawn last stays.
pub struct Bar {
    keys: Keys,
    look: Look,
    shown: bool,
    drawn: Drawn,
}

/// What is on screen, and where its cursor was left.
#[derive(Default)]
struct Drawn {
    widths: Vec<usize>,
    row: usize,
    column: usize,
    /// The rows of the text in view.
    rows: Range<usize>,
}

impl Bar {
    pub fn open(look: Look) -> io::Result<Bar> {
        let keys = Keys::open()?;
        terminal::enable_raw_mode()?;
        let shown = io::stderr().is_terminal();
        let bar = Bar { keys, look, shown, drawn: Drawn::default() };
        if shown {
            // Shift-Enter is plain Enter without the keyboard flags, and
            // Alt-< would be Alt-Shift-comma without the alternate keys.
            let flags = KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS;
            execute!(
                io::stderr(),
                cursor::Hide,
                EnableBracketedPaste,
                PushKeyboardEnhancementFlags(flags),
                other_keys()
            )?;
        }
        Ok(bar)
    }

    pub fn draw(&mut self, view: &View) -> io::Result<()> {
        if !self.shown {
            return Ok(());
        }
        let (width, height) = terminal::size()?;
        let (width, height) = (usize::from(width), usize::from(height));
        let from = self.drawn.rows.start;
        let (lines, at, rows) =
            lines(self.look, view, width, height, from);
        let mut err = io::stderr().lock();
        queue!(err, terminal::BeginSynchronizedUpdate, cursor::Hide)?;
        self.erase(&mut err, width)?;
        for line in &lines {
            for span in line {
                write!(err, "{span}")?;
            }
            write!(err, "\r\n")?;
        }
        let (row, column) = at.unwrap_or((lines.len(), 0));
        if at.is_some() {
            queue!(
                err,
                cursor::MoveUp(cells(lines.len() - row)),
                cursor::MoveToColumn(cells(column)),
                cursor::Show
            )?;
        }
        queue!(err, terminal::EndSynchronizedUpdate)?;
        err.flush()?;
        let widths = lines.iter().map(|l| width_of(l)).collect();
        self.drawn = Drawn { widths, row, column, rows };
        Ok(())
    }

    /// The rows of the text in view, as it was drawn last.
    pub fn rows(&self) -> Range<usize> {
        self.drawn.rows.clone()
    }

    /// Clear the screen: the next draw is at its top.
    pub fn clear(&mut self) -> io::Result<()> {
        if self.shown {
            let all = terminal::Clear(terminal::ClearType::All);
            execute!(io::stderr(), all, cursor::MoveTo(0, 0))?;
        }
        self.drawn = Drawn { rows: self.rows(), ..Drawn::default() };
        Ok(())
    }

    fn erase(&self, err: &mut impl Write, width: usize) -> io::Result<()> {
        // A narrower terminal has wrapped what was drawn before.
        let above = self.drawn.widths.iter().take(self.drawn.row);
        let rows = |w: &usize| w.div_ceil(width.max(1)).max(1);
        let up = above.map(rows).sum::<usize>()
            + self.drawn.column / width.max(1);
        if up > 0 {
            queue!(err, cursor::MoveUp(cells(up)))?;
        }
        let below = terminal::ClearType::FromCursorDown;
        queue!(err, cursor::MoveToColumn(0), terminal::Clear(below))?;
        Ok(())
    }

    /// The next key, paste or resize, if one comes within `wait`. A closed
    /// terminal is an error.
    pub fn event(&self, wait: Duration) -> io::Result<Option<event::Event>> {
        let from = Instant::now();
        loop {
            // Before the wait: it may hold keys read with the last one.
            if let Some(event) = self.keys.next()? {
                return Ok(Some(event));
            }
            let left = wait.saturating_sub(from.elapsed());
            if left.is_zero() {
                return Ok(None);
            }
            until_typed(&self.keys.tty, left.min(SLICE))?;
        }
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        if self.shown {
            let mut err = io::stderr();
            let down = self.drawn.widths.len() - self.drawn.row;
            if down > 0 {
                let _ = queue!(err, cursor::MoveToNextLine(cells(down)));
            }
            if !self.drawn.widths.is_empty() {
                let _ = write!(err, "\r\n");
            }
            let _ = execute!(
                err,
                NO_OTHER_KEYS,
                PopKeyboardEnhancementFlags,
                DisableBracketedPaste,
                cursor::Show
            );
        }
        let _ = terminal::disable_raw_mode();
    }
}

/// crossterm's events, read on a thread of their own: it reads a closed
/// terminal forever, and only that thread is then stuck.
struct Keys {
    tty: OwnedFd,
    ask: Sender<()>,
    told: Receiver<io::Result<Option<event::Event>>>,
}

impl Keys {
    fn open() -> io::Result<Keys> {
        let (ask, asked) = channel();
        let (tell, told) = channel();
        thread::Builder::new().spawn(move || {
            for () in asked {
                let ready = event::poll(Duration::ZERO);
                let event = ready.and_then(|ready| {
                    ready.then(event::read).transpose()
                });
                if tell.send(event).is_err() {
                    break;
                }
            }
        })?;
        Ok(Keys { tty: tty()?, ask, told })
    }

    /// The next event, if there is one now.
    fn next(&self) -> io::Result<Option<event::Event>> {
        until_typed(&self.tty, Duration::ZERO)?;
        self.ask.send(()).map_err(io::Error::other)?;
        loop {
            match self.told.recv_timeout(SLICE) {
                Err(RecvTimeoutError::Timeout) => {
                    until_typed(&self.tty, Duration::ZERO)?;
                }
                told => return told.map_err(io::Error::other)?,
            }
        }
    }
}

/// What crossterm reads keys from.
fn tty() -> io::Result<OwnedFd> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        return stdin.as_fd().try_clone_to_owned();
    }
    let tty = File::options().read(true).write(true).open("/dev/tty")?;
    Ok(tty.into())
}

/// Wait for something typed in `tty`, or a signal, for `wait` at most.
fn until_typed(tty: &OwnedFd, wait: Duration) -> io::Result<()> {
    let mut fds = [PollFd::new(tty, PollFlags::IN)];
    let wait = Timespec::try_from(wait).map_err(io::Error::other)?;
    match rustix::event::poll(&mut fds, Some(&wait)) {
        Err(rustix::io::Errno::INTR) => return Ok(()),
        polled => polled?,
    };
    // NVAL is a terminal macOS revoked, as its session ended.
    let gone = PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL;
    if fds[0].revents().intersects(gone) {
        return Err(io::Error::other("closed"));
    }
    Ok(())
}

fn other_keys() -> Print<&'static str> {
    if std::env::var_os("TMUX").is_none() {
        return OTHER_KEYS;
    }
    let format = Command::new("tmux")
        .args(["show-options", "-sv", "extended-keys-format"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match format {
        Ok(out) if out.stdout.trim_ascii() == b"csi-u" => ALL_OTHER_KEYS,
        _ => OTHER_KEYS,
    }
}

fn cells(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

/// How wide the text can be in a terminal of `width`.
fn room(width: usize) -> usize {
    width.saturating_sub(LEAD).clamp(1, TEXT)
}

/// The width of the text in this terminal, which decides where it wraps.
pub fn text_width() -> io::Result<usize> {
    Ok(room(usize::from(terminal::size()?.0)))
}

/// The lines to draw, the row and column of the cursor in them, and the rows
/// of the text they show: those from `from` on, if the cursor is in them.
fn lines(
    look: Look,
    view: &View,
    width: usize,
    height: usize,
    from: usize,
) -> (Vec<Vec<Span>>, Option<Place>, Range<usize>) {
    let both = !view.text.is_empty() && !view.dim.is_empty();
    let gap = if both { " " } else { "" };
    let text = format!("{}{gap}{}", view.text, view.dim);
    let room = room(width);
    let rows = wrap(&text, room);
    let at = view.cursor.map(|at| place(&text, &rows, at));
    let framed = width.min(LEAD + TEXT);
    let (mut lines, below) = look.frame(framed, height);
    let above = lines.len();
    // The status, the details and the row the cursor ends on take one each.
    let details = details(look, view, width).filter(|_| height >= SHORT);
    let taken = above + below.len() + 2 + usize::from(details.is_some());
    let names = view.menu.map_or(0, |menu| {
        menu.len().min(NAMES).min(height.saturating_sub(taken + 1))
    });
    let tall = height.saturating_sub(taken + names).max(1);
    // The end of the text, unless the cursor is above it: then the rows
    // around the cursor, once it has left those in view.
    let end = rows.len().saturating_sub(tall);
    let first = match at {
        Some((row, _)) if (from..from + tall).contains(&row) => from,
        Some((row, _)) => row.saturating_sub(tall / 2),
        None => end,
    };
    let first = first.min(end);
    for (i, row) in rows.iter().enumerate().skip(first).take(tall) {
        let mut line = vec![look.lead(i)];
        let shown = &text[row.clone()];
        // Spaces at a wrap hang past the edge, where nobody misses them.
        let shown = match columns(shown) > room {
            true => shown.trim_end(),
            false => shown,
        };
        let dim = view.text.len().saturating_sub(row.start).min(shown.len());
        let (plain, guess) = shown.split_at(dim);
        let within = |at: usize| at.saturating_sub(row.start).min(dim);
        let mark = view.mark.clone().unwrap_or_default();
        let (from, to) = (within(mark.start), within(mark.end));
        let piece = |of: Range<usize>| plain[of].replace('\t', TAB);
        let labels: Vec<_> = view
            .labels
            .iter()
            .filter(|(at, _)| {
                // The start of the next row, which is not in view.
                let past = i + 1 == first + tall && *at == row.end;
                past || row_of(&rows, *at) == i
            })
            .map(|(at, label)| (at - row.start, *label))
            .collect();
        if labels.is_empty() {
            line.push(piece(0..from).stylize());
            if from < to {
                line.push(piece(from..to).reverse());
            }
            line.push(piece(to..dim).stylize());
        } else {
            line.extend(labelled(plain, labels, room));
        }
        line.push(guess.replace('\t', TAB).dim());
        lines.push(line);
    }
    lines.extend(below);
    lines.extend(view.menu.into_iter().flat_map(|m| menu(m, names, framed)));
    let at = at.map(|(row, column)| {
        let edge = width.saturating_sub(1).min(LEAD + TEXT);
        (row - first + above, (column + LEAD).min(edge))
    });
    let at = match &view.prompt {
        Some(prompt) => {
            let (line, column) = asked(look, view, prompt, width);
            lines.push(line);
            Some((lines.len() - 1, column))
        }
        None => {
            lines.push(status(look, view, width));
            at
        }
    };
    lines.extend(details);
    (lines, at, first..rows.len().min(first + tall))
}

/// The byte range of each row of `text`, no wider than `room` but for the
/// spaces at its end. Newlines are in none.
fn wrap(text: &str, room: usize) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let mut from = 0;
    for line in text.split('\n') {
        let (mut start, mut word, mut used) = (from, from, 0);
        for (i, piece) in line.grapheme_indices(true) {
            let at = from + i;
            let space = piece.chars().all(char::is_whitespace);
            let wide = columns(piece);
            if used + wide > room && !space && at > start {
                let cut = if word > start { word } else { at };
                rows.push(start..cut);
                start = cut;
                used = columns(&text[start..at]);
            }
            used += wide;
            if space {
                word = at + piece.len();
            }
        }
        rows.push(start..from + line.len());
        from += line.len() + 1;
    }
    rows
}

/// `row` with `labels` over what is at their bytes, as wide as it was. One
/// past its end is after it, or over its last letter when there is no room.
fn labelled(
    row: &str,
    mut labels: Vec<(usize, char)>,
    room: usize,
) -> Vec<Span> {
    labels.sort_unstable();
    let piece = |of: Range<usize>| row[of].replace('\t', TAB).stylize();
    let mut line = Vec::new();
    let mut from = 0;
    for (at, label) in labels {
        let at = at.min(row.len());
        let under = match row[at..].graphemes(true).next() {
            Some(under) => at..at + under.len(),
            None if columns(row) < room => at..at,
            None => {
                let last = row.grapheme_indices(true).next_back();
                last.map_or(0, |(i, _)| i)..at
            }
        };
        if under.start < from {
            continue;
        }
        line.push(piece(from..under.start));
        line.push(label.to_string().magenta().bold().reverse());
        let wide = columns(&row[under.clone()]);
        line.push(" ".repeat(wide.saturating_sub(1)).stylize());
        from = under.end;
    }
    line.push(piece(from..row.len()));
    line
}

fn row_of(rows: &[Range<usize>], at: usize) -> usize {
    rows.partition_point(|row| row.start <= at).saturating_sub(1)
}

/// The row and column of the byte `at` of `text`.
fn place(text: &str, rows: &[Range<usize>], at: usize) -> (usize, usize) {
    let row = row_of(rows, at);
    (row, columns(&text[rows[row].start..at]))
}

/// The status led by `prompt`, and the column of the cursor in it.
fn asked(
    look: Look,
    view: &View,
    prompt: &Prompt,
    width: usize,
) -> (Vec<Span>, usize) {
    let label = format!("{}: ", prompt.label);
    let lead = look.indent().len() + label.width();
    // Past the end, the cursor takes a column of its own.
    let room = width.saturating_sub(lead + 1).max(1);
    let text = prompt.text.replace('\n', " ");
    let (shown, before) = around(&text, prompt.cursor, room);
    let first = vec![label.dim(), shown.to_string().stylize()];
    let view = View {
        status: [&[first], &view.status[..]].concat(),
        name: view.name.map(|i| i + 1),
        keys: view.keys,
        ..View::default()
    };
    let column = (lead + before).min(width.saturating_sub(1));
    (status(look, &view, width), column)
}

/// What `room` columns show of `text` with the byte `at` in them, and how
/// many of them are before it.
fn around(text: &str, at: usize, room: usize) -> (&str, usize) {
    let edges = || {
        let starts = text.grapheme_indices(true).map(|(i, _)| i);
        starts.chain([text.len()])
    };
    let fits = |from: usize, to: usize| columns(&text[from..to]) <= room;
    let from = edges().find(|&i| i >= at || fits(i, at)).unwrap_or(at);
    let after = edges().skip_while(|&i| i < from);
    let to = after.take_while(|&i| fits(from, i)).fold(from, usize::max);
    (&text[from..to], columns(&text[from..at]))
}

fn status(look: Look, view: &View, width: usize) -> Vec<Span> {
    let indent = look.indent();
    let mut line = vec![indent.to_string().stylize()];
    for (i, part) in squeezed(look, view, width).iter().enumerate() {
        if i > 0 {
            line.push(BETWEEN.to_string().dim());
        }
        line.extend(part.iter().cloned());
    }
    let is_between = |span: &Span| span.content() == BETWEEN;
    // One too long would wrap, and the next draw would miss a row.
    while width_of(&line) > width && line.len() > 2 {
        line.pop();
        if line.len() > 2 && line.last().is_some_and(is_between) {
            line.pop();
        }
    }
    if let [indent, only] = &mut line[..] {
        let room = width.saturating_sub(indent.content().width());
        *only = StyledContent::new(*only.style(), cut(only.content(), room));
    }
    let left = width.saturating_sub(width_of(&line));
    match look {
        Look::Claude => {
            // The keys end where the rules do.
            let left = left.saturating_sub(width.saturating_sub(LEAD + TEXT));
            // Two columns at least on either side.
            let keys = fitting(view.keys, left.saturating_sub(4));
            if !keys.is_empty() {
                let gap = " ".repeat(left - keys.width() - 2);
                line.push(format!("{gap}{keys}").dim());
            }
        }
        Look::Fx => {
            let room = left.saturating_sub(BETWEEN.len());
            let keys = fitting(view.keys, room);
            if !keys.is_empty() {
                line.push(format!("{BETWEEN}{keys}").dim());
            }
        }
    }
    line
}

/// The parts of the status, the name cut if that lets the first key fit, or
/// else as far as the parts need to fit themselves.
fn squeezed(look: Look, view: &View, width: usize) -> Vec<Vec<Span>> {
    let mut parts = view.status.clone();
    let taken: usize = parts.iter().map(|p| width_of(p)).sum();
    let between = BETWEEN.len() * parts.len().saturating_sub(1);
    let line = look.indent().len() + taken + between;
    let (room, gap) = match look {
        Look::Claude => (width.min(LEAD + TEXT), 4),
        Look::Fx => (width, BETWEEN.len()),
    };
    let key = view.keys.first().map(|key| gap + key.width());
    let name = view.name.and_then(|i| parts.get_mut(i));
    if let Some([name]) = name.map(|p| &mut p[..]) {
        let wide = name.content().width();
        let least = NAME.min(wide);
        let with_key =
            key.and_then(|key| (wide + room).checked_sub(line + key));
        let alone = (wide + width).saturating_sub(line);
        let kept = with_key.filter(|&kept| kept >= least);
        let kept = kept.unwrap_or(alone.max(least));
        *name = StyledContent::new(*name.style(), cut(name.content(), kept));
    }
    parts
}

/// `rows` of the menu's names, each with what it is where there is room.
fn menu(menu: &Menu, rows: usize, width: usize) -> Vec<Vec<Span>> {
    let room = width.saturating_sub(LEAD);
    let shown: Vec<_> = menu.rows(rows).collect();
    let wide = shown.iter().map(|(_, l)| l.name.width()).max();
    let wide = wide.unwrap_or_default().min(room);
    let row = |(here, link): &(bool, &Linked)| {
        let name = cut(&link.name, wide);
        let gap = " ".repeat(wide - name.width() + BETWEEN.len());
        let of = cut(&link.of, room.saturating_sub(wide + BETWEEN.len()));
        let mut line = match here {
            true => vec!["▌ ".to_string().blue(), name.bold()],
            false => vec![" ".repeat(LEAD).stylize(), name.stylize()],
        };
        if !of.is_empty() {
            line.push(format!("{gap}{of}").dim());
        }
        line
    };
    shown.iter().map(row).collect()
}

fn details(look: Look, view: &View, width: usize) -> Option<Vec<Span>> {
    if view.details.is_empty() {
        return None;
    }
    let indent = look.indent();
    let shown = view.details.join(BETWEEN);
    let shown = cut(&shown, width.saturating_sub(indent.len()));
    Some(vec![format!("{indent}{shown}").dim()])
}

/// `text` in at most `room` columns, ending in `…` when cut.
fn cut(text: &str, room: usize) -> String {
    if text.width() <= room {
        return text.to_string();
    }
    let ends = text.grapheme_indices(true).map(|(i, _)| i);
    let fits = ends.take_while(|&i| text[..i].width() < room).last();
    match fits {
        Some(end) => format!("{}…", &text[..end]),
        None => String::new(),
    }
}

/// The first of `keys`, as many as `room` columns take.
fn fitting(keys: &[&str], room: usize) -> String {
    (1..=keys.len())
        .rev()
        .map(|n| keys[..n].join(BETWEEN))
        .find(|shown| shown.width() <= room)
        .unwrap_or_default()
}

fn width_of(line: &[Span]) -> usize {
    line.iter().map(|s| s.content().width()).sum()
}

#[cfg(test)]
mod tests {
    use crossterm::style::Attribute;

    use super::*;

    fn view<'a>(text: &'a str, dim: &'a str) -> View<'a> {
        let time = vec!["●".to_string().red(), " 1:14".to_string().dim()];
        let status = vec![time, vec!["daily".to_string().dim()]];
        let keys = &["enter save", "esc cancel"];
        View { text, dim, status, keys, ..View::default() }
    }

    fn lines(
        look: Look,
        view: &View,
        width: usize,
        height: usize,
    ) -> (Vec<Vec<Span>>, Option<(usize, usize)>) {
        let (lines, at, _) = super::lines(look, view, width, height, 0);
        (lines, at)
    }

    fn plain(lines: &[Vec<Span>]) -> Vec<String> {
        let line = |l: &Vec<Span>| {
            l.iter().map(|s| s.content().as_str()).collect()
        };
        lines.iter().map(line).collect()
    }

    #[test]
    fn the_text_is_between_rules_over_the_status() {
        let view = view("позвонить Анне", "завтра");
        let (lines, at) = lines(Look::Claude, &view, 43, 24);
        assert_eq!(at, None);
        let rule = "─".repeat(43);
        let status = "  ● 1:14   daily  enter save   esc cancel";
        let want = [&rule, "> позвонить Анне завтра", &rule, status];
        assert_eq!(plain(&lines), want);
        let dim = |s: &Span| s.style().attributes.has(Attribute::Dim);
        let guess: Vec<_> = lines[1].iter().filter(|s| dim(s)).collect();
        assert_eq!(guess.len(), 1);
        assert_eq!(guess[0].content(), " завтра");
    }

    #[test]
    fn fx_has_a_line_down_the_text_and_no_rules() {
        let shown = |width, height| {
            let view = view("one two abcdefghijkl", "end");
            plain(&lines(Look::Fx, &view, width, height).0)
        };
        assert_eq!(shown(40, 10)[..2], [format!("plc{VERSION}"), "".into()]);
        let shown = |width, height| {
            let all = shown(width, height);
            all[if height < SHORT { 0 } else { 2 }..].to_vec()
        };
        let status = "● 1:14   daily   enter save   esc cancel";
        assert_eq!(shown(40, 24), ["┃ one two abcdefghijkl end", "", status]);
        // The keys give way from the right, and the text from the top.
        let status = "● 1:14   daily   enter save";
        assert_eq!(shown(39, 24)[2], status);
        assert_eq!(shown(26, 24)[2], "● 1:14   daily");
        assert_eq!(shown(15, 4), ["┃ end", "", "● 1:14   daily"]);
    }

    #[test]
    fn in_fx_the_cursor_is_on_its_row() {
        let at = |cursor, height| {
            let text = "1\n2\n3\n4";
            let view = View { text, cursor: Some(cursor), ..View::default() };
            lines(Look::Fx, &view, 10, height).1.unwrap()
        };
        assert_eq!(at(0, 24), (2, 2));
        assert_eq!(at(7, 24), (5, 3));
        assert_eq!(at(7, 5), (1, 3));
    }

    #[test]
    fn long_text_wraps_and_keeps_its_end_in_view() {
        let shown = |h| {
            let view = view("one two abcdefghijkl", "end");
            let lines = plain(&lines(Look::Claude, &view, 10, h).0);
            lines[1..lines.len() - 2].to_vec()
        };
        assert_eq!(shown(24), ["> one two ", "  abcdefgh", "  ijkl end"]);
        assert_eq!(shown(6), ["  abcdefgh", "  ijkl end"]);
        assert_eq!(shown(1), ["  ijkl end"]);
    }

    #[test]
    fn a_wide_terminal_leaves_the_text_readable() {
        let text = format!("{} {}  ", "a".repeat(66), "b".repeat(66));
        for look in [Look::Claude, Look::Fx] {
            let shown = |width| {
                let cursor = Some(text.len());
                let view = View { cursor, ..view(&text, "") };
                let (lines, at) = lines(look, &view, width, 24);
                (plain(&lines), at.unwrap())
            };
            let (wide, at) = shown(200);
            let letters = |c| wide.iter().find(|l| l.contains(c)).unwrap();
            assert_eq!(letters("aa").width(), 68);
            assert_eq!(letters("bb").width(), 68);
            // Past the last letter, however many spaces hang there.
            assert_eq!(at.1, 68);
            assert_eq!(wide, shown(69).0);
        }
    }

    #[test]
    fn details_are_under_the_status_if_there_is_room() {
        let details = &["a/b.md", "2 lines"].map(String::from);
        for (look, indent) in [(Look::Claude, "  "), (Look::Fx, "")] {
            let shown = |width, height| {
                let cursor = Some(0);
                let view = View { details, cursor, ..view("one", "") };
                let (lines, at) = lines(look, &view, width, height);
                assert!(lines.len() < height);
                assert!(plain(&lines)[at.unwrap().0].contains("one"));
                plain(&lines).pop().unwrap()
            };
            assert_eq!(shown(40, 24), format!("{indent}a/b.md   2 lines"));
            assert_eq!(shown(40, SHORT), shown(40, 24));
            assert!(shown(40, SHORT - 1).contains("daily"));
            let cut = shown(12, 24);
            assert!(cut.ends_with('…') && cut.width() <= 12, "{cut}");
        }
    }

    #[test]
    fn a_prompt_leads_the_status_and_has_the_cursor() {
        let details = ["a/b.md".to_string()];
        let shown = |text: &str, look, width, height| {
            let (text, cursor) = match text.split_once('|') {
                Some((a, b)) => (format!("{a}{b}"), a.len()),
                None => (text.to_string(), text.len()),
            };
            let prompt = Prompt { label: "note", text: &text, cursor };
            let view = View {
                prompt: Some(prompt),
                cursor: Some(3),
                status: vec![vec!["exists".to_string().dim()]],
                name: Some(0),
                keys: &["enter set", "esc back"],
                details: &details,
                ..view("one", "")
            };
            let (lines, at) = lines(look, &view, width, height);
            let (row, column) = at.unwrap();
            let line = plain(&lines)[row].clone();
            assert!(line.width() <= width, "{line}");
            (line, column)
        };
        let line = "  note: idea   exists  enter set   esc back";
        assert_eq!(shown("idea|", Look::Claude, 45, 24), (line.into(), 12));
        assert_eq!(shown("|idea", Look::Claude, 45, 24).1, 8);
        assert_eq!(shown("да|", Look::Claude, 45, 24).1, 10);
        assert_eq!(shown("a\nb|", Look::Claude, 45, 24).1, 11);
        let line = "note: idea   exists   enter set   esc back";
        assert_eq!(shown("idea|", Look::Fx, 45, 24), (line.into(), 10));
        // A low terminal has the prompt last, over no details.
        assert_eq!(shown("idea|", Look::Fx, 45, SHORT - 1).1, 10);
        // One too long shows the part around the cursor.
        for (text, want, at) in [
            ("abcdefghijklmn|", "  note: efghijklmn", 18),
            ("|abcdefghijklmn", "  note: abcdefghij", 8),
            ("abcdefghijkl|mn", "  note: cdefghijkl", 18),
        ] {
            let want = (want.to_string(), at);
            assert_eq!(shown(text, Look::Claude, 19, 24), want);
        }
        for width in 2..12 {
            assert!(shown("idea|", Look::Claude, width, 24).1 < width);
        }
    }

    #[test]
    fn a_long_name_gives_way_to_the_first_key() {
        let name = "a rather long note name for the lease of the flat";
        let status = [name, "call", "append"];
        let status = status.map(|s| vec![s.to_string().dim()]).to_vec();
        let keys = &["enter append", "esc cancel"];
        for look in [Look::Claude, Look::Fx] {
            for width in [48, 60, 80, 200] {
                let status = status.clone();
                let view =
                    View { status, name: Some(0), keys, ..View::default() };
                let shown = plain(&lines(look, &view, width, 24).0);
                let shown = shown.last().unwrap();
                assert!(shown.width() <= width, "{shown}");
                assert!(shown.contains("   call   append  "), "{shown}");
                assert!(shown.contains("enter append"), "{shown}");
                let whole = look == Look::Fx && width >= 80;
                assert_eq!(shown.contains(name), whole, "{shown}");
            }
        }
    }

    #[test]
    fn only_a_name_is_cut_and_only_for_a_key() {
        let shown = |name: &str, i| {
            let stashed = "1 stashed (ctrl-shift-s)";
            let status = [name, "call", "new", stashed];
            let status = status.map(|s| vec![s.to_string().dim()]).to_vec();
            let keys = &["enter create"];
            let view = View { status, name: i, keys, ..View::default() };
            plain(&lines(Look::Claude, &view, 90, 24).0).pop().unwrap()
        };
        let rest = "   call   new   1 stashed (ctrl-shift-s)";
        for name in ["lease of the flat", "a long name for the flat"] {
            for i in [None, Some(0)] {
                assert_eq!(shown(name, i), format!("  {name}{rest}"));
            }
        }
        let stashed = "1 stashed (ctrl-shift-s)".to_string().dim();
        let name = "lease of flat, Paris 1".to_string().dim();
        let status = vec![vec![name], vec![stashed]];
        let keys = &["enter create or append"];
        let view = View { status, name: Some(0), keys, ..View::default() };
        let line = plain(&lines(Look::Claude, &view, 90, 24).0).pop();
        let want = "  lease of fla…   1 stashed (ctrl-shift-s)  enter create";
        assert!(line.as_ref().unwrap().starts_with(want), "{line:?}");
    }

    #[test]
    fn a_name_is_cut_before_a_part_is_left_out() {
        let name = "lease of the flat in Paris with the landlord";
        let status = ["murmur", name, "new", "1 stashed (ctrl-shift-s)"];
        let status = status.map(|s| vec![s.to_string().dim()]).to_vec();
        let shown = |look, width, keys| {
            let status = status.clone();
            let view = View { status, name: Some(1), keys, ..View::default() };
            plain(&lines(look, &view, width, 24).0).pop().unwrap()
        };
        for look in [Look::Claude, Look::Fx] {
            for keys in [&["enter create"][..], &[]] {
                for width in [60, 70, 80] {
                    let line = shown(look, width, keys);
                    assert!(line.contains("murmur   lease of t"), "{line}");
                    let rest = "…   new   1 stashed (ctrl-shift-s)";
                    assert!(line.contains(rest), "{width}: {line}");
                    assert!(line.width() <= width, "{width}: {line}");
                }
                assert!(shown(look, 120, keys).contains(name));
            }
        }
    }

    #[test]
    fn a_long_alert_goes_past_the_rules() {
        let alert = "x".repeat(90);
        let status = vec![vec![alert.clone().yellow()]];
        let view = View { status, ..View::default() };
        let lines = plain(&lines(Look::Claude, &view, 120, 24).0);
        assert_eq!(lines.last().unwrap().trim(), alert);
    }

    #[test]
    fn an_alert_wider_than_the_terminal_is_cut() {
        let alert = "две заметки share the name: a, b";
        for look in [Look::Claude, Look::Fx] {
            for width in 0..40 {
                let status = vec![vec![alert.to_string().yellow()]];
                let view = View { status, ..View::default() };
                let lines = plain(&lines(look, &view, width, 24).0);
                let shown = lines.last().unwrap();
                assert!(shown.width() <= width.max(2), "{width}: {shown}");
                let whole = shown.trim() == alert;
                assert!(whole || width < 5 || shown.ends_with('…'));
            }
        }
    }

    #[test]
    fn only_the_keys_of_fx_go_past_the_text() {
        let long = "x".repeat(60);
        let keys = &[long.as_str(), "esc cancel"];
        let status = |look| {
            let view = View { keys, ..view("one", "") };
            let lines = plain(&lines(look, &view, 200, 24).0);
            assert!(lines[..lines.len() - 1].iter().all(|l| l.width() <= 68));
            lines.last().unwrap().clone()
        };
        assert!(status(Look::Fx).ends_with("esc cancel"));
        assert_eq!(status(Look::Claude), "  ● 1:14   daily");
    }

    #[test]
    fn under_rules_the_keys_give_way_from_the_right() {
        let shown = |label: &str| {
            let status = vec![vec![label.to_string().dim()]];
            let keys = &["enter save", "shift-enter line", "esc cancel"];
            let view = View { status, keys, ..View::default() };
            plain(&lines(Look::Claude, &view, 120, 24).0).pop().unwrap()
        };
        assert!(shown("daily").ends_with("line   esc cancel"));
        let stashed = shown("daily   1 stashed (ctrl-shift-s)");
        assert!(stashed.ends_with("enter save   shift-enter line"));
        assert_eq!(stashed.width(), 66);
    }

    #[test]
    fn rows_are_seen_on_both_sides_of_the_cursor() {
        let text = "1\n2\n3\n4\n5\n6\n7\n8";
        let shown = |cursor| {
            let view = View { text, cursor: Some(cursor), ..View::default() };
            let (lines, at) = lines(Look::Fx, &view, 10, 6);
            (plain(&lines)[..3].join(" "), at.unwrap().0)
        };
        assert_eq!(shown(15), ("┃ 6 ┃ 7 ┃ 8".to_string(), 2));
        assert_eq!(shown(6), ("┃ 3 ┃ 4 ┃ 5".to_string(), 1));
        assert_eq!(shown(0), ("┃ 1 ┃ 2 ┃ 3".to_string(), 0));
    }

    #[test]
    fn the_view_stays_until_the_cursor_leaves_it() {
        let text = "1\n2\n3\n4\n5\n6\n7\n8";
        let rows = |cursor, from| {
            let view = View { text, cursor: Some(cursor), ..View::default() };
            super::lines(Look::Fx, &view, 10, 6, from).2
        };
        for cursor in [4, 6, 8] {
            assert_eq!(rows(cursor, 2), 2..5);
        }
        assert_eq!(rows(2, 2), 0..3);
        assert_eq!(rows(10, 2), 4..7);
        // One left past the end by a text cut short comes back to it.
        assert_eq!(rows(14, 7), 5..8);
    }

    #[test]
    fn a_match_is_in_reverse_on_each_of_its_rows() {
        let shown = |mark| {
            let view = View { text: "one two", mark, ..View::default() };
            let lines = lines(Look::Fx, &view, 6, 24).0;
            let marked =
                |s: &&Span| s.style().attributes.has(Attribute::Reverse);
            let marked: Vec<_> =
                lines.iter().flatten().filter(marked).cloned().collect();
            (plain(&lines)[2..4].join("|"), plain(&[marked]).concat())
        };
        let text = "┃ one |┃ two".to_string();
        assert_eq!(shown(Some(1..5)), (text.clone(), "ne t".into()));
        assert_eq!(shown(Some(4..7)), (text.clone(), "two".into()));
        assert_eq!(shown(None), (text, String::new()));
    }

    #[test]
    fn a_label_is_over_the_text_which_stays_in_place() {
        let shown = |text, labels: &[(usize, char)], width| {
            let view = View { text, labels, ..View::default() };
            let lines = lines(Look::Fx, &view, width, 24).0;
            plain(&lines[2..lines.len() - 2]).join("|")
        };
        assert_eq!(shown("lease leaves", &[(8, 's'), (2, 'd')], 20),
            "┃ ledse lesves");
        assert_eq!(shown("a\tb", &[(1, 's')], 20), "┃ as   b");
        assert_eq!(shown("a日b", &[(1, 's')], 20), "┃ as b");
        // At the end of a line, and on the next row when it goes on there.
        assert_eq!(shown("ab\ncd", &[(2, 's')], 20), "┃ abs|┃ cd");
        assert_eq!(shown("one two", &[(4, 's')], 6), "┃ one |┃ swo");
        // With no room after it.
        assert_eq!(shown("abcd", &[(4, 's')], 6), "┃ abcs");
    }

    #[test]
    fn a_label_past_the_last_row_in_view_is_at_its_end() {
        let shown = |text, at, height| {
            let labels = &[(at, 's')];
            let cursor = Some(0);
            let view = View { text, labels, cursor, ..View::default() };
            let lines = lines(Look::Fx, &view, 6, height).0;
            plain(&lines[..lines.len() - 2]).join("|")
        };
        assert_eq!(shown("abcdefgh", 4, 4), "┃ abcs");
        assert_eq!(shown("one two three", 8, 5), "┃ one |┃ twos");
        // With the next row in view, it is there.
        assert_eq!(shown("abcdefgh", 4, 5), "┃ abcd|┃ sfgh");
        // One further on is out of view.
        assert_eq!(shown("abcdefgh", 5, 4), "┃ abcd");
    }

    #[test]
    fn a_menu_is_between_the_text_and_the_status() {
        let link = |i: usize| Linked {
            name: format!("name{}", "e".repeat(i)),
            of: format!("notes/{i}.md"),
        };
        let names: std::rc::Rc<[Linked]> = (0..7).map(link).collect();
        let open = plc_plugin::complete::Opened::at("@na", 3).unwrap();
        let mut menu = Menu::new(names, open, "@na", 3).unwrap();
        let shown = |menu: &Menu, look, width, height| {
            let cursor = Some(3);
            let view = View { cursor, menu: Some(menu), ..view("@na", "") };
            let (lines, at) = lines(look, &view, width, height);
            let lines = plain(&lines);
            assert!(lines.len() < height, "{height}: {lines:?}");
            assert!(lines.iter().all(|l| l.width() <= width), "{lines:?}");
            assert!(lines[at.unwrap().0].contains("@na"), "{lines:?}");
            let from = lines.iter().position(|l| l.contains("name"));
            from.map_or(vec![], |i| lines[i..lines.len() - 1].to_vec())
        };
        menu.step(1);
        let all = shown(&menu, Look::Claude, 40, 24);
        assert_eq!(all.len(), NAMES);
        assert_eq!(all[0], "  name       notes/0.md");
        assert_eq!(all[1], "▌ namee      notes/1.md");
        // The one gone to is in view, and a low terminal has fewer.
        menu.step(-2);
        for look in [Look::Claude, Look::Fx] {
            for width in [12, 40, 200] {
                for height in 6..24 {
                    let rows = shown(&menu, look, width, height);
                    assert!(rows.iter().any(|r| r.starts_with('▌')));
                }
            }
        }
        assert_eq!(shown(&menu, Look::Claude, 40, 7).len(), 2);
        assert_eq!(shown(&menu, Look::Claude, 40, 5).len(), 0);
    }

    #[test]
    fn a_tab_is_drawn_and_wrapped_four_wide() {
        let text = "\tab\tcd";
        let view = View { text, cursor: Some(6), ..View::default() };
        let (lines, at) = lines(Look::Fx, &view, 12, 24);
        let shown = plain(&lines);
        assert_eq!(shown[2..4], ["┃     ab    ", "┃ cd"]);
        assert_eq!(at, Some((3, 4)));
    }

    #[test]
    fn no_line_is_wider_than_the_terminal() {
        let view = view("слово за словом", "日本語日本語");
        for look in [Look::Claude, Look::Fx] {
            for width in 12..80 {
                for line in lines(look, &view, width, 24).0 {
                    assert!(width_of(&line) <= width, "{width}: {line:?}");
                }
            }
        }
    }

    #[test]
    fn the_cursor_is_where_the_text_wraps_to() {
        let at = |text: &str, cursor, height| {
            let cursor = Some(cursor);
            let view = View { text, cursor, ..View::default() };
            lines(Look::Claude, &view, 10, height).1.unwrap()
        };
        assert_eq!(at("", 0, 24), (1, 2));
        assert_eq!(at("да", 2, 24), (1, 3));
        assert_eq!(at("one\n", 4, 24), (2, 2));
        assert_eq!(at("one\ntwo", 3, 24), (1, 5));
        assert_eq!(at("one two three", 8, 24), (2, 2));
        // At the edge, or past it, it stays in the last column.
        assert_eq!(at("abcdefgh  ", 10, 24), (1, 9));
        // The rows above it scroll away, but never its own.
        assert_eq!(at("1\n2\n3\n4", 7, 6), (2, 3));
        assert_eq!(at("1\n2\n3\n4", 0, 6), (1, 2));
    }

    #[test]
    fn wrapping_loses_nothing() {
        let text = "a  bb ccc\n\n👩‍👩‍👧 семья  длинноеслово ";
        for room in 1..20 {
            let rows = wrap(text, room);
            let kept: String =
                rows.iter().map(|r| &text[r.clone()]).collect();
            assert_eq!(kept, text.replace('\n', ""), "{room}");
        }
    }
}
