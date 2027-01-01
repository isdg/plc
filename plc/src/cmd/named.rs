//! The kinds of note named by hand, `plc note` and `plc murmur`.
//!
//!   `plc <kind> NAME`     create/resolve NAME (".md" appended) → its path
//!   `plc <kind> -n NAME`  the same, as a flag
//!   `plc <kind> -l`       list the notes, the last changed first → a list
//!   `plc <kind> --last`   resolve the note changed last → its path
//!
//! A new note is seeded with the stamp line, the kind's tag and its name as
//! typed; in its file name each run of spaces is one `_`. A
//! note of that name anywhere in the vault, matched as links match names, is
//! kept and its path printed.

use std::path::{Path, PathBuf};

use clap::Args;
use plc_core::kind::{Kind, NOTE};

use crate::cmd::list::{self, ListArgs};
use crate::config::Palace;
use crate::note::{self, NoteOpts};

#[derive(Args)]
pub struct NamedArgs {
    /// The note's name (".md" appended if missing).
    #[arg(value_name = "NAME", conflicts_with = "new")]
    name: Option<String>,
    /// The name, as a flag.
    #[arg(short = 'n', long = "new", value_name = "NAME")]
    new: Option<String>,
    #[command(flatten)]
    listed: ListArgs,
    #[command(flatten)]
    pub note: note::NoteArgs,
}

pub fn run(
    kind: &'static Kind,
    args: NamedArgs,
    opts: &NoteOpts,
) -> Result<String, String> {
    let err = |e: String| format!("{}: {e}", kind.name);
    let dir = kind.dir(vault_root)?;
    // No vault, no other note: an absolute notes dir needs none.
    let root = vault_root().ok();
    let listed = || match kind {
        // Its dir may hold those of other kinds.
        &NOTE => {
            let root = root.as_deref().unwrap_or(&dir);
            Ok(list::changed(root, &dir, kind))
        }
        _ => list::within(&dir),
    };
    if let Some(answer) = args.listed.answer(&dir, listed, |_| true) {
        return answer.map_err(err);
    }
    let name = args.name.or(args.new).ok_or_else(|| {
        err("a note name is required (or pass -l to list)".to_string())
    })?;
    make(kind, root.as_deref(), &dir, &name, opts)
        .map(|path| path.display().to_string())
        .map_err(err)
}

fn make(
    kind: &Kind,
    root: Option<&Path>,
    dir: &Path,
    name: &str,
    opts: &NoteOpts,
) -> Result<PathBuf, String> {
    if let Some(found) = note::find(root, dir, name, opts)? {
        return Ok(found);
    }
    let filename = note::md_name(name)?;
    note::ensure_named_note(dir, "", &filename, name, kind.tag, opts)
        .map_err(|e| e.to_string())
}

/// The vault, which has to be a valid one.
fn vault_root() -> Result<PathBuf, String> {
    Palace::resolve().map(|p| p.root().to_path_buf())
}
