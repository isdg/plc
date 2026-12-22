//! End to end: `plc daily --fold` and `plc weekly --fold` move shots into
//! the note of their day or week.

mod common;

use std::collections::BTreeMap;
use std::fs;

use chrono::{Days, Local, NaiveDate, Weekday};
use plc_core::{notes, week};

use common::{display, fail, ok, Home};

const DIR: &str = "palace/notes/management/daily/2026/11";

fn with_rc(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    home
}

fn note(home: &Home, name: &str, text: &str) {
    home.write(&format!("{DIR}/{name}.md"), text);
}

fn fold(home: &Home, date: &str) -> String {
    let mut args = vec!["daily", "--fold"];
    args.extend(date.split(' '));
    ok(&mut home.plc(&args))
}

/// Every file of the vault with its text.
fn snapshot(home: &Home) -> BTreeMap<String, String> {
    let root = home.path("palace");
    notes::files(&root)
        .map(|p| {
            let text = fs::read_to_string(&p).unwrap();
            let rel = p.strip_prefix(&root).unwrap().display().to_string();
            (rel, text)
        })
        .collect()
}

const DAILY: &str = "isg 2026-11-10 08:55:02 +0100\n\n[[daily]]\n\n\
                     plan the day\n";

#[test]
fn shots_move_into_the_daily_note() {
    let home = with_rc("fold-move");
    note(&home, "2026-11-10", DAILY);
    note(
        &home,
        "2026-11-10T14.03",
        "isg 2026-11-10 14:03:11 +0100\n\n[[shots]]\n\nfold idea\n",
    );
    note(
        &home,
        "2026-11-10T17.40+review",
        "isg+review 2026-11-10 17:40:28 +0100\n\n[[shots]]\n[[pr]]\n\n\
         look at PR 42\n\n",
    );
    let seeded = "isg 2026-11-10 18:00:00 +0100\n\n[[shots]]\n";
    note(&home, "2026-11-10T18.00", seeded);
    note(&home, "2026-11-11T09.00", "isg 2026-11-11 09:00:00 +0100\nnext\n");
    note(&home, "2026-11-10+ledger", "isg 2026-11-10 08:00:00 +0100\n");

    let daily = home.path(&format!("{DIR}/2026-11-10.md"));
    assert_eq!(fold(&home, "10 11 26"), display(&daily));
    let want = format!(
        "{DAILY}\nisg 2026-11-10 14:03:11 +0100\n\nfold idea\n\n\
         isg+review 2026-11-10 17:40:28 +0100\n\n[[pr]]\nlook at PR 42\n"
    );
    assert_eq!(fs::read_to_string(&daily).unwrap(), want);
    let left: Vec<String> = snapshot(&home).into_keys().collect();
    let dir = "notes/management/daily/2026/11";
    let want = [
        format!("{dir}/2026-11-10+ledger.md"),
        format!("{dir}/2026-11-10.md"),
        format!("{dir}/2026-11-11T09.00.md"),
    ];
    assert_eq!(left, want);
}

#[test]
fn a_new_daily_note_is_seeded_and_marked() {
    let home = with_rc("fold-new");
    note(&home, "2026-11-10T14.03", "fold idea\n");
    let daily = fold(&home, "10 11 26");
    let text = fs::read_to_string(daily).unwrap();
    let (head, rest) = text.split_once("\n\n[[daily]]\n\n").unwrap();
    assert!(head.starts_with("isg ") && head.ends_with(" *"), "{head}");
    let (stamp, body) = rest.split_once('\n').unwrap();
    assert!(stamp.starts_with("isg 2026-11-10 14:03:00 "), "{stamp}");
    assert_eq!(body, "\nfold idea\n");
}

#[test]
fn a_tag_goes_into_the_notes_a_fold_seeds() {
    let home = with_rc("fold-tag");
    let shot = "isg 2026-11-10 14:03:11 +0100\n\nidea\n";
    note(&home, "2026-11-10T14.03", shot);
    fold(&home, "10 11 26 -t pr");
    let daily = home.path(&format!("{DIR}/2026-11-10.md"));
    let text = fs::read_to_string(daily).unwrap();
    let (_, body) = text.split_once('\n').unwrap();
    assert_eq!(body, format!("\n[[daily]]\n[[pr]]\n\n{shot}"));

    let weekly = "palace/notes/management/weekly";
    home.write(&format!("{weekly}/2026-11-10T14.03.md"), shot);
    let week = ok(&mut home.plc(&["weekly", "--fold", "-t", "pr"]));
    let text = fs::read_to_string(week).unwrap();
    let (_, body) = text.split_once('\n').unwrap();
    assert_eq!(body, format!("\n[[weekly]]\n[[pr]]\n\n{shot}"));
}

