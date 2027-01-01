//! `plc recent` — the notes changed last and the shots taken last.
//!
//! A note is dated by its mtime. A shot that is a block in a daily or weekly
//! note has no mtime of its own, so its stamp dates it.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use chrono::{DateTime, FixedOffset, Local, TimeDelta};
use clap::builder::PossibleValue;
use clap::{Args, ValueEnum};
use plc_core::kind::{Kind, Naming, NOTE};
use plc_core::{lone_link, notes, rc, shot};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::cmd::kind;
use crate::config::Palace;
use crate::note::NoteOpts;

/// How long after a shot its note's mtime still stands for taking it.
const SAME: TimeDelta = TimeDelta::minutes(1);

#[derive(Args)]
pub struct RecentArgs {
    /// How many to show.
    #[arg(
        short = 'n',
        long,
        value_name = "N",
        default_value_t = 10,
        value_parser = clap::value_parser!(u32).range(1..)
    )]
    number: u32,
    /// How to show them: a `list`, or `tsv` with each path, line and text.
    #[arg(
        short = 'f',
        long,
        value_enum,
        value_name = "FORMAT",
        default_value_t = Format::List
    )]
    format: Format,
    /// Only those with this postfix: `work` for `2026-12-23+work`.
    #[arg(short = 'x', long, value_name = "TEXT")]
    postfix: Option<String>,
    /// Only those with a `@TAG` line under their stamp.
    #[arg(short = 't', long, value_name = "TAG")]
    tag: Option<String>,
    /// Only those of this type, or of several: `ds,ws`.
    #[arg(
        short = 'k',
        long,
        value_enum,
        value_name = "TYPE",
        value_delimiter = ','
    )]
    kind: Vec<Type>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    List,
    Tsv,
}

/// What was changed, shown as the shell alias that makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Type {
    Note(&'static Kind),
    /// A shot beside or into a note of a kind that takes them.
    Shot(&'static Kind),
    Other,
}

impl ValueEnum for Type {
    fn value_variants<'a>() -> &'a [Type] {
        static TYPES: LazyLock<Vec<Type>> = LazyLock::new(|| {
            let notes = kind::all().iter().map(Type::Note);
            let shots = notes.clone().filter_map(Type::shot);
            notes.chain(shots).collect()
        });
        &TYPES
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        (*self != Type::Other).then(|| PossibleValue::new(self.code()))
    }
}

impl Type {
    fn code(self) -> &'static str {
        match self {
            Type::Note(kind) => kind.code,
            Type::Shot(kind) => kind.shots.map_or(kind.code, |s| s.code),
            Type::Other => "--",
        }
    }

    /// A shot into a note of this type, if it takes shots.
    fn shot(self) -> Option<Type> {
        match self {
            Type::Note(kind) => kind.shots.map(|_| Type::Shot(kind)),
            _ => None,
        }
    }

    fn is_shot(self) -> bool {
        matches!(self, Type::Shot(_))
    }
}

#[derive(Debug)]
struct Entry {
    at: DateTime<Local>,
    kind: Type,
    name: String,
    /// A shot's first line of text, empty when it has none.
    text: String,
    path: PathBuf,
    /// The line it starts on, from 1.
    line: usize,
}

/// A shot written into a note.
#[derive(Debug, PartialEq)]
struct Block {
    at: DateTime<FixedOffset>,
    name: String,
    text: String,
    tags: Vec<String>,
    line: usize,
}

pub fn run(palace: &Palace, args: RecentArgs) -> Result<String, String> {
    let err = |e: String| format!("plc recent: {e}");
    let marks = NoteOpts::new(args.postfix, args.tag).map_err(err)?;
    let found = find(palace, &marks, &args.kind).map_err(err)?;
    let found = &found[..found.len().min(args.number as usize)];
    Ok(match args.format {
        Format::List => list(found, terminal_width()),
        Format::Tsv => tsv(found),
    })
}

/// The shots there are into the notes of `kind`, the last first.
pub fn shots(palace: &Palace, kind: &'static Kind) -> Result<String, String> {
    let found = find(palace, &NoteOpts::default(), &[Type::Shot(kind)])?;
    Ok(list(&found, terminal_width()))
}

