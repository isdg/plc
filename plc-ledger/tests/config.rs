//! End to end: the settings are this machine's, in `<plc home>/<vault name>`,
//! where `plc doctor --fix` moves those an older plc kept in the vault.

mod common;

use std::fs;

use common::{ok, Home};
use plc_plugin::{doctor_api, API_ENV};

const OLD: &str = "palace/.plc/config";
const MID: &str = ".plc/palace/config";
const NEW: &str = ".plc/palace/ledger.conf";
const TEXT: &str = "# mine\ncurrency = CHF\n\n[accounts]\ncash\n";
const HEAD: &str = "where the ledger settings are";

fn doctor(home: &Home, args: &[&str]) -> String {
    ok(home.ledger(args).env(API_ENV, doctor_api()))
}

fn read(home: &Home, rel: &str) -> String {
    fs::read_to_string(home.path(rel)).unwrap()
}

fn declare(home: &Home, name: &str) {
    ok(&mut home.ledger(&["account", "-a", name, "--physical"]));
}

#[test]
fn new_settings_go_to_the_state_dir() {
    let home = Home::with_vault("config-new");
    declare(&home, "bnp");
    assert!(read(&home, NEW).contains("bnp"));
    assert!(!home.path("palace/.plc").exists());
    assert!(!doctor(&home, &[]).contains(HEAD));
}

#[test]
fn settings_in_the_vault_are_used_until_moved() {
    let home = Home::with_vault("config-old");
    home.write(OLD, TEXT);
    declare(&home, "bnp");
    assert!(!home.path(NEW).exists());
    let held = read(&home, OLD);
    assert!(held.contains("CHF") && held.contains("bnp"), "{held}");
}

#[test]
fn doctor_moves_the_settings_as_they_are() {
    let home = Home::with_vault("config-move");
    home.write(OLD, TEXT);
    let out = doctor(&home, &[]);
    assert!(out.contains("! in an old place: ~/palace/.plc/config"), "{out}");
    assert_eq!(read(&home, OLD), TEXT);

    let out = doctor(&home, &["--fix"]);
    assert!(out.contains("fixed: moved ~/palace/.plc/config"), "{out}");
    assert_eq!(read(&home, NEW), TEXT);
    assert!(!home.path(OLD).exists());
    assert_eq!(fs::read_dir(home.path(".plc/palace")).unwrap().count(), 1);
    assert!(ok(&mut home.ledger(&["account"])).contains("cash"));
    assert!(!doctor(&home, &["--fix"]).contains(HEAD));
}

#[test]
fn doctor_deletes_a_copy_in_the_vault() {
    let home = Home::with_vault("config-copy");
    home.write(OLD, TEXT);
    home.write(NEW, TEXT);
    assert!(doctor(&home, &[]).contains("is a copy of"));
    assert!(home.path(OLD).exists());
    assert!(doctor(&home, &["--fix"]).contains("fixed: deleted"));
    assert!(!home.path(OLD).exists());
    assert_eq!(read(&home, NEW), TEXT);
}

#[test]
fn doctor_leaves_settings_whose_place_is_taken() {
    let home = Home::with_vault("config-both");
    home.write(OLD, TEXT);
    let new = "currency = EUR\n";
    home.write(NEW, new);
    for args in [&[][..], &["--fix"]] {
        let out = doctor(&home, args);
        assert!(out.contains("~/palace/.plc/config is not read"), "{out}");
        assert_eq!(read(&home, OLD), TEXT);
        assert_eq!(read(&home, NEW), new);
    }
}

#[test]
fn with_no_state_dir_the_settings_stay_in_the_vault() {
    let home = Home::new("config-dot");
    let vault = home.vault(".notes");
    home.write(".notes/.plc/config", TEXT);
    let mut cmd = home.ledger(&["--fix"]);
    cmd.env("PALACE_DIR", &vault).env(API_ENV, doctor_api());
    assert!(!ok(&mut cmd).contains(HEAD));
    let mut cmd = home.ledger(&["account"]);
    assert!(ok(cmd.env("PALACE_DIR", &vault)).contains("cash"));
}