#[test]
fn links_to_a_shot_name_its_daily_note() {
    let home = with_rc("fold-links");
    note(&home, "2026-11-10", DAILY);
    note(
        &home,
        "2026-11-10T14.03",
        "isg 2026-11-10 14:03:11 +0100\n\nsee [[2026-11-10T17.40]]\n",
    );
    note(&home, "2026-11-10T17.40", "isg 2026-11-10 17:40:00 +0100\nb\n");
    let other = home.write(
        "palace/notes/triage/idea.md",
        "x [[2026-11-10T14.03|the idea]] [[daily/2026/11/2026-11-10t17.40]]\n\
         [[2026-11-10T18.00]]\n",
    );
    fold(&home, "10 11 26");
    let got = fs::read_to_string(other).unwrap();
    let want = "x [[2026-11-10|the idea]] [[daily/2026/11/2026-11-10]]\n\
                [[2026-11-10T18.00]]\n";
    assert_eq!(got, want);
    let daily = fs::read_to_string(home.path(&format!("{DIR}/2026-11-10.md")));
    assert!(daily.unwrap().contains("\nsee [[2026-11-10]]\n"));
}

#[test]
fn a_fold_keeps_what_stat_counts() {
    let home = with_rc("fold-stat");
    note(&home, "2026-11-10", "isg 2026-11-12 08:00:00 +0100 *\n\n[[daily]]\n");
    note(
        &home,
        "2026-11-10T14.03+r",
        "isg+r 2026-11-10 14:03:11 +0100\n\n[[shots]]\n[[pr]]\n\nabc\n\
         [[x]]\nisg 2026-11-11 09:00:00 +0100\nde\n  \n\n",
    );
    note(&home, "2026-11-10T15.00", "no stamp\n");
    let stat = || ok(&mut home.plc(&["stat", "-", "11", "26", "-f", "tsv"]));
    let before = stat();
    fold(&home, "10 11 26");
    assert_eq!(stat(), before);
    assert!(before.contains("2026-11-10\t16\n2026-11-11\t4\n"), "{before}");
}

#[test]
fn a_shot_with_two_blocks_folds_whole() {
    let home = with_rc("fold-two-blocks");
    note(&home, "2026-11-10", DAILY);
    let shot = "isg 2026-11-10 14:03:11 +0100\n\none\n\n\
                isg 2026-11-10 14:03:40 +0100\n\ntwo\n";
    note(&home, "2026-11-10T14.03", shot);
    fold(&home, "10 11 26");
    let want = format!("{DAILY}\n{shot}");
    let daily = home.path(&format!("{DIR}/2026-11-10.md"));
    assert_eq!(fs::read_to_string(&daily).unwrap(), want);

    note(&home, "2026-11-10T14.03", shot);
    fold(&home, "10 11 26");
    assert_eq!(fs::read_to_string(&daily).unwrap(), want);
}

#[test]
fn a_second_fold_changes_nothing() {
    let home = with_rc("fold-again");
    note(&home, "2026-11-10", DAILY);
    note(&home, "2026-11-10T14.03", "isg 2026-11-10 14:03:11 +0100\nabc\n");
    fold(&home, "10 11 26");
    let once = snapshot(&home);
    fold(&home, "10 11 26");
    assert_eq!(snapshot(&home), once);
}

#[test]
fn a_shot_written_again_is_folded_again() {
    let home = with_rc("fold-resaved");
    note(&home, "2026-11-10", DAILY);
    let shot = "isg 2026-11-10 14:03:11 +0100\nabc\n";
    note(&home, "2026-11-10T14.03", shot);
    fold(&home, "10 11 26");
    note(&home, "2026-11-10T14.03", "isg 2026-11-10 14:03:11 +0100\nabcd\n");
    let daily = fold(&home, "10 11 26");
    let want = format!(
        "{DAILY}\nisg 2026-11-10 14:03:11 +0100\n\nabc\n\n\
         isg 2026-11-10 14:03:11 +0100\n\nabcd\n"
    );
    assert_eq!(fs::read_to_string(daily).unwrap(), want);
}

#[test]
fn with_no_shots_it_writes_nothing() {
    let home = with_rc("fold-none");
    assert_eq!(fold(&home, "10 11 26"), "");
    assert_eq!(ok(&mut home.plc(&["daily", "--fold"])), "");
    assert!(snapshot(&home).is_empty());
}

