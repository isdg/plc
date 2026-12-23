//! `plc doctor`'s links section: note names hold no whitespace, and links
//! are written `@name`.
//!
//! Every run of whitespace in a link's target, and in the name of a
//! file the links could reach, becomes one [`SEPARATOR`]. A path, `|alias`,
//! `#heading` or `^block` stays as written. Then each link that can stand
//! bare does ([`plc_core::at::to_bare`]), at the cost of its alias.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use plc_core::at::{self, to_bare, Plain};
use plc_core::{fold_name, links, normalize_target, notes, rename_links};

use crate::config::Palace;

/// Not `+`, which already joins a note to its `--postfix`.
const SEPARATOR: char = '_';

/// `name` with each whitespace run made one [`SEPARATOR`], when it has any.
/// A line break or `[` means an unclosed `[[` swallowed prose: not a name.
fn unspaced(name: &str) -> Option<String> {
    let broken = name.contains(['\n', '\r', '[']);
    if broken || !name.contains(char::is_whitespace) {
        return None;
    }
    let words: Vec<&str> = name.split_whitespace().collect();
    Some(words.join(&SEPARATOR.to_string()))
}

#[derive(Default)]
struct Plan {
    /// Files to move, from → to.
    moves: Vec<(PathBuf, PathBuf)>,
    /// Targets that exist or that two moves share, which stop every move.
    conflicts: Vec<PathBuf>,
    /// Notes whose links change, with their new text.
    notes: Vec<(PathBuf, String)>,
    /// How many links get a new name, and how many get bare.
    renamed: usize,
    bared: usize,
    /// Each link target renamed, from → to.
    names: BTreeSet<(String, String)>,
    /// Each link that loses its alias or heading, with the name it keeps.
    lost: BTreeSet<(String, String)>,
    /// Each link that has to stay in brackets.
    kept: BTreeSet<String>,
    /// Each `@word` that names no note or tag: prose, read as a link.
    words: BTreeSet<String>,
}

impl Plan {
    fn is_empty(&self) -> bool {
        self.moves.is_empty() && self.notes.is_empty()
    }
}

fn plan(root: &Path) -> Plan {
    let mut plan = Plan::default();
    for path in notes::files(root) {
        let name = path.file_name().and_then(|n| n.to_str());
        if let Some(new) = name.and_then(unspaced) {
            plan.moves.push((path.clone(), path.with_file_name(new)));
        }
    }
    let mut known: HashSet<String> = HashSet::new();
    let mut words: Vec<String> = Vec::new();
    let mut taken = HashSet::new();
    plan.conflicts = plan
        .moves
        .iter()
        .filter(|(_, to)| to.exists() || !taken.insert(to.clone()))
        .map(|(_, to)| to.clone())
        .collect();

    for path in notes::walk(root) {
        known.extend(notes::stem(&path).map(fold_name));
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        for link in links(&text) {
            let line = text[..link.range.start].rfind('\n');
            let line = &text[line.map_or(0, |n| n + 1)..];
            let written = &text[link.range.clone()];
            if written.starts_with("[[") {
                known.insert(normalize_target(link.inner));
            } else if written.starts_with('@') && !at::is_entry_head(line) {
                words.push(link.inner.to_string());
            }
        }
        let mut names = Vec::new();
        let plain = Plain::new(&text);
        let (new, n) = rename_links(&text, |link, name| {
            let new = unspaced(name).filter(|_| plain.holds(link))?;
            names.push((name.to_string(), new.clone()));
            Some(new)
        });
        let bared = to_bare(&new);
        plan.names.extend(names);
        plan.renamed += n;
        plan.bared += bared.count;
        plan.lost.extend(bared.lost);
        let broken = |l: &String| l.contains(['\n', '[']);
        plan.kept.extend(bared.kept.into_iter().filter(|l| !broken(l)));
        if n + bared.count > 0 {
            plan.notes.push((path, bared.text));
        }
    }
    words.retain(|w| !known.contains(&normalize_target(w)));
    plan.words.extend(words);
    plan
}

