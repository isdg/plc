//! Create-or-keep a note file and return its path.
//!
//! Ports the file half of `_palace_note` (palace.zsh): make the parent
//! directory, and when the note is absent or empty seed a header of the form
//!
//! ```text
//! isg 2026-06-20 14:03:11 +0200
//!
//! @daily
//! ```
//!
//! The editor is intentionally *not* launched here — `plc` prints the path
//! and the zsh wrapper opens it with `$EDITOR`.

use std::fs;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf, MAIN_SEPARATOR};

use chrono::{DateTime, Local};
use crate::at::link;
use crate::rename::is_same_file;
use crate::vault::Palace;
use crate::{fold_name, kind, moved, normalize_target, notes, rc, unspaced};

/// What a run adds to the notes it writes: a postfix, which joins their file
/// names and stamps, and an extra `@tag` line. The default adds nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteOpts {
    postfix: Option<String>,
    tag: Option<String>,
    at: Option<DateTime<Local>>,
}

impl NoteOpts {
    /// Check and clean both, so they fit a file name and a link.
    pub fn new(
        postfix: Option<String>,
        tag: Option<String>,
    ) -> Result<NoteOpts, String> {
        let postfix = validate_postfix(postfix)?;
        let tag = validate_tag(tag)?;
        Ok(NoteOpts { postfix, tag, at: None })
    }

    /// Stamp what is written `at` that time rather than now.
    pub fn stamped(mut self, at: DateTime<Local>) -> NoteOpts {
        self.at = Some(at);
        self
    }

    /// The time of what is written.
    pub fn time(&self) -> DateTime<Local> {
        self.at.unwrap_or_else(Local::now)
    }

    /// `filename` with the postfix, if any, before the extension:
    /// `2026-07-14T20.28.md` + `review` → `2026-07-14T20.28+review.md`.
    pub fn filename(&self, filename: &str) -> String {
        match &self.postfix {
            Some(postfix) => postfixed(filename, postfix),
            None => filename.to_string(),
        }
    }

    /// The tag, as it goes between the brackets of its line.
    pub fn tag(&self) -> Option<&str> {
        self.tag.as_deref()
    }

    /// Whether a note named `stem`, under `tags`, has what these add: each
    /// `+` part of the postfix, in any order, and the tag, as links match.
    pub fn fits(&self, stem: &str, tags: &[String]) -> bool {
        let stem = fold_name(stem);
        let parts: Vec<&str> = stem.split('+').skip(1).collect();
        let postfixed = self.postfix.as_deref().is_none_or(|postfix| {
            fold_name(postfix).split('+').all(|p| parts.contains(&p))
        });
        let tagged = self.tag.as_deref().is_none_or(|tag| {
            let tag = normalize_target(tag);
            tags.iter().any(|t| normalize_target(t) == tag)
        });
        postfixed && tagged
    }

    /// The stamp line leading a seeded note: `<prefix> <local datetime>`,
    /// e.g. `isg 2026-06-20 14:03:11 +0200`, its prefix joined by the
    /// postfix like a filename stem (`isg+review`).
    pub fn stamp_line(&self, prefix: &str) -> String {
        stamp_with(prefix, self.postfix.as_deref(), self.time())
    }
}

/// Validate `--postfix`: trim it, turn each inner whitespace run into one
/// `+`, and reject a blank value or one containing a path separator (it must
/// stay a single filename component). `None` when the flag was absent.
fn validate_postfix(postfix: Option<String>) -> Result<Option<String>, String> {
    let Some(raw) = postfix else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("--postfix must not be blank".to_string());
    }
    if trimmed.contains('/') || trimmed.contains(std::path::MAIN_SEPARATOR) {
        let what = "--postfix must not contain a path separator";
        return Err(format!("{what}: {trimmed}"));
    }
    Ok(Some(trimmed.split_whitespace().collect::<Vec<_>>().join("+")))
}

/// Validate `--tag`: trim it, and reject a blank value or one whose
/// characters would break the link it is seeded into (brackets or
/// a newline). Returns the cleaned tag (or `None` when the flag was absent).
fn validate_tag(tag: Option<String>) -> Result<Option<String>, String> {
    let Some(raw) = tag else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("--tag must not be blank".to_string());
    }
    if !is_tag(trimmed) {
        let what = "--tag must not contain brackets or newlines";
        return Err(format!("{what}: {trimmed}"));
    }
    Ok(Some(trimmed.to_string()))
}