/// The notes and shots `marks` fits, of one of `kinds` if there are any,
/// the last first.
fn find(
    palace: &Palace,
    marks: &NoteOpts,
    kinds: &[Type],
) -> Result<Vec<Entry>, String> {
    let root = palace.root();
    let triage = NOTE.dir(|| Ok(root.to_path_buf()))?;
    // With none set, each stamp is shown signed.
    let sign = rc::sign().unwrap_or_default();
    let mut found: Vec<Entry> = notes::walk(root)
        .flat_map(|path| entries(root, &triage, &sign, marks, path))
        .filter(|e| kinds.is_empty() || kinds.contains(&e.kind))
        .collect();
    found.sort_by(|a, b| {
        (b.at, &a.path, b.line).cmp(&(a.at, &b.path, a.line))
    });
    Ok(found)
}

/// The note at `path` and the shots in it, those `marks` fits. The note
/// itself is left out when one of these shots was its last change. One that
/// can't be read has no entry.
fn entries(
    root: &Path,
    triage: &Path,
    sign: &str,
    marks: &NoteOpts,
    path: PathBuf,
) -> Vec<Entry> {
    let Ok(modified) = fs::metadata(&path).and_then(|m| m.modified()) else {
        return Vec::new();
    };
    let (kind, name) = classify(kind::all(), root, triage, &path);
    let takes_shots = kind.shot().is_some();
    let held = if takes_shots || kind.is_shot() || marks.tag().is_some() {
        let bytes = fs::read(&path).unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        String::new()
    };
    let text = if kind.is_shot() {
        first_text(held.lines().skip_while(|l| is_stamp(l)))
    } else {
        String::new()
    };
    let mut lines = held.lines().peekable();
    lines.next_if(|l| notes::stamp(l).is_some());
    let mut tags = tags(lines);
    let mut blocks = blocks(&held, sign);
    if !takes_shots {
        tags.extend(blocks.drain(..).flat_map(|b| b.tags));
    }
    blocks.retain(|b| marks.fits(&b.name, &b.tags));
    let at = DateTime::<Local>::from(modified);
    let by_shot = blocks.iter().any(|b| is_same(modified, b.at));
    let mut found: Vec<Entry> = blocks
        .into_iter()
        .map(|b| Entry {
            at: b.at.into(),
            kind: kind.shot().unwrap_or(kind),
            name: b.name,
            text: b.text,
            path: path.clone(),
            line: b.line,
        })
        .collect();
    let stem = notes::stem(&path).unwrap_or_default();
    if !by_shot && marks.fits(stem, &tags) {
        found.push(Entry { at, kind, name, text, path, line: 1 });
    }
    found
}

fn is_same(modified: SystemTime, shot: DateTime<FixedOffset>) -> bool {
    let modified = DateTime::<Local>::from(modified);
    modified.signed_duration_since(shot).abs() < SAME
}

/// The kind, of `kinds`, of the note at `path` and the name it is shown by:
/// its own, or where plc keeps no such note, its path in the vault's `notes`.
pub(crate) fn classify(
    kinds: &'static [Kind],
    root: &Path,
    triage: &Path,
    path: &Path,
) -> (Type, String) {
    let stem = notes::stem(path).unwrap_or_default();
    let within = |dir: &Path| {
        let rel = path.strip_prefix(dir).ok()?.with_extension("");
        Some(rel.display().to_string())
    };
    let is_it = |k: &&Kind| match k.naming {
        Naming::One(file) => path == root.join(file),
        _ => false,
    };
    let holds = |k: &&Kind| {
        matches!(k.naming, Naming::Dated(_) | Naming::Own)
            && path.starts_with(root.join(k.subdir))
    };
    let found = kinds.iter().find(is_it);
    if let Some(kind) = found.or_else(|| kinds.iter().find(holds)) {
        let note = Type::Note(kind);
        let shot = shot::file_name(stem).and(note.shot());
        return (shot.unwrap_or(note), stem.to_string());
    }
    // The notes dir comes after the others: it may be one they are in.
    let named = kinds.iter().filter(|k| k.has_dir() && **k != NOTE);
    let own = named.map(|kind| (root.join(kind.subdir), Type::Note(kind)));
    let rest = [
        (triage.to_path_buf(), Type::Note(&NOTE)),
        (root.join("notes"), Type::Other),
        (root.to_path_buf(), Type::Other),
    ];
    own.chain(rest)
        .find_map(|(dir, kind)| Some((kind, within(&dir)?)))
        .unwrap_or_else(|| (Type::Other, stem.to_string()))
}

