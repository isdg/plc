//! Renaming a note: its file, and each link that leads to it.
//!
//! [`plan`] only reads, so that a dry run and an editor can show or apply
//! the same changes that [`Rename::apply`] writes.

use std::fs;
use std::ops::Range;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use crate::kind::{self, Kind};
use crate::{activity, at, edit, fold_name, note, notes};
use crate::{links, normalize_target, rewritten};

/// What a file name can hold that a link reads as more than a name.
const LINK_MARKS: [char; 6] = ['[', ']', '|', '#', '^', '\n'];

/// `text` in place of the bytes at `range`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

/// A note whose text changes, at its path before the rename.
#[derive(Debug)]
pub struct Change {
    pub path: PathBuf,
    pub old: String,
    /// In order, none over another.
    pub edits: Vec<Edit>,
    /// How many of the edits are links: one may be the note's title.
    pub links: usize,
}

impl Change {
    fn new_text(&self) -> String {
        let mut out = String::with_capacity(self.old.len());
        let mut at = 0;
        for edit in &self.edits {
            out.push_str(&self.old[at..edit.range.start]);
            out.push_str(&edit.text);
            at = edit.range.end;
        }
        out + &self.old[at..]
    }
}

/// A note to rename, and all that changes with it.
#[derive(Debug)]
pub struct Rename {
    pub from: PathBuf,
    pub to: PathBuf,
    pub changes: Vec<Change>,
    /// Where the old name stays, by note and line from 1: an account or a
    /// category of a ledger entry, or a `[[name]]` in code.
    pub kept: Vec<(PathBuf, usize)>,
    /// How many links say the new name already, and will lead to the note.
    pub met: usize,
}

/// Plan to name the note at `from` `new`, in the dir it is in. `texts` are
/// all the notes of the vault at `root`, with what they hold.
pub fn plan(
    root: &Path,
    kinds: &[Kind],
    from: &Path,
    new: &str,
    texts: impl IntoIterator<Item = (PathBuf, String)>,
) -> Result<Rename, String> {
    let old = notes::stem(from).ok_or("not a note")?;
    if let Some(kind) = kind::names(kinds, root, from) {
        let name = kind.name;
        return Err(format!("{old}: plc finds a {name} note by its name"));
    }
    let file = note::md_name(new)?;
    let to = from.with_file_name(&file);
    let name = notes::stem(Path::new(&file)).unwrap_or_default();
    if name.starts_with('.') || name.is_empty() {
        return Err(format!("{file}: plc reads no hidden file"));
    }
    if name.contains(LINK_MARKS) {
        return Err(format!("{name}: a link can't hold [ ] | # or ^"));
    }
    if to == from {
        return Err(format!("{old}: that is its name already"));
    }
    let (was, will) = (fold_name(old), fold_name(name));
    let mut plan = Rename {
        from: from.to_path_buf(),
        to,
        changes: Vec::new(),
        kept: Vec::new(),
        met: 0,
    };
    for (path, text) in texts {
        let own = path == from;
        let named = notes::stem(&path).map(fold_name);
        if !own && named.as_ref() == Some(&will) {
            return Err(taken(root, &path));
        }
        if !own && named.as_ref() == Some(&was) {
            let other = shown(root, &path);
            return Err(format!(
                "{old}: its links lead to {other} too, rename one by hand"
            ));
        }
        let title = title(&text, old, new).filter(|_| own);
        plan.add(path, text, title, (&was, &will), name);
    }
    // A note there is found above, by its name as the disk spells it.
    if is_taken(&plan.to, from) {
        return Err(taken(root, &plan.to));
    }
    plan.changes.sort_by(|a, b| a.path.cmp(&b.path));
    plan.kept.sort();
    Ok(plan)
}

impl Rename {
    fn add(
        &mut self,
        path: PathBuf,
        text: String,
        title: Option<Edit>,
        (was, will): (&str, &str),
        name: &str,
    ) {
        let found: Vec<_> = links(&text).collect();
        let mut edits = Vec::new();
        let mut plain = None;
        for (i, link) in found.iter().enumerate() {
            let target = normalize_target(link.inner);
            if target == will && was != will {
                self.met += 1;
            }
            if target != was {
                continue;
            }
            let start = link.range.start;
            let is_link = !text[start..].starts_with("[[")
                || plain
                    .get_or_insert_with(|| at::Plain::new(&text))
                    .holds(link);
            if is_link && !at::is_of_ledger(&text, &found[..i], link) {
                let text = rewritten(&text, link, name);
                edits.push(Edit { range: link.range.clone(), text });
            } else {
                let line = text[..start].matches('\n').count() + 1;
                self.kept.push((path.clone(), line));
            }
        }
        let links = edits.len();
        edits.extend(title);
        edits.sort_by_key(|edit| edit.range.start);
        if !edits.is_empty() {
            self.changes.push(Change { path, old: text, edits, links });
        }
    }

    /// How many links change.
    pub fn links(&self) -> usize {
        self.changes.iter().map(|change| change.links).sum()
    }

