//! The names of notes as prose says them, with no link: `reading list` for
//! `reading_list.md`.

use std::collections::HashMap;
use std::ops::Range;

use unicode_normalization::char::is_combining_mark;

use crate::{at, fold_name, links, notes};

/// The fewest letters of a name to look for, in one word or in several: a
/// shorter one is said too often to mean the note.
const ONE_WORD: usize = 8;
const WORDS: usize = 6;

/// Names to look for, each by its place in the list given.
pub struct Names {
    words: Vec<Vec<String>>,
    /// The names that start with a word.
    by_first: HashMap<String, Vec<usize>>,
}

impl Names {
    pub fn new<'a>(names: impl IntoIterator<Item = &'a str>) -> Names {
        let split = |name| words(name).map(|(_, word)| word).collect();
        let words: Vec<Vec<String>> = names.into_iter().map(split).collect();
        let mut by_first: HashMap<String, Vec<usize>> = HashMap::new();
        for (n, name) in words.iter().enumerate() {
            if tells(name) {
                by_first.entry(name[0].clone()).or_default().push(n);
            }
        }
        Names { words, by_first }
    }

    /// Where `text` says a name outside links, code, web addresses and
    /// stamp lines: which one, and the bytes that do.
    pub fn find(&self, text: &str) -> Vec<(usize, Range<usize>)> {
        let all: Vec<_> = words(text).collect();
        let starts = |(_, word): &(Range<usize>, String)| {
            self.by_first.contains_key(word)
        };
        if !all.iter().any(starts) {
            return Vec::new();
        }
        let taken = taken(text);
        let mut out = Vec::new();
        for (i, (first, word)) in all.iter().enumerate() {
            for &n in self.by_first.get(word).into_iter().flatten() {
                let name = &self.words[n];
                let Some(said) = all.get(i..i + name.len()) else {
                    continue;
                };
                let same = said.iter().map(|(_, w)| w).eq(name);
                let near = said.windows(2).all(|pair| {
                    joins(&text[pair[0].0.end..pair[1].0.start])
                });
                let range = first.start..said[said.len() - 1].0.end;
                let free = |t: &Range<usize>| {
                    t.end <= range.start || range.end <= t.start
                };
                if same && near && taken.iter().all(free) {
                    out.push((n, range));
                }
            }
        }
        out
    }
}

fn tells(words: &[String]) -> bool {
    let letters = words.iter().flat_map(|word| word.chars());
    let letters = letters.filter(|c| c.is_alphabetic()).count();
    letters >= if words.len() == 1 { ONE_WORD } else { WORDS }
}

/// The words of `text`, runs of letters and digits, folded as names are.
fn words(text: &str) -> impl Iterator<Item = (Range<usize>, String)> + '_ {
    let inside = |c: char| c.is_alphanumeric() || is_combining_mark(c);
    text.split(move |c| !inside(c)).filter(|w| !w.is_empty()).map(|word| {
        let start = word.as_ptr() as usize - text.as_ptr() as usize;
        (start..start + word.len(), fold_name(word))
    })
}

/// Whether `gap` keeps two words in one name: a space, a wrapped line, `_`
/// or `-`, and no blank line.
fn joins(gap: &str) -> bool {
    let joint = |c: char| c.is_whitespace() || c == '_' || c == '-';
    gap.chars().all(joint) && gap.matches('\n').count() < 2
}

fn taken(text: &str) -> Vec<Range<usize>> {
    let mut out = at::code_spans(text);
    out.extend(links(text).map(|link| link.range));
    let span = |part: &str| {
        let start = part.as_ptr() as usize - text.as_ptr() as usize;
        start..start + part.len()
    };
    let urls = text.split_whitespace().filter(|word| word.contains("://"));
    out.extend(urls.map(span));
    let stamps = text.lines().filter(|line| notes::stamp(line).is_some());
    out.extend(stamps.map(span));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said<'a>(names: &[&str], text: &'a str) -> Vec<(usize, &'a str)> {
        let found = Names::new(names.iter().copied()).find(text);
        found.into_iter().map(|(n, range)| (n, &text[range])).collect()
    }

    #[test]
    fn a_name_is_said_in_any_case_and_joint() {
        let text = "My Reading List, reading-list\nreading\nlist's end";
        let want = [(0, "Reading List"), (0, "reading-list")];
        let found = said(&["reading_list"], text);
        assert_eq!(found[..2], want);
        assert_eq!(found[2], (0, "reading\nlist"));
        let nfd = "\u{418}\u{306}ога дома";
        assert_eq!(said(&["йога_дома"], nfd), [(0, nfd)]);
    }

    #[test]
    fn another_word_or_paragraph_is_none() {
        for text in [
            "proofreading list",
            "reading lists",
            "reading. List",
            "reading\n\nlist",
            "reading",
        ] {
            assert_eq!(said(&["reading_list"], text), [], "{text}");
        }
    }

    #[test]
    fn what_is_no_prose_is_left_out() {
        let text = "@reading_list [[x|reading list]] `reading list`\n\
                    https://x.com/reading-list\n\
                    ada+reading-list 2026-07-19 15:22:06 +0200\n";
        assert_eq!(said(&["reading_list"], text), []);
    }

    #[test]
    fn a_short_name_or_a_date_is_not_looked_for() {
        let names = ["idea", "to_do", "2026-07-19", "isg20", "", "interview"];
        let text = "idea to do 2026-07-19 isg20 interview";
        assert_eq!(said(&names, text), [(5, "interview")]);
    }
}
