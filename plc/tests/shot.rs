//! End to end: `plc shot` leaves a block in the daily or weekly note, or a
//! file with `-n`, and `--last` resolves where the last one went.

mod common;

use std::fs;
use std::path::Path;

use plc_core::notes;

use common::{display, fail, ok, Home};

const TREE: &str = "palace/notes/management/daily";

fn with_rc(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    home
}

#[test]
fn the_last_shot_is_the_newest_in_the_daily_tree() {
    let home = with_rc("shot-last");
    home.write(&format!("{TREE}/2025/12/2025-12-31T23.59.md"), "a\n");
    home.write(&format!("{TREE}/2026/10/2026-10-02T08.00.md"), "b\n");
    let want = format!("{TREE}/2026/10/2026-10-02T09.15+r.md");
    let want = home.write(&want, "c\n");
    home.write(&format!("{TREE}/2026/11/2026-11-30.md"), "daily\n");
    home.write(&format!("{TREE}/2026/11/2026-11+ledger.md"), "$\n");
    home.write(&format!("{TREE}/2026/misc/2026-12-01T09.00.md"), "x\n");
    let got = ok(&mut home.plc(&["shot", "--last"]));
    assert_eq!(got, display(&want));
}

#[test]
fn with_a_path_the_last_shot_is_the_newest_there() {
    let home = with_rc("shot-last-path");
    let weekly = "palace/notes/management/weekly";
    home.write(&format!("{weekly}/2026-11-10T09.00.md"), "a\n");
    let want = home.write(&format!("{weekly}/2026-11-12T09.00.md"), "b\n");
    home.write(&format!("{weekly}/2026-W46.md"), "week\n");
    home.write(&format!("{TREE}/2026/11/2026-11-29T09.00.md"), "c\n");
    let args = ["shot", "--last", "-p", "@notes/management/weekly"];
    assert_eq!(ok(&mut home.plc(&args)), display(&want));
}

#[test]
fn with_no_shot_there_is_no_last() {
    let home = with_rc("shot-last-none");
    let err = fail(&mut home.plc(&["shot", "--last"]));
    assert_eq!(err, "shot: no shot yet");
}

#[test]
fn the_last_shot_writes_nothing() {
    let home = with_rc("shot-last-flags");
    for flag in [["-i", "x"], ["-x", "r"], ["-t", "r"]] {
        let err = fail(&mut home.plc(&["shot", "--last", flag[0], flag[1]]));
        assert!(err.contains("cannot be used with"), "{err}");
    }
    for flag in ["-H", "-n"] {
        let err = fail(&mut home.plc(&["shot", "--last", flag]));
        assert!(err.contains("cannot be used with"), "{err}");
    }
}

fn shot(home: &Home, args: &[&str]) -> String {
    ok(&mut home.plc(&[&["shot"], args].concat()))
}

/// The note's lines, each stamp line cut to its signature.
fn shape(path: &str) -> Vec<String> {
    let text = fs::read_to_string(path).unwrap();
    let cut = |l: &str| match notes::stamp(l) {
        Some(_) => format!("{} <now>", l.split(' ').next().unwrap()),
        None => l.to_string(),
    };
    text.lines().map(cut).collect()
}

fn is_shot_file(path: &str) -> bool {
    let stem = Path::new(path).file_stem().unwrap().to_str().unwrap();
    stem.as_bytes().get(10) == Some(&b'T')
}

#[test]
fn a_shot_is_a_block_in_the_daily_or_weekly_note() {
    for (cmd, flag) in [("daily", None), ("weekly", Some("-w"))] {
        let home = with_rc(&format!("shot-block-{cmd}"));
        let note = ok(&mut home.plc(&[cmd]));
        let take = |args: &[&str]| {
            let args: Vec<&str> =
                flag.into_iter().chain(args.iter().copied()).collect();
            assert_eq!(shot(&home, &args), note);
        };
        take(&["-i", "one"]);
        take(&["-i", "two", "-x", "call", "-t", "pr"]);
        take(&[]);
        take(&[]);
        let tag = format!("@{cmd}");
        let want = [
            "isg <now>", "", &tag, "", "isg <now>", "", "one", "",
            "call <now>", "", "@pr", "two", "", "isg <now>", "", "",
        ];
        assert_eq!(shape(&note), want);
    }
}