#[test]
fn fold_and_check_are_refused_together() {
    let home = with_rc("fold-check");
    let err = fail(&mut home.plc(&["daily", "--fold", "--check"]));
    assert!(err.contains("cannot be used with"), "{err}");
}

#[test]
fn a_month_folds_each_day_with_shots() {
    let home = with_rc("fold-month");
    note(&home, "2026-11-12T08.00", "isg 2026-11-12 08:00:00 +0100\nb\n");
    note(
        &home,
        "2026-11-10T14.03",
        "isg 2026-11-10 14:03:11 +0100\nsee [[2026-11-12T08.00]]\n",
    );
    note(&home, "2026-11-11T09.00", "isg 2026-11-11 09:00:00 +0100\n");
    home.write(
        "palace/notes/management/daily/2026/12/2026-12-01T09.00.md",
        "isg 2026-12-01 09:00:00 +0100\nc\n",
    );
    let out = fold(&home, "- 11 26");
    let path = |day| display(&home.path(&format!("{DIR}/{day}.md")));
    let want = format!("{}\n{}", path("2026-11-10"), path("2026-11-12"));
    assert_eq!(out, want);
    let tenth = fs::read_to_string(home.path(&format!("{DIR}/2026-11-10.md")));
    assert!(tenth.unwrap().ends_with("\nsee [[2026-11-12]]\n"));
    let left: Vec<String> = snapshot(&home).into_keys().collect();
    let dir = "notes/management/daily/2026";
    let want = [
        format!("{dir}/11/2026-11-10.md"),
        format!("{dir}/11/2026-11-12.md"),
        format!("{dir}/12/2026-12-01T09.00.md"),
    ];
    assert_eq!(left, want);
}

#[test]
fn a_range_folds_its_days() {
    let home = with_rc("fold-range");
    note(&home, "2026-11-09T09.00", "isg 2026-11-09 09:00:00 +0100\na\n");
    note(&home, "2026-11-10T09.00", "isg 2026-11-10 09:00:00 +0100\nb\n");
    let out = fold(&home, "10 11 26 .. 30 11 26");
    assert_eq!(out, display(&home.path(&format!("{DIR}/2026-11-10.md"))));
    assert!(home.path(&format!("{DIR}/2026-11-09T09.00.md")).exists());
    assert_eq!(fold(&home, "10 11 26 .. 30 11 26"), "");
}

#[test]
fn an_amount_back_folds_up_to_today() {
    let home = with_rc("fold-amount");
    let today = Local::now().date_naive();
    let shot = |back: u64| {
        let day = today - Days::new(back);
        let ym = day.format("%Y/%m");
        let rel = format!("palace/notes/management/daily/{ym}/{day}T09.00.md");
        home.write(&rel, "x\n")
    };
    let (recent, old) = (shot(3), shot(20));
    let out = fold(&home, "2w ..");
    assert!(out.ends_with(".md") && !out.contains('\n'), "{out}");
    assert!(!recent.exists());
    assert!(old.exists());
}

#[test]
fn with_no_date_every_shot_up_to_today_folds() {
    let home = with_rc("fold-all");
    let today = Local::now().date_naive();
    let tree = "palace/notes/management/daily";
    let shot = |day: chrono::NaiveDate| {
        let ym = day.format("%Y/%m");
        home.write(&format!("{tree}/{ym}/{day}T09.00.md"), "x\n")
    };
    let old = home.write(&format!("{tree}/2024/03/2024-03-05T10.00.md"), "a\n");
    let yesterday = shot(today - Days::new(1));
    let ahead = shot(today + Days::new(40));
    let stray = home.write(&format!("{tree}/misc/2026-02-02T10.00.md"), "b\n");
    let out = ok(&mut home.plc(&["daily", "--fold"]));
    let note = |day: chrono::NaiveDate| {
        let ym = day.format("%Y/%m");
        display(&home.path(&format!("{tree}/{ym}/{day}.md")))
    };
    let first = note(ymd(2024, 3, 5));
    assert_eq!(out, format!("{first}\n{}", note(today - Days::new(1))));
    assert!(!home.path(&note(today)).exists());
    assert!(!old.exists() && !yesterday.exists());
    assert!(home.path(&format!("{tree}/2024/03/2024-03-05.md")).exists());
    assert!(ahead.exists() && stray.exists());
}

