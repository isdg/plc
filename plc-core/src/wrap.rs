//! Breaking the long lines of a Markdown text, as prettier wraps prose.

use std::ops::Range;

use pulldown_cmark::{Event, Tag, TagEnd};
use unicode_width::UnicodeWidthStr as _;

use crate::{at, links, lone_link, notes};

/// The widest a line of prose gets, prettier's `printWidth` in the vault.
pub const WIDTH: usize = 66;

/// What a tab counts for, drawn too.
pub const TAB: &str = "    ";

/// How wide `text` is drawn.
pub fn columns(text: &str) -> usize {
    let tabs = text.matches('\t').count() * TAB.len();
    tabs + text.split('\t').map(|s| s.width()).sum::<usize>()
}

/// Whether `text` is wider than `room`, told from its start when it is long.
fn is_over(text: &str, room: usize) -> bool {
    let cut = text.char_indices().nth(1024).map_or(text.len(), |(i, _)| i);
    columns(&text[..cut]) > room || columns(text) > room
}

/// Break the lines of prose in `text` over [`WIDTH`] at their spaces, the
/// new ones indented under a list item's text. The lines there are stay,
/// and code, tables, headings, links and ledger entries are kept whole.
pub fn text(text: &str) -> String {
    let mut prose = prose(text).into_iter().peekable();
    let kept: Vec<_> = links(text).map(|link| link.range).collect();
    let code = at::code_spans(text);
    let mut out = String::with_capacity(text.len() + 16);
    let mut in_entry = false;
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let end = start + line.len();
        let mut spaces = Vec::new();
        let mut first = None;
        while let Some(span) = prose.next_if(|s| s.range.start < end) {
            first.get_or_insert(span.range.start.saturating_sub(start));
            if span.breaks {
                spaces.extend(runs(text, span.range, &kept).map(|r| {
                    r.start - start..r.end - start
                }));
            }
        }
        // In code, a `$` is a shell's.
        in_entry |= at::is_entry_head(line) && !at::holds(&code, start);
        in_entry &= !line.trim().is_empty();
        match first {
            Some(first) if !in_entry && is_over(line.trim_end(), WIDTH) => {
                push_broken(&mut out, line, first, &spaces);
            }
            _ => out.push_str(line),
        }
        start = end;
    }
    out
}

/// A part of a line of prose, and whether a line may end in it.
struct Span {
    range: Range<usize>,
    breaks: bool,
}

/// The inline parts of `content` in order, but for those of what stays on
/// one line.
fn prose(content: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut whole = 0;
    for (event, range) in at::markdown(content) {
        let breaks = matches!(event, Event::Text(_)) && whole == 0;
        match event {
            Event::Start(
                Tag::Heading { .. }
                | Tag::Table(_)
                | Tag::CodeBlock(_)
                | Tag::HtmlBlock,
            ) => whole += 1,
            Event::End(
                TagEnd::Heading(_)
                | TagEnd::Table
                | TagEnd::CodeBlock
                | TagEnd::HtmlBlock,
            ) => whole -= 1,
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => {
                out.push(Span { range, breaks: false });
                whole += 1;
            }
            Event::End(TagEnd::Link | TagEnd::Image) => whole -= 1,
            Event::Start(Tag::Emphasis | Tag::Strong)
            | Event::Text(_)
            | Event::Code(_)
            | Event::InlineHtml(_)
                if whole == 0 =>
            {
                out.push(Span { range, breaks });
            }
            _ => {}
        }
    }
    out
}

/// The runs of spaces of `text` in `range`, but for those in `kept`.
fn runs<'a>(
    text: &'a str,
    range: Range<usize>,
    kept: &'a [Range<usize>],
) -> impl Iterator<Item = Range<usize>> + 'a {
    let space = |b: u8| matches!(b, b' ' | b'\t');
    let bytes = text.as_bytes();
    let mut at = range.start;
    std::iter::from_fn(move || {
        let from = (at..range.end).find(|&i| space(bytes[i]))?;
        let to = (from..range.end).find(|&i| !space(bytes[i]));
        at = to.unwrap_or(range.end);
        Some(from..at)
    })
    .filter(|run| {
        let next = kept.partition_point(|k| k.end <= run.start);
        kept.get(next).is_none_or(|k| k.start >= run.end)
    })
}

/// The part of `line` that quotes its text, from `first` on, or makes it a
/// list item or a task, as further lines have it: quoted and indented.
fn lead(line: &str, first: usize) -> String {
    let before = &line[..first];
    let same = |c| if matches!(c, '>' | '\t') { c } else { ' ' };
    let mut rest = before;
    loop {
        let text = rest.trim_start_matches([' ', '\t', '>']);
        let digits = text.trim_start_matches(|c: char| c.is_ascii_digit());
        let marks = if digits.len() < text.len() { ".)" } else { "-+*" };
        let after = digits.strip_prefix(|c| marks.contains(c));
        rest = match after {
            Some(after) if after.starts_with([' ', '\t']) => after,
            _ => {
                let end = before.len() - text.len();
                let is_item = rest.len() < before.len();
                let box_len = if is_item { task(&line[end..]) } else { 0 };
                return line[..end + box_len].chars().map(same).collect();
            }
        };
    }
}

