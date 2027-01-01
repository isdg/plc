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

#[test]
fn a_mention_is_shown_under_the_note() {
    let v = Vault::new("mentions");
    let notes = v.0.join("notes");
    let long = "so much text stands before the one place it is said, ";
    let own = "@triage\n\nReading list\n";
    fs::write(notes.join("reading_list.md"), own).unwrap();
    fs::write(
        notes.join("b.md"),
        format!("{long}reading list\n\nmy Reading\nList, a reading list\n"),
    )
    .unwrap();
    fs::write(notes.join("often.md"), "@b reading-list\n\n".repeat(7))
        .unwrap();
    let out = stdout(&v.orphans(&["-m"]).output().unwrap());
    let want = format!(
        "  {}/reading_list.md\n      \
         b.md:1  …the one place it is said, reading list\n      \
         b.md:3  my Reading List, a reading list\n      \
         b.md:4  List, a reading list\n      \
         often.md:1  @b reading-list\n      \
         often.md:3  @b reading-list\n      … and 5 more\n",
        notes.display()
    );
    assert!(out.contains(&want), "{out}");
    assert!(out.contains("Said, not linked:  1 / 6"), "{out}");
    assert!(!out.contains("lone.md"), "{out}");
    let plain = stdout(&v.orphans(&[]).output().unwrap());
    assert!(!plain.contains("reading_list"), "{plain}");
}
