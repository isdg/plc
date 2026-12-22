//! End to end: `plc recent` on a small vault, as a list and as TSV.

mod common;

use std::fs::File;
use std::path::PathBuf;

use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use common::{display, fail, ok, Home};

const DAY: &str = "palace/notes/management/daily/2026/12";

fn at(time: &str) -> DateTime<Local> {
    let time = NaiveDateTime::parse_from_str(time, "%Y-%m-%d %H:%M").unwrap();
    Local.from_local_datetime(&time).unwrap()
}

fn stamp(time: &str) -> String {
    at(time).format("isg %Y-%m-%d %H:%M:%S %z").to_string()
}

fn with_vault(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    home
}

/// Write `text` to `rel`, last changed at `time`.
fn note(home: &Home, rel: &str, text: &str, time: &str) -> PathBuf {
    let path = home.write(rel, text);
    let file = File::options().write(true).open(&path).unwrap();
    file.set_modified(at(time).into()).unwrap();
    path
}

fn sample(tag: &str) -> (Home, PathBuf) {
    let home = with_vault(tag);
    let daily = format!(
        "{}\n\n[[daily]]\n\n{}\n\ncall back\n",
        stamp("2026-12-23 08:00"),
        stamp("2026-12-23 11:42"),
    );
    let rel = format!("{DAY}/2026-12-23.md");
    let path = note(&home, &rel, &daily, "2026-12-23 15:10");
    let murmur = "palace/notes/me/writing/murmur/on.md";
    note(&home, murmur, "x\n", "2026-12-23 10:20");
    let weekly = format!("w\n\n{}\n\ntrip\n", stamp("2026-12-22 17:05"));
    let week = "palace/notes/management/weekly/2026-W52.md";
    note(&home, week, &weekly, "2026-12-22 17:05");
    let project = "palace/notes/projects/plc.md";
    note(&home, project, "x\n", "2026-12-21 20:15");
    (home, path)
}

#[test]
fn notes_and_shots_are_listed_newest_first() {
    let (home, _) = sample("recent-list");
    let want = "2026-12-23 15:10  dl  2026-12-23\n\
                2026-12-23 11:42  sd  2026-12-23T11.42  call back\n\
                2026-12-23 10:20  mm  on\n\
                2026-12-22 17:05  sw  2026-12-22T17.05  trip\n\
                2026-12-21 20:15  --  projects/plc";
    assert_eq!(ok(&mut home.plc(&["recent"])), want);
    let two: Vec<&str> = want.lines().take(2).collect();
    assert_eq!(ok(&mut home.plc(&["recent", "-n", "2"])), two.join("\n"));
    assert!(fail(&mut home.plc(&["recent", "-n", "0"])).contains("0"));
}

#[test]
fn tsv_has_the_path_line_and_text_of_a_shot() {
    let (home, daily) = sample("recent-tsv");
    let text = std::fs::read_to_string(&daily).unwrap();
    let tabbed = text.replace("call back", "call\tback");
    let rel = format!("{DAY}/2026-12-23.md");
    note(&home, &rel, &tabbed, "2026-12-23 15:10");
    let got = ok(&mut home.plc(&["recent", "-n", "2", "-f", "tsv"]));
    let path = display(&daily);
    let want = format!(
        "2026-12-23 15:10\tdl\t2026-12-23\t{path}\t1\t\n\
         2026-12-23 11:42\tsd\t2026-12-23T11.42\t{path}\t5\tcall back"
    );
    assert_eq!(got, want);
}

#[test]
fn a_shot_file_is_dated_by_its_last_change() {
    let home = with_vault("recent-file");
    let text = format!("{}\n\n[[shots]]\nidea\n", stamp("2026-12-20 09:00"));
    let rel = format!("{DAY}/2026-12-20T09.00.md");
    note(&home, &rel, &text, "2026-12-23 12:00");
    let want = "2026-12-23 12:00  sd  2026-12-20T09.00  idea";
    assert_eq!(ok(&mut home.plc(&["recent"])), want);
}

#[test]
fn shots_plc_takes_are_listed_without_their_note() {
    let home = with_vault("recent-shot");
    ok(&mut home.plc(&["daily"]));
    ok(&mut home.plc(&["shot", "-i", "call back"]));
    let got = ok(&mut home.plc(&["recent"]));
    assert_eq!(got.lines().count(), 1, "{got}");
    assert!(got.contains("  sd  ") && got.ends_with("call back"), "{got}");
}

#[test]
fn triage_is_where_add_puts_notes() {
    let home = with_vault("recent-triage");
    let rc = "vault = ~/palace\nnotes = notes/inbox\n";
    home.write(".plc/.plcrc", rc);
    ok(&mut home.plc(&["add", "idea"]));
    let got = ok(&mut home.plc(&["recent"]));
    assert!(got.ends_with("  tg  idea"), "{got}");
}

#[test]
fn an_empty_vault_lists_nothing() {
    let home = with_vault("recent-empty");
    assert_eq!(ok(&mut home.plc(&["recent"])), "");
}
