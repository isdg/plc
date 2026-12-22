//! End to end: machine state lives in `<plc home>/<vault name>`, while the
//! vault's own `.plc` keeps only the settings that travel with it.

mod common;

use std::fs;

use common::{display, fail, ok, Home};

const LOG: &str = "last-transactions";
const POINTERS: [&str; 4] =
    ["last-todo", "last-isg", "last-shot", "last-weekly-shot"];

fn with_vault(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    home
}

#[test]
fn ledger_log_goes_to_the_state_dir() {
    let home = with_vault("state-log");
    ok(&mut home.plc(&["ledger", "last"]));
    assert!(home.path(".plc/palace").join(LOG).is_file());
    assert!(!home.path("palace/.plc").join(LOG).exists());
}

#[test]
fn legacy_log_moves_to_the_state_dir() {
    let home = with_vault("state-legacy");
    let legacy = home.write("palace/.plc/last-transactions", "stale\n");
    ok(&mut home.plc(&["ledger", "last"]));
    assert!(!legacy.exists());
    assert!(home.path(".plc/palace").join(LOG).is_file());
}

#[test]
fn legacy_log_is_dropped_beside_a_current_one() {
    let home = with_vault("state-both");
    home.write(".plc/palace/last-transactions", "current\n");
    let legacy = home.write("palace/.plc/last-transactions", "stale\n");
    ok(&mut home.plc(&["ledger", "last"]));
    assert!(!legacy.exists());
    assert!(home.path(".plc/palace").join(LOG).is_file());
}

#[test]
fn plc_home_relocates_the_state() {
    let home = Home::new("state-plc-home");
    home.vault("palace");
    home.write("elsewhere/.plcrc", "vault = ~/palace\n");
    let mut cmd = home.plc(&["ledger", "last"]);
    ok(cmd.env("PLC_HOME", home.path("elsewhere")));
    assert!(home.path("elsewhere/palace").join(LOG).is_file());
    assert!(!home.path(".plc").exists());
}

#[test]
fn no_pointer_is_kept_in_the_vault() {
    let home = with_vault("state-pointers");
    for args in [&["todo", "-n"][..], &["isg", "-n"], &["shot", "-w"]] {
        ok(&mut home.plc(args));
    }
    for name in POINTERS {
        assert!(home.path(".plc/palace").join(name).is_file(), "{name}");
    }
    assert!(!home.path("palace/.plc").exists());
}

#[test]
fn legacy_pointers_move_to_the_state_dir() {
    let home = with_vault("state-pointers-legacy");
    let todo = "palace/notes/management/todo";
    let old = home.write(&format!("{todo}/todo-2026-W01.md"), "a\n");
    home.write(&format!("{todo}/todo-2026-W02.md"), "b\n");
    home.write("palace/.plc/config", "[accounts]\nmonzo\n");
    for name in POINTERS {
        home.write(&format!("palace/.plc/{name}"), "todo-2026-W01.md\n");
    }
    home.write(".plc/palace/last-isg", "current\n");
    assert_eq!(ok(&mut home.plc(&["todo"])), display(&old));
    for name in POINTERS {
        assert!(!home.path("palace/.plc").join(name).exists(), "{name}");
        assert!(home.path(".plc/palace").join(name).is_file(), "{name}");
    }
    let isg = fs::read_to_string(home.path(".plc/palace/last-isg"));
    assert_eq!(isg.unwrap(), "current\n");
    assert!(home.path("palace/.plc/config").is_file());
}

#[test]
fn with_no_state_dir_the_pointers_stay_in_the_vault() {
    let home = Home::new("state-pointers-dot");
    let vault = home.vault(".notes");
    for args in [&["todo", "-n"][..], &["shot"]] {
        ok(home.plc(args).env("PALACE_DIR", &vault));
    }
    assert!(vault.join(".plc/last-todo").is_file());
    assert!(vault.join(".plc/last-shot").is_file());
}

#[test]
fn a_dot_name_is_no_state_dir() {
    let home = Home::new("state-dot");
    let vault = home.vault(".plcrc");
    let mut cmd = home.plc(&["ledger", "last"]);
    let err = fail(cmd.env("PALACE_DIR", &vault));
    let want = format!(
        "palace: vault '{}' can't name a state dir in ~/.plc: \
         its name must not be empty or start with '.'",
        vault.display()
    );
    assert_eq!(err, want);
    assert!(!home.path(".plc").exists());
}
