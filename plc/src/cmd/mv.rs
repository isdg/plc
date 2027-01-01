//! `plc mv` — rename a note and each link to it.

use std::fs;
use std::path::{Path, PathBuf};

use clap::Args;
use plc_core::rename::{self, Rename};
use plc_core::{kind, note, notes};

use crate::config::Palace;

#[derive(Args)]
pub struct MvArgs {
    /// Only say what would change.
    #[arg(short = 'n', long = "dry-run")]
    dry_run: bool,
    /// The note, by its name or a path to it.
    #[arg(value_name = "NOTE")]
    note: String,
    /// Its new name; it stays in its dir.
    #[arg(value_name = "NAME")]
    name: String,
}

pub fn run(palace: &Palace, args: MvArgs) -> Result<String, String> {
    answer(palace, &args).map_err(|e| format!("mv: {e}"))
}

fn answer(palace: &Palace, args: &MvArgs) -> Result<String, String> {
    let root = palace.root();
    let from = note::named(root, &args.note)?
        .ok_or_else(|| format!("no such note: {}", args.note))?;
    let mut unread = Vec::new();
    let texts = notes::walk(root).map(|path| {
        // One that can't be read still holds its name.
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(_) => {
                unread.push(path.clone());
                String::new()
            }
        };
        (path, text)
    });
    let mut plan = rename::plan(root, kind::kinds(), &from, &args.name, texts)?;
    if args.dry_run {
        return Ok(preview(root, &plan, &unread));
    }
    plan.apply()?;
    // What is left in the note itself is at its new path now.
    let places = plan.kept.iter_mut().map(|(path, _)| path);
    for path in places.chain(&mut unread).filter(|path| **path == from) {
        path.clone_from(&plan.to);
    }
    note::repoint(palace, &plan.from, &plan.to)
        .map_err(|e| format!("renamed, but not as the last note: {e}"))?;
    eprintln!("{}", summary(root, &plan, &unread));
    Ok(plan.to.display().to_string())
}

fn summary(root: &Path, plan: &Rename, unread: &[PathBuf]) -> String {
    let held = plan.changes.iter().filter(|change| change.links > 0);
    let (links, held) = (plan.links(), held.count());
    let mut lines = vec![format!("{links} link(s) in {held} note(s)")];
    lines.extend(asides(root, plan, unread));
    lines.join("\n")
}

fn shown(root: &Path, path: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).display().to_string()
}

fn preview(root: &Path, plan: &Rename, unread: &[PathBuf]) -> String {
    let shown = |path: &Path| shown(root, path);
    let mut lines =
        vec![format!("{} → {}", shown(&plan.from), shown(&plan.to))];
    let held = plan.changes.iter().filter(|change| change.links > 0);
    lines.extend(held.map(|change| {
        format!("{:>6}  {}", change.links, shown(&change.path))
    }));
    lines.extend(asides(root, plan, unread));
    lines.join("\n")
}

/// What a rename does besides, and the places it leaves to do by hand.
fn asides(root: &Path, plan: &Rename, unread: &[PathBuf]) -> Vec<String> {
    let mut lines = Vec::new();
    if plan.met > 0 {
        let name = notes::stem(&plan.to).unwrap_or_default();
        let met = plan.met;
        lines.push(format!("{met} link(s) said {name} before"));
    }
    if !plan.kept.is_empty() {
        let kept = plan.kept.len();
        let what = "left: a ledger's name, code, or in other markup";
        lines.push(format!("{kept} {what}"));
        lines.extend(plan.kept.iter().map(|(path, line)| {
            format!("        {}:{line}", shown(root, path))
        }));
    }
    if !unread.is_empty() {
        let n = unread.len();
        lines.push(format!("{n} note(s) not read, nor their links"));
        let rows = unread.iter().map(|path| shown(root, path));
        lines.extend(rows.map(|path| format!("        {path}")));
    }
    lines
}
