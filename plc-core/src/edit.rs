//! Changing the text of a note that is there already, whole.

use std::path::{Path, PathBuf};
use std::{fs, io, process};

use crate::{lone_link, note, notes};

/// A note as it was when opened. Its header, the stamp on its first line and
/// the tags under it, is no part of its text, and is kept as written.
#[derive(Debug)]
pub struct Open {
    path: PathBuf,
    held: String,
    /// Where in `held` the text starts.
    body: usize,
}

impl Open {
    /// Open the note at `path`: one with control characters is refused, as
    /// what edits it could not show them, and would lose them.
    pub fn read(path: &Path) -> Result<Open, String> {
        let shown = path.display();
        let held =
            fs::read_to_string(path).map_err(|e| format!("{shown}: {e}"))?;
        let odd = |c: char| c.is_control() && !matches!(c, '\n' | '\t');
        if held.contains(odd) {
            let what = "holds control characters, open it in an editor";
            return Err(format!("{shown}: {what}"));
        }
        let body = header(&held);
        Ok(Open { path: path.to_path_buf(), held, body })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What is under the header, less the newlines that end it.
    pub fn text(&self) -> &str {
        self.held[self.body..].trim_end_matches('\n')
    }

    /// Have the note hold `text` under its header, unless it is no longer
    /// as it was opened: then it is left alone.
    pub fn save(&self, text: &str) -> Result<(), String> {
        let shown = self.path.display();
        let now = match fs::read(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            read => Some(read.map_err(|e| format!("{shown}: {e}"))?),
        };
        if now.as_deref() != Some(self.held.as_bytes()) {
            return Err("the note changed on disk, not saved".to_string());
        }
        let head = &self.held[..self.body];
        let gap = if head.is_empty() { "" } else { note::gap(head) };
        let text = text.trim_start_matches('\n').trim_end();
        replace(&self.path, &format!("{head}{gap}{text}\n"))
            .map_err(|e| format!("{shown}: {e}"))
    }
}

/// Where the header of `text` ends, the blank lines after it included.
fn header(text: &str) -> usize {
    let mut lines = text.split_inclusive('\n');
    let first = lines.next().unwrap_or_default();
    if notes::stamp(first).is_none() {
        return 0;
    }
    let rest = lines.take_while(|line| {
        line.trim().is_empty() || lone_link(line).is_some()
    });
    first.len() + rest.map(str::len).sum::<usize>()
}

/// Have the file at `path` hold `new`, if it still holds `old`. It keeps its
/// modified time, which dates a note with no stamp.
pub(crate) fn rewrite(path: &Path, old: &str, new: &str) -> Result<(), String> {
    let shown = path.display();
    let err = |e: io::Error| format!("{shown}: {e}");
    let modified =
        fs::metadata(path).and_then(|m| m.modified()).map_err(err)?;
    if fs::read(path).map_err(err)? != old.as_bytes() {
        return Err(format!("{shown} changed meanwhile"));
    }
    replace(path, new).map_err(err)?;
    let file = fs::File::options().write(true).open(path);
    file.and_then(|f| f.set_modified(modified)).map_err(err)
}

/// Replace the file at `path`, or the one it links to, by a rename: a crash
/// leaves either text whole.
fn replace(path: &Path, text: &str) -> io::Result<()> {
    let path = fs::canonicalize(path)?;
    // A rename would replace a read-only file too.
    fs::OpenOptions::new().write(true).open(&path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = path.with_file_name(format!(".{name}.{}.tmp", process::id()));
    fs::write(&new, text)
        .and_then(|()| fs::metadata(&path))
        .and_then(|old| fs::set_permissions(&new, old.permissions()))
        .and_then(|()| fs::rename(&new, &path))
        .inspect_err(|_| drop(fs::remove_file(&new)))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{symlink, PermissionsExt as _};

    use super::*;

    const HEAD: &str = "isg7 2026-02-03 12:05:06 +0000\n\n@isg\n[[a b]]\n";

    struct Dir(PathBuf);

    impl Dir {
        fn new(tag: &str) -> Dir {
            let name = format!("plc-edit-{tag}-{}", process::id());
            let dir = std::env::temp_dir().join(name);
            fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }

        fn note(&self, text: &str) -> PathBuf {
            let path = self.0.join("note.md");
            fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_header_is_kept_and_not_shown() {
        let dir = Dir::new("header");
        let later = "one\n\nisg 2026-02-04 12:05:06 +0000\n\n@pr\ntwo";
        for (held, text, saved) in [
            (format!("{HEAD}\n{later}\n\n"), later, format!("{HEAD}\nnew\n")),
            (format!("{HEAD}tight\n"), "tight", format!("{HEAD}\nnew\n")),
            (HEAD.to_string(), "", format!("{HEAD}\nnew\n")),
            (HEAD.trim_end().into(), "", format!("{HEAD}\nnew\n")),
            ("@isg\n\tno stamp".into(), "@isg\n\tno stamp", "new\n".into()),
            (String::new(), "", "new\n".into()),
        ] {
            let path = dir.note(&held);
            let open = Open::read(&path).unwrap();
            assert_eq!(open.text(), text);
            open.save("\nnew \n\n").unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), saved);
        }
    }

    #[test]
    fn a_note_changed_meanwhile_is_left_alone() {
        let dir = Dir::new("changed");
        let path = dir.note("one\n");
        let open = Open::read(&path).unwrap();
        fs::write(&path, "two\n").unwrap();
        assert!(open.save("mine").unwrap_err().contains("changed on disk"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "two\n");
        fs::remove_file(&path).unwrap();
        assert!(open.save("mine").unwrap_err().contains("changed on disk"));
        assert!(!path.exists());
    }

    #[test]
    fn a_link_and_the_permissions_outlive_a_save() {
        let dir = Dir::new("link");
        let path = dir.note("one\n");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.0.join("link.md");
        symlink(&path, &link).unwrap();
        Open::read(&link).unwrap().save("two").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(&path).unwrap(), "two\n");
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    }

    #[test]
    fn a_read_only_note_is_left_alone() {
        let dir = Dir::new("read-only");
        let path = dir.note("one\n");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        // Root may write it all the same.
        let may = fs::OpenOptions::new().write(true).open(&path).is_ok();
        let saved = Open::read(&path).unwrap().save("two");
        assert_eq!(saved.is_ok(), may);
        let want = if may { "two\n" } else { "one\n" };
        assert_eq!(fs::read_to_string(&path).unwrap(), want);
    }

    #[test]
    fn control_characters_are_refused() {
        let dir = Dir::new("control");
        for text in ["a\r\nb", "a\x1b[31m"] {
            let err = Open::read(&dir.note(text)).unwrap_err();
            assert!(err.ends_with("open it in an editor"), "{err}");
        }
    }
}
