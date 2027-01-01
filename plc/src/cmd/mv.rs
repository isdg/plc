//! `plc mv` — rename a note and each link to it.

use std::fs;
use std::path::Path;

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
    let texts = notes::walk(root).filter_map(|path| {
        // One that can't be read still holds its name.
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(_) if path != from => String::new(),
            Err(_) => return None,
        };
        Some((path, text))
    });
    let plan = rename::plan(root, kind::kinds(), &from, &args.name, texts)?;
    if args.dry_run {
        return Ok(preview(root, &plan));
    }
    plan.apply()?;
    note::repoint(palace, &plan.from, &plan.to)
        .map_err(|e| format!("renamed, but not as the last note: {e}"))?;
    eprintln!("{}", summary(&plan));
    Ok(plan.to.display().to_string())
}

fn summary(plan: &Rename) -> String {
    let held = plan.changes.iter().filter(|change| change.links > 0);
    let (links, held) = (plan.links(), held.count());
    let mut lines = vec![format!("{links} link(s) in {held} note(s)")];
    lines.extend(asides(plan));
    lines.join("\n")
}

fn preview(root: &Path, plan: &Rename) -> String {
    let shown = |path: &Path| {
        path.strip_prefix(root).unwrap_or(path).display().to_string()
    };
    let mut lines =
        vec![format!("{} → {}", shown(&plan.from), shown(&plan.to))];
    let held = plan.changes.iter().filter(|change| change.links > 0);
    lines.extend(held.map(|change| {
        format!("{:>6}  {}", change.links, shown(&change.path))
    }));
    lines.extend(asides(plan));
    lines.extend(
        plan.kept
            .iter()
            .map(|(path, line)| format!("        {}:{line}", shown(path))),
    );
    lines.join("\n")
}

/// What a rename does besides, or leaves.
fn asides(plan: &Rename) -> Vec<String> {
    let mut lines = Vec::new();
    if plan.met > 0 {
        let name = notes::stem(&plan.to).unwrap_or_default();
        let met = plan.met;
        lines.push(format!("{met} link(s) said {name} before"));
    }
    if !plan.kept.is_empty() {
        let kept = plan.kept.len();
        lines.push(format!("{kept} left, in ledger entries or code"));
    }
    lines
}