/// Whether the link a note is seeded with can hold `tag`.
pub fn is_tag(tag: &str) -> bool {
    !tag.contains(['[', ']', '\n'])
}

/// Insert `postfix` (joined with `+`) before the final `.ext` of `filename`,
/// or at the end when there is no extension.
fn postfixed(filename: &str, postfix: &str) -> String {
    match filename.rsplit_once('.') {
        Some((stem, ext)) => format!("{stem}+{postfix}.{ext}"),
        None => format!("{filename}+{postfix}"),
    }
}

/// `name` as the file name of a new note: [`unspaced`], ending in `.md`, and
/// neither blank nor holding a path separator.
pub fn md_name(name: &str) -> Result<String, String> {
    typed_md_name(name).map(|name| unspaced(&name))
}

/// [`md_name`] with its inner whitespace kept, as older notes may be named.
fn typed_md_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("empty name".to_string());
    }
    if name.contains(['/', MAIN_SEPARATOR]) {
        let what = "name must not contain a path separator";
        return Err(format!("{what}: {name}"));
    }
    Ok(with_md(name))
}

fn with_md(name: &str) -> String {
    match name.ends_with(".md") {
        true => name.to_string(),
        false => format!("{name}.md"),
    }
}

/// The note of the vault at `root` to open instead of creating `target`:
/// one named like it, as links match names, when `target` does not exist.
/// Several are an error, since only one path can be opened.
pub fn named_like(
    root: &Path,
    target: &Path,
) -> Result<Option<PathBuf>, String> {
    if target.exists() {
        return Ok(None);
    }
    let name = target.file_name().and_then(|name| name.to_str());
    only(root, name.map_or_else(Vec::new, |name| sharing(root, name)))
}

/// The notes of the vault at `root` named `file`, as links match names.
fn sharing(root: &Path, file: &str) -> Vec<PathBuf> {
    let name = |p: &Path| p.file_name()?.to_str().map(fold_name);
    let want = Some(fold_name(file));
    notes::walk(root).filter(|p| name(p) == want).collect()
}

fn only(
    root: &Path,
    mut found: Vec<PathBuf>,
) -> Result<Option<PathBuf>, String> {
    if found.len() < 2 {
        return Ok(found.pop());
    }
    found.sort();
    let shown: Vec<String> = found
        .iter()
        .map(|p| p.strip_prefix(root).unwrap_or(p).display().to_string())
        .collect();
    let n = found.len();
    Err(format!("{n} notes share the name: {}", shown.join(", ")))
}

/// The note of the vault at `root` that `given` names: a path to it, from
/// here, the vault or its `notes`, else its name, as links match names.
pub fn named(root: &Path, given: &str) -> Result<Option<PathBuf>, String> {
    let given = given.trim();
    let real = fs::canonicalize(root).map_err(|e| e.to_string())?;
    let file = with_md(given);
    let here = [PathBuf::from(&file), root.join("notes").join(&file)];
    for path in here.into_iter().chain([root.join(&file)]) {
        let Ok(path) = fs::canonicalize(path) else {
            continue;
        };
        if let Ok(rel) = path.strip_prefix(&real) {
            if path.is_file() && notes::is_note(&real, &path) {
                return Ok(Some(root.join(rel)));
            }
        }
    }
    for name in [typed_md_name(given)?, md_name(given)?] {
        let found = sharing(root, &name);
        if !found.is_empty() {
            return only(root, found);
        }
    }
    Ok(None)
}

/// The path under `dir` that `name` is, if it is one a note there can have.
pub fn filed(dir: &Path, name: &str, opts: &NoteOpts) -> Option<PathBuf> {
    if !name.contains('/') {
        return None;
    }
    let path = dir.join(opts.filename(&with_md(name.trim())));
    // Drops what says nothing, such as `./`, but no `..`.
    let path: PathBuf = path.components().collect();
    notes::is_note(dir, &path).then_some(path)
}

