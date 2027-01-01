//! `plc links` — where the vault links to a note or a tag, and what it says
//! there.

use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, NaiveDateTime};
use clap::{Args, ValueEnum};
use plc_core::kind::{self, NOTE};
use plc_core::{activity, links, lone_link, normalize_target, note, notes};

use crate::cmd::recent::{classify, Type};
use crate::config::Palace;

#[derive(Args)]
pub struct LinksArgs {
    /// The note, by its name or a path to it, or a tag.
    #[arg(value_name = "NAME")]
    name: String,
    /// How to show them: a `list`, or `tsv` with each path and line.
    #[arg(
        short = 'f',
        long,
        value_enum,
        value_name = "FORMAT",
        default_value_t = Format::List
    )]
    format: Format,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    List,
    Tsv,
}

/// A passage that holds a link.
struct Entry {
    at: NaiveDateTime,
    /// Whether the time of day is known too.
    timed: bool,
    kind: Type,
    name: String,
    path: PathBuf,
    /// The line of its first link, from 1.
    line: usize,
    /// Its lines, trimmed.
    text: Vec<String>,
}

pub fn run(palace: &Palace, args: LinksArgs) -> Result<String, String> {
    let found = find(palace, &args.name).map_err(|e| format!("links: {e}"))?;
    Ok(match args.format {
        Format::List => list(&found),
        Format::Tsv => tsv(&found),
    })
}

/// The passages that link to `given`, the last written first.
fn find(palace: &Palace, given: &str) -> Result<Vec<Entry>, String> {
    let root = palace.root();
    let given = given.trim();
    let given = given.strip_prefix('@').unwrap_or(given);
    // Links lead to each note of a name, so two are no error here.
    let there = note::named(root, given);
    let note = there.as_ref().ok().and_then(Option::as_deref);
    let name = note.and_then(notes::stem).unwrap_or(given);
    let target = normalize_target(name.strip_suffix(".md").unwrap_or(name));
    let triage = NOTE.dir(|| Ok(root.to_path_buf()))?;
    let mut found: Vec<Entry> = notes::walk(root)
        .flat_map(|path| entries(root, &triage, &target, path))
        .collect();
    if found.is_empty() && matches!(there, Ok(None)) {
        return Err(format!("no note or link is named {given}"));
    }
    found.sort_by(|a, b| {
        (b.at, &a.path, a.line).cmp(&(a.at, &b.path, b.line))
    });
    Ok(found)
}

fn entries(
    root: &Path,
    triage: &Path,
    target: &str,
    path: PathBuf,
) -> Vec<Entry> {
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let to = |inner: &str| normalize_target(inner) == target;
    let found: Vec<_> = links(&text).filter(|l| to(l.inner)).collect();
    if found.is_empty() {
        return Vec::new();
    }
    let lines = lines(&text);
    let (kind, name) = classify(kind::kinds(), root, triage, &path);
    let mut out: Vec<Entry> = Vec::new();
    let mut last = 0..0;
    for link in found {
        let n = lines.partition_point(|l| l.start <= link.range.start) - 1;
        if last.contains(&n) {
            continue;
        }
        last = passage(&text, &lines, n);
        let (at, timed) = time(&text, link.range.start, &path);
        let said = lines[last.clone()].iter().map(|l| text[l.clone()].trim());
        out.push(Entry {
            at,
            timed,
            kind,
            name: name.clone(),
            path: path.clone(),
            line: n + 1,
            text: said.map(str::to_string).collect(),
        });
    }
    out
}

/// When what is at the byte `at` was written: the time of the stamp above it,
/// else the day its file is named by, else when the file changed.
fn time(text: &str, at: usize, path: &Path) -> (NaiveDateTime, bool) {
    if let Some(stamp) = activity::stamp_before(text, at) {
        return (stamp.with_timezone(&Local).naive_local(), true);
    }
    let named = notes::stem(path).and_then(notes::name_date);
    if let Some(day) = named {
        return (day.and_time(Default::default()), false);
    }
    let changed = fs::metadata(path).and_then(|m| m.modified());
    let changed = changed.map(|at| DateTime::<Local>::from(at).naive_local());
    (changed.unwrap_or_default(), true)
}

