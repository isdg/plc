//! `plc shot` — take a timestamped snapshot and print the note it went to.
//!
//! A shot is a block in today's daily note, or with `-w` this week's: its
//! stamp, then its text. It is a file, `<%Y-%m-%dT%H.%M>.md`, tagged
//! `shots`, with `-n`, `-H` (a block needs its stamp), a `+ledger` postfix
//! or `-p/--path`, which names its dir (created if absent):
//!   * omitted        → beside the note the block would go to
//!   * `@notes/inbox` → the vault root
//!   * any other path → used as-is if absolute, else relative to the cwd
//!
//! Only a filesystem `-p` does without the vault.
//!
//! `-i/--inline TEXT` gives the text inline (in a file, in place of the
//! `[[shots]]` tag). `--no-header` drops the stamp; the two are independent,
//! so `--no-header` alone creates an empty note and `-i … --no-header`
//! writes just the text.

use std::cmp::Reverse;
use std::env;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use clap::Args;
use plc_core::{dated, shot};

use crate::cmd::{daily, fold};
use crate::config::Palace;
use crate::note::{self, NoteOpts};

#[derive(Args)]
pub struct ShotArgs {
    /// Write a file into this directory instead, created if absent.
    /// A leading `@` resolves against the vault root (e.g. `@notes/inbox`);
    /// any other path is relative to the current directory (or absolute).
    #[arg(short = 'p', long = "path", value_name = "PATH")]
    path: Option<String>,
    /// Go to this week's note, or beside it, rather than today's.
    #[arg(short = 'w', long = "weekly", conflicts_with = "path")]
    weekly: bool,
    /// Make a file of the shot rather than a block in the note.
    #[arg(short = 'n', long = "new")]
    new: bool,
    /// Inline text, written under the stamp; in a file, in place of the
    /// `[[shots]]` tag.
    #[arg(short = 'i', long = "inline", value_name = "TEXT")]
    inline: Option<String>,
    /// Make a file with no stamp header: an empty note, or with `-i` just
    /// the inline text.
    #[arg(short = 'H', long = "no-header")]
    no_header: bool,
    /// Resolve the note the last shot went to instead of taking one: with
    /// `-w` the last weekly one, with `-p` the last file in its dir.
    #[arg(
        long = "last",
        conflicts_with_all = [
            "inline", "new", "no_header", "postfix", "tag",
        ]
    )]
    last: bool,
    /// With `--last`, print `<line><TAB><path>`: the line the shot starts
    /// on, for the shell to open the note at.
    #[arg(long = "line", requires = "last")]
    line: bool,
    #[command(flatten)]
    pub note: note::NoteArgs,
}

pub fn run(args: ShotArgs, opts: &NoteOpts) -> Result<String, String> {
    let shown = |p: PathBuf| p.display().to_string();
    if let Some(path) = args.path.as_deref() {
        let dir = target_dir(path)?;
        if args.last {
            let found = fold::newest(&dir).map_err(|e| format!("shot: {e}"))?;
            return shown_last(found.ok_or_else(none_yet)?, None, args.line);
        }
        return file(&dir, &args, Local::now(), opts)
            .map(shown)
            .map_err(|e| format!("shot: {e}"));
    }
    let palace = Palace::resolve()?;
    if args.last {
        let (path, stamp) = last(&palace, args.weekly)?;
        return shown_last(path, stamp.as_deref(), args.line);
    }
    take(&palace, &args, opts).map(shown)
}

/// Take a shot into the vault, as a block or a file, and record where.
fn take(
    palace: &Palace,
    args: &ShotArgs,
    opts: &NoteOpts,
) -> Result<PathBuf, String> {
    let err = |e: String| format!("shot: {e}");
    if !(args.new || args.no_header || opts.is_ledger()) {
        let text = args.inline.as_deref();
        return shot::leave(palace, args.weekly, text, opts).map_err(err);
    }
    let target = shot::target(args.weekly).map_err(err)?;
    let dir = palace.root().join(&target.subdir);
    file(&dir, args, Local::now(), opts)
        .and_then(|path| {
            if !opts.is_ledger() {
                shot::record(palace, args.weekly, &path)?;
            }
            Ok(path)
        })
        .map_err(|e| err(e.to_string()))
}

/// Write the shot taken `now` as a file in `dir`. A file is named by the
/// minute, so one may hold a shot already: the text then goes below it.
fn file(
    dir: &Path,
    args: &ShotArgs,
    now: DateTime<Local>,
    opts: &NoteOpts,
) -> std::io::Result<PathBuf> {
    let filename = now.format("%Y-%m-%dT%H.%M.md").to_string();
    let sign = note::SIGNATURE;
    let (blank, path) = note::would_create(dir, "", &filename, opts);
    if let (false, Some(text)) = (blank, args.inline.as_deref()) {
        if args.no_header {
            note::append_text(&path, text)?;
        } else {
            note::leave_block(&path, "shots", None, Some(text), opts)?;
        }
        return Ok(path);
    }
    // The plain shot (stamp + `[[shots]]` tag) is the seeded default; any
    // `-i`/`--no-header` combination assembles its own body instead.
    match (args.inline.as_deref(), args.no_header) {
        (None, false) => {
            note::ensure_note(dir, "", &filename, "shots", None, sign, opts)
        }
        (inline, no_header) => {
            let stamp = opts.stamp_line(sign);
            let body = build_body(&stamp, opts.tag(), inline, !no_header);
            note::ensure_file(dir, "", &filename, &body, opts)
        }
    }
}

