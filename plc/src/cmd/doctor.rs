//! `plc doctor` — vault health check.
//!
//! A single place to diagnose a vault and propose (or, with `--fix`, apply) safe
//! repairs. It runs *without* a resolved vault so it can diagnose a missing or
//! broken config. Its sections: the `.plcrc` config, whitespace in link and
//! file names, then what each enabled plugin has to say.
//! Structured to grow (orphan nodes, stale pointers, broken links, …).

use std::path::Path;

use clap::Args;
use plc_core::kind;
use plc_core::rc::{self, Rc};

use crate::cmd::{links, plugin};
use crate::config::Palace;

#[derive(Args)]
pub struct DoctorArgs {
    /// Apply the safe repairs each section proposes, instead of only reporting.
    #[arg(long = "fix")]
    fix: bool,
}

pub fn run(args: DoctorArgs) -> Result<String, String> {
    let mut out = vec![config_section()];
    // The rest needs a vault that resolves.
    match Palace::resolve() {
        Ok(palace) => {
            out.push(links::doctor(&palace, args.fix)?);
            out.extend(plugin::doctor(args.fix));
        }
        Err(e) => {
            let what = "Links, plugins";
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

/// Enabled plugins that can't run, and kinds of note plc can't use, that
/// clash or that it reads only in part.
fn plugin_findings() -> Vec<String> {
    let wrong = |plugin: plugin::Plugin| {
        let problem = plugin.problem()?;
        let path = rc::tilde(&plugin.path);
        Some(format!("  ! plugin {}: {path} ({problem})", plugin.name))
    };
    let plugins = plugin::enabled().into_iter().filter_map(wrong);
    let kinds = kind::enabled().iter().flat_map(|file| {
        let path = rc::tilde(&file.path);
        let wrong = file.kind.as_ref().err().or(file.clash.as_ref());
        let wrong = wrong
            .map(|why| format!("  ! plugin {}: {path} ({why})", file.name));
        let unknown = file.unknown.iter().map(move |key| {
            format!("  ! {path}: unknown key `{key}` (ignored)")
        });
        wrong.into_iter().chain(unknown)
    });
    plugins.chain(kinds).collect()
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
            match rc.sign() {
                Ok(Some(_)) => {}
                Ok(None) => lines.push(format!(
                    "  ! {shown}: no `sign = NAME`: plc makes no note \
                     without one"
                )),
                Err(e) => lines.push(format!("  ! {shown}: {e}")),
            }
            if let Err(e) = rc.week_start() {
                lines.push(format!("  ! {shown}: {e}"));
            }
        }
        Err(e) => lines.push(format!("  ! {e}")),
    }
    lines
}
