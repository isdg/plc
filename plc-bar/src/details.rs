//! What tells a note there already from another: where it is, how long, and
//! when it changed.

use std::fs;
use std::path::Path;
use std::time::Duration;

use plc_plugin::Context;

/// `notes/idea.md`, `42 lines` and `changed 3 days ago`, less what can't be
/// read.
pub fn of(ctx: &Context, path: &Path) -> Vec<String> {
    let lines = fs::read(path).ok().map(|held| {
        let n = held.split_inclusive(|&b| b == b'\n').count();
        count(n as u64, "line")
    });
    let changed = fs::metadata(path).and_then(|m| m.modified()).ok();
    // A clock behind the note's gives no age: it changed just now.
    let changed = changed
        .map(|at| format!("changed {}", ago(at.elapsed().unwrap_or_default())));
    [Some(place(ctx, path)), lines, changed].into_iter().flatten().collect()
}

/// `path` from the vault's root.
fn place(ctx: &Context, path: &Path) -> String {
    let real = |p: &Path| fs::canonicalize(p).ok();
    let inside = || {
        let root = ctx.vault().ok()?;
        if let Ok(rel) = path.strip_prefix(&root) {
            return Some(rel.to_path_buf());
        }
        let path = real(path)?;
        path.strip_prefix(real(&root)?).ok().map(Path::to_path_buf)
    };
    inside().as_deref().unwrap_or(path).display().to_string()
}

fn ago(age: Duration) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    let secs = age.as_secs();
    let (unit, name) = match secs {
        _ if secs < MINUTE => return "just now".to_string(),
        _ if secs < HOUR => (MINUTE, "minute"),
        _ if secs < DAY => (HOUR, "hour"),
        _ if secs < 60 * DAY => (DAY, "day"),
        _ if secs < 730 * DAY => (30 * DAY, "month"),
        _ => (365 * DAY, "year"),
    };
    format!("{} ago", count(secs / unit, name))
}

fn count(n: u64, name: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {name}{s}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_age_is_in_its_largest_unit() {
        let day = 24 * 3600;
        for (secs, want) in [
            (0, "just now"),
            (59, "just now"),
            (60, "1 minute ago"),
            (3599, "59 minutes ago"),
            (3600, "1 hour ago"),
            (day - 1, "23 hours ago"),
            (day, "1 day ago"),
            (59 * day, "59 days ago"),
            (60 * day, "2 months ago"),
            (729 * day, "24 months ago"),
            (730 * day, "2 years ago"),
        ] {
            assert_eq!(ago(Duration::from_secs(secs)), want);
        }
    }
}
