//! The bytes written each day across a vault, as `plc stat` scores them.
//! Text belongs to the stamp above it, the note's header or one written
//! inline, so a note kept for weeks counts on each day it grew.

use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use chrono::{DateTime, FixedOffset, Local, NaiveDate};

use crate::kind::{is_own, Kind};
use crate::{lone_link, unspaced};
use crate::notes::{self, TIMESTAMP_FMT};

/// The notes of the vault at `root` with their bytes by day, leaving out
/// those that, of these `kinds`, a program makes: their lines are its data,
/// which it counts itself. Text above a note's first stamp is dated by its
/// file name, else its mtime.
pub fn per_note<'a>(
    root: &'a Path,
    kinds: &'a [Kind],
) -> impl Iterator<Item = (PathBuf, Vec<(NaiveDate, u64)>)> + 'a {
    let written = notes::walk(root).filter(|p| !is_own(kinds, root, p));
    written.filter_map(|path| {
        let text = fs::read_to_string(&path).ok()?;
        let stem = notes::stem(&path).unwrap_or_default();
        let undated = notes::name_date(stem).or_else(|| modified(&path));
        let bytes = note_bytes(&text, stem, undated);
        Some((path, bytes))
    })
}

/// Bytes written per day across the vault at `root` (see [`per_note`]).
pub fn by_day(root: &Path, kinds: &[Kind]) -> HashMap<NaiveDate, u64> {
    let mut days = HashMap::new();
    for (day, bytes) in per_note(root, kinds).flat_map(|(_, bytes)| bytes) {
        *days.entry(day).or_default() += bytes;
    }
    days
}

/// The notes written on `day` with the bytes each, most first.
pub fn on_day(
    root: &Path,
    kinds: &[Kind],
    day: NaiveDate,
) -> Vec<(PathBuf, u64)> {
    let mut found: Vec<(PathBuf, u64)> = per_note(root, kinds)
        .filter_map(|(path, bytes)| {
            let on = bytes.iter().filter(|(d, _)| *d == day);
            let total: u64 = on.map(|(_, b)| b).sum();
            (total > 0).then_some((path, total))
        })
        .collect();
    found.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    found
}

fn modified(path: &Path) -> Option<NaiveDate> {
    let at: DateTime<Local> = fs::metadata(path).ok()?.modified().ok()?.into();
    Some(at.date_naive())
}

/// A note's bytes by the day of the stamp above them, in note order. The
/// stamps and the header plc seeds (a stamp line, blank lines and lone
/// `@tag` lines, then the name the note's file `stem` was made from)
/// count for nothing, as do the lone tags under any line that is only a
/// stamp; text above every stamp is `undated`.
pub fn note_bytes(
    text: &str,
    stem: &str,
    undated: Option<NaiveDate>,
) -> Vec<(NaiveDate, u64)> {
    let mut lines = text.lines().peekable();
    let mut day = undated;
    if let Some(at) = lines.peek().and_then(|l| notes::stamp(l)) {
        day = Some(at.date_naive());
        lines.next();
        while lines.next_if(|l| seeded(l)).is_some() {}
        lines.next_if(|l| names(l, stem));
    }
    let mut out: Vec<(NaiveDate, u64)> = Vec::new();
    let mut add = |day: Option<NaiveDate>, text: &str| {
        let (Some(day), bytes @ 1..) = (day, text.len() as u64) else {
            return;
        };
        match out.last_mut() {
            Some((last, total)) if *last == day => *total += bytes,
            _ => out.push((day, bytes)),
        }
    };
    let mut header = false;
    for line in lines {
        if header && seeded(line) {
            continue;
        }
        let stamps = inline_stamps(line);
        if let Some(at) = stamp_line(line, &stamps) {
            day = Some(at.date_naive());
            header = true;
            continue;
        }
        header = false;
        let mut from = 0;
        for (start, end, at) in stamps {
            add(day, &line[from..start]);
            day = Some(at.date_naive());
            from = end;
        }
        add(day, &line[from..]);
    }
    out
}

/// Where `text`, the note `stem`, holds the name plc seeded it with, below
/// its stamp and tags.
pub(crate) fn title(text: &str, stem: &str) -> Option<Range<usize>> {
    let mut lines = text.split_inclusive('\n');
    notes::stamp(lines.next()?)?;
    let line = lines.find(|line| !seeded(line))?;
    let name = line.trim();
    let start = name.as_ptr() as usize - text.as_ptr() as usize;
    names(line, stem).then(|| start..start + name.len())
}

