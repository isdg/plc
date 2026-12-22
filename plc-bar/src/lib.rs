//! A bar in place in the terminal: text between two rules, and a status
//! line below. It is drawn on stderr, so stdout has only what a command
//! returns.

use std::io::{self, IsTerminal as _, Write as _};
use std::time::Duration;

pub use crossterm::event;
pub use crossterm::style;

use crossterm::style::{StyledContent, Stylize as _};
use crossterm::{cursor, queue, terminal};
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

const PROMPT: &str = "> ";
/// The rows that are not text: two rules, the status and the cursor's.
const FRAME: usize = 4;

/// A piece of a line, in one style.
pub type Span = StyledContent<String>;

/// All the bar shows at one moment.
#[derive(Default)]
pub struct View<'a> {
    pub text: &'a str,
    /// Shown dim after `text`: a guess, or what to do when there is none.
    pub dim: &'a str,
    pub status: Vec<Span>,
    /// Shown dim at the right of the status, where there is room.
    pub keys: &'a str,
}

/// The terminal in raw mode, until dropped.
pub struct Bar {
    shown: bool,
    /// The width of each line on screen.
    drawn: Vec<usize>,
}

impl Bar {
    pub fn open() -> io::Result<Bar> {
        terminal::enable_raw_mode()?;
        let bar = Bar { shown: io::stderr().is_terminal(), drawn: vec![] };
        if bar.shown {
            queue!(io::stderr(), cursor::Hide)?;
        }
        Ok(bar)
    }

    pub fn draw(&mut self, view: &View) -> io::Result<()> {
        if !self.shown {
            return Ok(());
        }
        let (width, height) = terminal::size()?;
        let (width, height) = (usize::from(width), usize::from(height));
        let lines = lines(view, width, height);
        let mut err = io::stderr().lock();
        queue!(err, terminal::BeginSynchronizedUpdate)?;
        // A narrower terminal has wrapped what was drawn before.
        let rows = |w: &usize| w.div_ceil(width.max(1)).max(1);
        let up: usize = self.drawn.iter().map(rows).sum();
        if up > 0 {
            let up = u16::try_from(up).unwrap_or(u16::MAX);
            queue!(err, cursor::MoveToPreviousLine(up))?;
        }
        let below = terminal::ClearType::FromCursorDown;
        queue!(err, terminal::Clear(below))?;
        for line in &lines {
            for span in line {
                write!(err, "{span}")?;
            }
            write!(err, "\r\n")?;
        }
        queue!(err, terminal::EndSynchronizedUpdate)?;
        err.flush()?;
        self.drawn = lines.iter().map(|l| width_of(l)).collect();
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
            let _ = queue!(io::stderr(), cursor::Show);
            let _ = io::stderr().flush();
        }
        let _ = terminal::disable_raw_mode();
    }
}

fn lines(view: &View, width: usize, height: usize) -> Vec<Vec<Span>> {
    let rule = || vec!["─".repeat(width).dark_grey()];
    let mut text = text(view, width);
    let room = height.saturating_sub(FRAME).max(1);
    text.drain(..text.len().saturating_sub(room));
    let mut lines = vec![rule()];
    lines.append(&mut text);
    lines.extend([rule(), status(view, width)]);
    lines
}

/// The words wrapped to `width`, behind the prompt.
fn text(view: &View, width: usize) -> Vec<Vec<Span>> {
    let room = width.saturating_sub(PROMPT.len()).max(1);
    let text = view.text.split_whitespace().map(|w| (w, false));
    let words = text.chain(view.dim.split_whitespace().map(|w| (w, true)));
    let mut rows = vec![vec![PROMPT.to_string().bold()]];
    let mut used = 0;
    for (word, dim) in words {
        for (i, piece) in pieces(word, room).into_iter().enumerate() {
            let gap = usize::from(used > 0 && i == 0);
            if used > 0 && used + gap + piece.width() > room {
                rows.push(vec![" ".repeat(PROMPT.len()).stylize()]);
                used = 0;
            }
            let gap = if used > 0 { gap } else { 0 };
            used += gap + piece.width();
            let shown = format!("{}{piece}", " ".repeat(gap));
            let row = rows.last_mut().expect("the prompt's");
            row.push(if dim { shown.dim() } else { shown.stylize() });
        }
    }
    rows
}

/// `word`, cut where it is wider than `room`.
fn pieces(word: &str, room: usize) -> Vec<String> {
    let mut pieces = vec![String::new()];
    let mut used = 0;
    for c in word.chars() {
        let wide = c.width().unwrap_or(0);
        if used > 0 && used + wide > room {
            pieces.push(String::new());
            used = 0;
        }
        used += wide;
        pieces.last_mut().expect("one").push(c);
    }
    pieces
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
        View { text, dim, status, keys: "enter save" }
    }

    fn plain(lines: &[Vec<Span>]) -> Vec<String> {
        let line = |l: &Vec<Span>| {
            l.iter().map(|s| s.content().as_str()).collect()
        };
        lines.iter().map(line).collect()
    }

    #[test]
    fn the_text_is_between_rules_over_the_status() {
        let lines = lines(&view("позвонить Анне", "завтра"), 30, 24);
        let rule = "─".repeat(30);
        let status = format!("  ● 1:14{}enter save", " ".repeat(10));
        let want = [&rule, "> позвонить Анне завтра", &rule, &status];
        assert_eq!(plain(&lines), want);
        let dim = |s: &Span| s.style().attributes.has(Attribute::Dim);
        let dims: Vec<bool> = lines[1].iter().map(dim).collect();
        assert_eq!(dims, [false, false, false, true]);
    }

    #[test]
    fn long_text_wraps_and_keeps_its_end_in_view() {
        let shown = |h| {
            let view = view("one two abcdefghijkl", "end");
            let lines = plain(&lines(&view, 10, h));
            lines[1..lines.len() - 2].to_vec()
        };
        assert_eq!(shown(24), ["> one two", "  abcdefgh", "  ijkl end"]);
        assert_eq!(shown(6), ["  abcdefgh", "  ijkl end"]);
        assert_eq!(shown(1), ["  ijkl end"]);
    }

    #[test]
    fn no_line_is_wider_than_the_terminal() {
        let view = view("слово за словом", "日本語日本語");
        for width in 4..80 {
            for line in lines(&view, width, 24) {
                assert!(width_of(&line) <= width, "{width}: {line:?}");
            }
        }
    }
}
