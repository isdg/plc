//! End to end: the plugins in plc itself, daily, weekly and shot, are on
//! until turned off, and the rest of plc does without them.

mod common;

use std::fs;

use common::{display, fail, ok, Home};

fn home(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    home
}

fn turn(home: &Home, how: &str, name: &str) -> String {
    ok(&mut home.plc(&["plugin", how, name]))
}

#[test]
fn the_core_runs_alone() {
    let home = home("built-in-none");
    let day = ok(&mut home.plc(&["daily", "19", "7", "26"]));
    for name in ["daily", "weekly", "shot"] {
        assert_eq!(turn(&home, "disable", name), format!("Disabled {name}"));
    }
    fs::remove_dir_all(home.path("palace/notes/management/weekly")).ok();
    ok(&mut home.plc(&["init"]));
    assert!(!home.path("palace/notes/management/weekly").exists());
    let idea = ok(&mut home.plc(&["note", "idea"]));
    let recent = ok(&mut home.plc(&["recent"]));
    assert!(recent.contains("  nt  idea"), "{recent}");
    let rel = "  --  management/daily/2026/07/2026-07-19";
    assert!(recent.contains(rel), "{recent}");
    for args in [
        &["stat"][..],
        &["stat", "-"],
        &["config"],
        &["config", "notes"],
        &["doctor"],
        &["plugin"],
        &["note", "-l"],
        &["recent", "-k", "nt"],
    ] {
        ok(&mut home.plc(args));
    }
    assert_eq!(ok(&mut home.plc(&["note", "idea"])), idea);
    assert!(fs::metadata(day).is_ok());

    let help = ok(&mut home.plc(&["-h"]));
    let types = ok(&mut home.plc(&["recent", "-h"]));
    let keys = ok(&mut home.plc(&["config", "-h"]));
    for gone in ["    daily ", "    weekly ", "    shot ", "    dl ", "    ds "] {
        for page in [&help, &types, &keys] {
            assert!(!page.contains(gone), "{gone}: {page}");
        }
    }
    for args in [["config", "daily"], ["recent", "-kdl"], ["recent", "-kws"]] {
        fail(&mut home.plc(&args));
    }
}

#[test]
fn one_that_is_off_says_how_to_turn_it_on() {
    let home = home("built-in-off");
    let list = || ok(home.plc(&["plugin"]).env("PATH", home.path("none")));
    let on = "  daily   enabled    built in\n  \
              weekly  enabled    built in\n  \
              shot    enabled    built in";
    assert_eq!(list(), on);
    for name in ["daily", "weekly", "shot"] {
        turn(&home, "disable", name);
        let out = home.plc(&[name]).output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        let err = common::stderr(&out);
        let how = format!("{name} is a plugin, run: plc plugin enable {name}");
        assert!(err.ends_with(&how), "{err}");
        let err = fail(&mut home.plc(&["plugin", "disable", name]));
        assert_eq!(err, format!("plugin: {name} is not enabled"));
        assert!(list().contains("available  built in"));
        let out = turn(&home, "enable", name);
        assert_eq!(out, format!("Enabled {name}: built in"));
        assert_eq!(turn(&home, "enable", name), out);
        ok(&mut home.plc(&[name]));
    }
    assert_eq!(list(), on);
    let err = fail(&mut home.plc(&["plugin", "enable", "shot", "--as", "s"]));
    assert_eq!(err, "plugin: shot is in plc, by that name");
}

#[test]
fn its_name_and_its_notes_stay_taken() {
    let home = home("built-in-taken");
    turn(&home, "disable", "daily");
    let text = "names = given\ndir = notes/x\ncode = dl\n";
    let file = display(&home.write("kinds/x.kind", text));
    let err = fail(&mut home.plc(&["plugin", "enable", &file]));
    assert!(err.ends_with("code: `dl` is that of daily"), "{err}");
    let file = display(&home.write("kinds/daily.kind", text));
    let err = fail(&mut home.plc(&["plugin", "enable", &file]));
    assert!(err.ends_with("daily is a name plc has already"), "{err}");
}

#[test]
fn a_shot_into_a_note_that_is_off_is_refused() {
    let home = home("built-in-shot");
    let shot = |args: &[&str]| home.plc(&[&["shot"], args].concat());
    ok(&mut shot(&["-i", "before"]));
    turn(&home, "disable", "daily");
    let off = "shot: daily is off: use -w, or run plc plugin enable daily";
    for args in [&["-i", "x"][..], &[], &["-n"], &["-H"], &["-l"]] {
        assert_eq!(fail(&mut shot(args)), off, "{args:?}");
    }
    ok(&mut shot(&["-w", "-i", "x"]));
    ok(&mut shot(&["-p", "@notes/inbox"]));
    ok(&mut shot(&["-w", "-l"]));
    turn(&home, "disable", "weekly");
    let off = "shot: daily is off: run plc plugin enable daily";
    assert_eq!(fail(&mut shot(&["-i", "x"])), off);
    let off = "shot: weekly is off: run plc plugin enable weekly";
    assert_eq!(fail(&mut shot(&["-w", "-i", "x"])), off);
    turn(&home, "enable", "daily");
    assert_eq!(fail(&mut shot(&["-w", "-i", "x"])), off);
    ok(&mut shot(&["-i", "after"]));
    let day = fs::read_to_string(ok(&mut home.plc(&["daily"]))).unwrap();
    assert!(day.contains("before") && day.contains("after"), "{day}");
    assert!(!day.contains("\nx\n"), "{day}");
}