fn lines(text: &str) -> Vec<Range<usize>> {
    let mut at = 0;
    let lines = text.split_inclusive('\n').map(|line| {
        at += line.len();
        at - line.len()..at
    });
    lines.collect()
}

/// The lines that say what line `n` of `text` is about: its paragraph, or
/// its item in a list. Under a tag alone on its line, the first there is.
fn passage(text: &str, lines: &[Range<usize>], n: usize) -> Range<usize> {
    let line = |n: usize| text[lines[n].clone()].trim();
    let ends = |n: usize| line(n).is_empty() || notes::stamp(line(n)).is_some();
    let is_tag = |n: usize| lone_link(line(n)).is_some();
    let mut above = (0..n).rev().take_while(|&n| !ends(n));
    if is_tag(n) && above.all(is_tag) {
        let mut below = n..lines.len();
        let told = below.find(|&n| !line(n).is_empty() && !is_tag(n));
        return match told.filter(|&n| !ends(n)) {
            Some(told) => n..passage(text, lines, told).end,
            None => n..n + 1,
        };
    }
    let mut start = n;
    while !is_item(line(start)) && start > 0 && !ends(start - 1) {
        start -= 1;
    }
    let mut end = n + 1;
    while end < lines.len() && !ends(end) && !is_item(line(end)) {
        end += 1;
    }
    start..end
}

/// Whether `line` starts an item of a list, or a ledger entry.
fn is_item(line: &str) -> bool {
    let mark = line.split_whitespace().next().unwrap_or_default();
    let number = mark.strip_suffix(['.', ')']).is_some_and(|n| {
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
    });
    number || ["-", "*", "+", "$"].contains(&mark)
}

fn when(entry: &Entry) -> String {
    let format = if entry.timed { "%Y-%m-%d %H:%M" } else { "%Y-%m-%d" };
    entry.at.format(format).to_string()
}

/// A row per entry, its passage under it.
fn list(entries: &[Entry]) -> String {
    let rows = entries.iter().map(|e| {
        let code = e.kind.code();
        let mut rows = format!("{:16}  {code}  {}", when(e), e.name);
        for line in e.text.iter().filter(|line| !line.is_empty()) {
            rows.push_str(&format!("\n    {line}"));
        }
        rows
    });
    rows.collect::<Vec<_>>().join("\n\n")
}

/// The columns of `plc recent -f tsv`, a passage on one line.
fn tsv(entries: &[Entry]) -> String {
    let rows = entries.iter().map(|e| {
        let (code, path) = (e.kind.code(), e.path.display());
        let (name, line) = (&e.name, e.line);
        let words: Vec<&str> =
            e.text.iter().flat_map(|l| l.split_whitespace()).collect();
        let text = words.join(" ");
        format!("{}\t{code}\t{name}\t{path}\t{line}\t{text}", when(e))
    });
    rows.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str, n: usize) -> Range<usize> {
        passage(text, &lines(text), n)
    }

    #[test]
    fn a_passage_is_a_paragraph_or_an_item() {
        let text = "a\nb\n\nc\n- d\n  e\n- f\n\n1. g\nh";
        assert_eq!(said(text, 1), 0..2);
        assert_eq!(said(text, 3), 3..4);
        assert_eq!(said(text, 5), 4..6);
        assert_eq!(said(text, 6), 6..7);
        assert_eq!(said(text, 9), 8..10);
        assert_eq!(said("a\n[[b|c]]", 1), 0..2);
    }

    #[test]
    fn a_tag_stands_for_the_text_under_it() {
        let stamp = "ada 2026-07-19 15:22:06 +0200";
        let text = format!(
            "{stamp}\n\n@a\n@b\n\nc\nd\n\n{stamp}\n@b\n{stamp}\n"
        );
        assert_eq!(said(&text, 2), 2..7);
        assert_eq!(said(&text, 3), 3..7);
        assert_eq!(said(&text, 9), 9..10);
    }
}
