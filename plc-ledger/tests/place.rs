//! End to end: the ledgers are in a tree of their own, and those left among
//! the daily notes are moved there before anything else.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use plc_core::notes;
use plc_plugin::{doctor_api, kind_api, API_ENV};

use common::{fail, ok, Home};

const DAILY: &str = "palace/notes/management/daily";
const LEDGER: &str = "palace/notes/management/ledger";

fn entry(amount: &str, account: &str, id: &str) -> String {
    let at = "2026-07-19 09:00:00 +0200";
    format!("$ {at} {amount} EUR  @{account} #food ^{id}\n")
}

/// A vault with two ledgers among its daily notes, one named as a shot is.
fn old_vault(tag: &str) -> Home {
    let home = Home::with_vault(tag);
    let (a, b) = ("2026-07-19+ledger.md", "2026-07-20T14.03+ledger.md");
    let text = entry("-4.50", "cash", "aaaaaa");
    home.write(&format!("{DAILY}/2026/07/{a}"), &text);
    let text = entry("-12.00", "bank", "bbbbbb");
    home.write(&format!("{DAILY}/2026/07/{b}"), &text);
    home.write(&format!("{DAILY}/2026/07/2026-07-19.md"), "a day\n");
    home
}

fn doctor(home: &Home, args: &[&str]) -> Command {
    let mut cmd = home.ledger(args);
    cmd.env(API_ENV, doctor_api());
    cmd
}

/// Every note of the vault with its text, by path.
fn held(home: &Home) -> BTreeMap<PathBuf, String> {
    let notes = notes::walk(&home.path("palace"));
    notes.map(|p| (p.clone(), fs::read_to_string(p).unwrap())).collect()
}

#[test]
fn a_ledger_is_made_in_the_tree_of_ledgers() {
    let home = Home::with_vault("place-new");
    for read in [&["reg"][..], &["report"], &["bal"], &["check"], &["last"]] {
        ok(&mut home.ledger(read));
    }
    assert!(!home.path(LEDGER).exists());
    let args = ["add", "4", "-a", "cash", "-c", "food", "-d", "2026-07-05"];
    let path = ok(home.ledger(&args).arg("-n"));
    let want = home.path(LEDGER).join("2026/07/2026-07-05+ledger.md");
    assert!(path.contains(&want.display().to_string()), "{path}");
    let today = PathBuf::from(ok(&mut home.ledger(&[])));
    assert!(today.starts_with(home.path(LEDGER)), "{today:?}");
    assert!(!ok(&mut doctor(&home, &[])).contains("where the ledgers are"));
}

#[test]
fn every_command_waits_for_the_old_ledgers_to_move() {
    let home = old_vault("place-wait");
    let before = held(&home);
    for args in [
        &[][..],
        &["add", "4", "-a", "cash", "-c", "food", "-n"],
        &["edit", "aaaaaa", "--amount", "5"],
        &["rm", "aaaaaa"],
        &["undo"],
        &["report"],
        &["reg"],
        &["balance"],
        &["last"],
        &["stat"],
        &["account"],
        &["check", "--mark"],
        &["fmt"],
    ] {
        let err = fail(&mut home.ledger(args));
        let want = "ledger: 2 ledgers are still in notes/management/daily: \
                    run plc doctor --fix to move them";
        assert_eq!(err, want, "{args:?}");
    }
    let report = ok(&mut doctor(&home, &[]));
    assert!(report.contains("! 2 ledgers are in notes/management/daily,"));
    assert!(!report.contains("never used"), "{report}");
    assert_eq!(held(&home), before);
}

#[test]
fn doctor_moves_the_old_ledgers() {
    let home = old_vault("place-move");
    let out = ok(&mut doctor(&home, &["--fix"]));
    let moved = "  fixed: moved 2 to notes/management/ledger\n";
    assert!(out.contains(moved), "{out}");
    let dir = home.path(LEDGER).join("2026/07");
    for (name, id) in [
        ("2026-07-19+ledger.md", "aaaaaa"),
        ("2026-07-20T14.03+ledger.md", "bbbbbb"),
    ] {
        let text = fs::read_to_string(dir.join(name)).unwrap();
        assert!(text.contains(id), "{text}");
        assert!(!home.path(DAILY).join("2026/07").join(name).exists());
    }
    assert!(home.path(DAILY).join("2026/07/2026-07-19.md").exists());
    let balance = ok(&mut home.ledger(&["balance"]));
    assert!(balance.contains("-4.50") && balance.contains("-12.00"));
    assert!(!ok(&mut doctor(&home, &["--fix"])).contains("moved"));
}

