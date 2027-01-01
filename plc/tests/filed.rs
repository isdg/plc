//! End to end: notes filed in the dirs of a kind's dir are listed by their
//! paths there, opened by them or by name, and count as the kind's own.

mod common;

use std::fs;

use common::{display, fail, ok, Home};

const TRIAGE: &str = "palace/notes/triage";
const MURMUR: &str = "palace/notes/me/writing/murmur";
const TODO: &str = "palace/notes/management/todo";
const ISG: &str = "palace/notes/me/writing/isg";

fn with_vault(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.kinds();
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    home
}

/// The names `plc KIND -l` lists, without the mark of the last.
fn listed(home: &Home, kind: &str) -> Vec<String> {
    let rows = ok(&mut home.plc(&[kind, "-l"]));
    let name = |row: &str| row.trim_start_matches([' ', '*']).to_string();
    rows.lines().map(name).collect()
}

#[test]
fn a_filed_note_opens_by_the_path_it_is_listed_by() {
    let home = with_vault("filed-open");
    for (kind, dir, name) in [
        ("note", TRIAGE, "sub/deep one.md"),
        ("murmur", MURMUR, "sub/rain.md"),
        ("isg", ISG, "sub/more/isg4.md"),
    ] {
        let note = home.write(&format!("{dir}/{name}"), "x\n");
        assert_eq!(listed(&home, kind), [name]);
        let bare = name.strip_suffix(".md").unwrap();
        for name in [name, bare, &format!("./{bare}")] {
            assert_eq!(ok(&mut home.plc(&[kind, name])), display(&note));
        }
        assert_eq!(fs::read_to_string(&note).unwrap(), "x\n");
    }
    let name = "sub/todo-2026-W01.md";
    let note = home.write(&format!("{TODO}/{name}"), "x\n");
    home.write(&format!("{TODO}/todo-2026-W02.md"), "x\n");
    assert!(listed(&home, "todo").contains(&name.to_string()));
    let mark = ok(&mut home.plc(&["todo", "-L", name]));
    assert_eq!(mark, format!("Marked as last: {name}"));
    assert_eq!(ok(&mut home.plc(&["todo"])), display(&note));
}

#[test]
fn a_path_opens_a_note_of_the_kind_and_makes_none() {
    let home = with_vault("filed-refuse");
    for dir in [TRIAGE, MURMUR, TODO, ISG] {
        home.write(&format!("{dir}/sub/kept.md"), "x\n");
        home.write(&format!("{dir}/.trash/old.md"), "x\n");
    }
    home.write("palace/notes/work/other.md", "x\n");
    let what = "name must not contain a path separator";
    for args in [
        &["note"][..],
        &["murmur"],
        &["murmur", "-n"],
        &["isg"],
        &["isg", "-L"],
        &["todo", "-L"],
    ] {
        let err = fail(&mut home.plc(&[args, &["sub/new"]].concat()));
        let want = match args[0] {
            "isg" | "todo" => "no such note: sub/new.md".to_string(),
            _ => format!("{what}: sub/new"),
        };
        assert_eq!(err, format!("{}: {want}", args[0]));
        for name in [
            "sub/../sub/kept",
            "../../work/other",
            ".trash/old",
            "/kept",
        ] {
            let err = fail(&mut home.plc(&[args, &[name]].concat()));
            assert_eq!(err, format!("{}: {what}: {name}", args[0]));
        }
    }
    for dir in [TRIAGE, MURMUR, TODO, ISG] {
        assert!(!home.path(&format!("{dir}/sub/new.md")).exists());
    }
}

#[test]
fn a_filed_note_is_found_by_its_name_alone() {
    let home = with_vault("filed-name");
    let four = home.write(&format!("{ISG}/sub/isg4.md"), "x\n");
    assert_eq!(ok(&mut home.plc(&["isg", "isg4"])), display(&four));
    let pointer = home.path(".plc/palace/last-isg");
    assert_eq!(fs::read_to_string(pointer).unwrap(), "sub/isg4.md\n");
    assert_eq!(ok(&mut home.plc(&["isg"])), display(&four));

    home.write(&format!("{ISG}/old/isg4.md"), "x\n");
    let err = fail(&mut home.plc(&["isg", "isg4"]));
    let want = "isg: 2 notes share the name: old/isg4.md, sub/isg4.md";
    assert_eq!(err, want);
}