    /// Write the changes, then move the file. When one fails, those before
    /// it are undone. A note keeps its modified time.
    pub fn apply(&self) -> Result<(), String> {
        for (n, change) in self.changes.iter().enumerate() {
            let text = change.new_text();
            edit::rewrite(&change.path, &change.old, &text)
                .map_err(|e| self.undo(n, e))?;
        }
        let moved = match is_taken(&self.to, &self.from) {
            false => fs::rename(&self.from, &self.to)
                .map_err(|e| format!("{}: {e}", self.to.display())),
            true => Err(format!("{} is there now", self.to.display())),
        };
        moved.map_err(|e| self.undo(self.changes.len(), e))
    }

    /// Put back the first `n` changes: what to say of it after `why`.
    fn undo(&self, n: usize, why: String) -> String {
        let back = self.changes[..n].iter().filter_map(|change| {
            let text = change.new_text();
            edit::rewrite(&change.path, &text, &change.old).err()
        });
        let left: Vec<String> = back.collect();
        if left.is_empty() {
            return format!("{why}; nothing is renamed");
        }
        let left = left.join("\n  ");
        format!("{why}; these hold the new name still:\n  {left}")
    }
}

/// The edit that renames the title plc seeds under the header of `text`,
/// while it is still the name of the note `old`.
fn title(text: &str, old: &str, new: &str) -> Option<Edit> {
    let range = activity::title(text, old)?;
    let new = new.trim();
    let new = new.strip_suffix(".md").unwrap_or(new);
    let text = new.split('+').next().unwrap_or(new).trim();
    (!text.is_empty()).then(|| Edit { range, text: text.to_string() })
}

/// Whether something other than `from` is at `to`, a dead symlink included.
fn is_taken(to: &Path, from: &Path) -> bool {
    fs::symlink_metadata(to).is_ok() && !is_same_file(to, from)
}

/// Whether both are one file: by a link, say, or as two cases of its name
/// are on macOS.
pub fn is_same_file(a: &Path, b: &Path) -> bool {
    let id = |path: &Path| fs::metadata(path).map(|m| (m.dev(), m.ino()));
    matches!((id(a), id(b)), (Ok(a), Ok(b)) if a == b)
}

fn shown(root: &Path, path: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).display().to_string()
}

