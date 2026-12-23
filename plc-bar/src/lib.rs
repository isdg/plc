//! A bar in place in the terminal: text between two rules, and a status
//! line below. It is drawn on stderr, so stdout has only what a command
//! returns.

pub mod input;

use std::io::{self, IsTerminal as _, Write};
use std::ops::Range;
use std::time::Duration;

pub use crossterm::event;
pub use crossterm::style;

use crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::style::{Print, StyledContent, Stylize as _};
use crossterm::{cursor, execute, queue, terminal};
use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr as _;

const PROMPT: &str = "> ";
/// The rows that are not text: two rules, the status and the cursor's.
const FRAME: usize = 4;

/// Has xterm, and tmux, which knows no keyboard flags, tell Shift-Enter from
/// Enter; and the way back.
const OTHER_KEYS: Print<&str> = Print("\x1b[>4;1m");
const NO_OTHER_KEYS: Print<&str> = Print("\x1b[>4m");

/// A piece of a line, in one style.
pub type Span = StyledContent<String>;

/// All the bar shows at one moment.
#[derive(Default)]
pub struct View<'a> {
    pub text: &'a str,
    /// Where in `text` the cursor is, in bytes; hidden when there is none.
    pub cursor: Option<usize>,
    /// Shown dim after `text`: a guess, or what to do when there is none.
    pub dim: &'a str,
    pub status: Vec<Span>,
    /// Shown dim at the right of the status, where there is room.
    pub keys: &'a str,
}

/// The terminal in raw mode, until dropped.
pub struct Bar {
    shown: bool,
    drawn: Drawn,
}

/// What is on screen, and where its cursor was left.
#[derive(Default)]
struct Drawn {
    widths: Vec<usize>,
    row: usize,
    column: usize,
}

