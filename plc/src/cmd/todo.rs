//! `plc todo` — manage week-based todo notes with a "last" pointer.
//!
//! Ports `dn()` (palace.zsh). Todo notes live in `notes/management/todo/`
//! named `todo-<YYYY-Www>.md`, the week starting on `week_start` (see
//! [`week::label`]). A pointer kept on this machine (see [`note::pointer`])
//! records the basename of the note used last. Without one, or with a stale
//! one, the last note is the one of the latest week.
//!
//!   `plc todo -n`         create this week's note, mark it last → its path
//!   `plc todo -l`         list notes newest first, `*` the last → a list
//!   `plc todo -L NAME`    mark NAME (basename) last             → a notice
//!   `plc todo`, `--last`  resolve the last note                 → its path
//!
//! As with every command, `plc` only emits text; the zsh wrapper opens the
//! printed path (for `-n`, `--last` / no-arg) with `$EDITOR` and just echoes
//! the informational output of `-l` / `-L`.

use std::path::Path;

use chrono::Local;
use clap::Args;
use plc_core::{rc, week};

use crate::cmd::list;
use crate::config::Palace;
use crate::note::{self, NoteOpts};

pub(crate) const SUBDIR: &str = "notes/management/todo";

#[derive(Args)]
#[command(mut_args(note::only_new))]
pub struct TodoArgs {
    /// Create a new todo note for the current week and mark it last.
    #[arg(
        short = 'n',
        long = "new",
        conflicts_with_all = ["list", "mark", "last"]
    )]
    new: bool,
    /// List todo notes newest first, the last marked with `*`.
    #[arg(short = 'l', long = "list", conflicts_with_all = ["mark", "last"])]
    list: bool,
    /// Mark NAME (basename) as the last todo note, without opening it.
    #[arg(
        short = 'L',
        long = "mark",
        value_name = "NAME",
        conflicts_with = "last"
    )]
    mark: Option<String>,
    /// Open the last todo note, as no flag does.
    #[arg(long = "last")]
    last: bool,
    #[command(flatten)]
    pub note: note::NoteArgs,
}

pub fn run(
    palace: &Palace,
    args: TodoArgs,
    opts: &NoteOpts,
) -> Result<String, String> {
    let root = palace.root();
    let note_dir = root.join(SUBDIR);
    let pointer = note::pointer(palace, note::LAST_TODO)
        .map_err(|e| format!("todo: {e}"))?;

    if args.new {
        new_note(root, &note_dir, &pointer, opts)
    } else if let Some(file) = args.mark {
        mark_last(&note_dir, &pointer, &file)
    } else if args.list {
        Ok(list_notes(&note_dir, &pointer))
    } else {
        open_last(&note_dir, &pointer)
    }
}

/// `-n`: create this week's note, point "last" at it, return its path.
fn new_note(
    root: &Path,
    note_dir: &Path,
    pointer: &Path,
    opts: &NoteOpts,
) -> Result<String, String> {
    let start = rc::week_start().map_err(|e| format!("todo: {e}"))?;
    let today = Local::now().date_naive();
    let name = format!("todo-{}.md", week::label(today, start));
    let sign = note::SIGNATURE;
    let filed = note::find(Some(note_dir), note_dir, &name, opts)
        .map_err(|e| format!("todo: {e}"))?;
    let path = match filed {
        Some(path) => path,
        None => {
            note::ensure_note(root, SUBDIR, &name, "todo", None, sign, opts)
                .map_err(|e| format!("todo: {e}"))?
        }
    };
    write_pointer(pointer, &list::path_in(note_dir, &path))?;
    Ok(path.display().to_string())
}

/// `-L NAME`: re-point "last" at an existing note, `.md` optional.
fn mark_last(
    note_dir: &Path,
    pointer: &Path,
    name: &str,
) -> Result<String, String> {
    let file =
        list::existing(note_dir, name).map_err(|e| format!("todo: {e}"))?;
    write_pointer(pointer, &file)?;
    Ok(format!("Marked as last: {file}"))
}

/// `-l`: list the notes newest first, marking the "last" one with `*`.
fn list_notes(note_dir: &Path, pointer: &Path) -> String {
    let names = list::within(note_dir);
    let last = last_note(note_dir, pointer, &names);
    format_list(&names, last.as_deref())
}

/// no-arg: resolve the "last" note's path, erroring if there is no note.
fn open_last(note_dir: &Path, pointer: &Path) -> Result<String, String> {
    let names = list::within(note_dir);
    let last = last_note(note_dir, pointer, &names).ok_or_else(|| {
        "todo: no todo notes yet. Run 'plc todo -n' first.".to_string()
    })?;
    Ok(note_dir.join(last).display().to_string())
}

/// The last note: the one the pointer names while it exists, else the one
/// of the latest week, by its file name.
fn last_note(
    note_dir: &Path,
    pointer: &Path,
    names: &[String],
) -> Option<String> {
    note::read_pointer(pointer)
        .filter(|name| note_dir.join(name).is_file())
        .or_else(|| {
            let file = |name: &&String| {
                name.rsplit('/').next().unwrap_or_default().to_string()
            };
            let weeks = names.iter().filter(|n| file(n).starts_with("todo-"));
            weeks.max_by_key(file).cloned()
        })
}

/// Render the listing: `  * <name>` for the last note, `    <name>` otherwise.
fn format_list(names: &[String], last: Option<&str>) -> String {
    names
        .iter()
        .map(|n| {
            if Some(n.as_str()) == last {
                format!("  * {n}")
            } else {
                format!("    {n}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn write_pointer(pointer: &Path, name: &str) -> Result<(), String> {
    note::write_pointer(pointer, name).map_err(|e| format!("todo: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_marks_last() {
        let names = vec!["todo-2026-W24.md".into(), "todo-2026-W25.md".into()];
        let out = format_list(&names, Some("todo-2026-W25.md"));
        assert_eq!(out, "    todo-2026-W24.md\n  * todo-2026-W25.md");
    }

    #[test]
    fn list_no_last() {
        let names = vec!["todo-2026-W24.md".to_string()];
        assert_eq!(format_list(&names, None), "    todo-2026-W24.md");
    }

    #[test]
    fn list_empty() {
        assert_eq!(format_list(&[], Some("x.md")), "");
    }
}
