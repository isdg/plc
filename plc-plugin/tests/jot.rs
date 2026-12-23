//! End to end: a plugin, the `plc-jot` example, run as plc runs it.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use plc_core::notes;
use plc_plugin::{doctor_api, API, API_ENV};

struct Home(PathBuf);

impl Home {
    fn new(tag: &str) -> Home {
        let name = format!("plc-plugin-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(dir.join("palace/notes")).unwrap();
        fs::create_dir_all(dir.join(".plc")).unwrap();
        let home = Home(dir);
        home.rc("");
        home
    }

    fn rc(&self, more: &str) {
        let rc = format!("vault = ~/palace\n{more}");
        fs::write(self.0.join(".plc/.plcrc"), rc).unwrap();
    }

    fn jot(&self, api: Option<&str>, args: &[&str]) -> Output {
        let test = std::env::current_exe().unwrap();
        let jot = test
            .ancestors()
            .map(|dir| dir.join("examples/plc-jot"))
            .find(|path| path.is_file())
            .expect("cargo test builds the examples");
        let mut cmd = Command::new(jot);
        cmd.args(args).env("HOME", &self.0);
        for var in ["PALACE_DIR", "PLC_HOME", API_ENV] {
            cmd.env_remove(var);
        }
        if let Some(api) = api {
            cmd.env(API_ENV, api);
        }
        cmd.output().unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn stdout(out: &Output) -> String {
    assert!(out.status.success(), "{}", stderr(out));
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).trim_end().to_string()
}

#[test]
fn a_plugin_writes_a_shot_and_prints_its_note() {
    let home = Home::new("shot");
    let note = stdout(&home.jot(Some(&API.to_string()), &["call", "Anna"]));
    home.rc("jot.sign = memo\n");
    assert_eq!(stdout(&home.jot(None, &["buy milk"])), note);
    let text = fs::read_to_string(&note).unwrap();
    let signs: Vec<&str> = text
        .lines()
        .filter(|l| notes::stamp(l).is_some())
        .map(|l| l.split(' ').next().unwrap())
        .collect();
    assert_eq!(signs, ["isg", "jot", "memo"]);
    assert!(text.ends_with("\n\nbuy milk\n"), "{text}");
    let last = home.0.join(".plc/palace/last-shot");
    let last = fs::read_to_string(last).unwrap();
    assert!(note.ends_with(last.lines().next().unwrap()), "{last}");
}

#[test]
fn a_plugin_keeps_its_state_under_the_plc_home() {
    let home = Home::new("state");
    let dir = home.0.join(".plc/palace/jot");
    assert_eq!(stdout(&home.jot(None, &[])), dir.display().to_string());
    assert!(!dir.exists());
}

#[test]
fn a_plugin_of_another_api_writes_nothing() {
    let home = Home::new("api");
    let theirs = (API + 1).to_string();
    let out = home.jot(Some(&theirs), &["hello"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let what = format!("built for plugin API {API}, plc has {theirs}");
    assert_eq!(stderr(&out), format!("jot: {what}: rebuild it"));
    let notes = fs::read_dir(home.0.join("palace/notes")).unwrap();
    assert_eq!(notes.count(), 0);
}

#[test]
fn a_plugin_asked_for_its_checks_does_only_those() {
    let home = Home::new("doctor");
    for (args, fix) in [(&[][..], false), (&["--fix"], true)] {
        let out = stdout(&home.jot(Some(&doctor_api()), args));
        assert_eq!(out, format!("  Doctor — jot signs jot, fix {fix}"));
    }
    let notes = fs::read_dir(home.0.join("palace/notes")).unwrap();
    assert_eq!(notes.count(), 0);
}

#[test]
fn a_bad_postfix_or_vault_is_an_error() {
    let home = Home::new("errors");
    let fails = |want: &str| {
        let out = home.jot(None, &["x"]);
        assert_eq!(out.status.code(), Some(1));
        let err = stderr(&out);
        assert!(err.starts_with(want), "{err}");
    };
    home.rc("jot.sign = a/b\n");
    fails("jot: --postfix must not contain a path separator: a/b");
    home.rc("jot.sign = ledger\n");
    fails("jot: a +ledger postfix makes a file, not a block");
    fs::write(home.0.join(".plc/.plcrc"), "").unwrap();
    fails("jot: palace: no vault");
}

#[test]
fn a_shot_into_a_named_note_finds_or_makes_it() {
    let home = Home::new("named");
    home.rc("jot.note = idea\n");
    let note = PathBuf::from(stdout(&home.jot(None, &["one"])));
    assert_eq!(note, home.0.join("palace/notes/triage/idea.md"));
    let text = fs::read_to_string(&note).unwrap();
    let head = "\n\n[[00_triage]]\n\nidea\n\njot ";
    assert!(text.starts_with("isg 20") && text.contains(head), "{text}");
    assert!(text.ends_with("\n\none\n"), "{text}");

    let kept = home.0.join("palace/notes/Plan.md");
    fs::write(&kept, "kept\n").unwrap();
    home.rc("jot.note = plan\n");
    let found = PathBuf::from(stdout(&home.jot(None, &["two"])));
    assert_eq!(found, kept);
    let text = fs::read_to_string(&kept).unwrap();
    assert!(text.starts_with("kept\n\njot 20"), "{text}");
    assert!(text.ends_with("\n\ntwo\n"), "{text}");
    let last = home.0.join(".plc/palace/last-shot");
    let last = fs::read_to_string(last).unwrap();
    assert!(last.starts_with("notes/Plan.md\njot 20"), "{last}");
}
