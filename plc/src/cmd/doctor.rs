//! `plc doctor` — vault health check.
//!
//! A single place to diagnose a vault and propose (or, with `--fix`, apply) safe
//! repairs. It runs *without* a resolved vault so it can diagnose a missing or
//! broken config. Three sections: the `.plcrc` config, the ledger
//! `.plc/config`, then whitespace in link and file names.
//! Structured to grow (orphan nodes, stale pointers, broken links, …).

use std::path::Path;

use clap::Args;
use plc_core::rc::{self, Rc};

use crate::cmd::{ledger, links, plugin};
use crate::config::Palace;

#[derive(Args)]
pub struct DoctorArgs {
    /// Apply the safe repairs each section proposes, instead of only reporting.
    #[arg(long = "fix")]
    fix: bool,
}

pub fn run(args: DoctorArgs) -> Result<String, String> {
    let mut out = vec![config_section()];
    // Ledger checks need a valid vault; skip (with a note) when it doesn't resolve.
    match Palace::resolve() {
        Ok(palace) => {
            out.push(ledger::doctor(&palace, args.fix)?);
            out.push(links::doctor(&palace, args.fix)?);
            out.extend(plugin::doctor(args.fix));
        }
        Err(e) => {
            let what = "Ledger, links, plugins";
            out.push(format!("\n  {what} — skipped ({e})"));
        }
    }
    Ok(out.join("\n"))
}

/// Check `.plcrc` (see [`rc`]), then that the vault and its state dir
/// resolve.
fn config_section() -> String {
    let mut lines = vec![String::new()];
    match rc::path() {
        Ok(path) => {
            let shown = rc::tilde(&path);
            lines.push(format!("  Doctor — config ({shown})"));
            lines.push(String::new());
            lines.extend(rc_findings(&path, &shown));
            lines.extend(plugin_findings());
        }
        Err(e) => {
            lines.extend(["  Doctor — config".to_string(), String::new()]);
            lines.push(format!("  ! {e}"));
        }
    }
    match Palace::resolve() {
        Ok(p) => {
            lines.push(format!("  · vault OK → {}", p.root().display()));
            lines.push(match p.state_dir() {
                Ok(dir) => format!("  · machine state → {}", rc::tilde(&dir)),
                Err(e) => format!("  ! {e}"),
            });
        }
        Err(e) => lines.push(format!("  ! {e}")),
    }
    lines.join("\n")
}

/// Enabled plugins that can't run.
fn plugin_findings() -> Vec<String> {
    let wrong = |plugin: plugin::Plugin| {
        let problem = plugin.problem()?;
        let path = rc::tilde(&plugin.path);
        Some(format!("  ! plugin {}: {path} ({problem})", plugin.name))
    };
    plugin::enabled().into_iter().filter_map(wrong).collect()
}

/// Keys `.plcrc` sets that plc ignores or cannot read, or that no enabled
/// plugin reads.
fn rc_findings(path: &Path, shown: &str) -> Vec<String> {
    let mut lines = Vec::new();
    match Rc::read(path) {
        Ok(rc) => {
            for key in &rc.unknown {
                let what = format!("unknown key `{key}` (ignored)");
                lines.push(format!("  ! {shown}: {what}"));
            }
            let plugins = plugin::enabled();
            for key in rc.plugins.keys() {
                let name = key.split('.').next().unwrap_or(key);
                if !plugins.iter().any(|plugin| plugin.own_name() == name) {
                    let what = format!("no plugin {name} is enabled");
                    lines.push(format!("  ! {shown}: `{key}`: {what}"));
                }
            }
            if let Err(e) = rc.week_start() {
                lines.push(format!("  ! {shown}: {e}"));
            }
        }
        Err(e) => lines.push(format!("  ! {e}")),
    }
    lines
}