#[test]
fn a_ledger_in_both_trees_is_left_to_the_user() {
    let home = old_vault("place-both");
    let name = "2026/07/2026-07-19+ledger.md";
    let text = entry("-7.00", "cash", "cccccc");
    let new = home.write(&format!("{LEDGER}/{name}"), &text);
    let old = home.path(DAILY).join(name);
    for args in [&[][..], &["--fix"], &["--fix"]] {
        let out = ok(&mut doctor(&home, args));
        assert!(out.contains(&format!("      {name}")), "{out}");
    }
    assert_eq!(fs::read_to_string(&new).unwrap(), text);
    assert!(fs::read_to_string(&old).unwrap().contains("aaaaaa"));
    let shot = "2026/07/2026-07-20T14.03+ledger.md";
    assert!(!home.path(DAILY).join(shot).exists());
    let err = fail(&mut home.ledger(&["reg"]));
    let want = format!(
        "ledger: {name} is in notes/management/daily and in \
         notes/management/ledger: merge it into the one there, then delete it"
    );
    assert_eq!(err, want);
    fs::remove_file(old).unwrap();
    ok(&mut home.ledger(&["reg"]));
}

#[test]
fn a_ledger_elsewhere_is_named_and_left() {
    let home = Home::with_vault("place-stray");
    let rel = "notes/management/weekly/2026-07-19T14.03+ledger.md";
    let stray = home.write(&format!("palace/{rel}"), "x\n");
    for args in [&[][..], &["--fix"]] {
        let out = ok(&mut doctor(&home, args));
        assert!(out.contains(&format!("      {rel}")), "{out}");
    }
    assert!(stray.exists());
    ok(&mut home.ledger(&["reg"]));
}

#[test]
fn a_note_that_only_has_the_name_is_no_ledger() {
    let home = Home::with_vault("place-name");
    let args = ["add", "4", "-a", "cash", "-c", "food", "-n"];
    ok(&mut home.ledger(&args));
    // As `plc daily -x ledger` leaves it.
    let note = "2026/07/2026-07-19+ledger.md";
    let seeded = "isg+ledger 2026-07-19 09:00:00 +0200\n\n@daily\n";
    let note = home.write(&format!("{DAILY}/{note}"), seeded);
    assert!(ok(&mut home.ledger(&["reg"])).contains("1 transaction(s)"));
    let out = ok(&mut doctor(&home, &["--fix"]));
    assert!(!out.contains("where the ledgers are"), "{out}");
    assert!(note.exists());

    fs::write(&note, format!("{seeded}\nask the bank\n")).unwrap();
    ok(&mut home.ledger(&["reg"]));

    // What the ledger would read there makes it one.
    for line in [
        "$ -5 EUR @cash #food",
        "$ 2026-07-19 09:00:00 +0200 -5 EUR @cash #food",
        "$ 2026-07-19 09:00:00 +0200 @cash = 5",
        "$",
        "account cash",
        "category food",
        "commodity EUR",
    ] {
        fs::write(&note, format!("{seeded}\n{line}\n")).unwrap();
        let err = fail(&mut home.ledger(&["reg"]));
        assert!(err.contains("1 ledger is still in"), "{line}: {err}");
    }
}

#[test]
fn an_entry_on_the_first_line_is_no_stamp() {
    let home = Home::with_vault("place-first");
    let name = format!("{DAILY}/2026/07/2026-07-19+ledger.md");
    for indent in ["", "  ", "\t", "\u{a0}"] {
        for rest in ["-5 EUR @cash #food", "@cash = 5", "no entry"] {
            let line = format!("{indent}$ 2026-07-19 09:00:00 +0200 {rest}");
            home.write(&name, &line);
            let err = fail(&mut home.ledger(&["reg"]));
            assert!(err.contains("1 ledger is still in"), "{line}: {err}");
        }
    }
}

