//! End to end: `plc orphans` on a small vault.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Vault(PathBuf);

impl Vault {
    fn new(tag: &str) -> Vault {
        let name = format!("plc-orphans-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("notes/sub")).unwrap();
        for (note, text) in [
            ("a", "[[b]]\n"),
            ("b", "text\n"),
            ("lone", "text\n"),
            ("sub/z", ""),
        ] {
            let path = dir.join(format!("notes/{note}.md"));
            fs::write(path, text).unwrap();
        }
        Vault(dir)
    }

    fn orphans(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_plc-orphans"));
        cmd.args(args).env("HOME", &self.0).env("PALACE_DIR", &self.0);
        for var in ["PLC_HOME", "PLC_PLUGIN_API"] {
            cmd.env_remove(var);
        }
        cmd
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn stdout(out: &Output) -> String {
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    String::from_utf8_lossy(&out.stdout).to_string()
}

#[test]
fn lists_the_notes_no_link_joins() {
    let v = Vault::new("list");
    let out = stdout(&v.orphans(&[]).output().unwrap());
    assert!(out.contains("True orphans:  2 / 4"), "{out}");
    let notes = v.0.join("notes").display().to_string();
    let want = format!("\n  {notes}/lone.md\n  {notes}/sub/z.md\n");
    assert!(out.contains(&want), "{out}");
    let out = stdout(&v.orphans(&["-v"]).output().unwrap());
    assert!(out.contains(&format!("5 B   {notes}/lone.md")), "{out}");
}

#[test]
fn a_root_needs_no_vault() {
    let v = Vault::new("root");
    let run = |root: &str| {
        let mut cmd = v.orphans(&["-r", root]);
        cmd.current_dir(&v.0).env_remove("PALACE_DIR").output().unwrap()
    };
    let out = stdout(&run("notes/sub/"));
    assert!(out.contains("\n  notes/sub/z.md\n"), "{out}");
    let gone = run("gone");
    assert_eq!(gone.status.code(), Some(1));
    let err = String::from_utf8_lossy(&gone.stderr).to_string();
    assert_eq!(err, "orphans: cannot open gone\n");
}