/// The note `name` opens, rather than one to make in `dir`: the one at that
/// path in `dir`, as lists show those in its dirs, else one [`named_like`] it
/// under `root`, if there is a root to look in. One named with the spaces of
/// `name` comes before one named without.
pub fn find(
    root: Option<&Path>,
    dir: &Path,
    name: &str,
    opts: &NoteOpts,
) -> Result<Option<PathBuf>, String> {
    let filed = filed(dir, name, opts).filter(|path| path.is_file());
    if filed.is_some() {
        return Ok(filed);
    }
    let like = |file: &str| {
        let target = dir.join(opts.filename(file));
        root.map_or(Ok(None), |root| named_like(root, &target))
    };
    let (typed, file) = (typed_md_name(name)?, md_name(name)?);
    if typed != file {
        let spaced = dir.join(opts.filename(&typed));
        if spaced.is_file() {
            return Ok(Some(spaced));
        }
        if let Some(found) = like(&typed)? {
            return Ok(Some(found));
        }
    }
    like(&file)
}

/// Ensure a note exists at `<root>/<subdir>/<filename>`, seeding the header
/// (stamped with the current local time and the `@tag` line) only when the
/// file is absent or empty. Returns the note's path.
///
/// `own` leads the stamp line of a numbered note, which signs with its own
/// name, e.g. `isg20 2026-06-22 14:03:11 +0200`: others have the user's
/// signature there. `marker` is an optional suffix appended to the stamp line
/// — used to flag back-dated daily notes with `*`.
pub fn ensure_note(
    root: &Path,
    subdir: &str,
    filename: &str,
    tag: &str,
    marker: Option<&str>,
    own: Option<&str>,
    opts: &NoteOpts,
) -> std::io::Result<PathBuf> {
    seed(root, subdir, filename, opts, |sign| {
        seed_body(own.unwrap_or(sign), tag, marker, opts)
    })
}

/// [`ensure_note`] for a note named by hand: `name` as typed, less any dir
/// and `.md`, follows the tags, set off by a blank line.
pub fn ensure_named_note(
    root: &Path,
    subdir: &str,
    filename: &str,
    name: &str,
    tag: &str,
    opts: &NoteOpts,
) -> std::io::Result<PathBuf> {
    let name = name.trim();
    let name = name.rsplit_once('/').map_or(name, |(_, name)| name);
    let name = name.strip_suffix(".md").unwrap_or(name);
    seed(root, subdir, filename, opts, |sign| {
        format!("{}\n{name}\n", seed_body(sign, tag, None, opts))
    })
}

/// The plain note, `<root>/<subdir>/<filename>`, when the postfix goes
/// into it as a block: not with `new`, nor when the postfixed note exists.
fn fold_target(
    root: &Path,
    subdir: &str,
    filename: &str,
    new: bool,
    opts: &NoteOpts,
) -> Option<PathBuf> {
    let dir = root.join(subdir);
    let own = dir.join(postfixed(filename, opts.postfix.as_deref()?));
    (!new && !own.exists()).then(|| dir.join(filename))
}

/// [`ensure_note`] for a day's or week's note, but a postfix [`fold_target`]
/// sends to the plain note, seeded first if need be, leaves a block there:
/// a stamp led by the postfix alone, a blank line and the `--tag` link.
/// Returns the note's path.
pub fn ensure_dated(
    root: &Path,
    subdir: &str,
    filename: &str,
    tag: &str,
    marker: Option<&str>,
    new: bool,
    opts: &NoteOpts,
) -> std::io::Result<PathBuf> {
    let Some(plain) = fold_target(root, subdir, filename, new, opts) else {
        return ensure_note(root, subdir, filename, tag, marker, None, opts);
    };
    leave_block(&plain, tag, marker, None, opts)?;
    Ok(plain)
}

