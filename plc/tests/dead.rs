//! End to end: no flag is dropped in silence. One that can't apply is an
//! error, and a tag a note there already does not get is said on stderr.

mod common;

use std::fs;

use common::{ok, stderr, stdout, Home};

fn with_vault(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.kinds();
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    home
}

#[test]
fn what_marks_a_new_note_needs_one() {
    let home = with_vault("dead-new");
    for name in ["todo", "isg"] {
        let made = ok(&mut home.plc(&[name, "-n"]));
        for extra in [&[][..], &["-l"], &["--last"], &["-L", "x"]] {
            for mark in [["-x", "z"], ["-t", "z"]] {
                let args = [&[name], extra, &mark].concat();
                let out = home.plc(&args).output().unwrap();
                assert_eq!(out.status.code(), Some(2), "{args:?}");
            }
        }
        assert_eq!(ok(&mut home.plc(&[name])), made);
        let new = ok(&mut home.plc(&[name, "-n", "-x", "z", "-t", "pr"]));
        assert!(new.ends_with("+z.md"), "{new}");
        assert!(fs::read_to_string(&new).unwrap().contains("\n@pr\n"));
    }
    let out = home.plc(&["isg", "isg0", "-x", "z"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn a_list_of_murmurs_and_a_bare_shot_take_no_more() {
    let home = with_vault("dead-alone");
    for args in [
        &["murmur", "-l", "wind"][..],
        &["murmur", "-l", "-t", "pr"],
        &["shot", "-H", "-t", "pr"],
        &["shot", "-H", "-i", "x", "-t", "pr"],
    ] {
        let out = home.plc(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn a_tag_not_added_is_said() {
    let home = with_vault("dead-tag");
    for args in [
        &["daily"][..],
        &["daily", "-n", "-x", "own"],
        &["weekly"],
        &["add", "idea"],
        &["murmur", "wind"],
        &["top"],
        &["todo", "-n"],
    ] {
        let path = ok(&mut home.plc(args));
        let text = fs::read_to_string(&path).unwrap();
        let tagged = |tag| {
            let args = [args, &["-t", tag]].concat();
            let out = home.plc(&args).output().unwrap();
            assert!(out.status.success(), "{args:?}");
            assert_eq!(stdout(&out), path);
            stderr(&out)
        };
        let name = path.rsplit('/').next().unwrap();
        let said = format!("plc: {name} is there already: @late not added");
        assert_eq!(tagged("late"), said);
        let said = said.replace("@late", "[[on call]]");
        assert_eq!(tagged("on call"), said);
        assert_eq!(fs::read_to_string(&path).unwrap(), text, "{args:?}");
        fs::write(&path, format!("{text}\n@Late\n")).unwrap();
        assert_eq!(tagged("late"), "", "{args:?}");
    }
}

#[test]
fn a_tag_that_is_added_is_not_mentioned() {
    let home = with_vault("dead-tag-added");
    ok(&mut home.plc(&["daily"]));
    ok(&mut home.plc(&["weekly"]));
    for args in [
        &["daily", "-x", "call"][..],
        &["weekly", "-x", "call"],
        &["shot", "-i", "x"],
        &["shot", "-n"],
        &["add", "idea"],
        &["murmur", "wind"],
        &["top"],
        &["todo", "-n"],
        &["isg", "-n"],
        &["daily", "--check"],
        &["daily", "--fold"],
    ] {
        let args = [args, &["-t", "on call"]].concat();
        let out = home.plc(&args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
        assert_eq!(stderr(&out), "", "{args:?}");
    }
}
