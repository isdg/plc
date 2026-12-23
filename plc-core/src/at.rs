//! The bare form of a link: `@name`, and on a ledger entry whose account is
//! bare, `#category` and `~tag` too.
//!
//! An `@` opens a link at the start of a line or after a space, an opening
//! bracket or quote, `*` or `|`, so `me@mail.com` holds none. The name ends
//! before a space or a bracket, and leaves out the punctuation closing a
//! sentence. What stands in code is no link.

use std::ops::Range;

use crate::{links, Link};

const OPENERS: &str = "([{<\"'“‘«„*|";
const STOPS: &str = "[](){}<>\"`|*,;\\“”«»„";
const CLOSERS: &str = ".:!?'’…/#^";

/// The byte length of the bare name `s` starts with, 0 when there is none.
pub fn name_len(s: &str) -> usize {
    if !s.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
        return 0;
    }
    let end = s
        .find(|c: char| c.is_whitespace() || STOPS.contains(c))
        .unwrap_or(s.len());
    s[..end].trim_end_matches(|c| CLOSERS.contains(c)).len()
}

/// Whether `name` can stand bare, whole.
pub fn fits(name: &str) -> bool {
    !name.is_empty() && name_len(name) == name.len()
}

/// Whether `name` can stand bare in a ledger entry. One with no letter
/// can't: a memo's `#3` or `~20` is not a category or a tag.
pub fn fits_ledger(name: &str) -> bool {
    fits(name) && name.contains(char::is_alphabetic)
}

/// The link to `name`: `@name`, or `[[name]]` when it can't stand bare.
pub fn link(name: &str) -> String {
    if fits(name) {
        format!("@{name}")
    } else {
        format!("[[{name}]]")
    }
}

/// Whether an `@` after `before` opens a link.
pub fn opens(before: &str) -> bool {
    before
        .chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || OPENERS.contains(c))
}

/// The bare links of `content` in order, each range spanning its sigil.
pub(crate) fn bare_links(content: &str) -> Vec<Range<usize>> {
    let code = code_spans(content);
    let mut out = Vec::new();
    let mut in_entry = false;
    let mut start = 0;
    for line in content.split_inclusive('\n') {
        let mut found = ats(line);
        if is_entry_head(line) {
            let sigils = head_sigils(line);
            in_entry = sigils.is_some();
            found.extend(sigils.unwrap_or_default());
        } else if line.trim().is_empty() {
            in_entry = false;
        } else if in_entry {
            found.extend(leg_sigils(line));
        }
        found.sort_by_key(|r| r.start);
        let found = found.iter().map(|r| start + r.start..start + r.end);
        out.extend(found.filter(|r| !holds(&code, r.start)));
        start += line.len();
    }
    out
}

fn ats(line: &str) -> Vec<Range<usize>> {
    line.match_indices('@')
        .filter(|(at, _)| opens(&line[..*at]))
        .map(|(at, _)| at..at + 1 + name_len(&line[at + 1..]))
        .filter(|r| r.len() > 1)
        .collect()
}

/// Whether `line` opens a ledger entry: a `$` standing alone.
pub fn is_entry_head(line: &str) -> bool {
    let rest = line.trim_start().strip_prefix('$');
    rest.is_some_and(|r| r.starts_with(char::is_whitespace))
}

/// The `#` and `~` links between the bare account of an entry's head `line`
/// and its memo. `None` when `line` has no such account.
fn head_sigils(line: &str) -> Option<Vec<Range<usize>>> {
    let mut tokens = tokens(line).skip(1).peekable();
    while let Some((_, token)) = tokens.next_if(|(_, t)| !t.starts_with('@')) {
        if !(is_code(token) || token.starts_with(is_figure)) {
            return None;
        }
    }
    let (_, account) = tokens.next()?;
    if !fits_ledger(&account[1..]) {
        return None;
    }
    let mut out = Vec::new();
    let mut category = true;
    while let Some((at, token)) = tokens.next() {
        let allowed = category || !token.starts_with('#');
        category = false;
        match token.chars().next() {
            Some('#' | '~') if allowed => {
                if fits_ledger(&token[1..]) {
                    out.push(at..at + token.len());
                } else if !token[1..].starts_with("[[") {
                    break;
                }
            }
            Some('>' | '@') => {}
            Some('=') => {
                tokens.next_if(|(_, t)| t.starts_with(is_figure));
                tokens.next_if(|(_, t)| is_code(t));
            }
            _ => break,
        }
    }
    Some(out)
}