/// End `note` in a block of its own: its stamp, a blank line, the `opts` tag
/// link, then `text`. It replaces the same block left empty there, whose
/// time is stale. A blank note is seeded first, tagged `tag`; with no
/// postfix that header is stamped now, so it stands for the block's own.
pub fn leave_block(
    note: &Path,
    tag: &str,
    marker: Option<&str>,
    text: Option<&str>,
    opts: &NoteOpts,
) -> std::io::Result<()> {
    let sign = match &opts.postfix {
        Some(postfix) => postfix.clone(),
        None => signature()?,
    };
    let stamp = stamp_with(&sign, None, opts.time());
    let stamp = marked(stamp, marker);
    let tags: Vec<String> =
        opts.tag.iter().map(|t| link(t)).collect();
    let mut block = format!("{stamp}\n\n");
    tags.iter().for_each(|t| block.push_str(&format!("{t}\n")));
    if let Some(text) = text {
        block.push_str(&format!("{text}\n"));
    } else if tags.is_empty() {
        // Typing starts on the last line, which is past a blank one.
        block.push('\n');
    }

    if is_blank(note) {
        let sign = signature()?;
        if let Some(dir) = note.parent() {
            fs::create_dir_all(dir)?;
        }
        block = if opts.postfix.is_some() {
            let header = stamp_with(&sign, None, Local::now());
            let header = marked(header, marker);
            format!("{}\n{block}", body_with_tags(&header, tag, None))
        } else {
            let text = text.map(|t| format!("\n{t}\n")).unwrap_or_default();
            body_with_tags(&stamp, tag, opts.tag.as_deref()) + &text
        };
    } else {
        let held = fs::read_to_string(note)?;
        if let Some(at) = open_block(&held, &stamp, &tags) {
            return fs::write(note, format!("{}{block}", &held[..at]));
        }
        block.insert_str(0, gap(&held));
    }
    let mut file = OpenOptions::new().create(true).append(true).open(note)?;
    file.write_all(block.as_bytes())
}

/// [`leave_block`] in a note named by hand, seeded as [`ensure_named_note`]
/// does when blank: with no postfix its header stands for the block's own.
pub fn leave_named_block(
    note: &Path,
    name: &str,
    tag: &str,
    text: Option<&str>,
    opts: &NoteOpts,
) -> std::io::Result<()> {
    if !is_blank(note) {
        return leave_block(note, tag, None, text, opts);
    }
    let dir = note.parent().unwrap_or(Path::new(""));
    let file = note.file_name().unwrap_or_default().to_string_lossy();
    if opts.postfix.is_some() {
        let plain = NoteOpts::default();
        ensure_named_note(dir, "", &file, name, tag, &plain)?;
        return leave_block(note, tag, None, text, opts);
    }
    ensure_named_note(dir, "", &file, name, tag, opts)?;
    text.map_or(Ok(()), |text| append_text(note, text))
}

/// End `note`, which holds something, in `text` alone, under no stamp.
pub fn append_text(note: &Path, text: &str) -> std::io::Result<()> {
    let held = fs::read_to_string(note)?;
    let mut file = OpenOptions::new().append(true).open(note)?;
    file.write_all(format!("{}{text}\n", gap(&held)).as_bytes())
}

/// What sets off by a blank line the text appended to `held`.
pub(crate) fn gap(held: &str) -> &'static str {
    if held.ends_with("\n\n") {
        ""
    } else if held.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    }
}

/// Where the block `stamp` would open starts, when `text` ends in one still
/// empty: a stamp line of its signature, day and marker, then only `tags`.
/// The first line is the note's own header, never a block.
fn open_block(text: &str, stamp: &str, tags: &[String]) -> Option<usize> {
    let mut end = text.len();
    let mut rest = Vec::new();
    for line in text.split_inclusive('\n').rev() {
        end -= line.len();
        if notes::stamp(line).is_some() {
            rest.reverse();
            let same = stamp_key(line) == stamp_key(stamp);
            return (end > 0 && same && rest == tags).then_some(end);
        }
        if !line.trim().is_empty() {
            rest.push(line.trim());
        }
    }
    None
}

/// A stamp line less its time: signature, date and what follows the zone.
fn stamp_key(line: &str) -> (&str, &str, Vec<&str>) {
    let words: Vec<&str> = line.split_whitespace().collect();
    (words[0], words[1], words[4..].to_vec())
}

/// Ensure a file exists at `<root>/<subdir>/<filename>`, seeded (making parent
/// dirs as needed) only when it is absent or empty, with what `body` makes of
/// the user's signature: no note is made by nobody. Returns its path.
pub fn seed(
    root: &Path,
    subdir: &str,
    filename: &str,
    opts: &NoteOpts,
    body: impl FnOnce(&str) -> String,
) -> std::io::Result<PathBuf> {
    let dir = root.join(subdir);
    let note = dir.join(opts.filename(filename));
    if is_blank(&note) {
        let body = body(&signature()?);
        fs::create_dir_all(&dir)?;
        fs::write(&note, body)?;
    }
    Ok(note)
}

