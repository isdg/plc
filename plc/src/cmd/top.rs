//! `plc top` — create/resolve `TOP.md` at the vault root and print its path.
//!
//! The palace landing page: a single well-known file living directly under the
//! vault root (not under `notes/`), seeded with the usual header when absent or
//! empty. The zsh wrapper opens the printed path with `$EDITOR`.

use crate::config::Palace;
use crate::note::{self, NoteOpts};

pub fn run(palace: &Palace, opts: &NoteOpts) -> Result<String, String> {
    // Empty subdir → the note lands at the vault root itself.
    let (root, sign) = (palace.root(), note::SIGNATURE);
    note::ensure_note(root, "", "TOP.md", "top", None, sign, opts)
        .map(|p| p.display().to_string())
        .map_err(|e| format!("top: {e}"))
}
