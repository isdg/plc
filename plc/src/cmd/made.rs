//! The kinds of note plc names itself: `plc todo` by the week, `plc isg` by
//! number.
//!
//!   `plc <kind>`, `--last`  resolve the last note               → its path
//!   `plc <kind> NAME`       resolve that one, there already     → its path
//!   `plc <kind> -n`         create this week's note, or the next → its path
//!   `plc <kind> -n -f [N]`  follow up note N, or the last → isg<N><letter>
//!   `plc <kind> -l`         list the notes, the last changed first, `*` the
//!                           last                                 → a list
//!   `plc <kind> -L NAME`    mark NAME last                       → a notice
//!
//! The last note is the one made or opened by name last, recorded on this
//! machine (see [`note::pointer`]). Without a pointer, or with a stale one, it
//! is the one of the latest week, or the numbered one changed last.

use std::path::{Path, PathBuf};

use chrono::Local;
use clap::Args;
use plc_core::kind::{Kind, Naming};
use plc_core::{index, notes, rc, week};

use crate::cmd::list;
use crate::config::Palace;
use crate::note::{self, NoteOpts};

#[derive(Args)]
#[command(mut_args(|arg| match arg.get_id().as_str() {
    "postfix" | "tag" => note::only_new(arg).conflicts_with("name"),
    _ => arg,
}))]
pub struct MadeArgs {
    /// Create the next note, or this week's, and mark it last.
    #[arg(
        short = 'n',
        long = "new",
        conflicts_with_all = ["name", "list", "mark", "last"]
    )]
    new: bool,
    /// List the notes newest first, the last marked with `*`.
    #[arg(
        short = 'l',
        long = "list",
        conflicts_with_all = ["name", "mark", "last"]
    )]
    list: bool,
    /// Mark NAME as the last note, without opening it.
    #[arg(
        short = 'L',
        long = "mark",
        value_name = "NAME",
        conflicts_with_all = ["name", "last"]
    )]
    mark: Option<String>,
    /// Open the last note, as no flag does.
    #[arg(long = "last", conflicts_with = "name")]
    last: bool,
    /// Open an existing note by name (".md" appended if missing).
    #[arg(value_name = "NAME")]
    name: Option<String>,
    #[command(flatten)]
    pub note: note::NoteArgs,
}

/// [`MadeArgs`] for numbered notes, which can be followed up.
#[derive(Args)]
pub struct IndexArgs {
    #[command(flatten)]
    pub made: MadeArgs,
    /// With --new: follow up note INDEX (or the last note's) with the next
    /// letter suffix → isg<INDEX>a, isg<INDEX>b, …
    #[arg(
        short = 'f',
        long = "follow",
        value_name = "INDEX",
        num_args = 0..=1,
        requires = "new",
        // clap waives a requirement that conflicts with a flag given.
        conflicts_with_all = ["name", "list", "mark", "last"]
    )]
    pub follow: Option<Option<u64>>,
}

pub fn run(
    kind: &Kind,
    args: MadeArgs,
    follow: Option<Option<u64>>,
    opts: &NoteOpts,
) -> Result<String, String> {
    let palace = Palace::resolve()?;
    answer(kind, &palace, args, follow, opts)
        .map_err(|e| format!("{}: {e}", kind.name))
}

fn answer(
    kind: &Kind,
    palace: &Palace,
    args: MadeArgs,
    follow: Option<Option<u64>>,
    opts: &NoteOpts,
) -> Result<String, String> {
    let dir = palace.root().join(kind.subdir);
    let pointer = note::pointer(palace, &format!("last-{}", kind.name))
        .map_err(|e| e.to_string())?;
    let point = |name: &str| {
        note::write_pointer(&pointer, name).map_err(|e| e.to_string())
    };
    let names = list::names(&dir)?;
    if let Some(name) = args.mark {
        let file = list::existing(&dir, &name)?;
        point(&file)?;
        return Ok(format!("Marked as last: {file}"));
    }

    let last = last(kind, &dir, &pointer, &names);
    if args.list {
        return Ok(list::marked(&names, last.as_deref()));
    }
    let file = if args.new {
        next(kind, &names, last.as_deref(), follow)?
    } else if let Some(name) = args.name {
        list::existing(&dir, &name)?
    } else {
        let name = kind.name;
        let last = last.ok_or_else(|| {
            format!("no {name} notes yet. Run 'plc {name} -n' first.")
        })?;
        // Not recorded: the note of a later week is the last once there.
        if kind.naming == Naming::Week {
            return Ok(dir.join(last).display().to_string());
        }
        last
    };
    let path = make(kind, &dir, &file, opts)?;
    point(&list::path_in(&dir, &path))?;
    Ok(path.display().to_string())
}

/// The file of the note `-n` makes.
fn next(
    kind: &Kind,
    names: &[String],
    last: Option<&str>,
    follow: Option<Option<u64>>,
) -> Result<String, String> {
    if kind.naming == Naming::Week {
        let today = Local::now().date_naive();
        let week = week::label(today, rc::week_start()?);
        return Ok(format!("{}-{week}.md", kind.name));
    }
    let Some(base) = follow else {
        return Ok(index::next(kind.name, names));
    };
    let base = base
        .or_else(|| index::base_of(kind.name, last?))
        .ok_or("no note to follow up")?;
    Ok(index::follow_up(kind.name, names, base))
}

/// The note `file` in `dir`, or the one of that name in a dir there, seeded
/// if it is neither.
fn make(
    kind: &Kind,
    dir: &Path,
    file: &str,
    opts: &NoteOpts,
) -> Result<PathBuf, String> {
    if let Some(filed) = note::find(Some(dir), dir, file, opts)? {
        return Ok(filed);
    }
    // A numbered note signs its header with its own name: `isg20 <date>`.
    let sign = match kind.naming {
        Naming::Index => notes::stem(Path::new(file)).unwrap_or(file),
        _ => note::SIGNATURE,
    };
    note::ensure_note(dir, "", file, kind.tag, None, sign, opts)
        .map_err(|e| e.to_string())
}

/// The last note: the one the pointer names while it exists, else the one
/// of the latest week, by its file name, or the numbered one changed last.
fn last(
    kind: &Kind,
    dir: &Path,
    pointer: &Path,
    names: &[String],
) -> Option<String> {
    let there = |name: &String| {
        let path = dir.join(name);
        notes::is_note(dir, &path) && path.is_file()
    };
    note::read_pointer(pointer).filter(there).or_else(|| {
        if kind.naming != Naming::Week {
            return names.first().cloned();
        }
        let led = format!("{}-", kind.name);
        let file = |name: &&String| {
            name.rsplit('/').next().unwrap_or_default().to_string()
        };
        let weeks = names.iter().filter(|name| file(name).starts_with(&led));
        weeks.max_by_key(file).cloned()
    })
}
