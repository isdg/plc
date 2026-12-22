//! End to end: `plc daily -x` and `plc weekly -x` leave a block in the plain
//! note, under a fresh `TEXT <now>` stamp, and `-n` makes a note of its own.

mod common;

use std::fs;

use plc_core::notes;

use common::{display, fail, ok, Home};

const DIR: &str = "palace/notes/management/daily/2026/11";
const DAILY: &str = "isg 2026-11-10 08:55:02 +0100\n\n[[daily]]\nplan\n";

fn with_daily(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    home.write(&format!("{DIR}/2026-11-10.md"), DAILY);
    home
}

fn daily(home: &Home, extra: &[&str]) -> String {
    let mut args = vec!["daily", "10", "11", "26"];
    args.extend(extra);
    ok(&mut home.plc(&args))
}

/// The plain note's text after its seeded body, which must be unchanged.
fn added(home: &Home) -> String {
    let text = fs::read_to_string(home.path(&format!("{DIR}/2026-11-10.md")));
    let text = text.unwrap();
    text.strip_prefix(DAILY).expect("kept").to_string()
}

fn files(home: &Home) -> Vec<String> {
    let dir = home.path(DIR);
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_postfix_folds_into_the_daily_note() {
    let home = with_daily("postfix-fold");
    let got = daily(&home, &["-x", "code  review", "-t", "pr"]);
    assert_eq!(got, display(&home.path(&format!("{DIR}/2026-11-10.md"))));
    assert_eq!(files(&home), ["2026-11-10.md"]);
    let added = added(&home);
    let block = added.strip_prefix('\n').unwrap();
    let (stamp, rest) = block.split_once('\n').unwrap();
    assert!(stamp.starts_with("code+review 20"), "{stamp}");
    assert!(stamp.ends_with(" *"), "{stamp}");
    assert!(notes::stamp(stamp).is_some(), "{stamp}");
    assert_eq!(rest, "\n[[pr]]\n");
}

#[test]
fn an_empty_block_is_replaced_and_a_written_one_is_not() {
    let home = with_daily("postfix-again");
    daily(&home, &["-x", "r"]);
    let path = home.path(&format!("{DIR}/2026-11-10.md"));
    let text = fs::read_to_string(&path).unwrap();
    let (head, clock) = text.trim_end().rsplit_once(" *").unwrap().0
        .split_at(text.rfind("r 20").unwrap() + "r 2026-11-10 ".len());
    let stale = format!("{head}00:00:00{} *\n\n", &clock[8..]);
    fs::write(&path, &stale).unwrap();
    daily(&home, &["-x", "r"]);
    assert_eq!(added(&home).matches("\nr 20").count(), 1);
    assert_ne!(fs::read_to_string(&path).unwrap(), stale);
    daily(&home, &["-x", "r", "-t", "pr"]);
    assert_eq!(added(&home).matches("\nr 20").count(), 2);

    let mut text = fs::read_to_string(&path).unwrap();
    text.push_str("abc\n");
    fs::write(&path, text).unwrap();
    daily(&home, &["-x", "r", "-t", "pr"]);
    let added = added(&home);
    assert_eq!(added.matches("\nr 20").count(), 3, "{added}");
    assert!(added.contains("[[pr]]\nabc\n\nr 20"), "{added}");
}

#[test]
fn a_postfixed_note_already_there_is_kept() {
    let home = with_daily("postfix-kept");
    let own = home.write(&format!("{DIR}/2026-11-10+r.md"), "mine\n");
    assert_eq!(daily(&home, &["-x", "r"]), display(&own));
    assert_eq!(added(&home), "");
    assert_eq!(fs::read_to_string(own).unwrap(), "mine\n");
}

#[test]
fn with_no_daily_note_one_is_seeded_for_the_block() {
    let home = with_daily("postfix-none");
    let path = home.path(&format!("{DIR}/2026-11-10.md"));
    let seed = |empty: bool| {
        fs::remove_file(&path).unwrap();
        if empty {
            fs::write(&path, "").unwrap();
        }
        let want = format!("new\t{}", display(&path));
        assert_eq!(daily(&home, &["--check", "-x", "r"]), want);
        assert_eq!(daily(&home, &["-x", "r", "-t", "pr"]), display(&path));
        assert_eq!(files(&home), ["2026-11-10.md"]);
        let text = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].starts_with("isg 20"), "{text}");
        assert!(lines[4].starts_with("r 20"), "{text}");
        for stamp in [lines[0], lines[4]] {
            assert!(stamp.ends_with(" *"), "{text}");
        }
        assert_eq!(lines[1..4], ["", "[[daily]]", ""]);
        assert_eq!(lines[5..], ["", "[[pr]]"]);
        daily(&home, &["-x", "r", "-t", "pr"]);
        let again = fs::read_to_string(&path).unwrap();
        assert_eq!(again.lines().count(), lines.len(), "{again}");
    };
    seed(false);
    seed(true);
}