impl Bar {
    pub fn open() -> io::Result<Bar> {
        terminal::enable_raw_mode()?;
        let shown = io::stderr().is_terminal();
        let bar = Bar { shown, drawn: Drawn::default() };
        if shown {
            // Shift-Enter is plain Enter without the keyboard flags.
            let flags = KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES;
            execute!(
                io::stderr(),
                cursor::Hide,
                EnableBracketedPaste,
                PushKeyboardEnhancementFlags(flags),
                OTHER_KEYS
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
        let (lines, at) = lines(view, width, height);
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
        self.drawn = Drawn { widths, row, column };
        Ok(())
    }

    /// Take the bar off the screen.
    pub fn clear(&mut self) -> io::Result<()> {
        if !self.shown {
            return Ok(());
        }
        let width = usize::from(terminal::size()?.0);
        let mut err = io::stderr().lock();
        self.erase(&mut err, width)?;
        err.flush()?;
        self.drawn = Drawn::default();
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

    /// The next key, paste or resize, if one comes within `wait`.
    pub fn event(&self, wait: Duration) -> io::Result<Option<event::Event>> {
        if !event::poll(wait)? {
            return Ok(None);
        }
        event::read().map(Some)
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

fn cells(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

/// How wide the text can be in a terminal of `width`.
fn room(width: usize) -> usize {
    width.saturating_sub(PROMPT.len()).max(1)
}

/// The width of the text in this terminal, which decides where it wraps.
pub fn text_width() -> io::Result<usize> {
    Ok(room(usize::from(terminal::size()?.0)))
}

/// The lines to draw, and the row and column of the cursor in them.
fn lines(
    view: &View,
    width: usize,
    height: usize,
) -> (Vec<Vec<Span>>, Option<(usize, usize)>) {
    let rule = || vec!["─".repeat(width).dark_grey()];
    let both = !view.text.is_empty() && !view.dim.is_empty();
    let gap = if both { " " } else { "" };
    let text = format!("{}{gap}{}", view.text, view.dim);
    let room = room(width);
    let rows = wrap(&text, room);
    let at = view.cursor.map(|at| place(&text, &rows, at));
    let tall = height.saturating_sub(FRAME).max(1);
    // The end of the text, unless the cursor is above it.
    let end = rows.len().saturating_sub(tall);
    let first = at.map_or(end, |(row, _)| end.min(row));
    let mut lines = vec![rule()];
    for (i, row) in rows.iter().enumerate().skip(first).take(tall) {
        let mut line = vec![match i {
            0 => PROMPT.to_string().bold(),
            _ => " ".repeat(PROMPT.len()).stylize(),
        }];
        let shown = &text[row.clone()];
        // Spaces at a wrap hang past the edge, where nobody misses them.
        let shown = match shown.width() > room {
            true => shown.trim_end(),
            false => shown,
        };
        let dim = view.text.len().saturating_sub(row.start).min(shown.len());
        let (plain, guess) = shown.split_at(dim);
        line.push(plain.to_string().stylize());
        line.push(guess.to_string().dim());
        lines.push(line);
    }
    lines.extend([rule(), status(view, width)]);
    let at = at.map(|(row, column)| {
        let edge = width.saturating_sub(1);
        (row - first + 1, (column + PROMPT.len()).min(edge))
    });
    (lines, at)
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
            if used + piece.width() > room && !space && at > start {
                let cut = if word > start { word } else { at };
                rows.push(start..cut);
                start = cut;
                used = text[start..at].width();
            }
            used += piece.width();
            if space {
                word = at + piece.len();
            }
        }
        rows.push(start..from + line.len());
        from += line.len() + 1;
    }
    rows
}

/// The row and column of the byte `at` of `text`.
fn place(text: &str, rows: &[Range<usize>], at: usize) -> (usize, usize) {
    let after = rows.partition_point(|row| row.start <= at);
    let row = after.saturating_sub(1);
    (row, text[rows[row].start..at].width())
}

fn status(view: &View, width: usize) -> Vec<Span> {
    let mut line = view.status.clone();
    let taken = width_of(&line) + view.keys.width() + 2;
    let gap = width.saturating_sub(taken);
    if !view.keys.is_empty() && gap >= 2 {
        line.push(format!("{}{}", " ".repeat(gap), view.keys).dim());
    }
    // One too long would wrap, and the next draw would miss a row.
    while width_of(&line) > width {
        line.pop();
    }
    line
}

fn width_of(line: &[Span]) -> usize {
    line.iter().map(|s| s.content().width()).sum()
}

#[cfg(test)]
mod tests {
    use crossterm::style::Attribute;

    use super::*;

    fn view<'a>(text: &'a str, dim: &'a str) -> View<'a> {
        let status = vec!["  ●".to_string().red(), " 1:14".to_string().dim()];
        View { text, dim, status, keys: "enter save", cursor: None }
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
        let (lines, at) = lines(&view, 30, 24);
        assert_eq!(at, None);
        let rule = "─".repeat(30);
        let status = format!("  ● 1:14{}enter save", " ".repeat(10));
        let want = [&rule, "> позвонить Анне завтра", &rule, &status];
        assert_eq!(plain(&lines), want);
        let dim = |s: &Span| s.style().attributes.has(Attribute::Dim);
        let guess: Vec<_> = lines[1].iter().filter(|s| dim(s)).collect();
        assert_eq!(guess.len(), 1);
        assert_eq!(guess[0].content(), " завтра");
    }

    #[test]
    fn long_text_wraps_and_keeps_its_end_in_view() {
        let shown = |h| {
            let view = view("one two abcdefghijkl", "end");
            let lines = plain(&lines(&view, 10, h).0);
            lines[1..lines.len() - 2].to_vec()
        };
        assert_eq!(shown(24), ["> one two ", "  abcdefgh", "  ijkl end"]);
        assert_eq!(shown(6), ["  abcdefgh", "  ijkl end"]);
        assert_eq!(shown(1), ["  ijkl end"]);
    }

    #[test]
    fn no_line_is_wider_than_the_terminal() {
        let view = view("слово за словом", "日本語日本語");
        for width in 4..80 {
            for line in lines(&view, width, 24).0 {
                assert!(width_of(&line) <= width, "{width}: {line:?}");
            }
        }
    }

    #[test]
    fn the_cursor_is_where_the_text_wraps_to() {
        let at = |text: &str, cursor, height| {
            let cursor = Some(cursor);
            let view = View { text, cursor, ..View::default() };
            lines(&view, 10, height).1.unwrap()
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
