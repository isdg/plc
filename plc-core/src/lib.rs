//! Shared primitives for palace tools: wikilink parsing and
//! target normalization. Used by plc-orphans and the
//! plc LSP for go-to-definition and rename across [[links]].

pub mod activity;
pub mod at;
pub mod calendar;
pub mod cli;
pub mod complete;
pub mod dated;
pub mod edit;
pub mod index;
pub mod kind;
pub mod mention;
pub mod moved;
pub mod note;
pub mod notes;
pub mod plugins;
pub mod rc;
pub mod rename;
pub mod settings;
pub mod shot;
pub mod vault;
pub mod week;
pub mod when;
pub mod wrap;

use std::collections::HashSet;
use std::iter::Peekable;
use std::ops::Range;
use std::vec::IntoIter;

use unicode_normalization::UnicodeNormalization;

/// The key two note names are compared by: Unicode lowercase, then NFC, so
/// `[[Дар]]` meets `дар.md` whether the file system stored it NFC or NFD.
pub fn fold_name(s: &str) -> String {
    s.to_lowercase().nfc().collect()
}

/// `name` as file names hold it: trimmed, each whitespace run in it one `_`.
/// Not `+`, which already joins a note to its `--postfix`.
pub fn unspaced(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join("_")
}

/// ASCII-lowercase a string. Non-ASCII bytes pass through unchanged,
/// matching the byte-level behavior of the original zig implementation.
pub fn ascii_lower(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// Reduce a wikilink inner payload to its bare basename, folded by
/// [`fold_name`].
///
/// Handles every shape we see in palace notes:
///   `target`              -> "target"
///   `target|alias`        -> "target"
///   `path/to/target`      -> "target"
///   `target#heading`      -> "target"
///   `target^block`        -> "target"
pub fn normalize_target(inner: &str) -> String {
    let end = inner
        .find(|c: char| c == '|' || c == '#' || c == '^')
        .unwrap_or(inner.len());
    let mut seg = &inner[..end];
    if let Some(s) = seg.rfind('/') {
        seg = &seg[s + 1..];
    }
    fold_name(seg.trim())
}

/// A `[[...]]` or bare `@name` occurrence (see [`at`]): `range` spans the
/// brackets or the sigil too, in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link<'a> {
    pub range: Range<usize>,
    pub inner: &'a str,
}

/// Iterate the links of `content` in order, `[[...]]` and bare ones.
///
/// The scanner operates on bytes since `[` and `]` are ASCII and cannot
/// appear inside a multi-byte UTF-8 sequence, so byte offsets are
/// always char-boundary safe for slicing the string.
pub fn links(content: &str) -> Links<'_> {
    let bare = at::bare_links(content).into_iter().peekable();
    Links { content, pos: 0, bare }
}

pub struct Links<'a> {
    content: &'a str,
    pos: usize,
    bare: Peekable<IntoIter<Range<usize>>>,
}

impl<'a> Iterator for Links<'a> {
    type Item = Link<'a>;

    fn next(&mut self) -> Option<Link<'a>> {
        let bytes = self.content.as_bytes();
        let mut i = self.pos;
        while self.bare.next_if(|r| r.start < i).is_some() {}
        let until = self.bare.peek().map_or(bytes.len(), |r| r.start);
        while i + 1 < until {
            if bytes[i] != b'[' || bytes[i + 1] != b'[' {
                i += 1;
                continue;
            }
            let start = i + 2;
            let mut j = start;
            while j < bytes.len() && bytes[j] != b']' {
                j += 1;
            }
            if j + 1 < bytes.len() && bytes[j + 1] == b']' {
                self.pos = j + 2;
                return Some(Link {
                    range: i..j + 2,
                    inner: &self.content[start..j],
                });
            }
            i = start;
        }
        let Some(range) = self.bare.next() else {
            self.pos = bytes.len();
            return None;
        };
        self.pos = range.end;
        let inner = &self.content[range.start + 1..range.end];
        Some(Link { range, inner })
    }
}

/// The inner text of the link that is all `line` holds, as a tag's line is.
pub fn lone_link(line: &str) -> Option<&str> {
    let line = line.trim();
    if let Some(name) = line.strip_prefix('@') {
        return at::fits(name).then_some(name);
    }
    let inner = line.strip_prefix("[[")?.strip_suffix("]]")?;
    (!inner.contains("[[")).then_some(inner)
}

/// Where a link's `inner` text holds its target's name.
fn name_range(inner: &str) -> Range<usize> {
    let path = &inner[..inner.find(['|', '#', '^']).unwrap_or(inner.len())];
    let base_at = path.rfind('/').map_or(0, |s| s + 1);
    let base = &path[base_at..];
    let from = base_at + base.len() - base.trim_start().len();
    from..from + base.trim().len()
}

/// `link`, one of `content`'s, as written once its target is named `new`:
/// see [`rename_links`].
pub(crate) fn rewritten(content: &str, link: &Link, new: &str) -> String {
    let (inner, name) = (link.inner, name_range(link.inner));
    let inner = [&inner[..name.start], new, &inner[name.end..]].concat();
    let (before, from) = content.split_at(link.range.start);
    let sigil = &from[..1];
    match sigil {
        "[" => format!("[[{inner}]]"),
        // After a `[`, the brackets would open one too early.
        "@" if before.ends_with('[') && !at::fits(&inner) => {
            format!(" [[{inner}]]")
        }
        "@" => at::link(&inner),
        _ if at::fits_ledger(&inner) => format!("{sigil}{inner}"),
        _ => format!("{sigil}[[{inner}]]"),
    }
}