fn apply(plan: &Plan) -> Result<(), String> {
    let err = |e: std::io::Error| format!("links doctor: {e}");
    for (from, to) in &plan.moves {
        fs::rename(from, to).map_err(err)?;
    }
    for (path, text) in &plan.notes {
        let moved = plan.moves.iter().find(|(from, _)| from == path);
        let path = moved.map_or(path, |(_, to)| to);
        rewrite(path, text).map_err(err)?;
    }
    Ok(())
}

/// Write `text` to `path`, keeping its modified time: that dates a note with
/// no stamp.
fn rewrite(path: &Path, text: &str) -> std::io::Result<()> {
    let modified = fs::metadata(path)?.modified()?;
    fs::write(path, text)?;
    let file = fs::File::options().write(true).open(path)?;
    file.set_modified(modified)
}

/// `plc doctor`'s links section: the files and link targets whose names
/// hold whitespace, and the links to write bare. `fix` does both, unless a
/// new name is already taken.
pub fn doctor(palace: &Palace, fix: bool) -> Result<String, String> {
    let root = palace.root();
    let mut plan = plan(root);
    if plan.is_empty() {
        return Ok("\n  Links — all good  OK".to_string());
    }
    let rel =
        |p: &Path| p.strip_prefix(root).unwrap_or(p).display().to_string();
    let mut out = vec![
        String::new(),
        "  Links — names and the @name form".to_string(),
        String::new(),
    ];
    if !plan.moves.is_empty() {
        plan.moves.sort();
        out.push(format!("  ! {} file(s) to rename:", plan.moves.len()));
        for (from, to) in &plan.moves {
            out.push(format!("      {} → {}", rel(from), rel(to)));
        }
    }
    if plan.renamed > 0 {
        out.push(format!("  ! {} link(s) to rename:", plan.renamed));
        for (from, to) in &plan.names {
            out.push(format!("      {from} → {to}"));
        }
    }
    if plan.bared > 0 {
        let what = format!("{} [[link]](s) to write as @link", plan.bared);
        out.push(format!("  ! {what}, in {} note(s)", plan.notes.len()));
    }
    if !plan.lost.is_empty() {
        out.push("  ! an alias or heading is dropped from:".to_string());
        for (from, to) in &plan.lost {
            out.push(format!("      [[{from}]] → @{to}"));
        }
    }
    if !plan.kept.is_empty() {
        out.push("  · left in brackets, @ can't hold them there:".to_string());
        out.extend(plan.kept.iter().map(|l| format!("      [[{l}]]")));
    }
    if !plan.words.is_empty() {
        out.push("  · read as links, though they name no note:".to_string());
        out.extend(plan.words.iter().map(|w| format!("      @{w}")));
    }
    for to in &plan.conflicts {
        out.push(format!("  ! {} already taken", rel(to)));
    }
    out.push(String::new());
    if !plan.conflicts.is_empty() {
        let first = "  nothing changed: move or merge what is taken first";
        out.push(first.to_string());
    } else if fix {
        apply(&plan)?;
        out.push("  fixed: rewrote the files and links".to_string());
    } else {
        out.push("  run `plc doctor --fix` to apply this".to_string());
    }
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_runs_become_one_separator() {
        assert_eq!(unspaced("foo bar").as_deref(), Some("foo_bar"));
        assert_eq!(unspaced("a  b\tc").as_deref(), Some("a_b_c"));
        assert_eq!(unspaced("Дар  речи.md").as_deref(), Some("Дар_речи.md"));
        assert_eq!(unspaced("nb\u{a0}sp").as_deref(), Some("nb_sp"));
        assert_eq!(unspaced("foo_bar"), None);
    }

    #[test]
    fn swallowed_prose_is_no_name() {
        assert_eq!(unspaced("todo\n- [[x"), None);
        assert_eq!(unspaced("a [[b"), None);
    }
}