/// The length of the checkbox `item` starts with, and the spaces after it.
fn task(item: &str) -> usize {
    let boxes = ["[ ]", "[x]", "[X]"];
    let after = boxes.iter().find_map(|b| item.strip_prefix(b));
    let text = after.map(|a| a.trim_start_matches([' ', '\t']));
    match (after, text) {
        (Some(after), Some(text)) if text.len() < after.len() => {
            item.len() - text.len()
        }
        _ => 0,
    }
}

/// Add `line`, its text from `first` on, to `out`, broken at some of its
/// `spaces`.
fn push_broken(
    out: &mut String,
    line: &str,
    first: usize,
    mut spaces: &[Range<usize>],
) {
    let lead = lead(line, first);
    let end = line.trim_end().len();
    // Where the line being filled starts, with its lead, and its text.
    let (mut start, mut indent, mut from) = (0, 0, lead.len());
    while is_over(&line[start..end], WIDTH.saturating_sub(indent)) {
        // The last space that fits, or else the first one there is.
        let mut found = None;
        for (i, at) in spaces.iter().enumerate() {
            let fits = indent + columns(&line[start..at.start]) <= WIDTH;
            if at.end >= end || !fits && found.is_some() {
                break;
            }
            // A checkbox has a space too.
            if at.start < from {
                continue;
            }
            if splits(&line[from..at.start], &lead, &line[at.end..]) {
                found = Some(i);
            }
        }
        let Some(i) = found else { break };
        out.push_str(&line[start..spaces[i].start]);
        out.push('\n');
        out.push_str(&lead);
        (start, from) = (spaces[i].end, spaces[i].end);
        indent = columns(&lead);
        spaces = &spaces[i + 1..];
    }
    out.push_str(&line[start..]);
}

