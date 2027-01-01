//! A text being typed: its cursor, and the keys that edit it.

use std::ops::Range;
use std::rc::Rc;

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
};
use plc_plugin::complete::Opened;
use plc_plugin::wrap::columns;
use plc_plugin::Linked;
use unicode_segmentation::UnicodeSegmentation as _;

use crate::jump::Jump;
use crate::menu::{typed, Menu};
use crate::search::Search;
use crate::{place, wrap};

#[derive(Default)]
pub struct Input {
    text: String,
    /// In bytes, always between two graphemes.
    cursor: usize,
    /// The text and cursor before each edit, for undo.
    past: Vec<(String, usize)>,
    /// Where the cursor jumped from, the last on top.
    behind: Vec<usize>,
    /// Where going back through `behind` left from.
    ahead: Vec<usize>,
    /// What the last keys killed, for yank.
    killed: String,
    step: Step,
    search: Option<Search>,
    jump: Option<Jump>,
    menu: Option<Menu>,
    /// What was searched for last.
    sought: String,
}

/// What the last key did, which decides what the next one joins.
#[derive(Clone, Copy, Default, PartialEq)]
enum Step {
    #[default]
    Other,
    /// Typed into a word, undone as a whole with the space after it.
    Word,
    Space,
    Kill,
    Undo,
    Window(Spot),
}

/// A row among those in view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Middle,
    Top,
    Bottom,
}

/// What a key asks for that is not an edit.
#[derive(Debug, PartialEq)]
pub enum Asked {
    Enter,
    Cancel,
    Stash,
    Clear,
    /// To go to the start of this row, with `go_to_row`.
    Window(Spot),
    /// What Tab is for, away from a link.
    Tab,
    /// To complete the link being typed, with `complete`.
    Complete,
    /// To jump among the rows in view, with `jump_in`.
    Jump,
    /// What Alt and this letter are for: nothing in a text.
    Alt(char),
}

/// The lower case of `c`, a Russian letter as the Latin one on its key.
pub(crate) fn latin_twin(c: char) -> char {
    const RUSSIAN: &str = "йцукенгшщзфывапролдячсмитьХЪБЮ";
    const LATIN: &str = "qwertyuiopasdfghjklzxcvbnm{}<>";
    let mut pairs = RUSSIAN.chars().zip(LATIN.chars());
    let lower = c.to_lowercase().next().unwrap_or(c);
    let twin = pairs.find(|&(key, _)| key == c || key == lower);
    twin.map_or(lower, |(_, latin)| latin)
}

/// The key's code, a Russian letter under Ctrl or Alt as the Latin one on
/// the same key: shortcuts are where they are, whatever the layout. Ctrl-[
/// and -m are the keys they were before terminals told them apart.
pub fn latin(key: &KeyEvent) -> KeyCode {
    let shortcut = KeyModifiers::CONTROL | KeyModifiers::ALT;
    match key.code {
        KeyCode::Char(c) if key.modifiers.intersects(shortcut) => {
            let ctrl = key.modifiers == KeyModifiers::CONTROL;
            match latin_twin(c) {
                '[' if ctrl => KeyCode::Esc,
                'm' if ctrl => KeyCode::Enter,
                latin => KeyCode::Char(latin),
            }
        }
        code => code,
    }
}

/// Whether Shift is held: some terminals say so, others send the capital.
fn is_shifted(key: &KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::SHIFT)
        || matches!(key.code, KeyCode::Char(c) if c.is_uppercase())
}

/// `text` less what a terminal would act on.
fn clean(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.replace('\t', "    ");
    text.chars().filter(|&c| c == '\n' || !c.is_control()).collect()
}

/// Where `at` in `old` is in `new`, one edit later: in what it replaced,
/// where that starts.
fn moved(at: usize, old: &str, new: &str) -> usize {
    let same = |(a, b): &(char, char)| a == b;
    let len = |(c, _): (char, char)| c.len_utf8();
    let pairs = old.chars().zip(new.chars());
    let start: usize = pairs.take_while(same).map(len).sum();
    let pairs = old[start..].chars().rev().zip(new[start..].chars().rev());
    let end: usize = pairs.take_while(same).map(len).sum();
    if at >= old.len() - end {
        at + new.len() - old.len()
    } else {
        at.min(start)
    }
}

impl Input {
    /// A text to change, as it is, its cursor at the end.
    pub fn holding(text: &str) -> Input {
        let (text, cursor) = (text.to_string(), text.len());
        Input { text, cursor, ..Input::default() }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The search open in it.
    pub fn search(&self) -> Option<&Search> {
        self.search.as_ref()
    }

    /// The jump open in it.
    pub fn jump(&self) -> Option<&Jump> {
        self.jump.as_ref()
    }

    /// Open a jump among these `rows` of the text wrapped to `width`, if
    /// there is a text.
    pub fn jump_in(&mut self, rows: Range<usize>, width: usize) {
        if self.text.is_empty() {
            return;
        }
        let all = wrap(&self.text, width);
        if let Some([first, .., last] | [first @ last]) = all.get(rows) {
            let view = first.start..last.end;
            self.jump = Some(Jump::new(view, self.cursor));
        }
    }

    /// The names open to complete a link in it.
    pub fn menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
    }