/// The time of the last stamp before the byte `at` of `text`, the one what
/// is there belongs to.
pub fn stamp_before(text: &str, at: usize) -> Option<DateTime<FixedOffset>> {
    let line_end = text[at..].find('\n').map_or(text.len(), |n| at + n);
    let mut end = line_end;
    loop {
        let start = text[..end].rfind('\n').map_or(0, |n| n + 1);
        let stamps = inline_stamps(&text[start..end]);
        let before = |(_, e, _): &&(usize, usize, _)| start + e <= at;
        if let Some((_, _, time)) = stamps.iter().rev().find(before) {
            return Some(*time);
        }
        end = start.checked_sub(1)?;
    }
}

/// The time of `line` when its one stamp is all it holds, a `*` marker
/// aside, as the line plc seeds a note with.
fn stamp_line(
    line: &str,
    stamps: &[(usize, usize, DateTime<FixedOffset>)],
) -> Option<DateTime<FixedOffset>> {
    let [(start, end, at)] = stamps else {
        return None;
    };
    let rest = line[*end..].trim();
    let alone = line[..*start].trim().is_empty();
    (alone && (rest.is_empty() || rest == "*")).then_some(*at)
}

fn seeded(line: &str) -> bool {
    line.trim().is_empty() || lone_link(line).is_some()
}

/// Whether `line` holds the name a note was created under: its file `stem`,
/// less the `+postfix` the stem may end in, both [`unspaced`].
fn names(line: &str, stem: &str) -> bool {
    let (line, stem) = (unspaced(line), unspaced(stem));
    let rest = stem.strip_prefix(&line);
    !line.is_empty() && rest.is_some_and(|r| r.is_empty() || r.starts_with('+'))
}

/// The `<date> <time> <zone>` stamps in `line`, as byte spans and times.
/// One second on its line spans the signature before it, as a stamp line's
/// does.
fn inline_stamps(line: &str) -> Vec<(usize, usize, DateTime<FixedOffset>)> {
    let tokens = tokens(line);
    let mut found = Vec::new();
    let mut i = 0;
    while let [(start, date), (_, time), (zone_at, zone), ..] = tokens[i..] {
        let at = (date.len() == 10 && date.as_bytes()[4] == b'-')
            .then(|| format!("{date} {time} {zone}"))
            .and_then(|s| DateTime::parse_from_str(&s, TIMESTAMP_FMT).ok());
        let Some(at) = at else {
            i += 1;
            continue;
        };
        let start = if i == 1 { tokens[0].0 } else { start };
        found.push((start, zone_at + zone.len(), at));
        i += 3;
    }
    found
}

