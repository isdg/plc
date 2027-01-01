//! Where plc keeps what is enabled: `<plc home>/.plugins`, a link to the
//! binary of each plugin and to the file of each kind of note. No vault can
//! use that dir for its state: see `Palace::state_dir`.

use std::path::{Path, PathBuf};

use crate::rc;

/// What the file of a kind of note ends in, after a dot.
pub const KIND: &str = "kind";

pub fn dir() -> Result<PathBuf, String> {
    Ok(rc::home()?.join(".plugins"))
}

/// The kind a file is of, by its name: `recipe` for `recipe.kind`.
pub fn kind_name(file: &Path) -> Option<&str> {
    if file.extension()? != KIND {
        return None;
    }
    file.file_stem()?.to_str()
}

/// Whether a command can have this `name`.
pub fn is_name(name: &str) -> bool {
    let fits = |b: u8| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-');
    !name.is_empty() && !name.starts_with('-') && name.bytes().all(fits)
}
