//! End to end: machine state lives in `<plc home>/<vault name>`, not in the
//! vault's own `.plc`, where only `plc doctor --fix` touches the settings.

mod common;

use std::fs;

use common::{display, ok, Home};

const POINTERS: [&str; 4] =
    ["last-todo", "last-isg", "last-shot", "last-weekly-shot"];

fn with_vault(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.kinds();
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    home
}

#[test]
fn plc_home_relocates_the_state() {
    let home = Home::new("state-plc-home");
    home.vault("palace");
    home.kinds_in("elsewhere");
    home.write("elsewhere/.plcrc", "vault = ~/palace\nsign = isg\n");
    let mut cmd = home.plc(&["shot"]);
    ok(cmd.env("PLC_HOME", home.path("elsewhere")));
    assert!(home.path("elsewhere/palace/last-shot").is_file());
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
    home.write(".plc/.plcrc", "sign = isg\n");
    home.kinds();
    for args in [&["todo", "-n"][..], &["shot"]] {
        ok(home.plc(args).env("PALACE_DIR", &vault));
    }
    assert!(vault.join(".plc/last-todo").is_file());
    assert!(vault.join(".plc/last-shot").is_file());
}

#[test]
fn pointers_stay_when_the_state_dir_is_the_vaults() {
    let home = with_vault("state-pointers-linked");
    let weekly = home.write("palace/.plc/last-weekly-shot", "a.md\n");
    let state = home.path(".plc/palace");
    std::os::unix::fs::symlink(home.path("palace/.plc"), state).unwrap();
    ok(&mut home.plc(&["shot"]));
    assert_eq!(fs::read_to_string(weekly).unwrap(), "a.md\n");
}
