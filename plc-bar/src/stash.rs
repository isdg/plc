//! The one text put aside with Ctrl-Shift-S, for this bar or a later one.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use plc_bar::input::Input;
use plc_plugin::Context;

/// A bar can do without its dir: only a swap fails then.
pub struct Stash(Result<PathBuf, String>);

impl Stash {
    pub fn of(ctx: &Context) -> Stash {
        Stash(ctx.state_dir())
    }

    pub fn is_full(&self) -> bool {
        self.0.as_ref().is_ok_and(|dir| dir.join("stash").exists())
    }

    /// Have the text in `input` and the one here change places; with none
    /// in either, `input` keeps what undo could bring back.
    pub fn trade(&self, input: &mut Input) -> Result<(), String> {
        let old = self.swap(input.text())?;
        if !old.is_empty() || !input.text().trim().is_empty() {
            input.replace(&old);
        }
        Ok(())
    }

    /// Put `text` aside, a blank one as none, and return what was there.
    /// When it fails, what was there still is.
    fn swap(&self, text: &str) -> Result<String, String> {
        let dir = self.0.as_ref().map_err(String::clone)?;
        swap(dir, text).map_err(|e| format!("stash: {e}"))
    }
}

fn swap(dir: &Path, text: &str) -> io::Result<String> {
    fs::create_dir_all(dir)?;
    // Two bars at once would both take the same text, or lose one.
    let lock = private(&dir.join("stash.lock"))?;
    lock.lock()?;
    let path = dir.join("stash");
    let old = match fs::read_to_string(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        read => Some(read?),
    };
    if !text.trim().is_empty() {
        let new = dir.join("stash.new");
        let mut file = private(&new)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&new, &path)?;
    } else if old.is_some() {
        fs::remove_file(&path)?;
    }
    Ok(old.unwrap_or_default())
}

/// An empty file only the user can read: the vault may be encrypted, and
/// this is outside it.
fn private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    options.open(path)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use plc_bar::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use plc_bar::input::Asked;

    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(tag: &str) -> Dir {
            let name = format!("plc-stash-{tag}-{}", std::process::id());
            Dir(std::env::temp_dir().join(name))
        }

        fn stash(&self) -> Stash {
            Stash(Ok(self.0.join("bar")))
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_text_waits_for_the_next_bar() {
        let dir = Dir::new("waits");
        assert!(!dir.stash().is_full());
        for (text, want, full) in [
            ("", "", false),
            ("да\n two ", "", true),
            ("three", "да\n two ", true),
            (" \n", "three", false),
            ("", "", false),
        ] {
            let was = dir.stash().swap(text);
            assert_eq!(was.as_deref(), Ok(want), "{text:?}");
            assert_eq!(dir.stash().is_full(), full, "{text:?}");
        }
    }

    /// The text after `typed` and the Ctrl `keys`, an s being the stash's.
    fn after(stash: &Stash, typed: &str, keys: &str) -> String {
        let mut input = Input::default();
        input.on(&Event::Paste(typed.into()), 80);
        for c in keys.chars() {
            // Ctrl-Shift-s, the stash.
            let c = if c == 's' { 'S' } else { c };
            let key = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
            if input.on(&Event::Key(key), 80) == Some(Asked::Stash) {
                stash.trade(&mut input).unwrap();
            }
        }
        input.text().to_string()
    }

    #[test]
    fn a_cleared_text_outlives_a_swap() {
        let dir = Dir::new("cleared");
        for (old, keys, want) in [
            ("", "cs_", "draft"),
            ("", "csy", "draft"),
            ("old", "csy", "olddraft"),
            ("old", "cs_", "old"),
            ("old", "s_", "old"),
            ("", "s_", ""),
            ("", "ss", "draft"),
        ] {
            dir.stash().swap(old).unwrap();
            let text = after(&dir.stash(), "draft", keys);
            assert_eq!(text, want, "{old:?} {keys}");
        }
    }

    #[test]
    fn only_the_user_can_read_it() {
        let dir = Dir::new("private");
        dir.stash().swap("text").unwrap();
        let file = fs::metadata(dir.0.join("bar/stash")).unwrap();
        assert_eq!(file.permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_failed_swap_keeps_what_was_there() {
        let dir = Dir::new("failed");
        dir.stash().swap("old").unwrap();
        fs::create_dir(dir.0.join("bar/stash.new")).unwrap();
        let err = dir.stash().swap("new").unwrap_err();
        assert!(err.starts_with("stash: "), "{err}");
        assert_eq!(dir.stash().swap("").as_deref(), Ok("old"));

        let none = Stash(Err("no dir".into()));
        assert!(!none.is_full());
        assert_eq!(none.swap("text"), Err("no dir".into()));
    }

    #[test]
    fn bars_at_once_lose_and_double_nothing() {
        let dir = Dir::new("at-once");
        let mut seen: Vec<String> = std::thread::scope(|scope| {
            let bar = |i: usize| {
                let stash = dir.stash();
                move || stash.swap(&i.to_string()).unwrap()
            };
            let bars: Vec<_> =
                (10..40).map(|i| scope.spawn(bar(i))).collect();
            bars.into_iter().map(|b| b.join().unwrap()).collect()
        });
        seen.push(dir.stash().swap("").unwrap());
        seen.sort();
        let all = (10..40).map(|i| i.to_string());
        let want: Vec<_> = [String::new()].into_iter().chain(all).collect();
        assert_eq!(seen, want);
    }
}
