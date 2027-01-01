//! End to end: `plc random` on a small vault.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const DAY: &str = "notes/management/daily/2026/12/2026-12-23.md";
const SHOT: &str = "notes/management/daily/2026/12/2026-12-23T11.42.md";
const SOUP: &str = "notes/cooking/soup.md";
const IDEA: &str = "notes/triage/idea.md";
const LEDGER: &str = "notes/management/ledger/2026-12-23.md";

struct Vault(PathBuf);

impl Vault {
    fn new(tag: &str, notes: &[&str]) -> Vault {
        let name = format!("plc-random-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        let v = Vault(dir);
        fs::create_dir_all(v.0.join("notes")).unwrap();
        v.write(".plc/.plcrc", "");
        for (kind, text) in [
            ("recipe", "names = given\ndir = notes/cooking\ncode = re\n"),
            ("book", "names = own\ndir = notes/management/ledger\ncode = bk"),
        ] {
            v.write(&format!(".plc/.plugins/{kind}.kind"), text);
        }
        for note in notes {
            v.write(note, "text\n");
        }
        v
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn random(&self, args: &[&str]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_plc-random"));
        cmd.args(args).env("HOME", &self.0).env("PALACE_DIR", &self.0);
        for var in ["PLC_HOME", "PLC_PLUGIN_API"] {
            cmd.env_remove(var);
        }
        cmd.output().unwrap()
    }

    /// Each note picked in `runs`, by its path in the vault.
    fn picked(&self, runs: usize, args: &[&str]) -> BTreeSet<String> {
        let root = fs::canonicalize(&self.0).unwrap();
        let pick = |_| {
            let out = self.random(args);
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{err}");
            let path = String::from_utf8(out.stdout).unwrap();
            let path = fs::canonicalize(path.trim_end()).unwrap();
            path.strip_prefix(&root).unwrap().display().to_string()
        };
        (0..runs).map(pick).collect()
    }

    fn refused(&self, args: &[&str]) -> String {
        let out = self.random(args);
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        String::from_utf8(out.stderr).unwrap()
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn set(notes: &[&str]) -> BTreeSet<String> {
    notes.iter().map(|note| note.to_string()).collect()
}

/// 100 runs miss one of four notes once in 10^12.
#[test]
fn picks_any_note_but_one_a_program_makes() {
    let hidden = ".trash/old.md";
    let v = Vault::new("any", &[DAY, SHOT, SOUP, IDEA, LEDGER, hidden]);
    assert_eq!(v.picked(100, &[]), set(&[DAY, SHOT, SOUP, IDEA]));
}

#[test]
fn a_kind_narrows_it() {
    let v = Vault::new("kind", &[DAY, SHOT, SOUP, IDEA, LEDGER]);
    for (kind, note) in [
        ("daily", DAY),
        ("recipe", SOUP),
        ("note", IDEA),
        ("add", IDEA),
        ("book", LEDGER),
    ] {
        assert_eq!(v.picked(8, &["-k", kind]), set(&[note]), "{kind}");
    }
}

#[test]
fn the_notes_dir_may_be_outside_the_vault() {
    let v = Vault::new("outside", &[DAY]);
    let notes = v.0.with_extension("notes");
    v.write(".plc/.plcrc", &format!("notes = {}\n", notes.display()));
    let missing = v.refused(&["-k", "note"]);
    fs::create_dir_all(&notes).unwrap();
    fs::write(notes.join("idea.md"), "text\n").unwrap();
    let out = v.random(&["-k", "note"]);
    fs::remove_dir_all(&notes).unwrap();
    assert_eq!(missing, "random: no notes of kind note yet\n");
    let path = String::from_utf8(out.stdout).unwrap();
    assert_eq!(path.trim_end(), notes.join("idea.md").to_str().unwrap());
}

#[test]
fn with_none_to_pick_it_says_so() {
    let v = Vault::new("none", &[LEDGER]);
    assert_eq!(v.refused(&[]), "random: no notes yet\n");
    let want = "random: no notes of kind recipe yet\n";
    assert_eq!(v.refused(&["-k", "recipe"]), want);
    let want = "random: no kind of note is named soup\n";
    assert_eq!(v.refused(&["-k", "soup"]), want);
}