#[test]
fn a_filed_index_stays_taken() {
    let home = with_vault("filed-index");
    home.write(&format!("{ISG}/isg2.md"), "x\n");
    home.write(&format!("{ISG}/sub/isg7.md"), "x\n");
    home.write(&format!("{ISG}/sub/isg7a.md"), "x\n");
    let follow = ok(&mut home.plc(&["isg", "-n", "-f", "7"]));
    assert_eq!(follow, display(&home.path(&format!("{ISG}/isg7b.md"))));
    let next = ok(&mut home.plc(&["isg", "-n"]));
    assert_eq!(next, display(&home.path(&format!("{ISG}/isg8.md"))));
}

#[test]
fn the_todo_of_this_week_is_not_made_twice() {
    let home = with_vault("filed-week");
    let made = ok(&mut home.plc(&["todo", "-n"]));
    let name = made.rsplit('/').next().unwrap().to_string();
    let filed = home.write(&format!("{TODO}/2026/{name}"), "mine\n");
    fs::remove_file(&made).unwrap();
    assert_eq!(ok(&mut home.plc(&["todo", "-n"])), display(&filed));
    assert_eq!(ok(&mut home.plc(&["todo"])), display(&filed));
    assert_eq!(listed(&home, "todo"), [format!("2026/{name}")]);
}

#[test]
fn the_latest_week_is_told_by_the_file_name() {
    let home = with_vault("filed-latest");
    home.write(&format!("{TODO}/z/todo-2025-W50.md"), "x\n");
    let last = home.write(&format!("{TODO}/a/todo-2026-W02.md"), "x\n");
    home.write(&format!("{TODO}/todo-2026-W01.md"), "x\n");
    assert_eq!(ok(&mut home.plc(&["todo"])), display(&last));
}

#[test]
fn a_ledger_postfix_takes_an_index_and_is_the_last() {
    let home = with_vault("filed-ledger");
    for want in ["isg0+ledger", "isg1+ledger"] {
        let made = ok(&mut home.plc(&["isg", "-n", "-x", "ledger"]));
        assert!(made.ends_with(&format!("/{want}.md")), "{made}");
    }
    assert!(ok(&mut home.plc(&["isg", "-n"])).ends_with("/isg2.md"));
    ok(&mut home.plc(&["todo", "-n"]));
    let made = ok(&mut home.plc(&["todo", "-n", "-x", "ledger"]));
    let name = made.rsplit('/').next().unwrap();
    let list = ok(&mut home.plc(&["todo", "-l"]));
    assert!(list.contains(&format!("* {name}")), "{list}");
}

#[test]
fn a_list_makes_no_dir() {
    let home = with_vault("filed-dirs");
    for (kind, dir) in
        [("note", TRIAGE), ("murmur", MURMUR), ("todo", TODO), ("isg", ISG)]
    {
        assert_eq!(listed(&home, kind), [""; 0]);
        fail(&mut home.plc(&[kind, "--last"]));
        assert!(!home.path(dir).exists(), "{kind}");
    }
}

#[test]
fn a_dir_that_cannot_be_read_is_not_an_empty_one() {
    let home = with_vault("filed-unread");
    for (kind, dir) in [("murmur", MURMUR), ("todo", TODO), ("isg", ISG)] {
        // A file in its place fails for root too, as no permission would.
        home.write(dir, "x\n");
        for args in [&[kind, "-l"][..], &[kind, "--last"]] {
            let err = fail(&mut home.plc(args));
            assert!(err.contains("os error"), "{args:?}: {err}");
        }
    }
    for kind in ["todo", "isg"] {
        let err = fail(&mut home.plc(&[kind, "-L", "x"]));
        assert!(err.contains("os error"), "{kind}: {err}");
    }
}