/// The note the last shot went to, the last weekly one if `weekly`: the one
/// recorded while it exists, with the shot's stamp line, else the newest
/// shot file.
fn last(
    palace: &Palace,
    weekly: bool,
) -> Result<(PathBuf, Option<String>), String> {
    let err = |e: std::io::Error| format!("shot: {e}");
    if let Some(found) = shot::recorded(palace, weekly).map_err(err)? {
        return Ok(found);
    }
    let root = palace.root();
    let found = if weekly {
        fold::newest(&root.join(dated::WEEKLY))
    } else {
        newest_daily(&root.join(dated::DAILY))
    };
    Ok((found.map_err(err)?.ok_or_else(none_yet)?, None))
}

/// What `--last` prints for the note at `path`, with `line` the line of the
/// shot stamped `stamp` too.
fn shown_last(
    path: PathBuf,
    stamp: Option<&str>,
    line: bool,
) -> Result<String, String> {
    let shown = path.display();
    if !line {
        return Ok(shown.to_string());
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("shot: {shown}: {e}"))?;
    Ok(format!("{}\t{shown}", shot::line(&text, stamp)))
}

fn none_yet() -> String {
    "shot: no shot yet".to_string()
}

/// The shot taken last in the `YYYY/MM` dirs of the daily `tree`.
fn newest_daily(tree: &Path) -> std::io::Result<Option<PathBuf>> {
    let mut years = daily::numbered(tree, 4)?;
    years.sort_by_key(|(_, n)| Reverse(*n));
    for (year, _) in years {
        let mut months = daily::numbered(&tree.join(&year), 2)?;
        months.sort_by_key(|(_, n)| Reverse(*n));
        for (month, _) in months {
            let dir = tree.join(&year).join(month);
            if let Some(shot) = fold::newest(&dir)? {
                return Ok(Some(shot));
            }
        }
    }
    Ok(None)
}

/// Assemble the note body from a stamp, an optional tag and inline text, and
/// whether to keep the header, the stamp and the tag. A blank line follows
/// the stamp; each present piece ends in a newline (none → empty file).
fn build_body(
    stamp: &str,
    tag: Option<&str>,
    inline: Option<&str>,
    header: bool,
) -> String {
    let tag = tag.filter(|_| header).map(|tag| format!("[[{tag}]]"));
    let below: Vec<&str> = tag.as_deref().into_iter().chain(inline).collect();
    let below: String = below.iter().map(|l| format!("{l}\n")).collect();
    match (header, below.is_empty()) {
        (true, true) => format!("{stamp}\n"),
        (true, false) => format!("{stamp}\n\n{below}"),
        (false, _) => below,
    }
}

/// The directory `-p` names: an `@`-prefixed value is under the vault root;
/// anything else is on the filesystem, relative to the cwd (or used as-is
/// when absolute). Only the former resolves the vault.
fn target_dir(path: &str) -> Result<PathBuf, String> {
    if let Some(rest) = path.strip_prefix('@') {
        return Ok(Palace::resolve()?.root().join(rest.trim_matches('/')));
    }
    let cwd = env::current_dir().map_err(|e| format!("shot: {e}"))?;
    Ok(join_fs(&cwd, path))
}

/// A filesystem `-p` value: used as-is when absolute, else joined onto `cwd`.
fn join_fs(cwd: &Path, path: &str) -> PathBuf {
    let pb = PathBuf::from(path);
    if pb.is_absolute() {
        pb
    } else {
        cwd.join(pb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_path_joins_cwd() {
        assert_eq!(
            join_fs(Path::new("/home/u"), "notes"),
            Path::new("/home/u/notes")
        );
    }

    #[test]
    fn absolute_path_used_as_is() {
        assert_eq!(join_fs(Path::new("/home/u"), "/tmp/x"), Path::new("/tmp/x"));
    }

    #[test]
    fn body_header_and_text() {
        let body = |tag| build_body("isg 2026", tag, Some("note"), true);
        assert_eq!(body(None), "isg 2026\n\nnote\n");
        assert_eq!(body(Some("pr")), "isg 2026\n\n[[pr]]\nnote\n");
    }

    #[test]
    fn body_header_only() {
        assert_eq!(build_body("isg 2026", None, None, true), "isg 2026\n");
    }

    #[test]
    fn body_text_only() {
        for tag in [None, Some("pr")] {
            let body = build_body("isg 2026", tag, Some("note"), false);
            assert_eq!(body, "note\n");
        }
    }

    #[test]
    fn body_empty_when_no_header_no_text() {
        assert_eq!(build_body("isg 2026", None, None, false), "");
    }
}
