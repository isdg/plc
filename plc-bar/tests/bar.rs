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
        fs::write(dir.join(".plc/.plcrc"), "vault = ~/palace\n").unwrap();
        Home(dir)
    }

    fn bar(&self, args: &[&str]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_plc-bar"));
        cmd.args(args).env("HOME", &self.0).stdin(Stdio::null());
        for var in ["PALACE_DIR", "PLC_HOME", plc_plugin::API_ENV] {
            cmd.env_remove(var);
        }
        cmd.output().unwrap()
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
        (&["-m", "a/b"], "bar: name must not contain a path separator"),
        (&["-m", "idea"], "bar: needs a terminal"),
        (&["-m"], "bar: needs a terminal"),
        (&["-e", "/etc/hosts"], "bar: /etc/hosts: not a note of the vault"),
        (&["-n", "idea"], "bar: needs a terminal"),
        (&["-n"], "bar: needs a terminal"),
        (&["-n", "-x", "call"], "bar: needs a terminal"),
        (&["-n", "-x", "call", "idea"], "bar: needs a terminal"),
        (&["-n", "-x", "call", "a/b"], "bar: name must not contain a path"),
        (&["-n", "my", "idea"], r#"bar: one NAME, not "my" and "idea""#),
        (&["-n", "-x", "ledger"], "bar: a +ledger postfix makes a file"),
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
    for args in [&["idea"][..], &["-w", "idea"], &["-e", "a.md", "idea"]] {
        let out = home.bar(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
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
