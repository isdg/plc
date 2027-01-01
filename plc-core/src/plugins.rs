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

/// The plugins that are in plc itself, on unless turned off.
pub const BUILT_IN: &[&str] = &["daily", "weekly", "shot"];

/// The file that says that the plugin `name`, one of [`BUILT_IN`], is off.
pub fn off_mark(name: &str) -> Result<PathBuf, String> {
    Ok(dir()?.join(format!("{name}.off")))
}

pub fn is_off(name: &str) -> bool {
    BUILT_IN.contains(&name) && off_mark(name).is_ok_and(|at| at.exists())
}

/// What plc keeps of the kinds of note that plugins declare, a file for each
/// plugin. All in it is plc's: a file of the user's is never here.
pub fn kept_dir() -> Result<PathBuf, String> {
    Ok(dir()?.join(KEPT))
}

/// The name of [`kept_dir`] in [`dir`].
pub const KEPT: &str = ".kept";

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