fn taken(root: &Path, path: &Path) -> String {
    format!("{} is there already", shown(root, path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kind::BUILT_IN;

    struct Vault(PathBuf);

    impl Vault {
        fn new(tag: &str, notes: &[(&str, &str)]) -> Vault {
            let name = format!("plc-rename-{tag}-{}", std::process::id());
            let root = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&root);
            let vault = Vault(root);
            for (rel, text) in notes {
                let path = vault.0.join(rel);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            vault
        }

        fn plan(&self, from: &str, new: &str) -> Result<Rename, String> {
            let read = |p: PathBuf| {
                let text = fs::read_to_string(&p).ok()?;
                Some((p, text))
            };
            let texts = notes::walk(&self.0).filter_map(read);
            plan(&self.0, BUILT_IN, &self.0.join(from), new, texts)
        }

        fn read(&self, rel: &str) -> String {
            fs::read_to_string(self.0.join(rel)).unwrap()
        }
    }

    impl Drop for Vault {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn renamed(text: &str, old: &str, new: &str) -> String {
        let notes = [("old.md", ""), ("n.md", text)];
        let tag = format!("text-{old}-{}", text.len());
        let vault = Vault::new(&tag, &notes);
        let from = format!("{old}.md");
        fs::rename(vault.0.join("old.md"), vault.0.join(&from)).unwrap();
        vault.plan(&from, new).unwrap().apply().unwrap();
        vault.read("n.md")
    }

    #[test]
    fn every_form_of_link_follows() {
        let text = "@old, (@Old#Top) [[x/old#Two words|it]] ![[old^b]]\n\
                    @older me@old.com @old+x\n";
        let want = "@new, (@new#Top) [[x/new#Two words|it]] ![[new^b]]\n\
                    @older me@old.com @old+x\n";
        assert_eq!(renamed(text, "old", "new"), want);
        assert_eq!(renamed("see @old.\n", "old", "a (b)"), "see [[a_(b)]].\n");
        let got = renamed("@дар [[ДАР]]\n", "Дар", "речь");
        assert_eq!(got, "@речь [[речь]]\n");
    }

    #[test]
    fn a_link_in_a_bracket_is_still_one() {
        let got = renamed("see [@old] end\n", "old", "who?");
        assert_eq!(got, "see [ [[who?]]] end\n");
        let found: Vec<_> = links(&got).map(|l| l.inner).collect();
        assert_eq!(found, ["who?"]);
        assert_eq!(renamed("see [@old]\n", "old", "new"), "see [@new]\n");
    }

    #[test]
    fn a_dead_symlink_is_not_replaced() {
        let vault = Vault::new("dead-link", &[("a.md", "")]);
        let to = vault.0.join("z.md");
        std::os::unix::fs::symlink("gone", &to).unwrap();
        let err = vault.plan("a.md", "z").unwrap_err();
        assert_eq!(err, "z.md is there already");
    }

    #[test]
    fn code_and_citations_stay() {
        let text = "`@old` `[[old]]` [[old]](http://x) @old\n";
        let want = "`@old` `[[old]]` [[old]](http://x) @new\n";
        assert_eq!(renamed(text, "old", "new"), want);
    }

    #[test]
    fn a_ledger_keeps_its_names() {
        let text = "$ ^a1 * -4.50 EUR @cash #cash ~cash with @cash\n\
                    \x20   #cash -1 EUR\n\n\
                    $ 5 EUR [[my card]] > @cash\n\n\
                    $ 5 @[[cash]] #[[cash]] of [[cash]]\n\npaid in @cash\n";
        let want = "$ ^a1 * -4.50 EUR @cash #cash ~cash with @till\n\
                    \x20   #cash -1 EUR\n\n\
                    $ 5 EUR [[my card]] > @cash\n\n\
                    $ 5 @[[cash]] #[[cash]] of [[till]]\n\npaid in @till\n";
        assert_eq!(renamed(text, "cash", "till"), want);
    }

    #[test]
    fn the_title_follows_while_it_is_the_name() {
        let head = "ada 2026-07-19 15:22:06 +0200\n\n@triage\n\n";
        let text = format!("{head}my idea\nmy idea, and @my_idea\n");
        let vault = Vault::new("title", &[("my_idea+x.md", &text)]);
        vault.plan("my_idea+x.md", "a plan+y").unwrap().apply().unwrap();
        let want = format!("{head}a plan\nmy idea, and @my_idea\n");
        assert_eq!(vault.read("a_plan+y.md"), want);
        let plan = vault.plan("a_plan+y.md", "b").unwrap();
        assert_eq!((plan.links(), plan.changes.len()), (0, 1));
    }

    #[test]
    fn what_is_in_the_way_is_said() {
        let notes = [
            ("a.md", ""),
            ("sub/B.md", ""),
            ("c.md", ""),
            ("sub/c.md", "@gone @gone\n"),
            ("notes/management/daily/2026/07/2026-07-19.md", ""),
        ];
        let vault = Vault::new("refused", &notes);
        fs::write(vault.0.join("sub/C2.md"), "").unwrap();
        let no = |from, new| vault.plan(from, new).unwrap_err();
        assert_eq!(no("a.md", "b"), "sub/B.md is there already");
        assert_eq!(no("a.md", "a"), "a: that is its name already");
        assert!(no("c.md", "d").contains("lead to sub/c.md too"));
        assert!(no("a.md", "x/y").contains("path separator"));
        assert!(no("a.md", ".x").contains("hidden"));
        assert!(no("a.md", "x#y").contains("can't hold"));
        let day = "notes/management/daily/2026/07/2026-07-19.md";
        assert!(no(day, "x").contains("finds a daily note by its name"));
        assert_eq!(vault.plan("a.md", "gone").unwrap().met, 2);
    }

    #[test]
    fn the_case_of_a_name_can_change() {
        let vault = Vault::new("case", &[("a.md", "@a\n")]);
        let plan = vault.plan("a.md", "A").unwrap();
        assert_eq!(plan.met, 0);
        plan.apply().unwrap();
        let names: Vec<_> = notes::walk(&vault.0).collect();
        assert_eq!(names, [vault.0.join("A.md")]);
        assert_eq!(vault.read("A.md"), "@A\n");
    }

    #[test]
    fn a_rename_that_fails_changes_nothing() {
        let notes = [("a.md", ""), ("b.md", "@a 1\n"), ("c.md", "@a 2\n")];
        let vault = Vault::new("undo", &notes);
        let plan = vault.plan("a.md", "z").unwrap();
        fs::write(vault.0.join("c.md"), "@a, edited\n").unwrap();
        let err = plan.apply().unwrap_err();
        assert!(err.ends_with("; nothing is renamed"), "{err}");
        assert_eq!(vault.read("b.md"), "@a 1\n");
        assert_eq!(vault.read("c.md"), "@a, edited\n");
        assert!(vault.0.join("a.md").exists());

        let plan = vault.plan("a.md", "z").unwrap();
        fs::write(vault.0.join("z.md"), "mine").unwrap();
        assert!(plan.apply().unwrap_err().contains("is there now"));
        assert_eq!(vault.read("b.md"), "@a 1\n");
        assert_eq!(vault.read("z.md"), "mine");
    }

    #[test]
    fn a_note_keeps_its_modified_time() {
        let vault = Vault::new("mtime", &[("a.md", ""), ("b.md", "@a\n")]);
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(9);
        let b = vault.0.join("b.md");
        fs::File::options()
            .write(true)
            .open(&b)
            .unwrap()
            .set_modified(at)
            .unwrap();
        vault.plan("a.md", "z").unwrap().apply().unwrap();
        assert_eq!(vault.read("b.md"), "@z\n");
        assert_eq!(fs::metadata(&b).unwrap().modified().unwrap(), at);
    }
}
