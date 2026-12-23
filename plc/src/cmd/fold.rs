//! `plc daily --fold`, `plc weekly --fold`: shots move into the note of
//! their day or week.
//!
//! Each shot leaves a block under its own stamp line, so `plc stat` dates
//! its text as before. A shot is deleted only once its block reads back
//! from the note, and the links to it then name that note.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use chrono::{Local, NaiveDate, NaiveTime, TimeZone};
use plc_core::dated::Target;
use plc_core::notes::TIMESTAMP_FMT;
use plc_core::{
    fold_name, lone_link, notes, rename_links,
};

use crate::note::{self, NoteOpts};

/// The tag `plc shot` seeds, which a block leaves out.
const SHOTS: &str = "shots";

struct Shot {
    path: PathBuf,
    stem: String,
    day: NaiveDate,
    time: NaiveTime,
    postfix: Option<String>,
}

/// Fold the shots of each of `targets` into its note, and return the
/// notes that took a block, in the order of `targets`.
pub fn run(
    root: &Path,
    targets: &[Target],
    opts: &NoteOpts,
) -> io::Result<Vec<PathBuf>> {
    let mut dirs: HashMap<&str, Vec<Shot>> = HashMap::new();
    for target in targets {
        if !dirs.contains_key(target.shots.as_str()) {
            let shots = shots(&root.join(&target.shots))?;
            dirs.insert(&target.shots, shots);
        }
    }
    let mut folds = Vec::new();
    let mut names = Names::new();
    for target in targets {
        let dir = &dirs[target.shots.as_str()];
        let span = target.first..=target.last;
        let shots: Vec<&Shot> =
            dir.iter().filter(|s| span.contains(&s.day)).collect();
        let name = &target.filename;
        let name = name.strip_suffix(".md").unwrap_or(name);
        for shot in &shots {
            names.insert(fold_name(&shot.stem), name.to_string());
        }
        if !shots.is_empty() {
            folds.push((target, shots));
        }
    }

    // Every block is read before any note is written.
    let mut planned = Vec::new();
    for (target, shots) in &folds {
        let mut blocks = Vec::new();
        for &shot in shots {
            let text = fs::read_to_string(&shot.path)?;
            let block = block(&text, shot);
            blocks.push((shot, block.map(|b| relink(&b, &names).0)));
        }
        planned.push((*target, blocks));
    }

    let (mut into, mut gone) = (Vec::new(), Vec::new());
    for (target, blocks) in &planned {
        let texts: Vec<&str> =
            blocks.iter().filter_map(|(_, b)| b.as_deref()).collect();
        let mut text = String::new();
        if !texts.is_empty() {
            let path = append(root, target, &texts, opts)?;
            text = fs::read_to_string(&path)?;
            into.push(path);
        }
        for (shot, block) in blocks {
            if block.as_deref().is_none_or(|b| holds(&text, b)) {
                gone.push(*shot);
            }
        }
    }

    names.retain(|name, _| gone.iter().any(|s| fold_name(&s.stem) == *name));
    let paths: Vec<&PathBuf> = gone.iter().map(|s| &s.path).collect();
    for path in notes::walk(root).filter(|p| !paths.contains(&p)) {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        if let (new, 1..) = relink(&text, &names) {
            fs::write(&path, new)?;
        }
    }
    for path in paths {
        fs::remove_file(path)?;
    }
    Ok(into)
}

/// `paths`, one per line, as plc prints them.
pub fn lines(paths: &[PathBuf]) -> String {
    let shown: Vec<String> =
        paths.iter().map(|p| p.display().to_string()).collect();
    shown.join("\n")
}

/// Shot names, folded, to the note each goes into.
type Names = HashMap<String, String>;

fn relink(text: &str, names: &Names) -> (String, usize) {
    rename_links(text, |_, name| names.get(&fold_name(name)).cloned())
}

/// Append to `target`'s note, seeded if need be, the `blocks` it does not
/// hold yet, and return its path.
fn append(
    root: &Path,
    target: &Target,
    blocks: &[&str],
    opts: &NoteOpts,
) -> io::Result<PathBuf> {
    let path = note::ensure_note(
        root,
        &target.subdir,
        &target.filename,
        target.tag,
        target.marker,
        note::SIGNATURE,
        opts,
    )?;
    let add = suffix(&fs::read_to_string(&path)?, blocks);
    if !add.is_empty() {
        let mut file = OpenOptions::new().append(true).open(&path)?;
        file.write_all(add.as_bytes())?;
    }
    Ok(path)
}

/// The days of the shots in `dir`, in order, a day once.
pub fn shot_days(dir: &Path) -> io::Result<Vec<NaiveDate>> {
    let mut days: Vec<NaiveDate> =
        shots(dir)?.into_iter().map(|s| s.day).collect();
    days.sort();
    days.dedup();
    Ok(days)
}