/// The shots written into a note holding `text`: each line below the first,
/// the note's own header, that is only a stamp.
fn blocks(text: &str, sign: &str) -> Vec<Block> {
    let lines: Vec<&str> = text.lines().collect();
    let stamps = lines.iter().enumerate().skip(1);
    stamps
        .filter(|(_, line)| is_stamp(line))
        .filter_map(|(i, line)| {
            let at = notes::stamp(line)?;
            let below = lines[i + 1..].iter().copied();
            let body = below.take_while(|l| !is_stamp(l));
            Some(Block {
                at,
                name: shot_name(line, sign, at),
                text: first_text(body.clone()),
                tags: tags(body),
                line: i + 1,
            })
        })
        .collect()
}

/// Whether `line` is a stamp and nothing else but the `*` that marks a
/// back-dated note's.
fn is_stamp(line: &str) -> bool {
    let after = line.split_whitespace().skip(4).collect::<Vec<_>>();
    notes::stamp(line).is_some() && matches!(after[..], [] | ["*"])
}

/// The name a file of the shot stamped `line` would have: a postfix is all
/// that leads it but the user's `sign`.
fn shot_name(line: &str, sign: &str, at: DateTime<FixedOffset>) -> String {
    let led = line.split_whitespace().next().unwrap_or_default();
    let postfix = match led.strip_prefix(sign) {
        Some("") => String::new(),
        Some(rest) if rest.starts_with('+') => rest.to_string(),
        _ => format!("+{led}"),
    };
    format!("{}{postfix}", at.format("%Y-%m-%dT%H.%M"))
}

/// The tags `lines` open with, each alone on its line, blank ones between.
fn tags<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<String> {
    lines
        .filter(|l| !l.trim().is_empty())
        .map_while(lone_link)
        .map(str::to_string)
        .collect()
}

/// The first of `lines` with text of its own, not a lone `@tag`.
fn first_text<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    let mut texts = lines
        .map(str::trim)
        .filter(|l| !l.is_empty() && lone_link(l).is_none());
    texts.next().unwrap_or_default().to_string()
}

fn terminal_width() -> Option<usize> {
    let (width, _) = terminal_size::terminal_size_of(std::io::stdout())?;
    Some(width.0.into())
}

fn time(entry: &Entry) -> String {
    entry.at.format("%Y-%m-%d %H:%M").to_string()
}

/// A row per entry, the shots' texts in one column, cut to `width`.
fn list(entries: &[Entry], width: Option<usize>) -> String {
    let names = entries.iter().filter(|e| e.kind.is_shot());
    let column = names.map(|e| e.name.width()).max().unwrap_or(0);
    let rows = entries.iter().map(|e| {
        let head = format!("{}  {}  {}", time(e), e.kind.code(), e.name);
        let row = if e.text.is_empty() {
            head
        } else {
            let pad = column.saturating_sub(e.name.width());
            format!("{head}{:pad$}  {}", "", e.text)
        };
        match width {
            Some(width) => cut(&row, width),
            None => row,
        }
    });
    rows.collect::<Vec<_>>().join("\n")
}

/// `row` in at most `width` columns, ending in `…` when cut.
fn cut(row: &str, width: usize) -> String {
    if row.width() <= width {
        return row.to_string();
    }
    let mut left = width.saturating_sub(1);
    let fits = |c: &char| {
        let taken = c.width().unwrap_or(0);
        let fits = taken <= left;
        left = left.saturating_sub(taken);
        fits
    };
    let kept: String = row.chars().take_while(fits).collect();
    format!("{}…", kept.trim_end())
}

