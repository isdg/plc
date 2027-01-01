//! Where the ledgers are: in a tree of their own. Before 0.1.49 they were
//! in that of the daily notes, so [`check`] has every command wait until
//! `plc doctor --fix` has moved those: a day's transactions would be split
//! over two files, or left out of a total.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use plc_core::dated::DAILY;
use plc_core::{fold_name, lone_link, notes};
use walkdir::WalkDir;

/// The ledgers, each in its `<YYYY>/<MM>` subdir.
pub const LEDGER: &str = "notes/management/ledger";

/// A ledger among the daily notes.
struct Left {
    /// Its path there.
    rel: PathBuf,
    /// Whether it says anything: a total would miss it.
    holds: bool,
    /// Whether [`LEDGER`] has one of this path too.
    is_taken: bool,
}

/// The ledgers still among the daily notes of the vault at `root`. What
/// can't be read may be one, so it is an error.
fn left(root: &Path) -> Result<Vec<Left>, String> {
    let daily = root.join(DAILY);
    if !plc_ledger::is_there(&daily)? {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for entry in WalkDir::new(&daily).sort_by_file_name() {
        let entry = entry.map_err(|e| format!("ledger: {e}"))?;
        let path = entry.path();
        if !entry.file_type().is_file() || !is_named_ledger(path) {
            continue;
        }
        let text = fs::read(path)
            .map_err(|e| format!("ledger: {}: {e}", path.display()))?;
        let text = String::from_utf8_lossy(&text);
        let holds = says_something(&text);
        if holds || text.lines().any(is_tag) {
            let rel = path_in(&daily, path);
            let is_taken = is_taken(&root.join(LEDGER).join(&rel));
            found.push(Left { rel, holds, is_taken });
        }
    }
    Ok(found)
}

fn is_named_ledger(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| name.ends_with("+ledger.md"))
}

/// Whether `text` is more than a new note is seeded with: a stamp, which a
/// transaction's line reads as too, then tags.
fn says_something(text: &str) -> bool {
    let mut lines = text.lines().peekable();
    let is_entry = |line: &str| line.trim_start().starts_with('$');
    lines.next_if(|l| !is_entry(l) && notes::stamp(l).is_some());
    let mut below = lines.filter(|line| !line.trim().is_empty());
    below.any(|line| lone_link(line).is_none())
}

/// Whether `line` is the tag a ledger is seeded with. `plc daily -x ledger`
/// leaves a note of that name too, with a tag of its own.
fn is_tag(line: &str) -> bool {
    lone_link(line).is_some_and(|tag| fold_name(tag) == "ledger")
}

fn is_taken(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn path_in(dir: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(dir).unwrap_or(path).to_path_buf()
}

fn count(ledgers: usize) -> String {
    match ledgers {
        1 => "1 ledger is".to_string(),
        n => format!("{n} ledgers are"),
    }
}

/// Refuse to go on while a ledger that says something is among the daily
/// notes.
pub fn check(root: &Path) -> Result<(), String> {
    let held: Vec<Left> =
        left(root)?.into_iter().filter(|ledger| ledger.holds).collect();
    let movable = held.iter().filter(|ledger| !ledger.is_taken).count();
    match (&held[..], movable) {
        ([], _) => Ok(()),
        ([first, ..], 0) => Err(format!(
            "ledger: {} is in {DAILY} and in {LEDGER}: \
             merge it into the one there, then delete it",
            first.rel.display()
        )),
        (_, n) => Err(format!(
            "ledger: {} still in {DAILY}: run plc doctor --fix to move {}",
            count(n),
            if n == 1 { "it" } else { "them" },
        )),
    }
}

/// What `plc doctor` has to say of where the ledgers are, if anything, and
/// whether it moved some: with `fix`, all but those whose place is taken.
pub fn doctor(root: &Path, fix: bool) -> Result<(String, bool), String> {
    let (taken, movable): (Vec<_>, Vec<_>) =
        left(root)?.into_iter().partition(|ledger| ledger.is_taken);
    for Left { rel, .. } in movable.iter().filter(|_| fix) {
        move_one(root, rel)
            .map_err(|e| format!("ledger: {DAILY}/{}: {e}", rel.display()))?;
    }
    let taken: Vec<_> = taken.into_iter().map(|ledger| ledger.rel).collect();
    let strays = strays(root);
    let listed = |paths: &[PathBuf]| {
        let rows = paths.iter().map(|p| format!("      {}", p.display()));
        rows.collect::<Vec<_>>()
    };
    let mut lines = Vec::new();
    match (movable.len(), fix) {
        (0, _) => {}
        (n, true) => lines.push(format!("  fixed: moved {n} to {LEDGER}")),
        (n, false) => lines.extend([
            format!("  ! {} in {DAILY},", count(n)),
            format!("      not in {LEDGER}, and plc ledger waits"),
            "      move them: plc doctor --fix".to_string(),
        ]),
    }
    if !taken.is_empty() {
        lines.push(format!("  ! in {LEDGER} too, so left:"));
        let how = "merge each into the one there, then delete it";
        lines.push(format!("      {how}"));
        lines.extend(listed(&taken));
    }
    if !strays.is_empty() {
        lines.push(format!("  ! outside {LEDGER}, so plc ledger reads none:"));
        lines.extend(listed(&strays));
    }
    if lines.is_empty() {
        return Ok((String::new(), false));
    }
    let head = "\n  Doctor — where the ledgers are\n";
    let text = format!("{head}\n{}\n", lines.join("\n"));
    Ok((text, fix && !movable.is_empty()))
}

/// Move the ledger `rel`, which renaming would put in place of another that
/// came there meanwhile.
fn move_one(root: &Path, rel: &Path) -> io::Result<()> {
    let to = root.join(LEDGER).join(rel);
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    if is_taken(&to) {
        return Err(ErrorKind::AlreadyExists.into());
    }
    fs::rename(root.join(DAILY).join(rel), to)
}

/// The notes of the vault named as ledgers but in neither tree.
fn strays(root: &Path) -> Vec<PathBuf> {
    let trees = [LEDGER, DAILY].map(|dir| root.join(dir));
    let mut found: Vec<PathBuf> = notes::walk(root)
        .filter(|path| is_named_ledger(path))
        .filter(|path| !trees.iter().any(|tree| path.starts_with(tree)))
        .map(|path| path_in(root, &path))
        .collect();
    found.sort();
    found
}
