//! Taking a shot: a block in today's daily note, this week's or a named one,
//! and the record of where the last one went.

use std::{fs, io};
use std::path::{Path, PathBuf};

use chrono::{Local, NaiveDate, NaiveTime};

use crate::dated::{self, Target};
use crate::kind::{Kind, Naming, Period, BUILT_IN, NOTE};
use crate::note::{self, NoteOpts, LAST_SHOT};
use crate::notes;
use crate::plugins::is_off;
use crate::rc;
use crate::vault::Palace;

/// The tag of a shot file with no text yet.
const SHOTS: &str = "shots";

/// Whether the notes of `kind` take a shot: not when they are off, nor when
/// plc can't tell which week it is.
pub fn check(kind: &Kind) -> Result<(), String> {
    let name = kind.name;
    if !is_off(name) {
        return match kind.naming {
            Naming::Dated(Period::Week) => rc::week_start().map(drop),
            _ => Ok(()),
        };
    }
    let mut others =
        BUILT_IN.iter().filter(|k| k.name != name && !is_off(k.name));
    let or = others
        .find_map(|k| k.shots?.flag)
        .map(|flag| format!("use {flag}, or "))
        .unwrap_or_default();
    Err(format!("{name} is off: {or}run plc plugin enable {name}"))
}

/// [`note_of`] the day or week, when those notes are on.
fn target(kind: &Kind, opts: &NoteOpts) -> Result<Target, String> {
    check(kind)?;
    note_of(kind, opts)
}

/// The note of `kind` a shot with `opts` goes to, or beside as a file: that
/// of the day it is taken, today unless `opts` say, or of its week.
fn note_of(kind: &Kind, opts: &NoteOpts) -> Result<Target, String> {
    let (day, today) = (opts.time().date_naive(), Local::now().date_naive());
    match kind.naming {
        Naming::Dated(Period::Day) => Ok(dated::daily(day, today)),
        Naming::Dated(Period::Week) => {
            Ok(dated::weekly(day, today, rc::week_start()?))
        }
        _ => Err(format!("{}: its notes are not by date", kind.name)),
    }
}

/// Leave a shot as a block in its `target`, seeded first if need be,
/// record it and return the note's path.
pub fn leave(
    palace: &Palace,
    kind: &Kind,
    text: Option<&str>,
    opts: &NoteOpts,
) -> Result<PathBuf, String> {
    let target = target(kind, opts)?;
    let dir = palace.root().join(&target.subdir);
    let path = dir.join(&target.filename);
    note::leave_block(&path, target.tag, target.marker, text, opts)
        .and_then(|()| record(palace, kind, &path))
        .map_err(|e| e.to_string())?;
    Ok(path)
}

/// The note of `kind` a shot into `name` goes to: the one its command
/// prints for it, found anywhere in the vault, else in the kind's dir and
/// not yet made.
pub fn named(
    palace: &Palace,
    kind: &Kind,
    name: &str,
) -> Result<PathBuf, String> {
    let root = palace.root();
    let dir = kind.dir(|| Ok(root.to_path_buf()))?;
    let found = note::find(Some(root), &dir, name, &NoteOpts::default())?;
    found.map_or_else(|| Ok(dir.join(note::md_name(name)?)), Ok)
}

/// [`leave`] a shot in the note [`named`] `name`. Only one into a
/// [`NOTE`] is recorded: a note of another kind is no shot's.
pub fn leave_named(
    palace: &Palace,
    kind: &Kind,
    name: &str,
    text: Option<&str>,
    opts: &NoteOpts,
) -> Result<PathBuf, String> {
    let path = named(palace, kind, name)?;
    note::leave_named_block(&path, name, kind.tag, text, opts)
        .and_then(|()| match *kind == NOTE {
            true => record(palace, kind, &path),
            false => Ok(()),
        })
        .map_err(|e| e.to_string())?;
    Ok(path)
}

/// Leave a shot as a [`file`] beside its `target` note, and return its
/// path. It is recorded too.
pub fn leave_file(
    palace: &Palace,
    kind: &Kind,
    text: Option<&str>,
    header: bool,
    opts: &NoteOpts,
) -> Result<PathBuf, String> {
    let dir = palace.root().join(target(kind, opts)?.subdir);
    file(&dir, text, header, opts)
        .and_then(|path| record(palace, kind, &path).map(|()| path))
        .map_err(|e| e.to_string())
}

/// Write a shot as a file in `dir`, with no stamp or tag unless
/// `header`. A file is named by the minute, so one may hold a shot already:
/// the text then goes below it.
pub fn file(
    dir: &Path,
    text: Option<&str>,
    header: bool,
    opts: &NoteOpts,
) -> io::Result<PathBuf> {
    let filename = opts.time().format("%Y-%m-%dT%H.%M.md").to_string();
    let (blank, path) = note::would_create(dir, "", &filename, opts);
    if let (false, Some(text)) = (blank, text) {
        if header {
            note::leave_block(&path, SHOTS, None, Some(text), opts)?;
        } else {
            note::append_text(&path, text)?;
        }
        return Ok(path);
    }
    if text.is_none() && header {
        return note::ensure_note(dir, "", &filename, SHOTS, None, None, opts);
    }
    note::seed(dir, "", &filename, opts, |sign| {
        build_body(&opts.stamp_line(sign), opts.tag(), text, header)
    })
}