#[test]
fn a_month_is_no_daily_note() {
    let home = with_rc("fold-span");
    let err = fail(&mut home.plc(&["daily", "-", "11", "26"]));
    assert_eq!(err, "daily: a daily note is one day: DD MM YY");
}

const WEEKLY: &str = "palace/notes/management/weekly";

fn weekly_shot(home: &Home, name: &str, text: &str) -> std::path::PathBuf {
    home.write(&format!("{WEEKLY}/{name}.md"), text)
}

fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

#[test]
fn weekly_shots_fold_each_into_its_week() {
    let home = with_rc("fold-weekly");
    let today = Local::now().date_naive();
    weekly_shot(
        &home,
        "2026-11-10T09.00",
        "isg 2026-11-10 09:00:00 +0100\n\n[[shots]]\n\nan idea\n",
    );
    weekly_shot(
        &home,
        "2026-11-16T09.00+r",
        "isg+r 2026-11-16 09:00:00 +0100\n\nnext\n",
    );
    let ahead = today + Days::new(40);
    let ahead = weekly_shot(&home, &format!("{ahead}T09.00"), "later\n");
    let daily = home.write(&format!("{DIR}/2026-11-10T10.00.md"), "day\n");
    let triage = home.write(
        "palace/notes/triage/idea.md",
        "see [[2026-11-10T09.00|x]]\n",
    );

    let out = ok(&mut home.plc(&["weekly", "--fold"]));
    let note = |label: &str| home.path(&format!("{WEEKLY}/{label}.md"));
    let want = format!(
        "{}\n{}",
        display(&note("2026-W46")),
        display(&note("2026-W47"))
    );
    assert_eq!(out, want);
    assert!(!note(&week::label(today, Weekday::Mon)).exists());
    let read = |label: &str| {
        let path = home.path(&format!("{WEEKLY}/{label}.md"));
        fs::read_to_string(path).unwrap()
    };
    let w46 = read("2026-W46");
    let want = " *\n\n[[weekly]]\n\nisg 2026-11-10 09:00:00 +0100\n\nan idea\n";
    assert!(w46.ends_with(want), "{w46}");
    let w47 = read("2026-W47");
    let want = "[[weekly]]\n\nisg+r 2026-11-16 09:00:00 +0100\n\nnext\n";
    assert!(w47.ends_with(want), "{w47}");
    let gone = ["2026-11-10T09.00.md", "2026-11-16T09.00+r.md"];
    for name in gone {
        assert!(!home.path(&format!("{WEEKLY}/{name}")).exists(), "{name}");
    }
    assert!(ahead.exists() && daily.exists());
    let link = fs::read_to_string(triage).unwrap();
    assert_eq!(link, "see [[2026-W46|x]]\n");

    let once = snapshot(&home);
    ok(&mut home.plc(&["weekly", "--fold"]));
    assert_eq!(snapshot(&home), once);
}

#[test]
fn an_offset_folds_one_week() {
    let home = with_rc("fold-weekly-offset");
    let today = Local::now().date_naive();
    let w46 = weekly_shot(&home, "2026-11-10T09.00", "a\n");
    let w47 = weekly_shot(&home, "2026-11-16T09.00", "b\n");
    let this = week::first_day(today, Weekday::Mon);
    let back = (this - week::first_day(ymd(2026, 11, 10), Weekday::Mon))
        .num_days()
        / 7;
    let out = ok(&mut home.plc(&["weekly", "--fold", &format!("-{back}")]));
    assert_eq!(out, display(&home.path(&format!("{WEEKLY}/2026-W46.md"))));
    assert!(!w46.exists() && w47.exists());
}

#[test]
fn a_week_starts_on_week_start() {
    let home = with_rc("fold-weekly-start");
    home.write(".plc/.plcrc", "vault = ~/palace\nweek_start = saturday\n");
    weekly_shot(&home, "2026-11-14T09.00", "sat\n");
    ok(&mut home.plc(&["weekly", "--fold"]));
    let w47 = home.path(&format!("{WEEKLY}/2026-W47.md"));
    assert!(fs::read_to_string(w47).unwrap().ends_with("\n\nsat\n"));
    assert!(!home.path(&format!("{WEEKLY}/2026-W46.md")).exists());
}

#[test]
fn a_daily_fold_leaves_weekly_shots() {
    let home = with_rc("fold-weekly-apart");
    let yesterday = Local::now().date_naive() - Days::new(1);
    let shot = weekly_shot(&home, &format!("{yesterday}T09.00"), "w\n");
    ok(&mut home.plc(&["daily", "--fold"]));
    assert!(shot.exists());
}