#[test]
fn new_makes_a_note_of_its_own() {
    let home = with_daily("postfix-new");
    let own = display(&home.path(&format!("{DIR}/2026-11-10+r.md")));
    let check = daily(&home, &["--check", "-n", "-x", "r"]);
    assert_eq!(check, format!("new\t{own}"));
    assert_eq!(files(&home), ["2026-11-10.md"]);
    assert_eq!(daily(&home, &["--new", "-x", "r"]), own);
    let text = fs::read_to_string(&own).unwrap();
    assert!(text.starts_with("isg+r 20"), "{text}");
    assert!(text.ends_with(" *\n\n[[daily]]\n"), "{text}");
    for args in [&["-n", "-x", "r"][..], &["-x", "r"]] {
        assert_eq!(daily(&home, args), own);
    }
    assert_eq!(fs::read_to_string(&own).unwrap(), text);
    assert_eq!(added(&home), "");

    let week = ok(&mut home.plc(&["weekly", "-n", "-x", "r"]));
    assert!(week.ends_with("+r.md"), "{week}");
    assert_eq!(ok(&mut home.plc(&["weekly", "-x", "r"])), week);
}

#[test]
fn new_needs_a_postfix_and_no_fold() {
    let home = with_daily("postfix-new-alone");
    for cmd in ["daily", "weekly"] {
        let err = fail(&mut home.plc(&[cmd, "-n"]));
        assert!(err.contains("--postfix <TEXT>"), "{err}");
        let err = fail(&mut home.plc(&[cmd, "--fold", "-n"]));
        assert!(err.contains("cannot be used with"), "{err}");
    }
}

#[test]
fn a_ledger_is_never_folded() {
    let home = with_daily("postfix-ledger");
    for postfix in ["ledger", "a ledger"] {
        let got = daily(&home, &["-x", postfix]);
        assert!(got.ends_with("ledger.md"), "{got}");
    }
    assert_eq!(added(&home), "");
}

#[test]
fn check_names_the_daily_note_and_writes_nothing() {
    let home = with_daily("postfix-check");
    let got = daily(&home, &["--check", "-x", "r"]);
    let want = display(&home.path(&format!("{DIR}/2026-11-10.md")));
    assert_eq!(got, format!("old\t{want}"));
    assert_eq!(added(&home), "");
    assert_eq!(files(&home), ["2026-11-10.md"]);
}

#[test]
fn a_postfix_folds_into_the_weekly_note() {
    let home = with_daily("postfix-weekly");
    let plain = ok(&mut home.plc(&["weekly", "-1"]));
    let seeded = fs::read_to_string(&plain).unwrap();
    assert_eq!(ok(&mut home.plc(&["weekly", "-1", "-x", "plan"])), plain);
    let text = fs::read_to_string(&plain).unwrap();
    let block = text.strip_prefix(&seeded).unwrap();
    assert!(block.starts_with("\nplan 20"), "{block}");
    assert!(block.ends_with(" *\n\n\n"), "{block}");
    let dir = home.path("palace/notes/management/weekly");
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
}

#[test]
fn stat_dates_the_block_by_its_stamp() {
    let home = with_daily("postfix-stat");
    let path = daily(&home, &["-x", "r"]);
    let mut text = fs::read_to_string(&path).unwrap();
    text.push_str("abc\n");
    fs::write(&path, text).unwrap();
    let today = ok(&mut home.plc(&["stat", "-f", "tsv"]));
    assert_eq!(today, format!("{}/2026-11-10.md\t3", &DIR[7..]));
}

#[test]
fn fold_takes_no_postfix() {
    let home = with_daily("postfix-no-fold");
    for args in [
        &["daily", "--fold", "-x", "r"][..],
        &["daily", "10", "11", "26", "--fold", "--postfix", "r"],
        &["weekly", "--fold", "-x", "r"],
        &["weekly", "-1", "--fold", "-x", "r"],
    ] {
        let err = fail(&mut home.plc(args));
        assert!(err.contains("'--fold' cannot be used with"), "{err}");
    }
    assert_eq!(added(&home), "");
    assert_eq!(files(&home), ["2026-11-10.md"]);
}