/// The links of an entry's further `line`: a split leg's `#category`, alone
/// or before its amount, or the `~tag`s it starts with.
fn leg_sigils(line: &str) -> Vec<Range<usize>> {
    let mut tokens = tokens(line).peekable();
    let named = |sigil: char| {
        move |(_, t): &(usize, &str)| {
            t.strip_prefix(sigil).is_some_and(fits_ledger)
        }
    };
    let range = |(at, t): (usize, &str)| at..at + t.len();
    if let Some(leg) = tokens.next_if(named('#')) {
        let amount = tokens.next();
        let whole = amount.is_none_or(|(_, t)| t.starts_with(is_figure));
        return whole.then(|| range(leg)).into_iter().collect();
    }
    std::iter::from_fn(|| tokens.next_if(named('~')).map(range)).collect()
}

/// Whether `c` starts an id, a date, a state or an amount.
fn is_figure(c: char) -> bool {
    c.is_ascii_digit() || "^*!+-".contains(c)
}

fn is_code(token: &str) -> bool {
    token.bytes().all(|b| b.is_ascii_uppercase())
}

fn tokens(line: &str) -> impl Iterator<Item = (usize, &str)> {
    line.split_whitespace()
        .map(|t| (t.as_ptr() as usize - line.as_ptr() as usize, t))
}

fn holds(spans: &[Range<usize>], at: usize) -> bool {
    let next = spans.partition_point(|s| s.end <= at);
    spans.get(next).is_some_and(|s| s.contains(&at))
}

/// The code of `content`, in order: fenced blocks and inline spans, which
/// may run over the lines of a paragraph.
fn code_spans(content: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut fence: Option<(&str, usize, usize)> = None;
    let mut paragraph = 0;
    let mut start = 0;
    for line in content.split_inclusive('\n') {
        let end = start + line.len();
        let (quotes, body) = unquoted(line);
        // A quote that ends takes its open fence with it.
        if let Some((_, _, from)) = fence.take_if(|f| quotes < f.1) {
            out.push(from..start);
            paragraph = start;
        }
        if let Some((open, depth, from)) = fence {
            let mark = fence_mark(body);
            if quotes == depth && body == mark && mark.starts_with(open) {
                out.push(from..end);
                fence = None;
                paragraph = end;
            }
        } else {
            let mark = fence_mark(unlisted(body));
            if !mark.is_empty() || body.is_empty() {
                inline_code(&content[paragraph..start], paragraph, &mut out);
                paragraph = end;
            }
            if !mark.is_empty() {
                fence = Some((mark, quotes, start));
            }
        }
        start = end;
    }
    match fence {
        Some((_, _, from)) => out.push(from..content.len()),
        None => inline_code(&content[paragraph..], paragraph, &mut out),
    }
    out
}

/// How many `>` quote `line`, and what they quote, trimmed.
fn unquoted(line: &str) -> (usize, &str) {
    let quote = |c: char| c == '>' || c.is_whitespace();
    let body = line.trim_start_matches(quote);
    let lead = &line[..line.len() - body.len()];
    (lead.matches('>').count(), body.trim_end())
}

/// `body` less the list markers it starts with.
fn unlisted(body: &str) -> &str {
    let digits = body.trim_start_matches(|c: char| c.is_ascii_digit());
    let rest = if digits.len() < body.len() {
        digits.strip_prefix(['.', ')'])
    } else {
        body.strip_prefix(['-', '*', '+'])
    };
    match rest.filter(|r| r.starts_with([' ', '\t'])) {
        Some(rest) => unlisted(rest.trim_start()),
        None => body,
    }
}

/// The run of three or more backticks or tildes that makes `body` a fence.
fn fence_mark(body: &str) -> &str {
    for mark in ['`', '~'] {
        let rest = body.trim_start_matches(mark);
        let run = &body[..body.len() - rest.len()];
        if run.len() >= 3 && !(mark == '`' && rest.contains('`')) {
            return run;
        }
    }
    ""
}

