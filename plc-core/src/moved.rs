//! Moving a file from where an older plc kept it, such that no failure and
//! no second path to one file loses the only copy.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Move `old` to `new`, maybe on another filesystem. A copy cut short is never
/// at `new`, where it would pass for the whole one.
pub fn move_file(old: &Path, new: &Path) -> io::Result<()> {
    if let Some(dir) = new.parent() {
        fs::create_dir_all(dir)?;
    }
    let part = beside(new, ".part");
    fs::copy(old, &part)
        .and_then(|_| fs::rename(&part, new))
        .inspect_err(|_| drop(fs::remove_file(&part)))?;
    drop_copy(old, new).map(drop)
}

/// Delete `old` if `new` stays without it, and say whether it did. A link or
/// a mount can make both one file, and not every mount shows that by its
/// inode: so `old` is first put aside, and back when `new` went with it.
pub fn drop_copy(old: &Path, new: &Path) -> io::Result<bool> {
    let aside = beside(old, ".old");
    if aside.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} is in the way", aside.display()),
        ));
    }
    fs::rename(old, &aside)?;
    // Read, as a mount may still list what it can no longer open.
    if fs::read(new).is_ok() {
        fs::remove_file(&aside)?;
        return Ok(true);
    }
    fs::rename(&aside, old)?;
    Ok(false)
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    name.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let name = format!("plc-moved-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("vault")).unwrap();
        fs::write(dir.join("vault/a"), "text").unwrap();
        dir
    }

    #[test]
    fn a_copy_goes_but_not_the_file_itself() {
        let dir = tmp("drop");
        let (old, new) = (dir.join("vault/a"), dir.join("state/a"));
        std::os::unix::fs::symlink(dir.join("vault"), dir.join("state"))
            .unwrap();
        assert!(!drop_copy(&old, &new).unwrap());
        assert_eq!(fs::read_to_string(&new).unwrap(), "text");

        fs::remove_file(dir.join("state")).unwrap();
        fs::create_dir(dir.join("state")).unwrap();
        fs::write(&new, "text").unwrap();
        assert!(drop_copy(&old, &new).unwrap());
        assert_eq!(fs::read_dir(dir.join("vault")).unwrap().count(), 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_move_that_fails_leaves_no_part_of_it() {
        let dir = tmp("fail");
        let (old, new) = (dir.join("vault/a"), dir.join("state/a"));
        // A dir there makes the last step, the rename, fail.
        fs::create_dir_all(new.join("full")).unwrap();
        move_file(&old, &new).unwrap_err();
        assert_eq!(fs::read_to_string(&old).unwrap(), "text");
        assert_eq!(fs::read_dir(dir.join("state")).unwrap().count(), 1);

        fs::remove_dir_all(&new).unwrap();
        move_file(&old, &new).unwrap();
        assert_eq!(fs::read_to_string(&new).unwrap(), "text");
        assert!(!old.exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