/// The shot in `dir` taken last.
pub fn newest(dir: &Path) -> io::Result<Option<PathBuf>> {
    Ok(shots(dir)?.pop().map(|shot| shot.path))
}

/// The shots in `dir`, in the order they were taken.
fn shots(dir: &Path) -> io::Result<Vec<Shot>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        let Some(stem) = notes::stem(&path).map(str::to_string) else {
            continue;
        };
        if let Some((day, time, postfix)) = shot_name(&stem) {
            let postfix = postfix.map(str::to_string);
            found.push(Shot { path, stem, day, time, postfix });
        }
    }
    found.sort_by(|a, b| a.stem.cmp(&b.stem));
    Ok(found)
}

/// The day, time and postfix in `stem` when it names a shot,
/// `YYYY-MM-DDTHH.MM[+postfix]`, but a `+ledger` one, which is no shot.
pub fn shot_name(stem: &str) -> Option<(NaiveDate, NaiveTime, Option<&str>)> {
    if stem.ends_with("+ledger") {
        return None;
    }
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

/// The block `shot`, holding `text`, leaves in its daily note: its stamp
/// line, a blank line, the tags under it but `@shots`, then its text.
/// `None` when it holds nothing but its own stamp and that tag.
fn block(text: &str, shot: &Shot) -> Option<String> {
    // To the minute, which the name holds, and with nothing after it.
    let synthesized = stamp(shot);
    let own = |line: &str| {
        let line = line.trim_end();
        let line = line.strip_suffix(" *").unwrap_or(line);
        let minute = &synthesized[..synthesized.len() - ":00 +0000".len()];
        line.starts_with(minute)
            && line.len() == synthesized.len()
            && notes::stamp(line).is_some()
    };
    let mut held = text.lines().peekable();
    held.next_if(|l| own(l));
    if held.all(|l| l.trim().is_empty() || shots_tag(l)) {
        return None;
    }
    let mut lines = text.lines().peekable();
    let first = lines.next_if(|l| notes::stamp(l).is_some());
    let mut out = vec![first.unwrap_or(&synthesized), ""];
    while let Some(line) = lines.next_if(|l| first.is_some() && header(l)) {
        if !line.trim().is_empty() && !shots_tag(line) {
            out.push(line);
        }
    }
    let mut body: Vec<&str> = lines.collect();
    while body.last() == Some(&"") {
        body.pop();
    }
    out.extend(body);
    Some(out.join("\n"))
}

/// The stamp line a shot with none would have been seeded with.
fn stamp(shot: &Shot) -> String {
    let at = shot.day.and_time(shot.time);
    let local = Local
        .from_local_datetime(&at)
        .earliest()
        .unwrap_or_else(|| Local.from_utc_datetime(&at));
    let signature = match &shot.postfix {
        Some(postfix) => format!("{}+{postfix}", note::SIGNATURE),
        None => note::SIGNATURE.to_string(),
    };
    format!("{signature} {}", local.format(TIMESTAMP_FMT))
}

/// Whether `line` is the tag `plc shot` seeds, with nothing of the user's.
fn shots_tag(line: &str) -> bool {
    lone_link(line).is_some_and(|tag| fold_name(tag) == SHOTS)
}

fn header(line: &str) -> bool {
    line.trim().is_empty() || lone_link(line).is_some()
}

/// Whether the daily note holding `text` holds `block`.
fn holds(text: &str, block: &str) -> bool {
    text.contains(&format!("{block}\n"))
}

/// What to append to a daily note holding `text` for `blocks`: the ones it
/// does not hold yet, each set off by a blank line.
fn suffix(text: &str, blocks: &[&str]) -> String {
    let mut out = String::new();
    let mut blank = text.is_empty() || text.ends_with("\n\n");
    for block in blocks.iter().filter(|b| !holds(text, b)) {
        if out.is_empty() && !text.is_empty() && !text.ends_with('\n') {
            out.push('\n');
        }
        if !blank {
            out.push('\n');
        }
        out.push_str(block);
        out.push('\n');
        blank = false;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, d).unwrap()
    }

    fn shot(stem: &str) -> Shot {
        let (day, time, postfix) = shot_name(stem).unwrap();
        let postfix = postfix.map(str::to_string);
        let path = PathBuf::from(format!("{stem}.md"));
        Shot { path, stem: stem.to_string(), day, time, postfix }
    }

    fn hm(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn a_shot_is_named_by_its_day_and_minute() {
        let name = shot_name;
        let plain = name("2026-11-10T14.03");
        assert_eq!(plain, Some((day(10), hm(14, 3), None)));
        let postfixed = name("2026-11-11T09.30+code+review");
        let want = (day(11), hm(9, 30), Some("code+review"));
        assert_eq!(postfixed, Some(want));
        for other in [
            "2026-11-10",
            "2026-11-10+ledger",
            "2026-11-10T14.03+ledger",
            "2026-11-10T14.03+",
            "2026-11-31T14.03",
            "2026-11-1T14.03",
            "2026-11-10T4.03",
            "2026-11-10T14.3",
            "2026-11-10T24.00",
            "2026-11-10T14.03x",
            "x2026-11-10T14.03",
        ] {
            assert_eq!(name(other), None, "{other}");
        }
    }

    #[test]
    fn a_block_is_the_stamp_the_tags_and_the_text() {
        let text = "isg+r 2026-11-10 14:03:11 +0100\n\n@shots\n\
                    @pr\n\nlook at\n\n@shots\nPR 42\n\n\n";
        let got = block(text, &shot("2026-11-10T14.03+r"));
        let want = "isg+r 2026-11-10 14:03:11 +0100\n\n@pr\n\
                    look at\n\n@shots\nPR 42";
        assert_eq!(got.as_deref(), Some(want));
        let inline = "isg 2026-11-10 14:03:11 +0100\n\nabc\n";
        let got = block(inline, &shot("2026-11-10T14.03"));
        let want = "isg 2026-11-10 14:03:11 +0100\n\nabc";
        assert_eq!(got.as_deref(), Some(want));
    }

    #[test]
    fn a_shot_with_no_text_leaves_no_block() {
        let seeded = "isg 2026-11-10 14:03:11 +0100\n\n@shots\n";
        assert_eq!(block(seeded, &shot("2026-11-10T14.03")), None);
        assert_eq!(block("", &shot("2026-11-10T14.03")), None);
    }

    #[test]
    fn a_shot_of_one_at_word_is_kept() {
        let text = "isg 2026-11-10 14:03:11 +0100\n\n@john\n";
        let got = block(text, &shot("2026-11-10T14.03"));
        assert_eq!(got.as_deref(), Some(text.trim_end()));
    }

    #[test]
    fn a_shot_is_empty_only_past_its_stamp_and_shots_tag() {
        let shot = shot("2026-11-10T14.03");
        let head = "isg 2026-11-10 14:03:11 +0100\n\n@shots\n\n";
        for text in [
            "dentist 2026-11-20 15:00:00 +0100",
            "isg 2026-11-10 15:00:00 +0100",
            "[[shots|buy milk]]",
            "[[shots#call Bob back]]",
            "@ideas/shots",
            "2026-11-10T14.03",
        ] {
            let got = block(&format!("{head}{text}\n"), &shot);
            assert!(got.is_some_and(|b| b.ends_with(text)), "{text}");
        }
        for line in ["isg 2026-11-10 14:03:11 +0100 call Bob back",
            "dentist 2026-11-10 14:03:00 +0100"]
        {
            let got = block(&format!("{line}\n\n@shots\n"), &shot);
            assert!(got.is_some_and(|b| b.starts_with(line)), "{line}");
        }
        let marked = "isg 2026-11-10 14:03:11 +0100 *\n\n@shots\n";
        assert_eq!(block(marked, &shot), None);
        let alone = "dentist 2026-11-20 15:00:00 +0100\n";
        let got = block(alone, &shot).unwrap();
        assert!(got.starts_with(alone.trim_end()), "{got}");
        assert_eq!(block(&head.replace("@shots", "[[shots]]"), &shot), None);
    }

    #[test]
    fn a_shot_with_no_stamp_gets_one() {
        let shot = shot("2026-11-10T14.03+r");
        let got = block("abc\n\n[[x]]\n", &shot).unwrap();
        let (stamp, rest) = got.split_once('\n').unwrap();
        assert_eq!(rest, "\nabc\n\n[[x]]");
        assert!(stamp.starts_with("isg+r 2026-11-10 14:03:00 "), "{stamp}");
        assert!(notes::stamp(stamp).is_some(), "{stamp}");
    }

    #[test]
    fn blocks_are_set_off_by_a_blank_line() {
        let blocks = ["s1\na", "s2\nb"];
        assert_eq!(suffix("", &blocks), "s1\na\n\ns2\nb\n");
        assert_eq!(suffix("h\n", &blocks), "\ns1\na\n\ns2\nb\n");
        assert_eq!(suffix("h\n\n", &blocks), "s1\na\n\ns2\nb\n");
        assert_eq!(suffix("h", &blocks), "\n\ns1\na\n\ns2\nb\n");
    }

    #[test]
    fn a_block_held_already_is_not_appended() {
        let text = "h\n\ns1\na\n";
        assert_eq!(suffix(text, &["s1\na"]), "");
        assert_eq!(suffix(text, &["s1\na", "s2"]), "\ns2\n");
        assert_eq!(suffix(text, &["s1\nab"]), "\ns1\nab\n");
        assert_eq!(suffix("h\n\ns1\nab\n", &["s1\na"]), "\ns1\na\n");
    }
}