fn signature() -> std::io::Result<String> {
    rc::sign().map_err(std::io::Error::other)
}

/// Whether [`ensure_note`] *would* seed a new note here — i.e. the file is
/// absent or empty — without creating anything (not even the parent directory).
/// Returns the flag alongside the note's path. Used by `--check` flows that
/// prompt in the shell before a note is actually created.
pub fn would_create(
    root: &Path,
    subdir: &str,
    filename: &str,
    opts: &NoteOpts,
) -> (bool, PathBuf) {
    let note = root.join(subdir).join(opts.filename(filename));
    (is_blank(&note), note)
}

/// [`would_create`] for the note [`ensure_dated`] resolves to.
pub fn would_create_dated(
    root: &Path,
    subdir: &str,
    filename: &str,
    new: bool,
    opts: &NoteOpts,
) -> (bool, PathBuf) {
    match fold_target(root, subdir, filename, new, opts) {
        Some(plain) => (is_blank(&plain), plain),
        None => would_create(root, subdir, filename, opts),
    }
}

/// Absent or zero-length: zsh seeds on `[ ! -s "$note" ]`.
fn is_blank(note: &Path) -> bool {
    fs::metadata(note).map(|m| m.len() == 0).unwrap_or(true)
}

fn stamp_with(
    prefix: &str,
    postfix: Option<&str>,
    at: DateTime<Local>,
) -> String {
    let date = at.format(notes::TIMESTAMP_FMT);
    match postfix {
        Some(postfix) => format!("{prefix}+{postfix} {date}"),
        None => format!("{prefix} {date}"),
    }
}

/// The seeded file contents: `<prefix> <date>[ <marker>]`, blank line, `@tag`,
/// plus a trailing link line when `opts` holds a tag.
fn seed_body(
    stamp_prefix: &str,
    tag: &str,
    marker: Option<&str>,
    opts: &NoteOpts,
) -> String {
    let stamp = marked(opts.stamp_line(stamp_prefix), marker);
    body_with_tags(&stamp, tag, opts.tag.as_deref())
}

/// `stamp` with `marker` after it, as a back-dated note is flagged.
fn marked(stamp: String, marker: Option<&str>) -> String {
    match marker {
        Some(m) if !m.is_empty() => format!("{stamp} {m}"),
        _ => stamp,
    }
}

/// Assemble a seeded body: the stamp line, a blank line, the `@tag`, and an
/// optional extra tag line beneath it.
fn body_with_tags(stamp: &str, tag: &str, extra: Option<&str>) -> String {
    let mut body = format!("{stamp}\n\n{}\n", link(tag));
    if let Some(extra) = extra {
        body.push_str(&format!("{}\n", link(extra)));
    }
    body
}

/// Append `entry` (one line, or a multi-line block) to a tagged note, seeding the
/// standard header when the file is absent or empty. Returns the note's path.
///
/// The *first* entry is separated from the seeded header block by a blank line;
/// every later entry follows consecutively (no blank between them), even after a
/// multi-line block whose last line is an indented continuation. Unlike
/// [`ensure_note`], this writes body *content* — used by `plc ledger add` to record
/// a transaction in one shot rather than opening an editor.
pub fn append_line(
    root: &Path,
    subdir: &str,
    filename: &str,
    tag: &str,
    entry: &str,
) -> std::io::Result<PathBuf> {
    let opts = NoteOpts::default();
    let path =
        ensure_note(root, subdir, filename, tag, None, None, &opts)?;
    let content = fs::read_to_string(&path)?;

    let mut suffix = String::new();
    // Close an unterminated final line so the appended text starts fresh.
    if !content.is_empty() && !content.ends_with('\n') {
        suffix.push('\n');
    }
    // Separate the *first* entry from the header with one blank line; once any
    // transaction (`$` head line) exists, keep entries adjacent. Checking for an
    // existing `$` head — rather than the previous line — keeps blocks (whose
    // last line is a memo/tag continuation) from triggering a spurious blank.
    let has_entry = content.lines().any(|l| l.starts_with('$'));
    let ends_blank = suffix.is_empty() && content.ends_with("\n\n");
    if !content.is_empty() && !has_entry && !ends_blank {
        suffix.push('\n');
    }
    suffix.push_str(entry);
    suffix.push('\n');

    let mut file = OpenOptions::new().append(true).open(&path)?;
    file.write_all(suffix.as_bytes())?;
    Ok(path)
}

