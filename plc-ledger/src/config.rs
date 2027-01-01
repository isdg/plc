//! Where the settings are: with this machine's state for the vault. Before
//! 0.2.14 they were in the vault, tracked with the notes, and still are read
//! there until `plc doctor --fix` has moved them.

use std::fs;
use std::io;
use std::path::Path;

use plc_core::rc::tilde;
use plc_core::settings::Settings;

/// What `plc doctor` has to say of where the settings are, if anything. With
/// `fix`, those in the vault move, unless others are in their place.
pub fn doctor(root: &Path, fix: bool) -> Result<String, String> {
    let old = Settings::in_vault(root);
    let Ok(new) = Settings::in_state(root) else {
        return Ok(String::new());
    };
    if !old.is_file() || is_same(&old, &new) {
        return Ok(String::new());
    }
    let (from, to) = (tilde(&old), tilde(&new));
    let failed = |e: io::Error| format!("ledger: {from}: {e}");
    let is_taken = new.symlink_metadata().is_ok();
    let is_copy = is_taken
        && fs::read(&old).map_err(failed)?
            == fs::read(&new).map_err(|e| format!("ledger: {to}: {e}"))?;
    let lines = match (is_taken, is_copy, fix) {
        (false, _, true) => {
            move_to(&old, &new).map_err(failed)?;
            format!("  fixed: moved {from}\n      to {to}")
        }
        (false, _, false) => format!(
            "  ! in the vault: {from}\n      \
             move them to {to}: plc doctor --fix"
        ),
        (true, true, true) => {
            fs::remove_file(&old).map_err(failed)?;
            format!("  fixed: deleted {from},\n      a copy of {to}")
        }
        (true, true, false) => format!(
            "  ! {from} is a copy of {to}\n      \
             delete it: plc doctor --fix"
        ),
        (true, false, _) => format!(
            "  ! {from} is not read: {to} is\n      \
             add what that one lacks to it, then delete the one in the vault"
        ),
    };
    Ok(format!("\n  Doctor — where the ledger settings are\n\n{lines}\n"))
}

/// Whether a symlink makes both one file: no copy, to be deleted, but the
/// settings themselves, which someone chose to keep in the vault.
fn is_same(old: &Path, new: &Path) -> bool {
    match (old.canonicalize(), new.canonicalize()) {
        (Ok(old), Ok(new)) => old == new,
        _ => false,
    }
}

/// Move `old` to `new`, maybe on another filesystem. A copy cut short is never
/// at `new`, where it would be read in place of the whole one.
fn move_to(old: &Path, new: &Path) -> io::Result<()> {
    if let Some(dir) = new.parent() {
        fs::create_dir_all(dir)?;
    }
    let part = new.with_extension("part");
    fs::copy(old, &part)?;
    fs::rename(&part, new)?;
    fs::remove_file(old)
}
