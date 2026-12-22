//! Taking a shot: a block in today's daily note, or this week's, and the
//! record of where the last one went.

use std::io;
use std::path::{Path, PathBuf};

use chrono::Local;

use crate::dated::{self, Target};
use crate::note::{self, NoteOpts, LAST_SHOT, LAST_WEEKLY_SHOT};
use crate::rc;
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

/// Leave a shot as a block in its [`target`], seeded first if need be,
/// record it and return the note's path. A `+ledger` postfix is refused:
/// it names a file of its own.
pub fn leave(
    palace: &Palace,
    weekly: bool,
    text: Option<&str>,
    opts: &NoteOpts,
) -> Result<PathBuf, String> {
    if opts.is_ledger() {
        return Err("a +ledger postfix makes a file, not a block".into());
    }
    let target = target(weekly)?;
    let dir = palace.root().join(&target.subdir);
    let path = dir.join(&target.filename);
    note::leave_block(&path, target.tag, target.marker, text, opts)
        .and_then(|()| record(palace, weekly, &path))
        .map_err(|e| e.to_string())?;
    Ok(path)
}

/// Record `path`, in the vault, as the note the last shot went to.
pub fn record(palace: &Palace, weekly: bool, path: &Path) -> io::Result<()> {
    let name = path.strip_prefix(palace.root()).unwrap_or(path);
    let name = name.display().to_string();
    let weekly = weekly.then_some(LAST_WEEKLY_SHOT);
    for pointer in [LAST_SHOT].into_iter().chain(weekly) {
        note::write_pointer(&note::pointer(palace, pointer)?, &name)?;
    }
    Ok(())
}

/// The note recorded last, for a weekly shot if `weekly`, while it exists.
pub fn recorded(
    palace: &Palace,
    weekly: bool,
) -> io::Result<Option<PathBuf>> {
    let pointer = if weekly { LAST_WEEKLY_SHOT } else { LAST_SHOT };
    let name = note::read_pointer(&note::pointer(palace, pointer)?);
    let path = name.map(|name| palace.root().join(name));
    Ok(path.filter(|p| p.is_file()))
}