/// `time<TAB>type<TAB>name<TAB>path<TAB>line<TAB>text` for each entry, a tab
/// in the text a space.
fn tsv(entries: &[Entry]) -> String {
    let rows = entries.iter().map(|e| {
        let (code, path) = (e.kind.code(), e.path.display());
        let (name, line) = (&e.name, e.line);
        let text = e.text.replace('\t', " ");
        format!("{}\t{code}\t{name}\t{path}\t{line}\t{text}", time(e))
    });
    rows.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use plc_core::kind::{declared, BUILT_IN};

    use super::*;

    /// The kinds in plc, and one for each way notes are named.
    static KINDS: LazyLock<Vec<Kind>> = LazyLock::new(|| {
        let files = [
            ("isg", include_str!("../../tests/kinds/isg.kind")),
            ("murmur", include_str!("../../tests/kinds/murmur.kind")),
            ("todo", include_str!("../../tests/kinds/todo.kind")),
            ("top", include_str!("../../tests/kinds/top.kind")),
        ];
        let named = files.map(|(name, text)| {
            declared(name, text, BUILT_IN).unwrap()
        });
        [BUILT_IN, &named].concat()
    });

    fn kind_of(rel: &str) -> (&'static str, String) {
        let root = Path::new("/v");
        let triage = root.join(NOTE.subdir);
        let path = root.join(rel);
        let (kind, name) = classify(&KINDS, root, &triage, &path);
        (kind.code(), name)
    }

    #[test]
    fn a_note_is_typed_by_where_it_is() {
        let day = "notes/management/daily/2026/12";
        let week = "notes/management/weekly";
        for (rel, code, name) in [
            (format!("{day}/2026-12-23.md"), "dl", "2026-12-23"),
            (format!("{day}/2026-12-23+x.md"), "dl", "2026-12-23+x"),
            (format!("{day}/2026-12-23T11.42.md"), "ds", "2026-12-23T11.42"),
            (format!("{day}/2026-12-23T11.42+x.md"), "ds",
             "2026-12-23T11.42+x"),
            (format!("{week}/2026-W52.md"), "wk", "2026-W52"),
            (format!("{week}/2026-12-22T17.05.md"), "ws", "2026-12-22T17.05"),
            ("notes/management/todo/t.md".into(), "td", "t"),
            ("notes/me/writing/murmur/on.x.md".into(), "mm", "on.x"),
            ("notes/me/writing/isg/isg0.md".into(), "ig", "isg0"),
            ("notes/triage/sub/a.md".into(), "nt", "sub/a"),
            ("notes/projects/plc.md".into(), "--", "projects/plc"),
            ("templates/t.md".into(), "--", "templates/t"),
            ("TOP.md".into(), "pt", "TOP"),
        ] {
            assert_eq!(kind_of(&rel), (code, name.to_string()), "{rel}");
        }
    }

    #[test]
    fn a_kind_is_asked_for_by_the_code_it_is_shown_by() {
        for kind in Type::value_variants() {
            let value = kind.to_possible_value().unwrap();
            assert_eq!(value.get_name(), kind.code());
        }
    }

    #[test]
    fn no_two_types_share_a_code() {
        let mut codes: Vec<_> =
            Type::value_variants().iter().map(|t| t.code()).collect();
        codes.sort();
        let all = codes.len();
        codes.dedup();
        assert_eq!(codes.len(), all, "{codes:?}");
    }

    #[test]
    fn blocks_are_the_stamp_lines_below_the_header() {
        let text = "isg 2026-12-23 08:00:00 +0100\n\n@daily\nmorning\n\n\
                    isg 2026-12-23 09:31:00 +0100\n\n[[home]]\nlease\nmore\n\n\
                    call 2026-12-23 10:00:00 +0100 *\n\n\
                    isg+a+b 2026-12-23 11:42:00 +0100\n\nback\n\
                    at 2026-12-23 12:00:00 +0100 we met\n";
        let got: Vec<_> = blocks(text, "isg")
            .into_iter()
            .map(|b| (b.name, b.text, b.line))
            .collect();
        let want = [
            ("2026-12-23T09.31", "lease", 6),
            ("2026-12-23T10.00+call", "", 12),
            ("2026-12-23T11.42+a+b", "back", 14),
        ];
        let want = want.map(|(n, t, l)| (n.to_string(), t.to_string(), l));
        assert_eq!(got, want);
    }

    #[test]
    fn tags_end_at_the_first_text() {
        let lines = ["", "@daily", " ", "[[a|b]]", "text", "@late"];
        assert_eq!(tags(lines.into_iter()), ["daily", "a|b"]);
    }

    #[test]
    fn a_row_is_cut_by_columns() {
        assert_eq!(cut("дар", 3), "дар");
        assert_eq!(cut("дары", 3), "да…");
        assert_eq!(cut("日本語", 4), "日…");
        assert_eq!(cut("ab cd", 4), "ab…");
    }
}