/// The pointers to the note the last shot went to. The one to the last note
/// of a kind is `last-<kind>`.
pub const LAST_SHOT: &str = "last-shot";
pub const LAST_WEEKLY_SHOT: &str = "last-weekly-shot";

/// Where the pointer `name` is kept: this machine's state for the vault,
/// which nothing tracks, or the vault's `.plc` when it can have none. The
/// pointers older plc kept in the vault move there first, all of them.
pub fn pointer(palace: &Palace, name: &str) -> std::io::Result<PathBuf> {
    let old = palace.plc_dir();
    let Ok(dir) = palace.state_dir() else {
        return Ok(old.join(name));
    };
    for entry in fs::read_dir(&old).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let is_pointer = name.as_encoded_bytes().starts_with(b"last-");
        let (from, to) = (entry.path(), dir.join(&name));
        let is_linked = is_same_file(&from, &to);
        if !is_pointer || is_linked || !from.is_file() {
            continue;
        }
        if to.exists() {
            moved::drop_copy(&from, &to)?;
        } else {
            moved::move_file(&from, &to)?;
        }
    }
    Ok(dir.join(name))
}

/// Have each pointer that says `from`, a note in the vault, say `to`.
pub fn repoint(palace: &Palace, from: &Path, to: &Path) -> std::io::Result<()> {
    let root = palace.root();
    let kinds = kind::kinds().iter();
    let own = kinds.clone().filter_map(|kind| kind.shots?.last);
    let shots = [LAST_SHOT].into_iter().chain(own);
    let shots = shots.map(|name| (name.to_string(), root.to_path_buf()));
    let kinds = kinds
        .map(|k| (format!("last-{}", k.name), root.join(k.subdir)));
    for (name, dir) in shots.chain(kinds) {
        let path = pointer(palace, &name)?;
        let (Some(mark), Ok(from), Ok(to)) = (
            read_pointer(&path),
            from.strip_prefix(&dir),
            to.strip_prefix(&dir),
        ) else {
            continue;
        };
        // A shot's stamp line follows the path.
        if let Some(rest) = mark.strip_prefix(&from.display().to_string()) {
            if rest.is_empty() || rest.starts_with('\n') {
                write_pointer(&path, &format!("{}{rest}", to.display()))?;
            }
        }
    }
    Ok(())
}