/// Whether a line can end after `before` with `after` on the next one, past
/// `lead`, and both still read as the prose they are.
fn splits(before: &str, lead: &str, after: &str) -> bool {
    let word = after.split_whitespace().next().unwrap_or_default();
    let number = word.trim_start_matches(|c: char| c.is_ascii_digit());
    let marks = number.len() < word.len() && matches!(number, "." | ")");
    let rule = |s: &str| s.chars().all(|c| "-=*_+#$:| \t".contains(c));
    // Backticks further on are what keeps it from opening a fence.
    let fence = before.starts_with("```")
        && !before.trim_start_matches('`').contains('`');
    // Alone on its line, a tag opens a block of HTML.
    let tag = before.ends_with('>') && before.rfind('<') == Some(0);
    // And `[a]: b` is the target of a link, which is not shown.
    let target = before.starts_with('[')
        && (before.ends_with("]:") || at::markdown(before).next().is_none());
    let stamp = [after, &format!("{lead}{after}")]
        .iter()
        .any(|line| notes::stamp(line).is_some());
    !(marks
        || fence
        || tag
        || target
        || rule(word)
        || rule(before)
        || word.starts_with(['>', '<', '|'])
        || word.starts_with("```")
        || word.starts_with("~~~")
        || before.ends_with('\\')
        || lone_link(before).is_some()
        || stamp)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line of `n` words of nine letters, ten columns each.
    fn words(n: usize) -> String {
        vec!["wordswords"; n].join(" ")
    }

    #[test]
    fn prose_is_broken_as_prettier_does() {
        for (long, want) in [
            (
                "Call Anna about the lease before Friday, she said the \
                 landlord wants an answer and the new flat is not certain \
                 yet.\n",
                "Call Anna about the lease before Friday, she said the \
                 landlord\nwants an answer and the new flat is not certain \
                 yet.\n",
            ),
            (
                "- [ ] call the landlord about the lease before Friday \
                 and tell him that we want the flat in March, but only if \
                 the kitchen window is repaired and the rent stays",
                "- [ ] call the landlord about the lease before Friday \
                 and tell him\n      that we want the flat in March, but \
                 only if the kitchen\n      window is repaired and the \
                 rent stays",
            ),
            (
                "- book the night train to Vienna, the one that leaves \
                 after nine so that we can still have dinner\n- pay rent",
                "- book the night train to Vienna, the one that leaves \
                 after nine\n  so that we can still have dinner\n- pay rent",
            ),
        ] {
            assert_eq!(text(long), want);
            assert_eq!(text(want), want);
        }
    }

    #[test]
    fn new_lines_are_in_the_same_block() {
        let (seven, five, two) = (words(7), words(5), words(2));
        for (mark, lead) in [
            ("- [ ] ", "      "),
            ("> 1. [x] ", ">        "),
            ("[ ] ", ""),
            ("12. ", "    "),
            ("> ", "> "),
            ("> - ", ">   "),
            ("  * ", "    "),
            ("- one\n  - ", "    "),
            ("- one\n\n  ", "  "),
        ] {
            let want = format!("{mark}{five}\n{lead}{two}\n");
            assert_eq!(text(&format!("{mark}{seven}\n")), want);
        }
    }

    #[test]
    fn what_a_break_would_change_is_kept() {
        let seven = words(7);
        let url = format!("https://example.com/{}", "a".repeat(80));
        for whole in [
            format!("```\n{seven}\n```"),
            format!("    {seven}"),
            format!("# {seven}"),
            format!("{seven}\n==="),
            format!("| {seven} | b |\n| --- | --- |\n| {seven} | c |"),
            format!("[{seven}](x)"),
            format!("[[{seven}]]"),
            format!("`{seven}`"),
            format!("<div>\n{seven}\n</div>"),
            format!("---\nkey: {seven}\n---\n"),
            format!("$ -4.50 EUR @cash {seven}\n{seven}"),
            format!("    $ -4.50 EUR @cash\n{seven}"),
            // Alone on its line, it would be a tag.
            format!("@anna {url}"),
            format!("[^1]: word {url}"),
            url,
            "one\ntwo  \n\n\nthree\t\n".to_string(),
        ] {
            assert_eq!(text(&whole), whole);
        }
    }

    #[test]
    fn a_name_and_a_colon_start_prose() {
        for name in ["[[Anna]]:", "[Anna]:", "- [ ] [[Anna]]:", "[^1]:"] {
            let broken = text(&format!("{name} {}", words(7)));
            assert_eq!(broken.lines().count(), 2, "{broken}");
            assert!(broken.lines().all(|l| columns(l) <= WIDTH), "{broken}");
        }
    }

    #[test]
    fn a_shell_prompt_in_code_opens_no_entry() {
        let code = "```\n$ cargo build\n```\n";
        let want = format!("{code}{}\n{}", words(6), words(1));
        assert_eq!(text(&format!("{code}{}", words(7))), want);
    }

    #[test]
    fn no_new_line_starts_with_a_mark() {
        let head = format!("{} abcdefgh", words(5));
        for mark in [
            "-", "+", "*", "1.", "12)", "#", "##", ">", "---", "===", "$",
            "<div>", "```", "|", "isg 2026-02-03 12:05:06 +0000",
        ] {
            let long = format!("{head} {mark} {}", words(2));
            let broken = text(&long);
            assert!(broken.contains('\n'), "{broken}");
            let starts = |l: &str| l.starts_with(mark);
            assert!(!broken.lines().any(starts), "{broken}");
        }
    }

    #[test]
    fn a_quote_mark_makes_no_stamp_of_a_time() {
        let time = "2026-02-03 12:05:06 +0000";
        let long = format!("> {} abc {time} {}", words(5), words(2));
        let stamped = |l: &str| notes::stamp(l).is_some();
        assert!(!text(&long).lines().any(stamped), "{}", text(&long));
    }

    /// What `content` reads as, its line breaks as spaces.
    fn read(content: &str) -> String {
        let mut out = String::new();
        for (event, _) in at::markdown(content) {
            match event {
                Event::Text(text) => out.push_str(&text),
                Event::SoftBreak => out.push(' '),
                other => out.push_str(&format!("<{other:?}>")),
            }
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_broken_text_reads_the_same() {
        const PARTS: [&str; 34] = [
            "word", "слово", "日本語", "a", "longerword", "-", "+", "*",
            "1.", "2)", "#", ">", "---", "==", "**bold", "text**", "*it*",
            "`some", "code`", "[a", "link](url)", "[[wiki", "link]]",
            "@anna", "<b>", "\\", "|", "```", "$", "~~~", "&amp;", "_x",
            "y_", "https://example.com/some/long/address",
        ];
        const STARTS: [&str; 7] = ["", "- ", "1. ", "> ", "  - ", "\n", "# "];
        let mut seed = 7u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 33) as usize % n
        };
        for _ in 0..20_000 {
            let mut long = String::new();
            for _ in 0..1 + next(3) {
                long.push_str(STARTS[next(STARTS.len())]);
                for _ in 0..1 + next(24) {
                    long.push_str(PARTS[next(PARTS.len())]);
                    long.push(' ');
                }
                long.push('\n');
            }
            let broken = text(&long);
            assert_eq!(read(&broken), read(&long), "{long}\n->\n{broken}");
            assert_eq!(text(&broken), broken, "{long}");
        }
    }
}
