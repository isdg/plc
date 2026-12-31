//! `plc note NAME` — create a stamped note in the notes directory.
//!
//! The directory is `plc config notes`: `notes` in `.plcrc`, under the vault
//! unless absolute, else `<vault>/notes/triage`. The note is seeded with the
//! stamp line, the [`note::TRIAGE`] line and its name. A note of that name
//! anywhere in the vault, matched as links match names, is kept and its path
//! printed.

use std::path::{Path, PathBuf};

use clap::Args;
use plc_core::kind::NOTE;
use plc_core::rc::{self, Rc};

use crate::cmd::list::{self, ListArgs};
use crate::config::Palace;
use crate::note::{self, NoteOpts};

#[derive(Args)]
pub struct AddArgs {
    /// The note's name (".md" appended if missing).
    #[arg(
        value_name = "NAME",
        required_unless_present_any = ["list", "last"]
    )]
    name: Option<String>,
    #[command(flatten)]
    listed: ListArgs,
    #[command(flatten)]
    pub note: note::NoteArgs,
}

pub fn run(args: AddArgs, opts: &NoteOpts) -> Result<String, String> {
    let rc = Rc::read(&rc::path().map_err(led)?).map_err(led)?;
    let changed = |dir: &Path| {
        let root = vault_root().unwrap_or_else(|_| dir.to_path_buf());
        list::changed(&root, dir, &NOTE)
    };
    if args.name.is_none() {
        let dir = rc.notes_dir(vault_root)?;
        let answer = args.listed.answer(&dir, || changed(&dir), |_| true);
        return answer.unwrap_or_else(|| Err("a note name is required".into())).map_err(led);
    }
    let name = args.name.unwrap_or_default();
    let dir = rc.notes_dir(vault_root)?;
    // No vault, no other note: an absolute notes dir needs none.
    let root = vault_root().ok();
    let found = note::find(root.as_deref(), &dir, &name, opts);
    if let Some(found) = found.map_err(led)? {
        return Ok(found.display().to_string());
    }
    let filename = note::md_name(&name).map_err(led)?;
    note::ensure_named_note(&dir, "", &filename, note::TRIAGE, opts)
        .map(|p| p.display().to_string())
        .map_err(led)
}

/// A relative notes dir lands in the vault, so it must be a valid one.
fn vault_root() -> Result<PathBuf, String> {
    Palace::resolve().map(|p| p.root().to_path_buf())
}

fn led(e: impl std::fmt::Display) -> String {
    format!("note: {e}")
}
