//! What `plc bar` says without a terminal to draw in.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

struct Home(PathBuf);

impl Home {
    fn new(tag: &str) -> Home {
        let name = format!("plc-bar-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(dir.join("palace/notes")).unwrap();
        fs::create_dir_all(dir.join(".plc")).unwrap();
        let rc = "vault = ~/palace\nsign = isg\n";
        fs::write(dir.join(".plc/.plcrc"), rc).unwrap();
        fs::create_dir_all(dir.join(".plc/.plugins")).unwrap();
        let murmur = "names = given\ndir = notes/murmur\ncode = mm\n";
        fs::write(dir.join(".plc/.plugins/murmur.kind"), murmur).unwrap();
        let count = "names = index\ndir = notes/count\ncode = co\n";
        fs::write(dir.join(".plc/.plugins/count.kind"), count).unwrap();
        Home(dir)
    }

    fn bar(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_plc-bar"));
        cmd.args(args).env("HOME", &self.0).stdin(Stdio::null());
        for var in ["PALACE_DIR", "PLC_HOME", plc_plugin::API_ENV] {
            cmd.env_remove(var);
        }
        cmd
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn what_cannot_be_saved_is_refused_before_it_is_typed() {
    let home = Home::new("refused");
    for (args, want) in [
        (&["-x", "a/b"][..], "bar: --postfix must not contain a path"),
        (&["-n", "a/b"], "bar: name must not contain a path separator"),
        (&["-n", " "], "bar: empty name"),
        (&["-k", "murmur", "a/b"], "bar: name must not contain a path separator"),
        (&["-k", "murmur", "idea"], "bar: needs a terminal"),
        (&["-k", "murmur"], "bar: needs a terminal"),
        (&["-e", "/etc/hosts"], "bar: /etc/hosts: not a note of the vault"),
        (&["-e", "./idea"], "bar: ./idea: No such file"),
        (&["-e", "idea"], "bar: no note named idea"),
        (&["-e"], "bar: needs a terminal"),
        (&["-n", "idea"], "bar: needs a terminal"),
        (&["-n"], "bar: needs a terminal"),
        (&["-n", "-x", "call"], "bar: needs a terminal"),
        (&["-n", "-x", "call", "idea"], "bar: needs a terminal"),
        (&["-n", "-x", "call", "a/b"], "bar: name must not contain a path"),
        (&["-n", "my", "idea"], r#"bar: one NAME, not "my" and "idea""#),
        (&["-w"], "bar: needs a terminal; plc shot -i TEXT does not"),
    ] {
        let out = home.bar(args);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(1), "{err}");
        assert!(err.starts_with(want), "{err}");
    }
    let notes = fs::read_dir(home.0.join("palace/notes")).unwrap();
    assert_eq!(notes.count(), 0);
}

#[test]
fn a_name_needs_the_flag_of_its_note() {
    let home = Home::new("no-flag");
    for args in [
        &["idea"][..],
        &["-w", "idea"],
        &["-e", "a.md", "idea"],
        // What a command that failed gives: no reason to ask for a name.
        &["-e", ""],
    ] {
        let out = home.bar(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
    }
}

#[test]
fn a_note_to_edit_is_found_by_name_or_path() {
    let home = Home::new("edit-name");
    let palace = home.0.join("palace");
    for note in ["notes/a/one.md", "notes/b/two.md", "notes/c/two.md"] {
        fs::create_dir_all(palace.join(note).parent().unwrap()).unwrap();
        fs::write(palace.join(note), "text\n").unwrap();
    }
    let path = palace.join("notes/b/two.md");
    for (at, want) in [
        ("one", "bar: needs a terminal"),
        ("one.md", "bar: needs a terminal"),
        ("two", "bar: 2 notes share the name: notes/b/two.md, notes/c"),
        (path.to_str().unwrap(), "bar: needs a terminal"),
    ] {
        let out = home.bar(&["-e", at]);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(err.starts_with(want), "{at}: {err}");
    }
}

#[test]
fn a_note_in_the_current_directory_is_a_path() {
    let home = Home::new("edit-here");
    let palace = home.0.join("palace");
    fs::create_dir_all(home.0.join("out")).unwrap();
    for note in ["palace/notes/idea.md", "palace/idea.md", "out/idea.md"] {
        fs::write(home.0.join(note), "text\n").unwrap();
    }
    for (dir, at, want) in [
        (home.0.join("out"), "idea.md", "bar: idea.md: not a note of"),
        (home.0.join("out"), "idea", "bar: 2 notes share the name"),
        (palace.join("notes"), "idea.md", "bar: needs a terminal"),
    ] {
        let out = home.command(&["-e", at]).current_dir(dir).output();
        let err = String::from_utf8_lossy(&out.unwrap().stderr).into_owned();
        assert!(err.starts_with(want), "{at}: {err}");
    }
}

#[test]
fn help_needs_no_vault() {
    let home = Home::new("help");
    fs::write(home.0.join(".plc/.plcrc"), "").unwrap();
    let page = include_str!("../src/help/bar.txt");
    assert!(page.lines().all(|l| l.chars().count() <= 80));
    let out = home.bar(&["-h"]);
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), page.trim());
}

#[test]
fn a_note_that_is_off_is_refused_before_it_is_typed() {
    let home = Home::new("off");
    let plugins = home.0.join(".plc/.plugins");
    fs::create_dir_all(&plugins).unwrap();
    fs::write(plugins.join("daily.off"), "").unwrap();
    for (args, want) in [
        (&[][..], "bar: daily is off: use -w, or run plc plugin enable"),
        (&["-w"], "bar: needs a terminal"),
        (&["-n"], "bar: needs a terminal"),
        (&["-k", "murmur"], "bar: needs a terminal"),
        (&["-n", "idea"], "bar: needs a terminal"),
        (&["-n", "-x", "a/b"], "bar: --postfix must not contain a path"),
    ] {
        let out = home.bar(args);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(err.starts_with(want), "{args:?}: {err}");
    }
}

#[test]
fn a_kind_is_one_whose_notes_are_named_by_hand() {
    let home = Home::new("kind");
    for (args, want) in [
        (&["-k", "murmur"][..], "bar: needs a terminal"),
        (&["-k", "murmur", "rain"], "bar: needs a terminal"),
        (&["-k", "note", "idea"], "bar: needs a terminal"),
        (&["-k", "murmur", "a/b"], "bar: name must not contain a path"),
        (&["-k", "daily"], "bar: daily notes are not named by hand"),
        (&["-k", "count", "x"], "bar: count notes are not named by hand"),
        (&["-k", "nope", "x"], "bar: no kind of note is named nope"),
    ] {
        let err = home.bar(args).stderr;
        let err = String::from_utf8_lossy(&err).into_owned();
        assert!(err.starts_with(want), "{args:?}: {err}");
    }
    for args in [
        &["-k"][..],
        &["-k", "murmur", "-w"],
        &["-k", "murmur", "-n", "x"],
        &["-k", "murmur", "-x", "a"],
    ] {
        assert_eq!(home.bar(args).status.code(), Some(2), "{args:?}");
    }
    fs::write(home.0.join(".plc/.plcrc"), "vault = ~/palace\n").unwrap();
    let err = String::from_utf8(home.bar(&[]).stderr).unwrap();
    assert!(err.starts_with("bar: no signature: add `sign"), "{err}");
}