#[test]
fn doctor_keeps_settings_linked_into_the_vault() {
    use std::os::unix::fs::symlink;
    let home = Home::with_vault("config-link");
    home.write(OLD, TEXT);
    fs::create_dir_all(home.path(".plc/palace")).unwrap();
    symlink(home.path(OLD), home.path(NEW)).unwrap();
    assert!(!doctor(&home, &["--fix"]).contains(HEAD));
    assert_eq!(read(&home, OLD), TEXT);
    assert_eq!(read(&home, NEW), TEXT);

    // Under the old name, the link gives way to what it led to.
    for (tag, to, at) in [
        ("config-mid-link", OLD, MID),
        ("config-dir-link", "palace/.plc", ".plc/palace"),
    ] {
        let home = Home::with_vault(tag);
        home.write(OLD, TEXT);
        let at = home.path(at);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        symlink(home.path(to), at).unwrap();
        for _ in 0..2 {
            doctor(&home, &["--fix"]);
            assert_eq!(read(&home, NEW), TEXT, "{tag}");
        }
    }
}

#[test]
fn doctor_keeps_settings_that_are_one_file_by_two_paths() {
    let home = Home::with_vault("config-hard-link");
    let old = home.write(OLD, TEXT);
    fs::create_dir_all(home.path(".plc/palace")).unwrap();
    fs::hard_link(&old, home.path(NEW)).unwrap();
    assert!(!doctor(&home, &["--fix"]).contains(HEAD));
    assert_eq!(read(&home, OLD), TEXT);
    assert_eq!(read(&home, NEW), TEXT);
}

/// macOS has each file of the data volume at a second path, which no
/// canonical path tells from the first.
#[cfg(target_os = "macos")]
#[test]
fn doctor_keeps_settings_linked_through_the_data_volume() {
    let home = Home::with_vault("config-volume");
    let old = home.write(OLD, TEXT).canonicalize().unwrap();
    let dir = old.parent().unwrap().strip_prefix("/").unwrap();
    let twin = std::path::Path::new("/System/Volumes/Data").join(dir);
    std::os::unix::fs::symlink(twin, home.path(".plc/palace")).unwrap();
    for _ in 0..2 {
        doctor(&home, &["--fix"]);
        assert_eq!(read(&home, NEW), TEXT);
    }
}

#[test]
fn settings_under_the_old_name_are_used_then_renamed() {
    let home = Home::with_vault("config-mid");
    home.write(MID, TEXT);
    home.write(OLD, TEXT);
    assert!(ok(&mut home.ledger(&["account"])).contains("cash"));
    let out = doctor(&home, &[]);
    assert!(out.contains("! in an old place: ~/.plc/palace/config"), "{out}");
    assert!(out.contains("~/palace/.plc/config is a copy of"), "{out}");
    assert!(!home.path(NEW).exists());

    doctor(&home, &["--fix"]);
    assert_eq!(read(&home, NEW), TEXT);
    assert!(!home.path(MID).exists() && !home.path(OLD).exists());
}

#[test]
fn of_two_old_settings_the_latest_move() {
    let home = Home::with_vault("config-mid-old");
    home.write(MID, TEXT);
    let old = "currency = EUR\n";
    home.write(OLD, old);
    let out = doctor(&home, &["--fix"]);
    assert!(out.contains("~/palace/.plc/config is not read"), "{out}");
    assert_eq!(read(&home, NEW), TEXT);
    assert_eq!(read(&home, OLD), old);
}

#[test]
fn a_linked_config_is_still_one_once_renamed() {
    let home = Home::with_vault("config-mid-kept");
    let kept = home.write("kept/ledger.conf", TEXT);
    fs::create_dir_all(home.path(".plc/palace")).unwrap();
    std::os::unix::fs::symlink(&kept, home.path(MID)).unwrap();
    doctor(&home, &["--fix"]);
    assert_eq!(fs::read_link(home.path(NEW)).unwrap(), kept);
    assert_eq!(read(&home, NEW), TEXT);
}
