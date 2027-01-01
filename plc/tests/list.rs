//! End to end: `-l` lists the notes of a kind, and `--last` prints the path
//! of the last, making none.

mod common;

use std::fs::File;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use chrono::{Days, Local};
use common::{display, fail, ok, Home};

const DAILY: &str = "palace/notes/management/daily";
const WEEKLY: &str = "palace/notes/management/weekly";

fn with_vault(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.kinds();
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    home
}

/// Write the note `rel`, last changed `ago` seconds ago.
fn note(home: &Home, rel: &str, ago: u64) -> PathBuf {
    let path = home.write(rel, "x\n");
    let file = File::options().write(true).open(&path).unwrap();
    let at = SystemTime::now() - Duration::from_secs(ago);
    file.set_modified(at).unwrap();
    path
}

#[test]
fn dated_notes_are_listed_by_their_date() {
    let home = with_vault("list-dated");
    let ahead = Local::now().date_naive() + Days::new(40);
    let ahead = format!("{}/{ahead}.md", ahead.format("%Y/%m"));
    note(&home, &format!("{DAILY}/{ahead}"), 0);
    let old = [
        "2020/03/2020-03-05.md",
        "2020/03/2020-03-05+call.md",
        "2020/03/2020-03-05+ledger.md",
        "2020/03/2020-03-04.md",
        "2019/12/2019-12-31.md",
    ];
    // Changed in the other order, which counts for nothing.
    for (ago, rel) in (1..).zip(old.iter().rev()) {
        note(&home, &format!("{DAILY}/{rel}"), ago);
    }
    let not = ["2020-03-05T10.00", "ideas"];
    for name in not {
        note(&home, &format!("{DAILY}/2020/03/{name}.md"), 0);
    }
    let want = format!("{ahead}\n{}", old.join("\n"));
    for flag in ["-l", "--list"] {
        assert_eq!(ok(&mut home.plc(&["daily", flag])), want);
    }
    let last = home.path(&format!("{DAILY}/{}", old[0]));
    assert_eq!(ok(&mut home.plc(&["daily", "--last"])), display(&last));

    let weeks = ["2020-W10.md", "2020-W09+call.md", "2019-W52.md"];
    for week in weeks.iter().chain(&["2999-W01.md", "2020-03-05T10.00.md"]) {
        note(&home, &format!("{WEEKLY}/{week}"), 0);
    }
    let want = format!("2999-W01.md\n{}", weeks.join("\n"));
    assert_eq!(ok(&mut home.plc(&["weekly", "-l"])), want);
    let last = home.path(&format!("{WEEKLY}/2020-W10.md"));
    assert_eq!(ok(&mut home.plc(&["weekly", "--last"])), display(&last));
}

#[test]
fn named_notes_are_listed_by_their_last_change() {
    let home = with_vault("list-named");
    let dir = "palace/notes/triage";
    note(&home, &format!("{dir}/old.md"), 200);
    let last = note(&home, &format!("{dir}/sub/new one.md"), 100);
    note(&home, "palace/notes/projects/other.md", 0);
    for name in ["add", "note", "no"] {
        let got = ok(&mut home.plc(&[name, "-l"]));
        assert_eq!(got, "sub/new one.md\nold.md");
        let got = ok(&mut home.plc(&[name, "--last"]));
        assert_eq!(got, display(&last));
    }

    // A notes dir outside any vault has a list too.
    let notes = note(&home, "out/idea.md", 0);
    let dir = display(&home.path("out"));
    home.write(".plc/.plcrc", &format!("notes = {dir}\n"));
    assert_eq!(ok(&mut home.plc(&["add", "-l"])), "idea.md");
    assert_eq!(ok(&mut home.plc(&["add", "--last"])), display(&notes));
}

#[test]
fn a_notes_dir_above_other_kinds_lists_its_own() {
    let home = with_vault("list-above");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\nnotes = notes\n");
    let own = note(&home, "palace/notes/work/idea.md", 10);
    note(&home, "palace/notes/me/writing/murmur/rain.md", 0);
    note(&home, &format!("{DAILY}/2020/03/2020-03-05.md"), 0);
    assert_eq!(ok(&mut home.plc(&["note", "-l"])), "work/idea.md");
    assert_eq!(ok(&mut home.plc(&["note", "--last"])), display(&own));
}

#[test]
fn the_last_murmur_is_the_one_changed_last() {
    let home = with_vault("list-murmur");
    let dir = "palace/notes/me/writing/murmur";
    let last = note(&home, &format!("{dir}/rain.md"), 10);
    note(&home, &format!("{dir}/wind.md"), 20);
    let got = ok(&mut home.plc(&["murmur", "--last"]));
    assert_eq!(got, display(&last));
}

#[test]
fn shots_are_listed_without_their_notes() {
    let home = with_vault("list-shots");
    let day = "isg 2020-03-05 08:00:00 +0000\n\n@daily\n\n\
               isg 2020-03-05 09:00:00 +0000\n\none\n\n\
               call 2020-03-05 10:00:00 +0000\n\ntwo\n";
    home.write(&format!("{DAILY}/2020/03/2020-03-05.md"), day);
    let week = "isg 2020-03-05 08:00:00 +0000\n\n\
                isg 2020-03-05 11:00:00 +0000\n\ntrip\n";
    home.write(&format!("{WEEKLY}/2020-W10.md"), week);
    let texts = |args: &[&str]| -> Vec<String> {
        let rows = ok(&mut home.plc(args));
        let last = |row: &str| row.rsplit("  ").next().unwrap().to_string();
        rows.lines().map(last).collect()
    };
    assert_eq!(texts(&["shot", "-l"]), ["two", "one"]);
    assert_eq!(texts(&["shot", "-wl"]), ["trip"]);
    assert_eq!(texts(&["recent", "-k", "ds"]), ["two", "one"]);
    assert_eq!(texts(&["recent", "-k", "ds,ws"]), ["trip", "two", "one"]);
    assert_eq!(texts(&["recent", "-k", "ds", "-n", "1"]), ["two"]);
    assert!(fail(&mut home.plc(&["recent", "-k", "xx"])).contains("xx"));
}

#[test]
fn with_no_note_the_list_is_empty_and_there_is_no_last() {
    let home = with_vault("list-none");
    for (name, dir) in [
        ("daily", DAILY),
        ("weekly", WEEKLY),
        ("note", "palace/notes/triage"),
        ("murmur", "palace/notes/me/writing/murmur"),
    ] {
        assert_eq!(ok(&mut home.plc(&[name, "-l"])), "", "{name}");
        let err = fail(&mut home.plc(&[name, "--last"]));
        assert_eq!(err, format!("{name}: no note yet"));
        let made = std::fs::read_dir(home.path(dir)).into_iter().flatten();
        assert_eq!(made.count(), 0, "{name}");
    }
    assert_eq!(ok(&mut home.plc(&["shot", "-l"])), "");
}

#[test]
fn a_list_takes_nothing_else() {
    let home = with_vault("list-alone");
    for args in [
        &["daily", "-l", "1"][..],
        &["daily", "--last", "-x", "a"],
        &["daily", "-l", "--last"],
        &["weekly", "-l", "--fold"],
        &["add", "-l", "idea"],
        &["add", "--last", "-t", "a"],
        &["murmur", "--last", "rain"],
        &["shot", "-l", "-i", "a"],
        &["add"],
    ] {
        let out = home.plc(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
}
