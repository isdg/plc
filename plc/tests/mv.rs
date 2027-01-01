//! End to end: `plc mv` renames a note and the links to it.

mod common;

use std::fs;

use common::{display, fail, ok, stderr, Home};

fn with_vault(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.kinds();
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = ada\n");
    home
}

#[test]
fn a_note_and_its_links_get_the_name() {
    let home = with_vault("mv");
    let path = ok(&mut home.plc(&["note", "my idea"]));
    let day = home.write(
        "palace/notes/management/daily/2026/12/2026-12-23.md",
        "see @my_idea\n$ 5 EUR @my_idea\n",
    );
    let to = home.path("palace/notes/triage/a_plan.md");

    let plan = ok(&mut home.plc(&["mv", "-n", "my idea", "a plan"]));
    let want = "notes/triage/my_idea.md → notes/triage/a_plan.md\n     \
                1  notes/management/daily/2026/12/2026-12-23.md\n\
                1 left: a ledger's name, code, or in other markup\n        \
                notes/management/daily/2026/12/2026-12-23.md:2";
    assert_eq!(plan, want);
    assert!(fs::metadata(&path).is_ok() && !to.exists());

    let out = home.plc(&["mv", "my idea", "a plan"]).output().unwrap();
    assert_eq!(common::stdout(&out), display(&to));
    let want = "1 link(s) in 1 note(s)\n\
                1 left: a ledger's name, code, or in other markup\n        \
                notes/management/daily/2026/12/2026-12-23.md:2";
    assert_eq!(stderr(&out), want);
    assert!(fs::read_to_string(&to).unwrap().ends_with("\na plan\n"));
    let held = fs::read_to_string(&day).unwrap();
    assert_eq!(held, "see @a_plan\n$ 5 EUR @my_idea\n");
    assert!(fs::metadata(&path).is_err());
}

#[test]
fn a_note_is_named_by_a_path_too() {
    let home = with_vault("mv-path");
    home.write("palace/notes/projects/plc.md", "");
    let mut cmd = home.plc(&["mv", "projects/plc", "x"]);
    assert!(ok(&mut cmd).ends_with("palace/notes/projects/x.md"));
    let mut cmd = home.plc(&["mv", "x.md", "y"]);
    cmd.current_dir(home.path("palace/notes/projects"));
    assert!(ok(&mut cmd).ends_with("palace/notes/projects/y.md"));
}

#[test]
fn the_last_note_is_still_the_last() {
    let home = with_vault("mv-last");
    let shot = ok(&mut home.plc(&["shot", "-n", "-p", "@notes/in"]));
    let isg = ok(&mut home.plc(&["isg", "-n"]));
    assert!(fail(&mut home.plc(&["mv", &isg, "x"])).contains("isg note"));
    home.write("palace/notes/in/a.md", "ada 2026-12-23 08:00:00 +0100\n");
    let state = ".plc/palace/last-shot";
    home.write(state, "notes/in/a.md\nada 2026-12-23 08:00:00 +0100\n");
    ok(&mut home.plc(&["mv", "a", "b"]));
    let held = fs::read_to_string(home.path(state)).unwrap();
    assert_eq!(held, "notes/in/b.md\nada 2026-12-23 08:00:00 +0100\n");
    assert!(ok(&mut home.plc(&["shot", "--last"])).ends_with("in/b.md"));
    assert!(fs::metadata(shot).is_ok());
}

#[test]
fn what_cannot_be_renamed_is_said() {
    let home = with_vault("mv-no");
    home.write("palace/notes/a.md", "");
    home.write("palace/notes/b.md", "");
    let no = |args: &[&str]| fail(&mut home.plc(args));
    assert_eq!(no(&["mv", "gone", "x"]), "mv: no such note: gone");
    assert_eq!(no(&["mv", "a", "B"]), "mv: notes/b.md is there already");
    let day = ok(&mut home.plc(&["daily"]));
    assert!(no(&["mv", &day, "x"]).contains("finds a daily note"));
}

#[test]
fn a_note_that_cannot_be_read_is_named() {
    let home = with_vault("mv-unread");
    home.write("palace/notes/a.md", "");
    fs::write(home.path("palace/notes/b.md"), b"@a \xff\n").unwrap();
    let want = "1 note(s) not read, nor their links\n        notes/b.md";
    let plan = ok(&mut home.plc(&["mv", "-n", "a", "x"]));
    assert!(plan.ends_with(want), "{plan}");
    let out = home.plc(&["mv", "a", "x"]).output().unwrap();
    assert!(stderr(&out).ends_with(want), "{}", stderr(&out));
}

#[test]
fn what_is_left_in_the_note_itself_is_listed_where_it_is() {
    let home = with_vault("mv-own");
    home.write("palace/notes/a.md", "`[[a]]`\n");
    let out = home.plc(&["mv", "a", "x"]).output().unwrap();
    assert!(stderr(&out).ends_with("\n        notes/x.md:1"));
    fs::write(home.path("palace/notes/b.md"), b"@b \xff\n").unwrap();
    let plan = ok(&mut home.plc(&["mv", "-n", "b", "y"]));
    let want = "1 note(s) not read, nor their links\n        ";
    assert!(plan.ends_with(&format!("{want}notes/b.md")), "{plan}");
    let out = home.plc(&["mv", "b", "y"]).output().unwrap();
    assert!(stderr(&out).ends_with(&format!("{want}notes/y.md")));
    let held = fs::read(home.path("palace/notes/y.md")).unwrap();
    assert_eq!(held, b"@b \xff\n");
}