fn inline_code(text: &str, start: usize, out: &mut Vec<Range<usize>>) {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for (at, _) in text.match_indices('`') {
        match runs.last_mut() {
            Some(run) if run.end == at => run.end += 1,
            _ => runs.push(at..at + 1),
        }
    }
    let mut runs = runs.as_slice();
    while let [open, rest @ ..] = runs {
        let close = rest.iter().position(|r| r.len() == open.len());
        runs = match close {
            Some(n) => {
                out.push(start + open.start..start + rest[n].end);
                &rest[n + 1..]
            }
            None => rest,
        };
    }
}

/// Tells the links of a text from what only looks like one: code, a shell
/// test, a citation's `[[1]](url)`, an unclosed `[[` that swallowed prose.
pub struct Plain<'a> {
    content: &'a str,
    code: Vec<Range<usize>>,
}

impl<'a> Plain<'a> {
    pub fn new(content: &'a str) -> Plain<'a> {
        Plain { content, code: code_spans(content) }
    }

    /// Whether `link`, one of the text's [`links`], may be rewritten.
    pub fn holds(&self, link: &Link) -> bool {
        let inner = link.inner;
        let spaced = inner.starts_with(char::is_whitespace)
            && inner.ends_with(char::is_whitespace);
        let test = spaced && inner.split_whitespace().nth(1).is_some();
        !test
            && !inner.contains(['\n', '[', '`'])
            && !inner.contains("||")
            && !self.content[link.range.end..].starts_with(['(', '['])
            && !holds(&self.code, link.range.start)
    }
}

/// What [`to_bare`] made of a text.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Bared {
    pub text: String,
    /// How many links it rewrote.
    pub count: usize,
    /// The ones that lost an alias or a heading: old inner text, new name.
    pub lost: Vec<(String, String)>,
    /// The inner text of the ones left in brackets.
    pub kept: Vec<String>,
}

/// Rewrite the `[[link]]`s of `content` as `@name`, dropping an alias, and a
/// heading or block that can't stand bare. A link stays when it would not
/// read back as the same name, is not [`Plain`], or is in front matter, whose
/// values can't start with an `@`. Ledger entries' heads are
/// `plc ledger fmt`'s.
pub fn to_bare(content: &str) -> Bared {
    let plain = Plain::new(content);
    let matter = front_matter(content);
    let mut out = Bared::default();
    let mut at = 0;
    for link in links(content) {
        let Range { start, end } = link.range.clone();
        let line_at = content[..start].rfind('\n').map_or(0, |n| n + 1);
        let bracketed = content[start..].starts_with("[[");
        let sigil = content[..start].ends_with(['@', '#', '~']);
        if !bracketed || sigil || is_entry_head(&content[line_at..]) {
            continue;
        }
        let full = link.inner.split('|').next().unwrap_or_default().trim();
        let name = full.split(['#', '^']).next().unwrap_or_default().trim();
        let after = &content[end..];
        let near = &after[..after.find('\n').unwrap_or(after.len())];
        let reads = |s: &&str| {
            fits(s) && name_len(&format!("{s}{near}")) == s.len()
        };
        let before = &content[..start];
        // A quote inside a word would run on into the new link.
        let quoted = before.strip_suffix('\'').is_none_or(|b| {
            b.is_empty() || b.ends_with(char::is_whitespace)
        });
        let free = plain.holds(&link)
            && quoted
            && start >= matter
            && opens(before);
        let new = [full, name].into_iter().find(reads).filter(|_| free);
        let Some(new) = new else {
            out.kept.push(link.inner.to_string());
            continue;
        };
        if new != link.inner.trim() {
            out.lost.push((link.inner.to_string(), new.to_string()));
        }
        out.text.push_str(&content[at..start]);
        out.text.push_str(&format!("@{new}"));
        out.count += 1;
        at = end;
    }
    out.text.push_str(&content[at..]);
    out
}

