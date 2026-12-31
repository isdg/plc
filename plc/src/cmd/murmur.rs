//! `plc murmur` — manage free-form "murmur" notes.
//!
//! Ports the file half of `tg()` (palace.zsh). Notes live in
//! `notes/me/writing/murmur/`.
//!
//!   `plc murmur -l`          list notes newest-first → zsh pipes to fzf
//!   `plc murmur -n NAME`     create/resolve NAME (".md" appended) → prints path
//!   `plc murmur NAME`        same, positional form
//!
//! A note of that name elsewhere in the vault is opened, not cloned.
//!
//! The interactive name prompt and the fzf picker stay in the zsh wrapper;
//! this command is non-interactive and only emits text.

use clap::Args;
use plc_core::shot::MURMUR;

use crate::cmd::list;
use crate::config::Palace;
use crate::note::{self, NoteOpts};

pub(crate) use plc_core::shot::MURMURS as SUBDIR;

#[derive(Args)]
pub struct MurmurArgs {
    /// List murmur notes newest-first (zsh pipes this through fzf).
    #[arg(short = 'l', long = "list", exclusive = true)]
    list: bool,
    /// Resolve the note changed last, creating none.
    #[arg(long = "last", exclusive = true)]
    last: bool,
    /// Name of the note to create/resolve (".md" appended if missing).
    #[arg(short = 'n', long = "new", value_name = "NAME")]
    name: Option<String>,
    /// Positional note name (alternative to -n NAME).
    #[arg(value_name = "NAME", conflicts_with = "name")]
    positional: Option<String>,
    #[command(flatten)]
    pub note: note::NoteArgs,
}

pub fn run(
    palace: &Palace,
    args: MurmurArgs,
    opts: &NoteOpts,
) -> Result<String, String> {
    let note_dir = palace.root().join(SUBDIR);
    if args.list {
        return Ok(list::within(&note_dir).join("\n"));
    }

    if args.last {
        let newest = list::within(&note_dir);
        let last = newest.first().ok_or("murmur: no note yet")?;
        return Ok(note_dir.join(last).display().to_string());
    }

    let name = args
        .name
        .or(args.positional)
        .ok_or_else(|| "murmur: a note name is required (or pass -l to list)".to_string())?;
    let found = note::find(Some(palace.root()), &note_dir, &name, opts)
        .map_err(|e| format!("murmur: {e}"))?;
    if let Some(found) = found {
        return Ok(found.display().to_string());
    }
    let filename =
        note::md_name(&name).map_err(|e| format!("murmur: {e}"))?;
    note::ensure_named_note(palace.root(), SUBDIR, &filename, MURMUR, opts)
        .map(|p| p.display().to_string())
        .map_err(|e| format!("murmur: {e}"))
}
