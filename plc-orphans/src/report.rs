//! Orphan-note detection. An orphan is a `.md` note with neither an outbound
//! `[[link]]` nor any inbound link from another note.

use std::collections::HashSet;
use std::fs;
use std::ops::Range;
use std::path::PathBuf;
use std::time::{Instant, UNIX_EPOCH};

use plc_core::mention::Names;
use plc_core::{fold_name, scan_content};
use walkdir::WalkDir;

/// The most mentions to show of a note.
const SHOWN: usize = 5;
/// The most characters to show on each side of a mention.
const AROUND: usize = 30;

struct FileInfo {
    path: PathBuf,
    basename_lower: String,
    has_outbound: bool,
    size: u64,
    mtime_secs: i64,
    /// What it holds, kept only to look for mentions.
    text: String,
}

/// Scan `root` for orphan notes and return the formatted report.
///
/// `root_display` is the prefix shown before each relative path (the root as
/// the user spelled it). When `verbose`, each orphan line also carries mtime
/// and size. With `mentions` it lists instead the notes no link leads to,
/// though others say their name, and where: a tag, as plc seeds each note
/// with, is a link out, so few of those are orphans.
/// Returns `Err` with a user-facing message if `root` is not a directory.
pub fn report(
    root: &std::path::Path,
    root_display: &str,
    verbose: bool,
    mentions: bool,
) -> Result<String, String> {
    let t_start = Instant::now();
    if !root.is_dir() {
        return Err(format!("cannot open {root_display}"));
    }

    let mut targets: HashSet<String> = HashSet::new();
    let mut files: Vec<FileInfo> = Vec::new();

    for entry in WalkDir::new(root).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !name.ends_with(".md") {
            continue;
        }
        let Ok(content) = fs::read_to_string(path) else {
            continue;
        };

        let has_outbound = scan_content(&content, &mut targets);
        let base = &name[..name.len() - 3];
        let base_lower = fold_name(base);

        let (size, mtime_secs) = if verbose {
            match entry.metadata() {
                Ok(m) => {
                    let secs = m
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    (m.len(), secs)
                }
                Err(_) => (0, 0),
            }
        } else {
            (0, 0)
        };

        let rel = path.strip_prefix(root).unwrap_or(path).to_path_buf();
        files.push(FileInfo {
            path: rel,
            basename_lower: base_lower,
            has_outbound,
            size,
            mtime_secs,
            text: if mentions { content } else { String::new() },
        });
    }

    let mut orphans: Vec<&FileInfo> = Vec::new();
    let mut no_out = 0usize;
    for f in &files {
        if !f.has_outbound {
            no_out += 1;
        }
        if f.has_outbound || targets.contains(&f.basename_lower) {
            continue;
        }
        orphans.push(f);
    }
    orphans.sort_by(|a, b| a.path.cmp(&b.path));

    let mut places = Vec::new();
    if mentions {
        let linked = |f: &&FileInfo| targets.contains(&f.basename_lower);
        orphans = files.iter().filter(|f| !linked(f)).collect();
        orphans.sort_by(|a, b| a.path.cmp(&b.path));
        let said = said(&files, &orphans);
        let found = orphans.into_iter().zip(said);
        (orphans, places) = found.filter(|(_, p)| !p.is_empty()).unzip();
    }

    let root_clean = root_display.trim_end_matches('/');

    let mut lines: Vec<String> = Vec::new();
    lines.push(String::new());
    let (what, why) = match mentions {
        true => ("Said, not linked", "no inbound, but named in prose"),
        false => ("True orphans", "no outbound and no inbound"),
    };
    let (n, all) = (orphans.len(), files.len());
    lines.push(format!("  {what}:  {n} / {all}  ({why})"));
    lines.push(format!(
        "    no outbound : {}   distinct inbound targets : {}",
        no_out,
        targets.len()
    ));
    lines.push(String::new());
    for (n, f) in orphans.iter().enumerate() {
        if verbose {
            let (y, m, d) = ymd_from_secs(f.mtime_secs);
            lines.push(format!(
                "  {:04}-{:02}-{:02}   {:>6} B   {}/{}",
                y,
                m,
                d,
                f.size,
                root_clean,
                f.path.display()
            ));
        } else {
            lines.push(format!("  {}/{}", root_clean, f.path.display()));
        }
        let places = places.get(n).map_or(&[][..], Vec::as_slice);
        let shown = places.iter().take(SHOWN);
        lines.extend(shown.map(|place| format!("      {place}")));
        if let Some(more @ 1..) = places.len().checked_sub(SHOWN) {
            lines.push(format!("      … and {more} more"));
        }
    }
    lines.push(String::new());
    lines.push("  ── runtime ───────────────────────".to_string());
    lines.push("  backend : rust".to_string());
    lines.push(format!("  elapsed : {} ms", t_start.elapsed().as_millis()));

    Ok(lines.join("\n"))
}

/// For each of `unlinked`, where the other `files` say its name: the path,
/// the line and the words around it, once a line.
fn said(files: &[FileInfo], unlinked: &[&FileInfo]) -> Vec<Vec<String>> {
    let names = Names::new(unlinked.iter().map(|f| f.basename_lower.as_str()));
    let mut out = vec![Vec::new(); unlinked.len()];
    let mut files: Vec<&FileInfo> = files.iter().collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    for file in files {
        let mut last = vec![0; unlinked.len()];
        for (n, range) in names.find(&file.text) {
            let line = file.text[..range.start].matches('\n').count() + 1;
            if unlinked[n].path == file.path || last[n] == line {
                continue;
            }
            last[n] = line;
            let (path, near) = (file.path.display(), around(&file.text, range));
            out[n].push(format!("{path}:{line}  {near}"));
        }
    }
    out
}

/// What the lines of `text` that hold `range` say near it.
fn around(text: &str, range: Range<usize>) -> String {
    let start = text[..range.start].rfind('\n').map_or(0, |n| n + 1);
    let end = text[range.end..].find('\n').map_or(text.len(), |n| {
        range.end + n
    });
    let before = &text[start..range.start];
    let after = &text[range.end..end];
    let cut = before.char_indices().rev().nth(AROUND).map(|(at, _)| at);
    let (lead, before) = match cut {
        Some(at) => ("…", from_word(&before[at..])),
        None => ("", before),
    };
    let (after, tail) = match after.char_indices().nth(AROUND) {
        Some((at, _)) => (to_word(&after[..at]), "…"),
        None => (after, ""),
    };
    let near = format!("{before}{}{after}", &text[range]);
    let near: Vec<&str> = near.split_whitespace().collect();
    format!("{lead}{}{tail}", near.join(" "))
}

/// `text` past the word it may start inside.
fn from_word(text: &str) -> &str {
    text.find(char::is_whitespace).map_or(text, |at| &text[at..])
}

/// `text` up to the word it may end inside.
fn to_word(text: &str) -> &str {
    text.rfind(char::is_whitespace).map_or(text, |at| &text[..at])
}

/// Convert unix seconds (UTC) to (year, month, day).
/// Howard Hinnant's date algorithm — see
/// http://howardhinnant.github.io/date_algorithms.html
fn ymd_from_secs(secs: i64) -> (i32, u8, u8) {
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    if m <= 2 {
        y += 1;
    }
    (y as i32, m, d)
}
