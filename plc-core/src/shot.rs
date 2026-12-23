//! Taking a shot: a block in today's daily note, this week's or a named one,
//! and the record of where the last one went.

use std::{fs, io};
use std::path::{Path, PathBuf};

use chrono::Local;

use crate::dated::{self, Target};
use crate::note::{self, NoteOpts, LAST_SHOT, LAST_WEEKLY_SHOT};
use crate::notes;
use crate::rc::{self, Rc};
use crate::vault::Palace;

/// The note a shot taken now goes to, or beside as a file: today's, or this
/// week's if `weekly`.
pub fn target(weekly: bool) -> Result<Target, String> {
    let today = Local::now().date_naive();
    if !weekly {
        return Ok(dated::daily(today, today));
    }
    Ok(dated::weekly(today, today, rc::week_start()?))
}

/// Whether a shot with `opts` can be a block.
pub fn check(opts: &NoteOpts) -> Result<(), String> {
    if opts.is_ledger() {
        return Err("a +ledger postfix makes a file, not a block".into());
    }
    Ok(())
}

/// Leave a shot as a block in its [`target`], seeded first if need be,
/// record it and return the note's path. A `+ledger` postfix is refused:
/// it names a file of its own.
pub fn leave(
    palace: &Palace,
    weekly: bool,
    text: Option<&str>,
    opts: &NoteOpts,
) -> Result<PathBuf, String> {
    check(opts)?;
    let target = target(weekly)?;
    let dir = palace.root().join(&target.subdir);
    let path = dir.join(&target.filename);
    note::leave_block(&path, target.tag, target.marker, text, opts)
        .and_then(|()| record(palace, weekly, &path))
        .map_err(|e| e.to_string())?;
    Ok(path)
}

/// The note a shot into `name` goes to: the one `plc add` prints for it,
/// found anywhere in the vault, else in the notes dir and not yet made.
pub fn named(palace: &Palace, name: &str) -> Result<PathBuf, String> {
    let filename = note::md_name(name)?;
    let rc = Rc::read(&rc::path()?)?;
    let dir = rc.notes_dir(|| Ok(palace.root().to_path_buf()))?;
    let target = dir.join(filename);
    let found = note::named_like(palace.root(), &target)?;
    Ok(found.unwrap_or(target))
}

/// [`leave`] a shot in the note [`named`] `name`.
pub fn leave_named(
    palace: &Palace,
    name: &str,
    text: Option<&str>,
    opts: &NoteOpts,
) -> Result<PathBuf, String> {
    check(opts)?;
    let path = named(palace, name)?;
    note::leave_named_block(&path, text, opts)
        .and_then(|()| record(palace, false, &path))
        .map_err(|e| e.to_string())?;
    Ok(path)
}

/// Record `path`, in the vault, as the note the last shot went to, with the
/// shot's stamp line under it: a shot ends its note, so the last one there.
pub fn record(palace: &Palace, weekly: bool, path: &Path) -> io::Result<()> {
    let name = path.strip_prefix(palace.root()).unwrap_or(path);
    let mut mark = name.display().to_string();
    let text = fs::read_to_string(path)?;
    if let Some(stamp) = text.lines().rfind(is_stamp) {
        mark = format!("{mark}\n{stamp}");
    }
    let weekly = weekly.then_some(LAST_WEEKLY_SHOT);
    for pointer in [LAST_SHOT].into_iter().chain(weekly) {
        note::write_pointer(&note::pointer(palace, pointer)?, &mark)?;
    }
    Ok(())
}

/// The note recorded last, for a weekly shot if `weekly`, while it exists,
/// and the shot's stamp line when one was recorded.
pub fn recorded(
    palace: &Palace,
    weekly: bool,
) -> io::Result<Option<(PathBuf, Option<String>)>> {
    let pointer = if weekly { LAST_WEEKLY_SHOT } else { LAST_SHOT };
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
