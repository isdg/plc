//! Completing a link: where the one being typed starts, and how a name is
//! written there.

use crate::at;

/// A link being typed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opened {
    /// The byte from which a name replaces what is typed.
    pub start: usize,
    form: Form,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Form {
    /// After `[[`, with its `]]` there already or not.
    Bracketed { closed: bool },
    /// In place of its sigil and what is typed after it.
    Bare(char),
}

impl Opened {
    /// The link being typed up to the byte `at` of `text`, if there is one.
    pub fn at(text: &str, at: usize) -> Option<Opened> {
        let from = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let before = &text[from..at];
        let (start, form) = match open_link(before) {
            Some(start) => {
                let closed = text[at..].starts_with("]]");
                (start, Form::Bracketed { closed })
            }
            None => {
                let line = text[from..].lines().next().unwrap_or_default();
                let in_entry = in_bare_entry(&text[..from], line);
                let (start, sigil) = open_bare(before, in_entry)?;
                (start, Form::Bare(sigil))
            }
        };
        Some(Opened { start: from + start, form })
    }

    /// The character it starts with, when that is replaced too.
    pub fn sigil(&self) -> Option<char> {
        match self.form {
            Form::Bracketed { .. } => None,
            Form::Bare(sigil) => Some(sigil),
        }
    }

    /// What goes from `start` on to link to `name`.
    pub fn written(&self, name: &str) -> String {
        match self.form {
            Form::Bracketed { closed: true } => name.to_string(),
            Form::Bracketed { closed: false } => format!("{name}]]"),
            Form::Bare('@') => at::link(name),
            Form::Bare(c) if at::fits_ledger(name) => format!("{c}{name}"),
            Form::Bare(c) => format!("{c}[[{name}]]"),
        }
    }
}

/// The open `[[` at the end of `before`: the byte where the typed name
/// starts. `None` once the link is closed or has reached its alias/anchor.
fn open_link(before: &str) -> Option<usize> {
    let start = before.rfind("[[")? + 2;
    let typed = &before[start..];
    (!typed.contains([']', '|', '#', '^'])).then_some(start)
}

/// The bare link at the end of `before`: the byte of its sigil, and the
/// sigil. `#` and `~` count only with `in_entry`, on a ledger entry.
fn open_bare(before: &str, in_entry: bool) -> Option<(usize, char)> {
    let (at, sigil) = before.char_indices().rev().find(|&(at, c)| {
        let lead = &before[..at];
        match c {
            '@' => at::opens(lead),
            '#' | '~' => in_entry && lead.ends_with([' ', '\t']),
            _ => false,
        }
    })?;
    let typed = &before[at + 1..];
    let whole = at::name_len(&format!("{typed}x")) == typed.len() + 1;
    (whole && !typed.contains(['#', '^'])).then_some((at, sigil))
}

/// Whether `line`, under the text `above`, is of a ledger entry whose
/// account is bare.
fn in_bare_entry(above: &str, line: &str) -> bool {
    std::iter::once(line)
        .chain(above.lines().rev())
        .take_while(|line| !line.trim().is_empty())
        .find(|line| at::is_entry_head(line))
        .and_then(|head| head.split_whitespace().find(|t| t.starts_with('@')))
        .is_some_and(|account| at::fits_ledger(&account[1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_link_finds_the_typed_name() {
        assert_eq!(open_link("see [[да"), Some(6));
        assert_eq!(open_link("[["), Some(2));
        assert_eq!(open_link("[[a]] b"), None);
        assert_eq!(open_link("[[a|al"), None);
        assert_eq!(open_link("[[a]] [[b"), Some(8));
        assert_eq!(open_link("no link"), None);
    }

    #[test]
    fn open_bare_finds_the_sigil() {
        assert_eq!(open_bare("see @да", false), Some((4, '@')));
        assert_eq!(open_bare("@", false), Some((0, '@')));
        assert_eq!(open_bare("@a/", false), Some((0, '@')));
        assert_eq!(open_bare("@a b", false), None);
        assert_eq!(open_bare("me@ma", false), None);
        assert_eq!(open_bare("@a#to", false), None);
        assert_eq!(open_bare("$ -1 @a #fo", true), Some((8, '#')));
        assert_eq!(open_bare("$ -1 @a #fo", false), None);
    }

    /// `text` with `name` put where its `|` is.
    fn with(text: &str, name: &str) -> Option<String> {
        let (before, after) = text.split_once('|').unwrap();
        let text = format!("{before}{after}");
        let open = Opened::at(&text, before.len())?;
        let written = open.written(name);
        Some(format!("{}{written}{after}", &text[..open.start]))
    }

    #[test]
    fn a_name_takes_the_place_of_what_is_typed() {
        for (text, name, want) in [
            ("a\nsee @le| b", "lease", Some("a\nsee @lease b")),
            ("@le|", "my lease", Some("[[my lease]]")),
            ("да\n[[le|", "my lease", Some("да\n[[my lease]]")),
            ("[[le|]] b", "lease", Some("[[lease]] b")),
            // `#` and `~` are links only on an entry with a bare account.
            ("$ -1 @bank #fo|", "food", Some("$ -1 @bank #food")),
            ("$ -1 @bank\n  ~t|", "trip", Some("$ -1 @bank\n  ~trip")),
            ("$ -1 @bank #|", "eat out", Some("$ -1 @bank #[[eat out]]")),
            ("$ -1 @bank\n\n #fo|", "food", None),
            ("$ -1 [[bank]] #fo|", "food", None),
            ("$ -1 | #fo @bank", "food", None),
            ("a #fo|", "food", None),
            ("@le\n|", "lease", None),
            ("|@le", "lease", None),
        ] {
            assert_eq!(with(text, name).as_deref(), want, "{text}");
        }
    }
}
