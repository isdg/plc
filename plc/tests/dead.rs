//! End to end: no flag is dropped in silence: one that can't apply is an
//! error.

mod common;

use std::fs;

use common::{ok, Home};

fn with_vault(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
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
