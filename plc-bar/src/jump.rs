//! A jump in the text in view, like flash.nvim's: what is typed is looked
//! for, and the label at a match goes to it.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use crate::input::latin_twin;
use crate::search::matches;

/// The home row first, as in flash.nvim.
const LABELS: &str = "asdfghjklqwertyuiopzxcvbnm";

pub struct Jump {
    /// The part of the text in view, in bytes.
    view: Range<usize>,
    /// Where the cursor is meanwhile.
    origin: usize,
    query: String,
    /// The matches, the nearest first, those at the cursor last; there may be
    /// more than labels.
    found: Vec<(Range<usize>, Option<char>)>,
}

impl Jump {
    pub fn new(view: Range<usize>, origin: usize) -> Jump {
        Jump { view, origin, query: String::new(), found: Vec::new() }
    }

    /// How it goes, for people: `jump: le`.
    pub fn label(&self) -> String {
        let missed = self.found.is_empty() && !self.query.is_empty();
        let missed = if missed { ", no match" } else { "" };
        format!("jump{missed}: {}", self.query.replace('\n', " "))
    }

    /// The labels, each with the byte after its match.
    pub fn labels(&self) -> Vec<(usize, char)> {
        let labels = self.found.iter().filter_map(|(m, c)| {
            c.map(|c| (m.end, c))
        });
        labels.collect()
    }

    /// The start of the match that `c` is the label of, on either layout.
    pub fn labelled(&self, c: char) -> Option<usize> {
        let c = Some(latin_twin(c));
        self.found.iter().find(|(_, l)| *l == c).map(|(m, _)| m.start)
    }

    pub fn nearest(&self) -> Option<usize> {
        self.found.first().map(|(m, _)| m.start)
    }

    /// Look in `text` for `more` after what is there.
    pub fn add(&mut self, text: &str, more: &str) {
        self.query += more;
        self.seek(text);
    }

    /// Look for one letter less.
    pub fn back(&mut self, text: &str) {
        let last = self.query.grapheme_indices(true).next_back();
        self.query.truncate(last.map_or(0, |(i, _)| i));
        self.seek(text);
    }

    fn seek(&mut self, text: &str) {
        let mut found = matches(text, &self.query);
        found.retain(|m| self.view.start <= m.start && m.end <= self.view.end);
        found.sort_by_key(|m| {
            (m.start == self.origin, m.start.abs_diff(self.origin))
        });
        // A letter that may be the next one typed is no label.
        let next: Vec<char> = found
            .iter()
            .filter_map(|m| text[m.end..].chars().next())
            .map(latin_twin)
            .collect();
        let labels = LABELS.chars().filter(|c| !next.contains(c));
        let labels = labels.map(Some).chain(std::iter::repeat(None));
        self.found = found.into_iter().zip(labels).collect();
    }
}
