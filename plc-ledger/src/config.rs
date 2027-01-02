//! Where the settings are: with this machine's state for the vault, in
//! `ledger.conf`. Older plc had them in the vault, then beside that state as
//! `config`; they are read there until `plc doctor --fix` has moved them.

use std::fs;
use std::io;
use std::path::Path;

use plc_core::rc::tilde;
use plc_core::rename::is_same_file;
use plc_core::settings::Settings;

/// What `plc doctor` has to say of where the settings are, if anything. With
/// `fix`, those in use move to their place, and copies of them go.
pub fn doctor(root: &Path, fix: bool) -> Result<String, String> {
    let Ok(new) = Settings::in_state(root) else {
        return Ok(String::new());
    };
    let mut lines = Vec::new();
    for old in Settings::outdated(root) {
        let used = Settings::path(root);
        // One file by two paths is no copy to delete: someone linked them.
        let is_linked = old != used && is_same_file(&old, &used);
        if !old.is_file() || is_linked {
            continue;
        }
        let from = tilde(&old);
        let failed = |e: io::Error| format!("ledger: {from}: {e}");
        if old == used {
            let to = tilde(&new);
            lines.push(if fix {
                move_to(&old, &new).map_err(failed)?;
                format!("  fixed: moved {from}\n      to {to}")
            } else {
                format!(
                    "  ! in an old place: {from}\n      \
                     move them to {to}: plc doctor --fix"
                )
            });
            continue;
        }
        let at = tilde(&used);
        let text = fs::read(&old).map_err(failed)?;
        let is_copy =
            text == fs::read(&used).map_err(|e| format!("ledger: {at}: {e}"))?;
        lines.push(match (is_copy, fix) {
            (true, true) => {
                fs::remove_file(&old).map_err(failed)?;
                format!("  fixed: deleted {from},\n      a copy of {at}")
            }
            (true, false) => format!(
                "  ! {from} is a copy of {at}\n      \
                 delete it: plc doctor --fix"
            ),
            (false, _) => format!(
                "  ! {from} is not read: {at} is\n      \
                 merge it into the one read, then delete it"
            ),
        });
    }
    if lines.is_empty() {
        return Ok(String::new());
    }
    let head = "\n  Doctor — where the ledger settings are\n";
    Ok(format!("{head}\n{}\n", lines.join("\n")))
}

/// Move `old` to `new`: in one dir by its name alone, which keeps a symlink
/// one. Else maybe to another filesystem, and a copy cut short is never at
/// `new`, where it would be read in place of the whole one.
fn move_to(old: &Path, new: &Path) -> io::Result<()> {
    if old.parent() == new.parent() {
        return fs::rename(old, new);
    }
    if let Some(dir) = new.parent() {
        fs::create_dir_all(dir)?;
    }
    let part = new.with_extension("part");
    fs::copy(old, &part)?;
    fs::rename(&part, new)?;
    fs::remove_file(old)
}