/// Rename the targets of `content`'s links: `rename` gets each link and its
/// target's name as written (compare it with [`fold_name`]) and may return a new one,
/// which replaces it, keeping any path, `|alias`, `#heading` or `^block`.
/// A bare link whose new name can't stand bare gets brackets.
/// Returns the new content and how many links it renamed.
pub fn rename_links<F>(content: &str, mut rename: F) -> (String, usize)
where
    F: FnMut(&Link, &str) -> Option<String>,
{
    let mut out = String::with_capacity(content.len());
    let (mut at, mut renamed) = (0, 0);
    for link in links(content) {
        let name = &link.inner[name_range(link.inner)];
        let Some(new) = rename(&link, name) else {
            continue;
        };
        out.push_str(&content[at..link.range.start]);
        out.push_str(&rewritten(content, &link, &new));
        at = link.range.end;
        renamed += 1;
    }
    out.push_str(&content[at..]);
    (out, renamed)
}

/// Scan markdown content for outbound links. Each normalized
/// target is inserted into `targets`. Returns true iff any was seen.
pub fn scan_content(
    content: &str,
    targets: &mut HashSet<String>,
) -> bool {
    let mut has_outbound = false;
    for link in links(content) {
        has_outbound = true;
        targets.insert(normalize_target(link.inner));
    }
    has_outbound
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lone_link_is_all_its_line_holds() {
        assert_eq!(lone_link(" [[a b|c]] "), Some("a b|c"));
        for line in ["", "[[a]] [[b]]", "see [[a]]", "[[a]].", "[[a"] {
            assert_eq!(lone_link(line), None, "{line}");
        }
    }

    #[test]
    fn normalize_plain() {
        assert_eq!(normalize_target("Foo"), "foo");
    }

    #[test]
    fn normalize_strips_alias() {
        assert_eq!(normalize_target("Foo|bar"), "foo");
    }

    #[test]
    fn normalize_strips_heading() {
        assert_eq!(normalize_target("Foo#heading"), "foo");
    }

    #[test]
    fn normalize_strips_block() {
        assert_eq!(normalize_target("Foo^block"), "foo");
    }

    #[test]
    fn normalize_takes_basename() {
        assert_eq!(normalize_target("path/to/Foo"), "foo");
    }

    #[test]
    fn normalize_trims_whitespace() {
        assert_eq!(normalize_target("  Foo  "), "foo");
    }

    #[test]
    fn normalize_folds_non_ascii_case() {
        assert_eq!(normalize_target("Дар"), "дар");
        assert_eq!(normalize_target("Братья Карамазовы"), "братья карамазовы");
    }

    #[test]
    fn fold_name_unifies_nfc_and_nfd() {
        let nfd = "И\u{306}ога"; // Й spelled as И + combining breve
        assert_eq!(fold_name(nfd), "йога");
        assert_eq!(fold_name(nfd), fold_name("Йога"));
    }

    #[test]
    fn links_report_byte_ranges() {
        let text = "дар [[Дар|x]] и [[b]]";
        let got: Vec<_> = links(text).collect();
        assert_eq!(got.len(), 2);
        assert_eq!(&text[got[0].range.clone()], "[[Дар|x]]");
        assert_eq!(got[0].inner, "Дар|x");
        assert_eq!(&text[got[1].range.clone()], "[[b]]");
    }

    #[test]
    fn links_skip_unclosed_and_continue() {
        let got: Vec<_> = links("[[a] x [[b]]").map(|l| l.inner).collect();
        assert_eq!(got, ["b"]);
        assert_eq!(links("[[open").count(), 0);
    }

    #[test]
    fn rename_links_keeps_path_alias_and_heading() {
        let text = "[[do]] [[a/Do-W1|w#x]] [[do-2#h]] [[dog]] [[ do-W1 ]]";
        let rename = |_: &Link, name: &str| match fold_name(name).as_str() {
            "do" | "do-w1" => Some(format!("to{name}")),
            _ => None,
        };
        let (out, n) = rename_links(text, rename);
        let want =
            "[[todo]] [[a/toDo-W1|w#x]] [[do-2#h]] [[dog]] [[ todo-W1 ]]";
        assert_eq!((out.as_str(), n), (want, 3));
        assert_eq!(rename_links("[[x]] no", |_, _| None), ("[[x]] no".into(), 0));
    }

    #[test]
    fn scan_finds_outbound() {
        let mut t = HashSet::new();
        let has = scan_content(
            "see [[Bar]] and [[Baz|q]] also [[a/Qux#x]]",
            &mut t,
        );
        assert!(has);
        assert!(t.contains("bar"));
        assert!(t.contains("baz"));
        assert!(t.contains("qux"));
    }

    #[test]
    fn scan_no_outbound() {
        let mut t = HashSet::new();
        let has = scan_content("plain text [single] ]", &mut t);
        assert!(!has);
        assert!(t.is_empty());
    }

    #[test]
    fn scan_unterminated_link_falls_through() {
        // Scanner does not backtrack on an unterminated `[[`. After
        // hitting end-of-buffer without finding `]]`, it advances
        // past the opening brackets and continues — but if a later
        // valid `[[…]]` follows on the SAME line without a preceding
        // unmatched `]`, the unterminated prefix is absorbed into
        // its inner text. This matches the original zig behavior;
        // the test pins it so future refactors don't drift silently.
        let mut t = HashSet::new();
        let has = scan_content("[[broken-tail-no-close", &mut t);
        assert!(!has);
        assert!(t.is_empty());
    }
}
