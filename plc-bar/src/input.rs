//! A text being typed: its cursor, and the keys that edit it.

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
};
use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr as _;

use crate::{place, wrap};

#[derive(Default)]
pub struct Input {
    text: String,
    /// In bytes, always between two graphemes.
    cursor: usize,
}

/// What a key asks for that is not an edit.
#[derive(Debug, PartialEq)]
pub enum Asked {
    Enter,
    Cancel,
}

impl Input {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Take `event` in a text wrapped to `width`; what it asks for, if it
    /// is for the caller to do.
    pub fn on(&mut self, event: &Event, width: usize) -> Option<Asked> {
        match event {
            Event::Paste(text) => self.insert(text),
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                return self.key(key, width);
            }
            _ => {}
        }
        None
    }

    fn key(&mut self, key: &KeyEvent, width: usize) -> Option<Asked> {
        let has = |m| key.modifiers.contains(m);
        let ctrl = has(KeyModifiers::CONTROL);
        let alt = has(KeyModifiers::ALT);
        let by_word = ctrl || alt;
        match key.code {
            KeyCode::Enter if alt || has(KeyModifiers::SHIFT) => {
                self.insert("\n");
            }
            KeyCode::Enter => return Some(Asked::Enter),
            KeyCode::Esc => return Some(Asked::Cancel),
            KeyCode::Left if by_word => self.cursor = self.word_left(),
            KeyCode::Right if by_word => self.cursor = self.word_right(),
            KeyCode::Left => self.cursor = self.left(),
            KeyCode::Right => self.cursor = self.right(),
            KeyCode::Up => self.vertical(width, -1),
            KeyCode::Down => self.vertical(width, 1),
            KeyCode::Home => self.cursor = self.line_start(),
            KeyCode::End => self.cursor = self.line_end(),
            KeyCode::Backspace if by_word => self.cut_to(self.word_left()),
            KeyCode::Backspace => self.cut_to(self.left()),
            KeyCode::Delete => self.cut_to(self.right()),
            KeyCode::Char(c) if ctrl => return self.ctrl(c, width),
            KeyCode::Char('b') if alt => self.cursor = self.word_left(),
            KeyCode::Char('f') if alt => self.cursor = self.word_right(),
            KeyCode::Char('d') if alt => self.cut_to(self.word_right()),
            KeyCode::Char(c) if !alt => self.insert(c.encode_utf8(&mut [0; 4])),
            _ => {}
        }
        None
    }

    /// The keys a shell edits its line with.
    fn ctrl(&mut self, c: char, width: usize) -> Option<Asked> {
        match c {
            'c' | 'd' if self.text.is_empty() => return Some(Asked::Cancel),
            'c' => *self = Input::default(),
            'd' => self.cut_to(self.right()),
            'j' => self.insert("\n"),
            'a' => self.cursor = self.line_start(),
            'e' => self.cursor = self.line_end(),
            'b' => self.cursor = self.left(),
            'f' => self.cursor = self.right(),
            'p' => self.vertical(width, -1),
            'n' => self.vertical(width, 1),
            'h' => self.cut_to(self.left()),
            'w' => self.cut_to(self.word_left()),
            'u' => self.cut_to(self.line_start()),
            'k' => self.cut_to(self.line_end()),
            _ => {}
        }
        None
    }

    /// Put `text` at the cursor, less what a terminal would act on.
    fn insert(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text = text.replace('\t', "    ");
        let text: String = text
            .chars()
            .filter(|&c| c == '\n' || !c.is_control())
            .collect();
        self.text.insert_str(self.cursor, &text);
        self.cursor += text.len();
        // What was typed may join the grapheme after it, as an accent does.
        let ends = self.text.grapheme_indices(true).map(|(i, _)| i);
        let end = self.text.len();
        let next = ends.chain([end]).find(|&i| i >= self.cursor);
        self.cursor = next.unwrap_or(end);
    }

    /// Delete from the cursor to `to`, on either side of it.
    fn cut_to(&mut self, to: usize) {
        let (from, to) = (self.cursor.min(to), self.cursor.max(to));
        self.text.replace_range(from..to, "");
        self.cursor = from;
    }

    fn left(&self) -> usize {
        let mut before = self.text[..self.cursor].grapheme_indices(true);
        before.next_back().map_or(0, |(i, _)| i)
    }

    fn right(&self) -> usize {
        let next = self.text[self.cursor..].graphemes(true).next();
        self.cursor + next.map_or(0, str::len)
    }

    fn word_left(&self) -> usize {
        let before = self.text[..self.cursor].trim_end();
        let space = before.char_indices().rfind(|(_, c)| c.is_whitespace());
        space.map_or(0, |(i, c)| i + c.len_utf8())
    }

    fn word_right(&self) -> usize {
        let after = &self.text[self.cursor..];
        let skipped = after.len() - after.trim_start().len();
        let word = after[skipped..].find(char::is_whitespace);
        self.cursor + word.map_or(after.len(), |i| skipped + i)
    }

    fn line_start(&self) -> usize {
        self.text[..self.cursor].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self) -> usize {
        let after = &self.text[self.cursor..];
        self.cursor + after.find('\n').unwrap_or(after.len())
    }

    /// Move `by` rows as they are on screen, to the nearest column.
    fn vertical(&mut self, width: usize, by: isize) {
        let rows = wrap(&self.text, width);
        let (row, column) = place(&self.text, &rows, self.cursor);
        let Some(to) = row.checked_add_signed(by) else {
            self.cursor = 0;
            return;
        };
        let Some(range) = rows.get(to) else {
            self.cursor = self.text.len();
            return;
        };
        // The end of a wrapped row is the start of the next one.
        let wrapped = rows.get(to + 1).is_some_and(|n| n.start == range.end);
        let line = &self.text[range.clone()];
        let mut at = 0;
        for (i, piece) in line.grapheme_indices(true) {
            let end = i + piece.len();
            if line[..end].width() > column || (wrapped && end == line.len())
            {
                break;
            }
            at = end;
        }
        self.cursor = range.start + at;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: KeyModifiers = KeyModifiers::NONE;
    const CTRL: KeyModifiers = KeyModifiers::CONTROL;
    const ALT: KeyModifiers = KeyModifiers::ALT;
    const SHIFT: KeyModifiers = KeyModifiers::SHIFT;

    /// The text with `|` for its cursor, after `keys` in `text`.
    fn after(text: &str, keys: &[(KeyCode, KeyModifiers)]) -> String {
        let cursor = text.find('|').unwrap();
        let mut input = Input { text: text.replacen('|', "", 1), cursor };
        for (code, mods) in keys {
            let event = Event::Key(KeyEvent::new(*code, *mods));
            assert_eq!(input.on(&event, 8), None, "{code:?}");
        }
        let mut text = input.text;
        text.insert(input.cursor, '|');
        text
    }

    #[test]
    fn keys_edit_at_the_cursor() {
        use KeyCode::*;
        for (text, code, mods, want) in [
            ("да|", Char('!'), NONE, "да!|"),
            ("a|b", Char('Я'), SHIFT, "aЯ|b"),
            ("a|b", Enter, SHIFT, "a\n|b"),
            ("a|b", Enter, ALT, "a\n|b"),
            ("a|b", Char('j'), CTRL, "a\n|b"),
            ("да|", Backspace, NONE, "д|"),
            ("x👩‍👩‍👧|", Backspace, NONE, "x|"),
            ("|", Backspace, NONE, "|"),
            ("|да", Delete, NONE, "|а"),
            ("|да", Char('d'), CTRL, "|а"),
            ("да|", Delete, NONE, "да|"),
            ("one two  |", Char('w'), CTRL, "one |"),
            ("one two|", Backspace, ALT, "one |"),
            ("|one two", Char('d'), ALT, "| two"),
            ("a\nbc|d", Char('u'), CTRL, "a\n|d"),
            ("a|bc\nd", Char('k'), CTRL, "a|\nd"),
            ("a\nbc|", Char('a'), CTRL, "a\n|bc"),
            ("|ab\nc", End, NONE, "ab|\nc"),
            ("one tw|o", Left, ALT, "one |two"),
            ("one| two x", Right, CTRL, "one two| x"),
            ("a|", Char('x'), ALT, "a|"),
        ] {
            assert_eq!(after(text, &[(code, mods)]), want, "{text} {code:?}");
        }
    }

    #[test]
    fn up_and_down_follow_the_rows_on_screen() {
        let (up, down) = ((KeyCode::Up, NONE), (KeyCode::Down, NONE));
        // Wrapped to 8: "one two " and "three".
        assert_eq!(after("one two th|ree", &[up]), "on|e two three");
        assert_eq!(after("on|e two three", &[down]), "one two th|ree");
        assert_eq!(after("abcd\nx\nabc|d", &[up]), "abcd\nx|\nabcd");
        assert_eq!(after("ab|c", &[up]), "|abc");
        assert_eq!(after("a|bc", &[down]), "abc|");
        // Too far right for the row above: its last place, not the next row.
        assert_eq!(after("aaaaaaaabbbbbbbb|", &[up]), "aaaaaaa|abbbbbbbb");
    }

    #[test]
    fn a_paste_keeps_its_lines_but_no_control_characters() {
        let mut input = Input::default();
        input.on(&Event::Paste("a\r\nb\rc\td\x1b[31m".into()), 80);
        assert_eq!(input.text(), "a\nb\nc    d[31m");
        assert_eq!(input.cursor(), input.text().len());
    }

    #[test]
    fn enter_and_cancel_are_the_callers() {
        let mut input = Input::default();
        let mut on = |code, mods| {
            input.on(&Event::Key(KeyEvent::new(code, mods)), 80)
        };
        assert_eq!(on(KeyCode::Char('d'), CTRL), Some(Asked::Cancel));
        assert_eq!(on(KeyCode::Char('x'), NONE), None);
        assert_eq!(on(KeyCode::Enter, NONE), Some(Asked::Enter));
        assert_eq!(on(KeyCode::Esc, NONE), Some(Asked::Cancel));
        // Ctrl-C empties the text before it asks to leave.
        assert_eq!(on(KeyCode::Char('c'), CTRL), None);
        assert_eq!(on(KeyCode::Char('c'), CTRL), Some(Asked::Cancel));
        assert_eq!((input.text(), input.cursor()), ("", 0));
    }
}