    /// Complete the link being typed with one of `names`: the only one that
    /// matches, or one to choose. Why, when there is none.
    pub fn complete(&mut self, names: Rc<[Linked]>) -> Result<(), String> {
        let Some(open) = Opened::at(&self.text, self.cursor) else {
            return Ok(());
        };
        let menu = Menu::new(names, open, &self.text, self.cursor);
        let typed = typed(&open, &self.text, self.cursor);
        let Some(menu) = menu else {
            return Err(format!("nothing to link named {typed}"));
        };
        if menu.len() > 1 {
            self.menu = Some(menu);
            return Ok(());
        }
        if menu.taken().1 == self.text[open.start..self.cursor] {
            return Err(format!("nothing else to link named {typed}"));
        }
        let before = (self.text.clone(), self.cursor);
        self.take(&menu);
        self.move_places(&before.0);
        self.past.push(before);
        Ok(())
    }

    fn take(&mut self, menu: &Menu) {
        let (from, written) = menu.taken();
        self.cut_to(from);
        self.insert(&written);
    }

    /// Start over with `text`, its cursor at the end. Undo can't go back
    /// past it: the text there may by now be elsewhere.
    pub fn replace(&mut self, text: &str) {
        let killed = std::mem::take(&mut self.killed);
        let sought = std::mem::take(&mut self.sought);
        *self = Input { killed, sought, ..Input::default() };
        self.insert(text);
    }

    /// Go to the start of `row` of the text wrapped to `width`.
    pub fn go_to_row(&mut self, row: usize, width: usize) {
        if let Some(row) = wrap(&self.text, width).get(row) {
            self.jump_to(row.start);
        }
    }