#[test]
fn with_no_note_a_shot_just_creates_it() {
    let cases: [(&[&str], &[&str]); 4] = [
        (&[], &[]),
        (&["-t", "pr"], &["@pr"]),
        (&["-i", "one"], &["", "one"]),
        (&["-i", "one", "-x", "call"], &["", "call <now>", "", "one"]),
    ];
    for (n, (args, rest)) in cases.iter().enumerate() {
        for (flag, tag) in [(None, "@daily"), (Some("-w"), "@weekly")] {
            let home = with_rc(&format!("shot-seed-{n}{}", flag.is_some()));
            let args: Vec<&str> =
                flag.into_iter().chain(args.iter().copied()).collect();
            let note = shot(&home, &args);
            assert!(!is_shot_file(&note), "{note}");
            let want = [&["isg <now>", "", tag], *rest].concat();
            assert_eq!(shape(&note), want, "{args:?}");
        }
    }
}

#[test]
fn a_shot_of_its_own_is_a_file_beside_the_note() {
    let home = with_rc("shot-new");
    for (args, dir) in [
        (&["-n"][..], "/daily/"),
        (&["-w", "-n"], "/weekly/"),
        (&["-H", "-i", "x"], "/daily/"),
        (&["-w", "-H", "-i", "x"], "/weekly/"),
        (&["-n", "-x", "ledger"], "/daily/"),
        (&["-p", "@notes/inbox"], "/inbox/"),
    ] {
        let path = shot(&home, args);
        assert!(is_shot_file(&path) && path.contains(dir), "{path}");
    }
    let err = fail(&mut home.plc(&["shot", "-w", "-p", "x"]));
    assert!(err.contains("cannot be used with"), "{err}");
}

#[test]
fn the_last_shot_is_where_the_last_one_went() {
    let home = with_rc("shot-last-block");
    let last = |args: &[&str]| shot(&home, &[&["--last"], args].concat());
    let file = shot(&home, &["-n", "-x", "a"]);
    assert_eq!(last(&[]), file);
    let day = shot(&home, &["-i", "one"]);
    assert_eq!(last(&[]), day);
    let week = shot(&home, &["-w", "-i", "two"]);
    assert_eq!(last(&[]), week);
    let day = shot(&home, &["-i", "three"]);
    shot(&home, &["-p", "@notes/inbox"]);
    assert_eq!(last(&[]), day);
    assert_eq!(last(&["-w"]), week);

    fs::remove_file(&day).unwrap();
    assert_eq!(last(&[]), file);
}

#[test]
fn a_weekly_shot_is_recorded_twice_and_any_other_once() {
    for new in [&[][..], &["-n"]] {
        let home = with_rc("shot-recorded");
        let recorded = |name: &str| {
            let path = home.path(".plc/palace").join(name);
            let mark = fs::read_to_string(path).ok()?;
            let note = home.path("palace").join(mark.lines().next()?);
            Some(display(&note))
        };
        let take = |args: &[&str]| shot(&home, &[args, new].concat());
        let daily = take(&["-i", "a"]);
        assert_eq!(recorded("last-shot"), Some(daily));
        assert_eq!(recorded("last-weekly-shot"), None);
        let weekly = take(&["-w", "-i", "b"]);
        assert_eq!(recorded("last-shot"), Some(weekly.clone()));
        assert_eq!(recorded("last-weekly-shot"), Some(weekly.clone()));
        let daily = take(&["-i", "c"]);
        assert_eq!(recorded("last-shot"), Some(daily));
        assert_eq!(recorded("last-weekly-shot"), Some(weekly));
    }
}