#[test]
fn a_link_that_leads_nowhere_may_hold_a_ledger() {
    let args = ["add", "4", "-a", "cash", "-c", "food", "-n"];
    for (n, dir) in [
        "notes/management",
        "notes/management/daily",
        "notes/management/ledger",
    ]
    .iter()
    .enumerate()
    {
        let home = Home::with_vault(&format!("place-away-{n}"));
        let dir = home.path("palace").join(dir);
        if dir.is_dir() {
            fs::remove_dir_all(&dir).unwrap();
        }
        std::os::unix::fs::symlink(home.path("away"), &dir).unwrap();
        let err = fail(&mut home.ledger(&["reg"]));
        assert!(err.starts_with("ledger: cannot read "), "{err}");
        fail(&mut home.ledger(&args));
        fail(&mut doctor(&home, &["--fix"]));
    }
}

#[test]
fn an_empty_old_ledger_moves_but_stops_nothing() {
    let home = Home::with_vault("place-empty");
    let name = "2026/07/2026-07-19+ledger.md";
    let seeded = "isg 2026-07-19 09:00:00 +0200\n\n@ledger\n";
    home.write(&format!("{DAILY}/{name}"), seeded);
    ok(&mut home.ledger(&["reg"]));
    assert!(ok(&mut doctor(&home, &["--fix"])).contains("moved 1 to"));
    assert!(home.path(LEDGER).join(name).exists());
}

#[test]
fn moving_changes_no_ledger() {
    let home = Home::with_vault("place-currency");
    let text = "$ 2026-07-19 09:00:00 +0200 -5.00  @cash #food\n\
                $ 2026-07-19 10:00:00 +0200 -7.00 USD  @cash #taxi\n";
    let name = "2026/07/2026-07-19+ledger.md";
    home.write(&format!("{DAILY}/{name}"), text);
    let out = ok(&mut doctor(&home, &["--fix"]));
    assert!(out.contains("moved 1 to"), "{out}");
    let unset = "no default currency in ~/.plc/palace/ledger.conf";
    assert!(out.contains(unset), "{out}");
    assert!(!out.contains("fixed: set") && !out.contains("assigned"));
    let moved = fs::read_to_string(home.path(LEDGER).join(name)).unwrap();
    assert_eq!(moved, text);
    assert!(!home.path(".plc/palace/ledger.conf").exists());
}

#[test]
fn a_dir_that_cant_be_read_may_hold_a_ledger() {
    use std::os::unix::fs::PermissionsExt;
    let home = old_vault("place-unread");
    let dir = home.path(DAILY).join("2026/07");
    let mode = |mode| {
        fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0o000);
    // Root reads it all the same.
    let is_root = fs::read_dir(&dir).is_ok();
    let args = ["add", "4", "-a", "cash", "-c", "food", "-n"];
    let out = home.ledger(&args).output().unwrap();
    let fixed = doctor(&home, &["--fix"]).output().unwrap();
    mode(0o755);
    assert!(!out.status.success());
    if !is_root {
        assert!(!fixed.status.success());
        assert!(!home.path(LEDGER).exists());
    }
}

#[test]
fn plc_is_told_of_the_tree() {
    let home = Home::with_vault("place-kind");
    let mut asked = home.ledger(&[]);
    asked.env(API_ENV, kind_api());
    let want = "names = own\ndir = notes/management/ledger\ncode = lr";
    assert_eq!(ok(&mut asked), want);
    assert!(!home.path(LEDGER).exists());
}

#[test]
fn the_ledger_does_without_daily_notes() {
    let home = Home::with_vault("place-off");
    home.write(".plc/.plugins/daily.off", "");
    let args = ["add", "4", "-a", "cash", "-c", "food", "-n"];
    ok(&mut home.ledger(&args));
    assert!(ok(&mut home.ledger(&["reg"])).contains("1 transaction(s)"));
}