/// Where `content`'s front matter, YAML or TOML, ends: 0 when it has none.
fn front_matter(content: &str) -> usize {
    let mut lines = content.split_inclusive('\n');
    let Some(first) = lines.next() else { return 0 };
    let ends: &[&str] = match first.trim_start_matches('\u{feff}').trim_end() {
        "---" => &["---", "..."],
        "+++" => &["+++"],
        _ => return 0,
    };
    let mut end = first.len();
    for line in lines {
        end += line.len();
        if ends.contains(&line.trim_end()) {
            return end;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<&str> {
        links(text).map(|l| &text[l.range]).collect()
    }

    #[test]
    fn an_at_opens_a_link_where_a_word_starts() {
        let text = "@daily see @a/Дар. (@b) **@c** \"@d\", |@e| @f#Top!";
        let want = ["@daily", "@a/Дар", "@b", "@c", "@d", "@e", "@f#Top"];
        assert_eq!(found(text), want);
        let dated = "@2026-07-19T14.03+review: x";
        assert_eq!(found(dated), ["@2026-07-19T14.03+review"]);
        let none = "me@mail.com x.com/@me @ @@a @[x] @. a@b";
        assert_eq!(found(none), [""; 0]);
    }

    #[test]
    fn both_forms_come_in_order() {
        let text = "@a [[b c|d]] @e [[f @g]] @h";
        let inner: Vec<_> = links(text).map(|l| l.inner).collect();
        assert_eq!(inner, ["a", "b c|d", "e", "f @g", "h"]);
    }

    #[test]
    fn code_holds_no_bare_link() {
        let text = "`x @a` @b ``c ` @d`` `@e\n```py\n@f\n```\n@g\n~~~\n@h";
        assert_eq!(found(text), ["@b", "@g"]);
    }

    #[test]
    fn ledger_sigils_link_on_bare_entries_only() {
        let text = "$ ^a1 * -4.50 EUR  @cash #food/out = -3 EUR ~trip #no\n\
                    \x20   #tea  -1.00 EUR\n    #no way\n    ~x ~y no ~z\n\n\
                    #no\n$ 5 @[[cash]] #no\n    #no\n$ npm i @x #no\n";
        let want = [
            "@cash", "#food/out", "~trip", "#tea", "~x", "~y", "[[cash]]",
            "@x",
        ];
        assert_eq!(found(text), want);
    }

    #[test]
    fn to_bare_drops_what_cannot_stand() {
        let text = "[[daily]]\n[[a|b c]] [[p/a#Top]] [[a#Two words]].";
        let got = to_bare(text);
        assert_eq!(got.text, "@daily\n@a @p/a#Top @a.");
        assert_eq!(got.count, 4);
        let lost = [("a|b c", "a"), ("a#Two words", "a")];
        assert_eq!(got.lost, lost.map(|(a, b)| (a.into(), b.into())));
        assert_eq!(to_bare(&got.text).count, 0);
    }

    #[test]
    fn to_bare_leaves_what_is_no_plain_link() {
        for text in [
            "Open [[a|the plan\n\nCall him.\n\nThen see [[b]] now.",
            "[[a#open\n\ntext [[b]]",
            "See [[1]](https://x.com/p.pdf), [[2]][src]",
            "---\nup: [[a]]\n---\n",
            "if [[ foo || bar ]]; then",
            "[[a|`x]]*[[a]]`",
            "> ```\n> [[a]]\n> ```",
            "@d'[[a]]",
        ] {
            assert_eq!(to_bare(text).text, text);
        }
        assert_eq!(to_bare("---\na\n---\n[[b]]").text, "---\na\n---\n@b");
        assert_eq!(to_bare("'[[a]]'").text, "'@a'");
    }

    #[test]
    fn to_bare_keeps_what_would_read_back_otherwise() {
        let text = "[[a]]s ![[b.pdf]] [[#Top]] [[c d/e]] [[f(1)]] [[g]].md \
                    x[[h]] `[[i]]`\n$ -1 EUR @[[j]] #[[k]]  [[l]]\n\
                    \x20   #[[m]]  -1 EUR";
        let got = to_bare(text);
        assert_eq!((got.text.as_str(), got.count), (text, 0));
        assert_eq!(got.kept.len(), 8);
    }
}
