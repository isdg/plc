//! The notes of a kind: `-l` lists them, by their paths in the dir `plc
//! config` prints for it, and `--last` prints the path of the last.

use std::cmp::Reverse;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use clap::Args;
use plc_core::kind::Kind;
use plc_core::notes;

use crate::cmd::kind;
use crate::cmd::recent::{classify, Type};
use crate::note::{self, NoteOpts};

#[derive(Args)]
pub struct ListArgs {
    /// List the notes, the last first, for a picker.
    #[arg(short = 'l', long = "list", exclusive = true)]
    list: bool,
    /// Resolve the last note there is, creating none.
    #[arg(long = "last", exclusive = true)]
    last: bool,
}

impl ListArgs {
    /// What a flag here asks for of the `notes` in `dir`, the last first,
    /// if one does. `is_past` tells those that can be the last.
    pub fn answer(
        &self,
        dir: &Path,
        notes: impl FnOnce() -> Result<Vec<PathBuf>, String>,
        is_past: impl Fn(&Path) -> bool,
    ) -> Option<Result<String, String>> {
        if !(self.last || self.list) {
            return None;
        }
        Some(notes().and_then(|found| {
            if self.last {
                let last = found.iter().find(|note| is_past(note));
                let shown = last.map(|note| note.display().to_string());
                return shown.ok_or_else(|| "no note yet".to_string());
            }
            let rows: Vec<_> =
                found.iter().map(|note| path_in(dir, note)).collect();
            Ok(rows.join("\n"))
        }))
    }
}

/// The notes of `kind` in `dir` named by a date `of` reads, the latest
/// first, one with a postfix after the plain one.
pub fn dated(
    root: &Path,
    dir: &Path,
    kind: &'static Kind,
    of: fn(&str) -> bool,
) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = of_kind(root, dir, kind)
        .filter(|path| of(date(path)))
        .collect();
    found.sort_by(|a, b| {
        let (a, b) = ((date(a), notes::stem(a)), (date(b), notes::stem(b)));
        b.0.cmp(a.0).then(a.1.cmp(&b.1))
    });
    found
}

/// The notes of `kind` in `dir`, the last changed first.
pub fn changed(
    root: &Path,
    dir: &Path,
    kind: &'static Kind,
) -> Vec<PathBuf> {
    by_change(of_kind(root, dir, kind))
}

/// Every note in `dir`, the last changed first.
pub fn within(dir: &Path) -> Result<Vec<PathBuf>, String> {
    // The walk leaves out what it can't read, `dir` itself too.
    match fs::read_dir(dir) {
        Ok(_) => Ok(by_change(notes::walk(dir))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// [`within`], by their paths in `dir`.
pub fn names(dir: &Path) -> Result<Vec<String>, String> {
    let found = within(dir)?;
    Ok(found.iter().map(|note| path_in(dir, note)).collect())
}

/// The path of `note` in `dir`.
pub fn path_in(dir: &Path, note: &Path) -> String {
    note.strip_prefix(dir).unwrap_or(note).display().to_string()
}

/// The note `name` in `dir`, by its path there: the one at that path, else
/// one of that file name.
pub fn existing(dir: &Path, name: &str) -> Result<String, String> {
    let opts = NoteOpts::default();
    let found = match note::filed(dir, name, &opts) {
        Some(path) => Some(path),
        None => note::find(Some(dir), dir, name, &opts)?,
    };
    let file = match found {
        Some(path) => path_in(dir, &path),
        None => note::md_name(name)?,
    };
    match dir.join(&file).is_file() {
        true => Ok(file),
        false => Err(format!("no such note: {file}")),
    }
}

/// `names`, one per line, behind a margin that holds a `*` for the `last`.
pub fn marked(names: &[String], last: Option<&str>) -> String {
    let row = |name: &String| match last == Some(name) {
        true => format!("  * {name}"),
        false => format!("    {name}"),
    };
    names.iter().map(row).collect::<Vec<_>>().join("\n")
}

fn by_change(notes: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut found: Vec<_> = notes
        .filter_map(|path| {
            let at = fs::metadata(&path).and_then(|m| m.modified()).ok()?;
            Some((Reverse(at), path))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, path)| path).collect()
}

fn of_kind<'a>(
    root: &'a Path,
    dir: &'a Path,
    kind: &'static Kind,
) -> impl Iterator<Item = PathBuf> + 'a {
    let own = Type::Note(kind);
    let of = move |p: &Path| classify(kind::all(), root, dir, p).0;
    notes::walk(dir).filter(move |p| of(p) == own)
}

/// The date the note at `path` is named by: its name less the postfix.
pub fn date(path: &Path) -> &str {
    let stem = notes::stem(path).unwrap_or_default();
    stem.split('+').next().unwrap_or_default()
}

pub fn is_day(date: &str) -> bool {
    date.len() == 10 && NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok()
}

pub fn is_week(date: &str) -> bool {
    date.len() == 8
        && date.bytes().enumerate().all(|(i, b)| match i {
            4 => b == b'-',
            5 => b == b'W',
            _ => b.is_ascii_digit(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_is_marked() {
        let names = ["isg1.md", "sub/isg0.md"].map(String::from);
        let marked = |last| marked(&names, last);
        assert_eq!(marked(None), "    isg1.md\n    sub/isg0.md");
        let want = "    isg1.md\n  * sub/isg0.md";
        assert_eq!(marked(Some("sub/isg0.md")), want);
        assert_eq!(super::marked(&[], Some("x.md")), "");
    }

    #[test]
    fn a_dated_note_is_named_by_a_day_or_a_week() {
        let named = |path| date(Path::new(path));
        assert_eq!(named("a/2026-12-23+on call.md"), "2026-12-23");
        assert_eq!(named("2026-W52.md"), "2026-W52");
        assert!(is_day("2026-12-23") && is_week("2026-W52"));
        for other in ["2026-12-32", "2026-1-2", "2026-W5", "ideas", ""] {
            assert!(!is_day(other) && !is_week(other), "{other}");
        }
    }
}