#[test]
fn a_shot_file_with_text_has_its_tag() {
    let home = with_rc("shot-file-tag");
    for to in [&["-n"][..], &["-w", "-n"], &["-p", "@notes/inbox"]] {
        let path = shot(&home, &[to, &["-i", "one", "-t", "pr"]].concat());
        assert_eq!(shape(&path), ["isg <now>", "", "@pr", "one"], "{to:?}");
    }
    let found = ok(&mut home.plc(&["recent", "-t", "pr"]));
    assert_eq!(found.lines().count(), 3, "{found}");
}

/// Take two shots into one file, again if the minute turned between them.
fn same_minute(home: &Home, first: &[&str], second: &[&str]) -> String {
    loop {
        let path = shot(home, first);
        let next = shot(home, second);
        if next == path {
            return path;
        }
        fs::remove_file(path).unwrap();
        fs::remove_file(next).unwrap();
    }
}

#[test]
fn a_shot_file_keeps_both_texts_of_a_minute() {
    let home = with_rc("shot-minute");
    for to in [&["-n"][..], &["-w", "-n"], &["-p", "@notes/inbox"]] {
        let one = [to, &["-i", "one"]].concat();
        let two = [to, &["-i", "two", "-t", "pr"]].concat();
        let path = same_minute(&home, &one, &two);
        let want =
            ["isg <now>", "", "one", "", "isg <now>", "", "@pr", "two"];
        assert_eq!(shape(&path), want, "{to:?}");
    }
    let one = ["-n", "-x", "call", "-i", "one"];
    let two = ["-n", "-x", "call", "-i", "two"];
    let path = same_minute(&home, &one, &two);
    let want = ["isg+call <now>", "", "one", "", "call <now>", "", "two"];
    assert_eq!(shape(&path), want);
}

#[test]
fn a_shot_file_with_no_header_keeps_both_texts_too() {
    let home = with_rc("shot-minute-bare");
    let path = same_minute(&home, &["-H", "-i", "one"], &["-H", "-i", "two"]);
    assert_eq!(fs::read_to_string(path).unwrap(), "one\n\ntwo\n");
}

#[test]
fn a_shot_file_with_no_new_text_is_reopened() {
    let home = with_rc("shot-minute-open");
    let path = same_minute(&home, &["-n", "-i", "one"], &["-n"]);
    assert_eq!(shape(&path), ["isg <now>", "", "one"]);
}

#[test]
fn the_last_shot_is_found_by_its_stamp() {
    let home = with_rc("shot-line");
    let line = |args: &[&str]| {
        let out = shot(&home, &[&["--last", "--line"], args].concat());
        let (line, path) = out.split_once('\t').unwrap();
        (line.parse::<usize>().unwrap(), path.to_string())
    };
    let day = shot(&home, &["-i", "one"]);
    assert_eq!(line(&[]), (1, day.clone()));
    shot(&home, &["-i", "two", "-x", "call"]);
    assert_eq!(line(&[]), (7, day.clone()));

    // A block of another command, and text put above, do not move it.
    ok(&mut home.plc(&["daily", "-x", "other"]));
    let text = fs::read_to_string(&day).unwrap();
    fs::write(&day, text.replacen("one", "one\nmore", 1)).unwrap();
    assert_eq!(line(&[]), (8, day.clone()));

    let week = shot(&home, &["-w", "-i", "three"]);
    assert_eq!(line(&[]), (1, week.clone()));
    shot(&home, &["-i", "four", "-x", "last"]);
    assert_eq!(line(&["-w"]), (1, week));

    // Its stamp gone, it is the note's last one.
    let text = fs::read_to_string(&day).unwrap();
    let (kept, _) = text.split_once("last 20").unwrap();
    fs::write(&day, kept).unwrap();
    assert_eq!(line(&[]).0, shape(&day).iter()
        .position(|l| l == "other <now>").unwrap() + 1);

    let bare = shot(&home, &["-H", "-i", "x", "-x", "h"]);
    assert_eq!(line(&[]), (1, bare));
    let path = ["-p", "@notes/inbox"];
    let file = shot(&home, &path);
    assert_eq!(line(&path), (1, file));
    let err = fail(&mut home.plc(&["shot", "--line"]));
    assert!(err.contains("--last"), "{err}");
}
