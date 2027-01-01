//! A search in a text, moving as it is typed, like emacs's isearch. It wraps
//! around the ends of the text.

use std::iter;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

pub struct Search {
    /// Where the cursor was before it.
    origin: usize,
    now: Step,
    /// What each key changed, for Backspace.
    past: Vec<Step>,
}

#[derive(Clone)]
struct Step {
    query: String,
    up: bool,
    /// The last match there was, kept when `query` has none.
    found: Option<Range<usize>>,
    missed: bool,
}

impl Search {
    pub fn new(origin: usize, up: bool) -> Search {
        let now =
            Step { query: String::new(), up, found: None, missed: false };
        Search { origin, now, past: Vec::new() }
    }

    pub fn origin(&self) -> usize {
        self.origin
    }

    pub fn query(&self) -> &str {
        &self.now.query
    }

    pub fn found(&self) -> Option<Range<usize>> {
        self.now.found.clone()
    }

    /// Where the cursor goes: the far end of the match.
    pub fn at(&self) -> usize {
        match &self.now.found {
            None => self.origin,
            Some(found) if self.now.up => found.start,
            Some(found) => found.end,
        }
    }

    /// How it goes, for people: `search up: anna`.
    pub fn label(&self) -> String {
        let way = if self.now.up { "up" } else { "down" };
        let missed = if self.now.missed { ", no match" } else { "" };
        let query = self.now.query.replace('\n', " ");
        format!("search {way}{missed}: {query}")
    }

    /// Search `text` for `more` after what is there.
    pub fn add(&mut self, text: &str, more: &str) {
        self.past.push(self.now.clone());
        self.now.query += more;
        self.seek(text, false);
    }

    /// Go to the next match `up` or down, of `last` when nothing is typed.
    pub fn again(&mut self, text: &str, up: bool, last: &str) {
        self.past.push(self.now.clone());
        self.now.up = up;
        if self.now.query.is_empty() {
            self.now.query = last.to_string();
        }
        self.seek(text, true);
    }

    /// Undo the last key.
    pub fn back(&mut self) {
        if let Some(step) = self.past.pop() {
            self.now = step;
        }
    }

    /// Go to the nearest match, but `past` the one there is.
    fn seek(&mut self, text: &str, past: bool) {
        let all = matches(text, &self.now.query);
        let stays = self.now.found.is_some() && !past;
        let from = self.now.found.as_ref().map_or(self.origin, |m| m.start);
        let anew = self.now.found.is_none();
        let near = if self.now.up {
            let mut above = all.iter().rev();
            above.find(|m| m.start < from || (stays && m.start == from))
        } else {
            let mut below = all.iter();
            below.find(|m| {
                m.start > from || ((stays || anew) && m.start == from)
            })
        };
        let wrapped = if self.now.up { all.last() } else { all.first() };
        let found = near.or(wrapped).cloned();
        self.now.missed = found.is_none() && !self.now.query.is_empty();
        self.now.found = found.or(self.now.found.take());
    }
}

/// Where `query` is in `text`, in whole graphemes. Its case counts only when
/// it has a capital letter.
pub(crate) fn matches(text: &str, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    let exact = query.chars().any(char::is_uppercase);
    let starts = text.grapheme_indices(true).map(|(i, _)| i);
    let edges: Vec<usize> = starts.chain([text.len()]).collect();
    let found = |&start: &usize| {
        let end = start + leads(&text[start..], query, exact)?;
        edges.binary_search(&end).ok().map(|_| start..end)
    };
    edges.iter().filter_map(found).collect()
}

/// How much of `text` is the `query` it starts with, if it does.
fn leads(text: &str, query: &str, exact: bool) -> Option<usize> {
    let mut rest = text.chars();
    for wanted in query.chars() {
        let c = rest.next()?;
        let same = c == wanted
            || (!exact && c.to_lowercase().eq(iter::once(wanted)));
        if !same {
            return None;
        }
    }
    Some(text.len() - rest.as_str().len())
}