/// The whitespace-separated tokens of `line` with their byte offsets.
fn tokens(line: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, ch) in line.char_indices() {
        match (ch.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                out.push((s, &line[s..i]));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, &line[s..]));
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::kind::declared;

    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, d).unwrap()
    }

    const HEAD: &str = "isg 2026-11-10 09:00:00 +0100\n\n@daily\n";

    #[test]
    fn a_seeded_note_is_empty() {
        assert!(note_bytes(HEAD, "n", Some(day(1))).is_empty());
        let shot = "isg 2026-11-10 09:00:00 +0100\n";
        assert!(note_bytes(shot, "n", None).is_empty());
        let tagged = format!("{HEAD}@review\n\n");
        assert!(note_bytes(&tagged, "n", None).is_empty());
    }

    #[test]
    fn the_name_seeded_after_the_tags_is_header() {
        let named = format!("{HEAD}\nmy idea\n");
        assert!(note_bytes(&named, "my idea", None).is_empty());
        assert!(note_bytes(&named, "my idea+on+call", None).is_empty());
        assert!(note_bytes(&named, "my_idea+on+call", None).is_empty());
        assert_eq!(note_bytes(&named, "my ideas", None), [(day(10), 7)]);
        assert_eq!(note_bytes(&named, "my", None), [(day(10), 7)]);
        let later = format!("{HEAD}abc\nmy idea\n");
        assert_eq!(note_bytes(&later, "my idea", None), [(day(10), 10)]);
    }

    #[test]
    fn text_belongs_to_the_stamp_above_it() {
        let text = format!(
            "{HEAD}abc\n\nisg 2026-11-12 20:00:00 +0100\nдар\n\
             x y 2026-11-13 08:00:00 +0100 yz"
        );
        let got = note_bytes(&text, "n", Some(day(1)));
        // "дар" is 6 bytes; "x y " stays with the day above it.
        assert_eq!(got, [(day(10), 3), (day(12), 6 + 4), (day(13), 3)]);
    }

    #[test]
    fn tags_under_a_stamp_line_are_header() {
        let text = format!(
            "{HEAD}abc\n\nisg+r 2026-11-12 20:00:00 +0100\n@pr\n\n\
             [[x]]\nde\n[[y]]\n2026-11-13 08:00:00 +0100 *\n[[z]]\n"
        );
        let got = note_bytes(&text, "n", None);
        assert_eq!(got, [(day(10), 3), (day(12), 2 + 5)]);
    }

    #[test]
    fn a_stamp_in_prose_opens_no_header() {
        let text = format!(
            "{HEAD}isg 2026-11-12 20:00:00 +0100 ab\n@pr\n\
             so be 2026-11-13 08:00:00 +0100\n[[x]]\n"
        );
        let got = note_bytes(&text, "n", None);
        assert_eq!(got, [(day(12), 3 + 3 + 6), (day(13), 5)]);
    }

    #[test]
    fn unstamped_text_is_undated() {
        assert_eq!(note_bytes("plain\n", "n", Some(day(5))), [(day(5), 5)]);
        assert!(note_bytes("plain\n", "n", None).is_empty());
        let late = "a\n2026-11-07 10:00:00 +0100 b";
        let got = note_bytes(late, "n", Some(day(5)));
        assert_eq!(got, [(day(5), 1), (day(7), 2)]);
    }

    #[test]
    fn only_a_full_stamp_dates() {
        let text = "2026-11-07 10:00:00 Z\n2026-11-07 x +0100\n";
        assert_eq!(note_bytes(text, "n", None), []);
        assert_eq!(note_bytes(text, "n", Some(day(1))), [(day(1), 21 + 18)]);
    }

    #[test]
    fn a_place_is_dated_by_the_stamp_before_it() {
        let text = format!(
            "x @a\n{HEAD}b\n$ 2026-11-12 20:00:00 +0100 @c\nd"
        );
        let on = |what: &str| {
            let at = stamp_before(&text, text.find(what).unwrap());
            at.map(|at| at.date_naive())
        };
        assert_eq!(on("@a"), None);
        assert_eq!(on("@daily"), Some(day(10)));
        assert_eq!(on("$"), Some(day(10)));
        assert_eq!(on("@c"), Some(day(12)));
        let last = stamp_before(&text, text.len()).unwrap();
        assert_eq!(last.date_naive(), day(12));
    }

    #[test]
    fn a_vault_adds_its_notes_by_day() {
        let root = std::env::temp_dir()
            .join(format!("plc-activity-{}", std::process::id()));
        let daily = root.join("notes/management/daily/2026/11");
        fs::create_dir_all(&daily).unwrap();
        fs::create_dir_all(root.join(".plc")).unwrap();
        fs::write(daily.join("2026-11-10.md"), format!("{HEAD}abc\n")).unwrap();
        fs::write(daily.join("2026-11-10T21.00.md"), "de").unwrap();
        let weekly = "isg 2026-11-09 08:00:00 +0100\n\n@weekly\nx\n\
                      isg 2026-11-10 08:00:00 +0100\nyy\n";
        fs::write(root.join("w.md"), weekly).unwrap();
        fs::write(root.join(".plc/hidden.md"), "zzzz").unwrap();
        let spend = "$ 2026-11-11 12:00:00 +0100 * 4.50 coffee -a cash\n";
        fs::create_dir_all(root.join("notes/money")).unwrap();
        fs::write(root.join("notes/money/2026-11.md"), spend.repeat(2)).unwrap();
        let text = "names = own\ndir = notes/money\ncode = mo\n";
        let kinds = [declared("money", text, &[]).unwrap()];

        let days = by_day(&root, &kinds);
        assert_eq!(days.get(&day(9)), Some(&1));
        assert_eq!(days.get(&day(10)), Some(&(3 + 2 + 2)));
        assert_eq!(days.len(), 2);

        let on = on_day(&root, &kinds, day(10));
        let want = [
            (daily.join("2026-11-10.md"), 3),
            (daily.join("2026-11-10T21.00.md"), 2),
            (root.join("w.md"), 2),
        ];
        assert_eq!(on, want);
        assert!(on_day(&root, &kinds, day(11)).is_empty());
        assert_eq!(on_day(&root, &[], day(11)).len(), 1);
        fs::remove_dir_all(&root).ok();
    }
}