    /// Take `event` in a text wrapped to `width`; what it asks for, if it
    /// is for the caller to do.
    pub fn on(&mut self, event: &Event, width: usize) -> Option<Asked> {
        let before = (self.text.clone(), self.cursor);
        let was = self.step;
        let asked = match event {
            Event::Paste(text) => {
                self.step = Step::Other;
                if let Some(search) = &mut self.search {
                    search.add(&self.text, &clean(text));
                    self.cursor = search.at();
                } else if let Some(jump) = &mut self.jump {
                    jump.add(&self.text, &clean(text));
                } else {
                    self.insert(text);
                }
                None
            }
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                self.key(key, width)
            }
            _ => return None,
        };
        // One thing is open at a time.
        let alone = asked.is_none() && self.search.is_none();
        let menu = self.menu.take().filter(|_| alone);
        let same = self.text == before.0 && self.cursor == before.1;
        self.menu = match same {
            true => menu,
            false => menu.and_then(|m| m.after(&self.text, self.cursor)),
        };
        if self.text != before.0 {
            self.move_places(&before.0);
        }
        let typing = matches!(self.step, Step::Word | Step::Space);
        let joins = was == Step::Word && typing;
        if self.text != before.0 && self.step != Step::Undo && !joins {
            self.past.push(before);
        }
        asked
    }

    fn key(&mut self, key: &KeyEvent, width: usize) -> Option<Asked> {
        let has = |m| key.modifiers.contains(m);
        let ctrl = has(KeyModifiers::CONTROL);
        let alt = has(KeyModifiers::ALT);
        let by_word = ctrl || alt;
        let was = std::mem::take(&mut self.step);
        if self.search_key(key)
            || self.jump_key(key)
            || self.menu_key(key)
        {
            return None;
        }
        match latin(key) {
            KeyCode::Char('s') if alt || (ctrl && is_shifted(key)) => {
                return Some(Asked::Stash);
            }
            KeyCode::Enter if alt || has(KeyModifiers::SHIFT) => {
                self.insert("\n");
            }
            KeyCode::Enter => return Some(Asked::Enter),
            KeyCode::Esc => return Some(Asked::Cancel),
            KeyCode::Tab if key.kind == KeyEventKind::Press => {
                let link = Opened::at(&self.text, self.cursor).is_some();
                return Some(if link { Asked::Complete } else { Asked::Tab });
            }
            KeyCode::Left if by_word => self.cursor = self.word_left(),
            KeyCode::Right if by_word => self.cursor = self.word_right(),
            KeyCode::Left => self.cursor = self.left(),
            KeyCode::Right => self.cursor = self.right(),
            KeyCode::Up => self.vertical(width, -1),
            KeyCode::Down => self.vertical(width, 1),
            KeyCode::Home => self.cursor = self.line_start(),
            KeyCode::End => self.cursor = self.line_end(),
            KeyCode::Backspace if by_word => self.kill(self.word_left(), was),
            KeyCode::Backspace => self.cut_to(self.left()),
            KeyCode::Delete => self.cut_to(self.right()),
            KeyCode::Char(c) if ctrl => return self.ctrl(c, width, was),
            KeyCode::Char('b') if alt => self.cursor = self.word_left(),
            KeyCode::Char('f') if alt => self.cursor = self.word_right(),
            KeyCode::Char('d') if alt => self.kill(self.word_right(), was),
            KeyCode::Char('<') if alt => self.jump_to(0),
            KeyCode::Char('>') if alt => self.jump_to(self.text.len()),
            KeyCode::Char('{') if alt => self.jump_to(self.paragraph_left()),
            KeyCode::Char('}') if alt => self.jump_to(self.paragraph_right()),
            KeyCode::Char('r') if alt => {
                let spot = match was {
                    Step::Window(Spot::Middle) => Spot::Top,
                    Step::Window(Spot::Top) => Spot::Bottom,
                    _ => Spot::Middle,
                };
                self.step = Step::Window(spot);
                return Some(Asked::Window(spot));
            }
            KeyCode::Char('j') if alt => return Some(Asked::Jump),
            KeyCode::Char(c) if alt => return Some(Asked::Alt(c)),
            KeyCode::Char(c) => {
                self.insert(c.encode_utf8(&mut [0; 4]));
                let space = c.is_whitespace();
                self.step = if space { Step::Space } else { Step::Word };
            }
            _ => {}
        }
        None
    }

    /// Take `key` in the search, if one is open; false when it is for the
    /// text, which closes the search.
    fn search_key(&mut self, key: &KeyEvent) -> bool {
        let Some(mut search) = self.search.take() else { return false };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let (text, last) = (&self.text, &self.sought);
        let open = match latin(key) {
            KeyCode::Char(c) if !ctrl && !alt => {
                search.add(text, c.encode_utf8(&mut [0; 4]));
                true
            }
            KeyCode::Char('r') if ctrl => {
                search.again(text, true, last);
                true
            }
            KeyCode::Char('s') if ctrl && !is_shifted(key) => {
                search.again(text, false, last);
                true
            }
            KeyCode::Char('h') if ctrl => {
                search.back();
                true
            }
            KeyCode::Backspace if !ctrl && !alt => {
                search.back();
                true
            }
            _ => false,
        };
        if open {
            self.cursor = search.at();
            self.search = Some(search);
            return true;
        }
        if !search.query().is_empty() {
            self.sought = search.query().to_string();
        }
        self.cursor = search.origin();
        match latin(key) {
            KeyCode::Esc => true,
            KeyCode::Char('c' | 'g') if ctrl => true,
            code => {
                self.jump_to(search.at());
                code == KeyCode::Enter && !alt && !is_shifted(key)
            }
        }
    }

    /// Take `key` in the jump, if one is open; false when it is for the
    /// text, which closes the jump.
    fn jump_key(&mut self, key: &KeyEvent) -> bool {
        let Some(mut jump) = self.jump.take() else { return false };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match latin(key) {
            KeyCode::Char(c) if !ctrl && !alt => {
                if let Some(at) = jump.labelled(c) {
                    self.jump_to(at);
                    return true;
                }
                jump.add(&self.text, c.encode_utf8(&mut [0; 4]));
            }
            KeyCode::Char('h') if ctrl => jump.back(&self.text),
            KeyCode::Backspace if !ctrl && !alt => jump.back(&self.text),
            KeyCode::Enter if !alt && !is_shifted(key) => {
                self.jump_to(jump.nearest().unwrap_or(self.cursor));
                return true;
            }
            KeyCode::Esc => return true,
            KeyCode::Char('c' | 'g') if ctrl => return true,
            _ => return false,
        }
        self.jump = Some(jump);
        true
    }

    /// Take `key` in the menu, if one is open; false when it is for the
    /// text, which narrows the menu or closes it.
    fn menu_key(&mut self, key: &KeyEvent) -> bool {
        let Some(mut menu) = self.menu.take() else { return false };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let by = match latin(key) {
            KeyCode::BackTab | KeyCode::Up => -1,
            KeyCode::Tab if is_shifted(key) => -1,
            KeyCode::Tab | KeyCode::Down => 1,
            KeyCode::Char('k' | 'p') if ctrl => -1,
            KeyCode::Char('i' | 'j' | 'n') if ctrl => 1,
            KeyCode::Enter if !alt && !is_shifted(key) => {
                self.take(&menu);
                return true;
            }
            KeyCode::Char('y') if ctrl => {
                self.take(&menu);
                return true;
            }
            KeyCode::Esc => return true,
            KeyCode::Char('e' | 'c' | 'g') if ctrl => return true,
            _ => {
                self.menu = Some(menu);
                return false;
            }
        };
        menu.step(by);
        self.menu = Some(menu);
        true
    }

    /// The keys a shell edits its line with.
    fn ctrl(&mut self, c: char, width: usize, was: Step) -> Option<Asked> {
        match c {
            'c' | 'd' if self.text.is_empty() => return Some(Asked::Cancel),
            'c' => {
                self.killed = std::mem::take(&mut self.text);
                self.cursor = 0;
            }
            'd' => self.cut_to(self.right()),
            'r' => self.search = Some(Search::new(self.cursor, true)),
            's' => self.search = Some(Search::new(self.cursor, false)),
            'i' => self.go_back(),
            'o' => self.go_forward(),
            'l' => return Some(Asked::Clear),
            'j' => self.insert("\n"),
            'a' => self.cursor = self.line_start(),
            'e' => self.cursor = self.line_end(),
            'b' => self.cursor = self.left(),
            'f' => self.cursor = self.right(),
            'p' => self.vertical(width, -1),
            'n' => self.vertical(width, 1),
            'h' => self.cut_to(self.left()),
            'w' => self.kill(self.word_left(), was),
            'u' => self.kill(self.line_start(), was),
            // At the end of a line, the newline: the next one joins it.
            'k' if self.cursor == self.line_end() => {
                self.kill(self.right(), was);
            }
            'k' => self.kill(self.line_end(), was),
            // As it was killed: a text held may have tabs.
            'y' => self.put(&self.killed.clone()),
            // Ctrl-_, which is also what terminals send as Ctrl-7 or Ctrl-/.
            '_' | '-' | '7' | '/' => self.undo(),
            _ => {}
        }
        None
    }

    /// Put `text` at the cursor, less what a terminal would act on.
    fn insert(&mut self, text: &str) {
        self.put(&clean(text));
    }

    fn put(&mut self, text: &str) {
        self.text.insert_str(self.cursor, text);
        // What was typed may join the grapheme after it, as an accent does.
        self.cursor = self.boundary(self.cursor + text.len());
    }

    /// The first place between two graphemes from `at` on.
    fn boundary(&self, at: usize) -> usize {
        let mut starts = self.text.grapheme_indices(true).map(|(i, _)| i);
        starts.find(|&i| i >= at).unwrap_or(self.text.len())
    }

    /// Go to `to`, for `go_back` to come back from.
    fn jump_to(&mut self, to: usize) {
        if to != self.cursor {
            self.behind.push(self.cursor);
            self.ahead.clear();
            self.cursor = to;
        }
    }

    /// Keep the places to go back and forward to where they were in `old`,
    /// the text before an edit.
    fn move_places(&mut self, old: &str) {
        for at in self.behind.iter_mut().chain(&mut self.ahead) {
            *at = moved(*at, old, &self.text);
        }
    }

    fn go_back(&mut self) {
        while let Some(at) = self.behind.pop() {
            let at = self.boundary(at);
            if at != self.cursor {
                self.ahead.push(self.cursor);
                self.cursor = at;
                return;
            }
        }
    }

    fn go_forward(&mut self) {
        while let Some(at) = self.ahead.pop() {
            let at = self.boundary(at);
            if at != self.cursor {
                self.behind.push(self.cursor);
                self.cursor = at;
                return;
            }
        }
    }

    /// Delete from the cursor to `to`, on either side of it.
    fn cut_to(&mut self, to: usize) {
        let (from, to) = (self.cursor.min(to), self.cursor.max(to));
        self.text.replace_range(from..to, "");
        self.cursor = from;
    }

    /// Delete up to `to` and keep it for yank, with what the kill just
    /// before took.
    fn kill(&mut self, to: usize, was: Step) {
        let (from, end) = (self.cursor.min(to), self.cursor.max(to));
        let cut = &self.text[from..end];
        self.step = match was {
            _ if !cut.is_empty() => Step::Kill,
            Step::Window(_) => Step::Other,
            _ => was,
        };
        if cut.is_empty() {
            return;
        }
        if was != Step::Kill {
            self.killed.clear();
        }
        let at = if to < self.cursor { 0 } else { self.killed.len() };
        self.killed.insert_str(at, cut);
        self.cut_to(to);
    }

    fn undo(&mut self) {
        self.step = Step::Undo;
        if let Some((text, cursor)) = self.past.pop() {
            (self.text, self.cursor) = (text, cursor);
        }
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

    /// The blank line before the paragraph, or the start of the text.
    fn paragraph_left(&self) -> usize {
        let mut end = self.line_end();
        let mut inside = false;
        for line in self.text[..end].rsplit('\n') {
            let start = end - line.len();
            let blank = line.trim().is_empty();
            if inside && blank {
                return start;
            }
            inside |= !blank;
            end = start.saturating_sub(1);
        }
        0
    }

    /// The blank line after the paragraph, or the end of the text.
    fn paragraph_right(&self) -> usize {
        let mut start = self.line_start();
        let mut inside = false;
        for line in self.text[start..].split('\n') {
            let blank = line.trim().is_empty();
            if inside && blank {
                return start;
            }
            inside |= !blank;
            start += line.len() + 1;
        }
        self.text.len()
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
            if columns(&line[..end]) > column || (wrapped && end == line.len())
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
        let text = text.replacen('|', "", 1);
        let mut input = Input { text, cursor, ..Input::default() };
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
            ("a|\nd", Char('k'), CTRL, "a|d"),
            ("a|", Char('k'), CTRL, "a|"),
            ("|ab\nc", End, NONE, "ab|\nc"),
            ("one tw|o", Left, ALT, "one |two"),
            ("one| two x", Right, CTRL, "one two| x"),
            ("да|", Char('ф'), CTRL, "|да"),
            ("раз два|", Char('и'), ALT, "раз |два"),
            ("|раз два", Char('в'), ALT, "| два"),
            ("да|", Char('ф'), NONE, "даф|"),
            ("a\nb|c", Char('<'), ALT, "|a\nbc"),
            ("a|b\nc", Char('>'), ALT, "ab\nc|"),
            ("a\nb|c", Char('Б'), ALT, "|a\nbc"),
            ("a|b\nc", Char('Ю'), ALT, "ab\nc|"),
            ("a\n\nb\nc|", Char('{'), ALT, "a\n|\nb\nc"),
            ("a\n \n\n|b", Char('{'), ALT, "a\n \n|\nb"),
            ("a\n\n |b", Char('{'), ALT, "a\n|\n b"),
            ("a\n \n|\nb", Char('{'), ALT, "|a\n \n\nb"),
            ("a\nb|c", Char('{'), ALT, "|a\nbc"),
            ("a\n  \nb|", Char('Х'), ALT, "a\n|  \nb"),
            ("|", Char('{'), ALT, "|"),
            ("a|\nb\n\nc", Char('}'), ALT, "a\nb\n|\nc"),
            ("a\n|\nb", Char('}'), ALT, "a\n\nb|"),
            ("a|\n  \nb", Char('Ъ'), ALT, "a\n|  \nb"),
            ("a\n|", Char('}'), ALT, "a\n|"),
            ("one two|", Char('B'), ALT, "one |two"),
            ("раз два|", Char('И'), ALT, "раз |два"),
            ("да|", Char('Ф'), CTRL, "|да"),
        ] {
            assert_eq!(after(text, &[(code, mods)]), want, "{text} {code:?}");
        }
    }

    fn ctrl(keys: &str) -> Vec<(KeyCode, KeyModifiers)> {
        keys.chars().map(|c| (KeyCode::Char(c), CTRL)).collect()
    }

    #[test]
    fn what_is_killed_can_be_yanked() {
        for (text, keys, want) in [
            ("one two|", "wy", "one two|"),
            ("one two|", "way", "two|one "),
            // Kills in a row are one, in the order of the text.
            ("one two three|", "wwy", "one two three|"),
            ("a|b\nc", "kkky", "ab\nc|"),
            ("a|b\nc", "kyy", "abb|\nc"),
            // One after another key starts anew.
            ("one two|", "wbwy", "one| "),
            ("ab|", "hy", "a|"),
            ("one| two", "cy", "one two|"),
        ] {
            assert_eq!(after(text, &ctrl(keys)), want, "{text} {keys}");
        }
    }

    #[test]
    fn undo_takes_back_a_word_or_an_edit() {
        let typed = |text: &str| -> Vec<_> {
            text.chars().map(|c| (KeyCode::Char(c), NONE)).collect()
        };
        for (first, keys, want) in [
            ("one two", "_", "one |"),
            ("one two", "__", "|"),
            ("one two", "___", "|"),
            ("one two", "7", "one |"),
            ("one two", "w_", "one two|"),
            ("one two", "c_", "one two|"),
            ("one two", "wy__", "one two|"),
            ("one two", "a_", "one |"),
        ] {
            let keys = [typed(first), ctrl(keys)].concat();
            assert_eq!(after("|", &keys), want, "{keys:?}");
        }
        let mut input = Input::default();
        input.on(&Event::Paste("a b\nc".into()), 80);
        input.on(&Event::Key(KeyEvent::new(KeyCode::Char('_'), CTRL)), 80);
        assert_eq!(input.text(), "");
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
    fn a_text_held_keeps_its_tabs() {
        let mut input = Input::holding("a\n\tb");
        assert_eq!(input.cursor(), 4);
        for c in ['u', 'y'] {
            let key = KeyEvent::new(KeyCode::Char(c), CTRL);
            input.on(&Event::Key(key), 80);
        }
        assert_eq!(input.text(), "a\n\tb");
        // Drawn four wide: up from past the tab is past the `a`.
        let up = &[(KeyCode::Up, NONE)];
        assert_eq!(after("abcdef\n\t|b", up), "abcd|ef\n\tb");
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
        // As tmux, Ghostty and any terminal send it, on either layout.
        for (c, mods) in [
            ('s', CTRL | SHIFT),
            ('S', CTRL),
            ('Ы', CTRL),
            ('s', ALT),
            ('ы', ALT),
        ] {
            assert_eq!(on(KeyCode::Char(c), mods), Some(Asked::Stash));
        }
        assert_eq!(on(KeyCode::Char('['), CTRL), Some(Asked::Cancel));
        assert_eq!(on(KeyCode::Char('m'), CTRL), Some(Asked::Enter));
        assert_eq!(on(KeyCode::Char('l'), CTRL), Some(Asked::Clear));
        for (c, latin) in [('x', 'x'), ('X', 'x'), ('ч', 'x'), ('ф', 'a')] {
            assert_eq!(on(KeyCode::Char(c), ALT), Some(Asked::Alt(latin)));
        }
        assert_eq!(on(KeyCode::Char('x'), CTRL | ALT), None);
        assert_eq!((input.text(), input.cursor()), ("", 0));
    }

    #[test]
    fn alt_r_goes_around_the_rows_in_view() {
        let mut input = Input::default();
        let mut on = |c, mods| {
            input.on(&Event::Key(KeyEvent::new(KeyCode::Char(c), mods)), 80)
        };
        let [middle, top, bottom] = [Spot::Middle, Spot::Top, Spot::Bottom]
            .map(|spot| Some(Asked::Window(spot)));
        assert_eq!(on('r', ALT), middle);
        assert_eq!(on('к', ALT), top);
        assert_eq!(on('r', ALT), bottom);
        assert_eq!(on('r', ALT), middle);
        // Another key in between starts over.
        for (c, mods) in [('b', CTRL), ('u', CTRL), ('k', CTRL), ('d', ALT)] {
            assert_eq!(on(c, mods), None);
            assert_eq!(on('r', ALT), middle, "{c}");
        }
    }

    #[test]
    fn a_row_is_gone_to_as_it_is_on_screen() {
        let mut input = Input::holding("one two three\nx");
        for (row, want) in [(1, 8), (0, 0), (2, 14), (3, 14)] {
            input.go_to_row(row, 8);
            assert_eq!(input.cursor(), want, "{row}");
        }
    }

    /// `^x` is Ctrl-x, `<` Backspace, `$` Enter and `!` Esc.
    fn keys(typed: &str) -> Vec<(KeyCode, KeyModifiers)> {
        let mut typed = typed.chars();
        let mut keys = Vec::new();
        while let Some(c) = typed.next() {
            keys.push(match c {
                '^' => (KeyCode::Char(typed.next().unwrap()), CTRL),
                '<' => (KeyCode::Backspace, NONE),
                '$' => (KeyCode::Enter, NONE),
                '!' => (KeyCode::Esc, NONE),
                c => (KeyCode::Char(c), NONE),
            });
        }
        keys
    }

    #[test]
    fn a_search_moves_as_it_is_typed() {
        for (text, typed, want) in [
            ("ab ac ad|", "^ra", "ab ac |ad"),
            ("ab ac ad|", "^rac", "ab |ac ad"),
            ("ab ac ad|", "^ra^r", "ab |ac ad"),
            ("|ab ac ad", "^sa", "a|b ac ad"),
            ("|ab ac ad", "^sac", "ab ac| ad"),
            ("|ab ac ad", "^sa^s", "ab a|c ad"),
            // Around the ends, at once.
            ("ab ac ad|", "^ra^r^r^r", "ab ac |ad"),
            ("ab ac ad|", "^sa", "a|b ac ad"),
            ("|ab ac", "^ra", "ab |ac"),
            // The other way.
            ("ab ac ad|", "^ra^r^s", "ab ac a|d"),
            ("|ab ac ad", "^sa^s^r", "|ab ac ad"),
            ("aaa|", "^raa^r", "|aaa"),
            // Backspace takes back a key, not only a letter.
            ("ab ac ad|", "^rac<", "ab ac |ad"),
            ("ab ac ad|", "^ra^r<", "ab ac |ad"),
            ("ab ac|", "^ra<<<", "ab ac|"),
            ("ab ac|", "^ra^h", "ab ac|"),
            // No match: the last one stays.
            ("ab ac ad|", "^racx", "ab |ac ad"),
            ("ab ac ad|", "^racx^r", "ab |ac ad"),
            ("ab|", "^r^r^s", "ab|"),
            ("|", "^ra", "|"),
            // Enter stays, Esc, Ctrl-c and Ctrl-g go back.
            ("ab ac|", "^rab$x", "x|ab ac"),
            ("ab ac|", "^rab!x", "ab acx|"),
            ("ab ac|", "^rab^cx", "ab acx|"),
            ("ab ac|", "^rabx^gx", "ab acx|"),
            // Any other key closes it and acts.
            ("ab ac|", "^rac^k", "ab |"),
            ("ab ac|", "^rab^fx", "ax|b ac"),
            // The last search again.
            ("ab ac ad|", "^ra$^r^r", "ab |ac ad"),
            ("ab ac ad|", "^rac!^r^r", "ab |ac ad"),
            // A capital counts, a small letter is either.
            ("Ab ab|", "^rab^r", "|Ab ab"),
            ("Ab ab|", "^rAb", "|Ab ab"),
            ("Анна анна|", "^rанна^r", "|Анна анна"),
            ("Анна да|", "^кан^к", "|Анна да"),
            // Not half of a grapheme.
            ("e e\u{301}|", "^re", "|e e\u{301}"),
        ] {
            assert_eq!(after(text, &keys(typed)), want, "{text} {typed}");
        }
    }

    /// The text and what is under it after `typed`, where Tab is `>`, when
    /// Tab was asked to complete it with these names.
    fn completed(text: &str, typed: &str) -> (String, String) {
        let names = ["bank", "lease_paris", "Lease_old", "my lease", "release"];
        let named = |name: &str| Linked { name: name.into(), of: "".into() };
        let names: Rc<[Linked]> = names.map(named).into();
        let cursor = text.find('|').unwrap();
        let text = text.replacen('|', "", 1);
        let mut input = Input { text, cursor, ..Input::default() };
        let mut under = String::new();
        for (code, mods) in keys(typed) {
            let code = match code {
                KeyCode::Char('>') => KeyCode::Tab,
                code => code,
            };
            let event = Event::Key(KeyEvent::new(code, mods));
            under = match input.on(&event, 80) {
                Some(Asked::Complete) => {
                    input.complete(names.clone()).err().unwrap_or_default()
                }
                Some(asked) => format!("{asked:?}"),
                None => String::new(),
            };
        }
        if let Some(menu) = input.menu() {
            under = menu.label();
        }
        let mut text = input.text;
        text.insert(input.cursor, '|');
        (text, under)
    }

    #[test]
    fn tab_completes_the_link_being_typed() {
        for (text, typed, want, under) in [
            // The only name goes in at once.
            ("see @ba| x", ">", "see @bank| x", ""),
            ("[[REL|", ">", "[[release]]|", ""),
            ("@my|", ">", "[[my lease]]|", ""),
            // Of more, those that start with it come first.
            ("@lea|", ">", "@lea|", "1/4"),
            ("@lea|", ">$", "@lease_paris|", ""),
            ("@lea|", ">>$", "@Lease_old|", ""),
            ("@lea|", ">^n^j^p^y", "@Lease_old|", ""),
            ("@lea|", ">^i$", "@Lease_old|", ""),
            ("@lea|", ">^k$", "@release|", ""),
            ("@lea|", ">>>>>$", "@lease_paris|", ""),
            ("[[lea|]]", ">$", "[[lease_paris|]]", ""),
            // It narrows as the name is typed, and closes past it.
            ("@lea|", ">>se_", "@lease_|", "1/2"),
            ("@lea|", ">se_p$", "@lease_paris|", ""),
            ("@lea|", ">se_<<", "@leas|", "1/4"),
            ("@lea|", "> ", "@lea |", ""),
            ("@lea|", ">zz", "@leazz|", ""),
            ("a @lea|", ">^a", "|a @lea", ""),
            // Esc and its like close it, and no more.
            ("@lea|", ">!", "@lea|", ""),
            ("@lea|", ">^e", "@lea|", ""),
            ("@lea|", ">^c", "@lea|", ""),
            ("@lea|", ">!!", "@lea|", "Cancel"),
            ("@lea|", ">^r", "@lea|", ""),
            // Undone as one.
            ("@lea|", ">$^_", "@lea|", ""),
            ("@ba|", ">^_", "@ba|", ""),
            // No name, or no link.
            ("@zz|", ">", "@zz|", "nothing to link named zz"),
            ("@bank|", ">", "@bank|", "nothing else to link named bank"),
            ("bank|", ">", "bank|", "Tab"),
            // A jump is gone back from to the same place in the text.
            ("one @ba two|", "^s@ba$>^i", "one @bank two|", ""),
            ("one @lea two|", "^s@lea$>$^i", "one @lease_paris two|", ""),
            ("@bank |", ">", "@bank |", "Tab"),
            ("|", ">", "|", "Tab"),
        ] {
            let want = (want.to_string(), under.to_string());
            assert_eq!(completed(text, typed), want, "{text} {typed}");
        }
    }

    #[test]
    fn a_key_held_asks_for_one_tab() {
        let mut input = Input::default();
        let mut key = KeyEvent::new(KeyCode::Tab, NONE);
        assert_eq!(input.on(&Event::Key(key), 80), Some(Asked::Tab));
        key.kind = KeyEventKind::Repeat;
        assert_eq!(input.on(&Event::Key(key), 80), None);
    }

    /// The text after Alt-j among its `rows`, and then what is `typed`.
    fn jumped(text: &str, rows: Range<usize>, typed: &str) -> String {
        let cursor = text.find('|').unwrap();
        let text = text.replacen('|', "", 1);
        let mut input = Input { text, cursor, ..Input::default() };
        let open = Event::Key(KeyEvent::new(KeyCode::Char('о'), ALT));
        assert_eq!(input.on(&open, 80), Some(Asked::Jump));
        input.jump_in(rows, 80);
        for (code, mods) in keys(typed) {
            input.on(&Event::Key(KeyEvent::new(code, mods)), 80);
        }
        let mut text = input.text;
        text.insert(input.cursor, '|');
        text
    }

    #[test]
    fn a_jump_goes_to_the_label_typed() {
        for (text, typed, want) in [
            // `a` may be typed next, so the labels are `s`, then `d`.
            ("|a lease he leaves", "les", "a |lease he leaves"),
            ("|a lease he leaves", "led", "a lease he |leaves"),
            ("|a lease he leaves", "leav$", "a lease he |leaves"),
            ("|a lease he leaves", "le$", "a |lease he leaves"),
            ("a |lease he leaves", "le$", "a lease he |leaves"),
            ("a |lease he leaves", "led", "a |lease he leaves"),
            ("a lease he leaves|", "les", "a lease he |leaves"),
            // By the key, on either layout.
            ("|a lease he leaves", "leы", "a |lease he leaves"),
            ("|да дом", "доa", "да |дом"),
            // Keys that leave it where it was; the next is for the text.
            ("|a lease", "le!x", "x|a lease"),
            ("|a lease", "le^cx", "x|a lease"),
            ("|a lease", "$x", "x|a lease"),
            ("|a lease", "zz$x", "x|a lease"),
            ("a lease|", "le^ax", "x|a lease"),
            // Backspace takes back a letter.
            ("|a lease", "lx<$", "a |lease"),
            ("|a lease", "l<<e$", "a l|ease"),
            ("|", "a", "a|"),
        ] {
            assert_eq!(jumped(text, 0..1, typed), want, "{text} {typed}");
        }
    }

    #[test]
    fn a_jump_stays_among_the_rows_in_view() {
        assert_eq!(jumped("|\nab\nab", 0..2, "ab$"), "\n|ab\nab");
        assert_eq!(jumped("|\nab\nab", 2..3, "ab$"), "\nab\n|ab");
    }

    #[test]
    fn a_jump_says_how_it_goes() {
        let mut input = Input::holding("lease leaves");
        input.jump_in(0..1, 80);
        let mut says = |typed: &str| {
            for (code, mods) in keys(typed) {
                input.on(&Event::Key(KeyEvent::new(code, mods)), 80);
            }
            input.jump().map(|j| (j.label(), j.labels()))
        };
        let label = |text: &str, labels| Some((text.to_string(), labels));
        assert_eq!(says(""), label("jump: ", vec![]));
        assert_eq!(says("le"), label("jump: le", vec![(8, 's'), (2, 'd')]));
        assert_eq!(says("z"), label("jump, no match: lez", vec![]));
        assert_eq!(says("!"), None);
        assert_eq!(input.text(), "lease leaves");
    }

    #[test]
    fn ctrl_i_and_ctrl_o_retrace_the_jumps() {
        // `<`, `>`, `{` and `}` are with Alt here.
        let after = |text: &str, typed: &str| {
            let alt = |(code, mods)| match code {
                KeyCode::Char('<' | '>' | '{' | '}') => (code, ALT),
                KeyCode::Backspace => (KeyCode::Char('<'), ALT),
                _ => (code, mods),
            };
            let keys: Vec<_> = keys(typed).into_iter().map(alt).collect();
            after(text, &keys)
        };
        for (text, typed, want) in [
            ("ab c|d", "<^i", "ab c|d"),
            ("ab c|d", "<^i^o", "|ab cd"),
            ("ab c|d", "<>^i", "|ab cd"),
            ("ab c|d", "<>^i^i", "ab c|d"),
            ("ab c|d", "<>^i^i^i", "ab c|d"),
            ("ab c|d", "<>^i^i^o^o^o", "ab cd|"),
            ("a\n\nb|", "{{^i^i", "a\n\nb|"),
            ("ab c|d", "<^ш^щ", "|ab cd"),
            // Nowhere to go, or no jump: moves by a step are not.
            ("ab c|d", "^i^o", "ab c|d"),
            ("ab c|d", "^a^i", "|ab cd"),
            ("|ab", "<^i", "|ab"),
            // A new jump drops what was ahead.
            ("ab c|d", "<^i>^o", "ab cd|"),
            // From where the cursor was moved to since.
            ("ab c|d", "<^f^i^o", "a|b cd"),
            // A search is one jump, and none when left.
            ("ab ac ad|", "^rab$^i", "ab ac ad|"),
            ("ab ac ad|", "^ra^r^i", "ab ac ad|"),
            ("ab ac| ad", "<^rad!^i", "ab ac| ad"),
            // The text changed since: the same place in it.
            ("ab c|d", "<да ^i", "да ab c|d"),
            ("ab c|d", "<^d^i", "b c|d"),
            ("ab c|d", "<^k^i", "|"),
        ] {
            assert_eq!(after(text, typed), want, "{text} {typed}");
        }
    }

    #[test]
    fn a_jump_to_a_label_or_a_row_is_gone_back_from() {
        assert_eq!(jumped("a lease|", 0..1, "le$^i"), "a lease|");
        assert_eq!(jumped("a lease|", 0..1, "les^i^o"), "a |lease");
        let mut input = Input::holding("one\ntwo");
        input.go_to_row(0, 80);
        input.on(&Event::Key(KeyEvent::new(KeyCode::Char('i'), CTRL)), 80);
        assert_eq!(input.cursor(), 7);
    }

    #[test]
    fn a_place_moves_with_the_text_around_it() {
        for (at, old, new, want) in [
            (3, "ab cd", "x ab cd", 5),
            (1, "ab cd", "ab cd x", 1),
            (3, "ab cd", "ad", 1),
            (4, "ab cd", "ad", 1),
            (2, "ab cd", "", 0),
            (2, "é", "è", 2),
            (2, "дa", "x", 0),
        ] {
            assert_eq!(moved(at, old, new), want, "{at} {old} {new}");
        }
    }

    #[test]
    fn a_search_says_how_it_goes() {
        let mut input = Input::holding("one two");
        let mut says = |typed: &str| {
            for (code, mods) in keys(typed) {
                input.on(&Event::Key(KeyEvent::new(code, mods)), 80);
            }
            input.search().map(|s| (s.label(), s.found()))
        };
        let label = |text: &str, found| Some((text.to_string(), found));
        assert_eq!(says("^r"), label("search up: ", None));
        assert_eq!(says("o"), label("search up: o", Some(6..7)));
        assert_eq!(says("^s"), label("search down: o", Some(0..1)));
        let missed = "search down, no match: ox";
        assert_eq!(says("x"), label(missed, Some(0..1)));
        assert_eq!(says("$"), None);
    }

    #[test]
    fn shift_held_after_a_capital_keeps_the_search() {
        let typed = [
            (KeyCode::Char('r'), CTRL),
            (KeyCode::Char('A'), SHIFT),
            (KeyCode::Backspace, SHIFT),
            (KeyCode::Char('b'), NONE),
        ];
        assert_eq!(after("ab Ac|", &typed), "a|b Ac");
    }

    #[test]
    fn a_paste_in_a_search_is_searched_for() {
        let mut input = Input::holding("one two");
        input.on(&Event::Key(KeyEvent::new(KeyCode::Char('r'), CTRL)), 80);
        input.on(&Event::Paste("one".into()), 80);
        assert_eq!((input.text(), input.cursor()), ("one two", 0));
    }

    #[test]
    fn undo_stops_at_a_replaced_text() {
        let mut input = Input::default();
        input.on(&Event::Paste("one two".into()), 80);
        let on = |input: &mut Input, c| {
            input.on(&Event::Key(KeyEvent::new(KeyCode::Char(c), CTRL)), 80)
        };
        on(&mut input, 'w');
        input.replace("да\n");
        assert_eq!((input.text(), input.cursor()), ("да\n", 5));
        on(&mut input, '_');
        assert_eq!(input.text(), "да\n");
        on(&mut input, 'y');
        assert_eq!(input.text(), "да\ntwo");
    }
}
