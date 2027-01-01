//! The names a link being typed may be completed with.

use std::rc::Rc;

use plc_plugin::complete::Opened;
use plc_plugin::{fold_name, Linked};

pub struct Menu {
    names: Rc<[Linked]>,
    /// The same names, as they are compared.
    folded: Vec<String>,
    open: Opened,
    /// Which names match, the best first; never empty.
    found: Vec<usize>,
    at: usize,
}

impl Menu {
    /// Those of `names` for the link `open` that ends at the byte `cursor`
    /// of `text`, if there are any.
    pub fn new(
        names: Rc<[Linked]>,
        open: Opened,
        text: &str,
        cursor: usize,
    ) -> Option<Menu> {
        let folded = names.iter().map(|l| fold_name(&l.name)).collect();
        let menu = Menu { names, folded, open, found: vec![], at: 0 };
        menu.narrowed(open, text, cursor)
    }

    /// The menu once `text` has changed, if it is for the same link and some
    /// name still matches.
    pub fn after(self, text: &str, cursor: usize) -> Option<Menu> {
        let open = Opened::at(text, cursor)?;
        let same = open.start == self.open.start;
        same.then(|| self.narrowed(open, text, cursor))?
    }

    fn narrowed(
        mut self,
        open: Opened,
        text: &str,
        cursor: usize,
    ) -> Option<Menu> {
        let typed = fold_name(typed(&open, text, cursor));
        let (mut first, mut rest) = (Vec::new(), Vec::new());
        for (i, name) in self.folded.iter().enumerate() {
            if name.starts_with(&typed) {
                first.push(i);
            } else if name.contains(&typed) {
                rest.push(i);
            }
        }
        first.append(&mut rest);
        (self.open, self.found, self.at) = (open, first, 0);
        (!self.found.is_empty()).then_some(self)
    }

    /// Go `by` names down, around the ends.
    pub fn step(&mut self, by: isize) {
        let to = self.at as isize + by;
        self.at = to.rem_euclid(self.found.len() as isize) as usize;
    }

    /// The byte from which the name gone to replaces the text, and what does.
    pub fn taken(&self) -> (usize, String) {
        let name = &self.names[self.found[self.at]].name;
        (self.open.start, self.open.written(name))
    }

    pub fn len(&self) -> usize {
        self.found.len()
    }

    pub fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    /// Which name of how many, for people: `2/14`.
    pub fn label(&self) -> String {
        format!("{}/{}", self.at + 1, self.found.len())
    }

    /// The `room` names around the one gone to, each with whether it is that
    /// one.
    pub(crate) fn rows(
        &self,
        room: usize,
    ) -> impl Iterator<Item = (bool, &Linked)> {
        let page = self.at - self.at.checked_rem(room).unwrap_or_default();
        let from = page.min(self.found.len().saturating_sub(room));
        let rows = self.found.iter().enumerate().skip(from).take(room);
        rows.map(|(i, &name)| (i == self.at, &self.names[name]))
    }
}

/// What is typed of the name of the link `open`, up to the byte `cursor`.
pub fn typed<'a>(open: &Opened, text: &'a str, cursor: usize) -> &'a str {
    &text[open.start + open.sigil().map_or(0, char::len_utf8)..cursor]
}