/// Read a pointer file's basename, trimming the trailing newline; `None` if
/// the file is absent or blank. Weekly and numbered notes keep their "last" so.
pub fn read_pointer(pointer: &Path) -> Option<String> {
    let s = fs::read_to_string(pointer).ok()?;
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Write a pointer file, creating its parent if needed.
pub fn write_pointer(pointer: &Path, name: &str) -> std::io::Result<()> {
    if let Some(parent) = pointer.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(pointer, format!("{name}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn postfix(raw: &str) -> Result<Option<String>, String> {
        validate_postfix(Some(raw.to_string()))
    }

    #[test]
    fn a_note_is_marked_by_its_postfix_and_tag() {
        let marks = |postfix: Option<&str>, tag: Option<&str>, stem| {
            let own = |s: &str| s.to_string();
            let opts = NoteOpts::new(postfix.map(own), tag.map(own));
            let tags = ["daily", "Дом|home"].map(own);
            opts.unwrap().fits(stem, &tags)
        };
        assert!(marks(None, None, "a"));
        assert!(marks(Some("call"), None, "2026-12-23+work+Call"));
        assert!(marks(Some("call work"), None, "2026-12-23+work+call"));
        assert!(!marks(Some("call home"), None, "2026-12-23+work+call"));
        assert!(!marks(Some("wor"), None, "2026-12-23+work"));
        assert!(!marks(Some("work"), None, "work"));
        assert!(marks(None, Some("дом"), "a"));
        assert!(!marks(None, Some("home"), "a"));
        assert!(marks(Some("x"), Some("daily"), "a+x"));
        assert!(!marks(Some("x"), Some("daily"), "a"));
        assert!(!marks(Some("x"), Some("work"), "a+x"));
    }

    #[test]
    fn md_name_cases() {
        assert_eq!(md_name(" idea ").unwrap(), "idea.md");
        assert_eq!(md_name("idea.md").unwrap(), "idea.md");
        assert_eq!(md_name("v0.2").unwrap(), "v0.2.md");
        assert_eq!(md_name(" foo \t bar ").unwrap(), "foo_bar.md");
        assert_eq!(md_name("a [b").unwrap(), "a_[b.md");
        assert!(md_name("  ").is_err());
        assert!(md_name("a/b").is_err());
        assert!(md_name("../b").is_err());
    }

    #[test]
    fn each_inner_whitespace_run_becomes_one_plus() {
        assert_eq!(postfix("code review"), Ok(Some("code+review".into())));
        assert_eq!(postfix("a  b"), Ok(Some("a+b".into())));
        assert_eq!(postfix("a \t\n b\nc"), Ok(Some("a+b+c".into())));
    }

    #[test]
    fn outer_whitespace_is_trimmed() {
        assert_eq!(postfix(" review "), Ok(Some("review".into())));
    }

    #[test]
    fn blank_and_separators_are_refused() {
        let blank = "--postfix must not be blank";
        assert_eq!(postfix(" \t"), Err(blank.into()));
        assert!(postfix("a/b").is_err());
    }

    #[test]
    fn pointer_roundtrip_and_trim() {
        let dir = std::env::temp_dir().join(format!("plc-ptr-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let p = dir.join(".plc").join("last");

        assert_eq!(read_pointer(&p), None); // absent
        write_pointer(&p, "do-2026-W25.md").unwrap(); // creates .plc
        assert_eq!(read_pointer(&p), Some("do-2026-W25.md".to_string()));

        fs::write(&p, "   \n").unwrap();
        assert_eq!(read_pointer(&p), None); // blank → None

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn postfixed_inserts_before_extension() {
        assert_eq!(postfixed("2026-07-14T20.28.md", "review"), "2026-07-14T20.28+review.md");
        assert_eq!(postfixed("TOP.md", "review"), "TOP+review.md");
    }

    #[test]
    fn postfixed_without_extension_appends() {
        assert_eq!(postfixed("NOTES", "review"), "NOTES+review");
    }

    #[test]
    fn body_with_tags_appends_extra_link() {
        assert_eq!(body_with_tags("isg 2026", "shots", None), "isg 2026\n\n@shots\n");
        assert_eq!(
            body_with_tags("isg 2026", "shots", Some("review")),
            "isg 2026\n\n@shots\n@review\n"
        );
    }

    #[test]
    fn would_create_reports_absent_empty_and_seeded() {
        let dir = std::env::temp_dir().join(format!("plc-note-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let root = &dir;
        let opts = NoteOpts::default();

        // Absent → would create, and nothing is written by the check.
        let (new, path) = would_create(root, "sub", "n.md", &opts);
        assert!(new);
        assert!(!path.exists());
        assert!(!dir.join("sub").exists()); // no parent dir created

        // Empty file → still "would create".
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(&path, "").unwrap();
        assert!(would_create(root, "sub", "n.md", &opts).0);

        // Non-empty → would keep.
        fs::write(&path, "x").unwrap();
        assert!(!would_create(root, "sub", "n.md", &opts).0);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn append_line_seeds_header_then_appends() {
        let dir = std::env::temp_dir().join(format!("plc-append-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        // First append seeds the header + tag, sets the transaction off with a
        // blank line, and writes the line.
        let path = append_line(&dir, "sub", "l.md", "ledger", "$ -4.50 EUR  @cash").unwrap();
        let after_first = fs::read_to_string(&path).unwrap();
        assert!(after_first.contains("@ledger\n"), "header seeded: {after_first:?}");
        assert!(after_first.ends_with("@ledger\n\n$ -4.50 EUR  @cash\n"), "{after_first:?}");

        // Second append lands on a new consecutive line — header written once.
        append_line(&dir, "sub", "l.md", "ledger", "$ +7.00 EUR  @cash").unwrap();
        let after_second = fs::read_to_string(&path).unwrap();
        assert_eq!(after_second.matches("@ledger").count(), 1);
        assert!(
            after_second.ends_with("$ -4.50 EUR  @cash\n$ +7.00 EUR  @cash\n"),
            "{after_second:?}"
        );

        fs::remove_dir_all(&dir).ok();
    }
}