/// The day, time and postfix in `stem` when it names a shot file,
/// `YYYY-MM-DDTHH.MM[+postfix]`.
pub fn file_name(stem: &str) -> Option<(NaiveDate, NaiveTime, Option<&str>)> {
    let (head, postfix) = match stem.split_once('+') {
        Some((_, "")) => return None,
        Some((head, postfix)) => (head, Some(postfix)),
        None => (stem, None),
    };
    let (date, clock) = head.split_once('T')?;
    let day = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    let time = NaiveTime::parse_from_str(clock, "%H.%M").ok()?;
    let written = format!("{day}T{}", time.format("%H.%M"));
    (written == head).then_some((day, time, postfix))
}

/// Assemble the note body from a stamp, an optional tag and inline text, and
/// whether to keep the header, the stamp and the tag. A blank line follows
/// the stamp; each present piece ends in a newline (none → empty file).
fn build_body(
    stamp: &str,
    tag: Option<&str>,
    inline: Option<&str>,
    header: bool,
) -> String {
    let tag = tag.filter(|_| header).map(crate::at::link);
    let below: Vec<&str> = tag.as_deref().into_iter().chain(inline).collect();
    let below: String = below.iter().map(|l| format!("{l}\n")).collect();
    match (header, below.is_empty()) {
        (true, true) => format!("{stamp}\n"),
        (true, false) => format!("{stamp}\n\n{below}"),
        (false, _) => below,
    }
}

/// Record `path`, in the vault, as the note the last shot went to, with the
/// shot's stamp line under it: a shot ends its note, so the last one there.
pub fn record(palace: &Palace, kind: &Kind, path: &Path) -> io::Result<()> {
    let name = path.strip_prefix(palace.root()).unwrap_or(path);
    let mut mark = name.display().to_string();
    let text = fs::read_to_string(path)?;
    if let Some(stamp) = text.lines().rfind(is_stamp) {
        mark = format!("{mark}\n{stamp}");
    }
    let own = kind.shots.and_then(|shots| shots.last);
    for pointer in [LAST_SHOT].into_iter().chain(own) {
        note::write_pointer(&note::pointer(palace, pointer)?, &mark)?;
    }
    Ok(())
}

/// The note recorded last, while it exists, and the shot's stamp line when
/// one was recorded: for a shot into `kind` if [`Shots::last`] sets those
/// apart, else for any.
///
/// [`Shots::last`]: crate::kind::Shots::last
pub fn recorded(
    palace: &Palace,
    kind: &Kind,
) -> io::Result<Option<(PathBuf, Option<String>)>> {
    let own = kind.shots.and_then(|shots| shots.last);
    let pointer = own.unwrap_or(LAST_SHOT);
    let mark = note::read_pointer(&note::pointer(palace, pointer)?);
    let found = mark.map(|mark| {
        let mut lines = mark.lines();
        let path = palace.root().join(lines.next().unwrap_or_default());
        (path, lines.next().map(str::to_string))
    });
    Ok(found.filter(|(path, _)| path.is_file()))
}

/// The line, from 1, the shot stamped `stamp` starts on in `text`: the last
/// stamp's when it does not hold that one, or the first when it holds none.
pub fn line(text: &str, stamp: Option<&str>) -> usize {
    let lines: Vec<&str> = text.lines().collect();
    let at = lines
        .iter()
        .rposition(|l| Some(*l) == stamp)
        .or_else(|| lines.iter().rposition(is_stamp));
    at.unwrap_or(0) + 1
}

fn is_stamp(line: &&str) -> bool {
    notes::stamp(line).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kind::DAILY;

    #[test]
    fn a_shot_goes_where_and_when_it_was_taken() {
        let name = format!("plc-core-shot-at-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let at = notes::stamp("x 2020-02-03 12:05:06 +0000").unwrap();
        let sign = Some("voice".to_string());
        let opts = NoteOpts::new(sign, None).unwrap().stamped(at.into());
        let day = note_of(&DAILY, &opts).unwrap();
        assert_eq!(day.filename, "2020-02-03.md");
        assert_eq!(day.marker, Some("*"));
        let note = root.join("day.md");
        note::leave_block(&note, day.tag, day.marker, Some("hi"), &opts)
            .unwrap();
        let block = fs::read_to_string(&note).unwrap();
        let file = file(&root, Some("hi"), true, &opts).unwrap();
        let held = fs::read_to_string(&file).unwrap();
        fs::remove_dir_all(&root).unwrap();
        let stamps: Vec<_> = block.lines().filter_map(notes::stamp).collect();
        assert!(stamps.len() == 2 && stamps[0] > at, "{block}");
        assert_eq!(stamps[1], at);
        assert_eq!(notes::stamp(held.lines().next().unwrap()), Some(at));
        let name = notes::stem(&file).unwrap();
        assert!(name.starts_with("2020-02-03T") && name.ends_with("+voice"));
    }

    #[test]
    fn body_header_and_text() {
        let body = |tag| build_body("isg 2026", tag, Some("note"), true);
        assert_eq!(body(None), "isg 2026\n\nnote\n");
        assert_eq!(body(Some("pr")), "isg 2026\n\n@pr\nnote\n");
    }

    #[test]
    fn body_header_only() {
        assert_eq!(build_body("isg 2026", None, None, true), "isg 2026\n");
    }

    #[test]
    fn body_text_only() {
        for tag in [None, Some("pr")] {
            let body = build_body("isg 2026", tag, Some("note"), false);
            assert_eq!(body, "note\n");
        }
    }

    #[test]
    fn body_empty_when_no_header_no_text() {
        assert_eq!(build_body("isg 2026", None, None, false), "");
    }
}
