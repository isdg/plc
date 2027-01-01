//! End to end: a note is signed by `sign` in `.plcrc`, and none is made
//! without one.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use common::{display, fail, ok, Home};

const DAY: &str = "palace/notes/management/daily/2026/07";

fn with_rc(tag: &str, sign: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.kinds();
    home.write(".plc/.plcrc", &format!("vault = ~/palace\n{sign}"));
    home
}

/// All there is under the vault, dirs too.
fn held(home: &Home) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    let mut dirs = vec![home.path("palace")];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path.clone());
            }
            found.insert(path);
        }
    }
    found
}

#[test]
fn no_note_is_made_without_a_signature() {
    let home = with_rc("sign-none", "");
    let before = held(&home);
    for args in [
        &["daily"][..],
        &["daily", "-x", "call"],
        &["daily", "-n", "-x", "call"],
        &["weekly"],
        &["shot", "-i", "x"],
        &["shot", "-n"],
        &["shot", "-H", "-i", "x"],
        &["shot", "-p", "@notes/inbox"],
        &["note", "idea"],
        &["murmur", "rain"],
        &["todo", "-n"],
        &["isg", "-n"],
        &["top"],
    ] {
        let err = fail(&mut home.plc(args));
        let want = ": no signature: add `sign = NAME` to ~/.plc/.plcrc";
        assert!(err.ends_with(want), "{args:?}: {err}");
        assert_eq!(held(&home), before, "{args:?}");
    }
    let doctor = ok(&mut home.plc(&["doctor"]));
    let want = "  ! ~/.plc/.plcrc: no `sign = NAME`: \
                plc makes no note without one";
    assert!(doctor.contains(want), "{doctor}");
}

#[test]
fn a_note_there_needs_none() {
    let home = with_rc("sign-there", "");
    let head = "bob 2026-07-19 09:00:00 +0200\n\n@daily\n";
    let day = home.write(&format!("{DAY}/2026-07-19.md"), head);
    let idea = home.write("palace/notes/triage/idea.md", "x\n");
    let run = |args: &[&str]| ok(&mut home.plc(args));
    assert_eq!(run(&["daily", "19", "7", "26"]), display(&day));
    assert_eq!(run(&["note", "idea"]), display(&idea));
    run(&["daily", "19", "7", "26", "-x", "call"]);
    let text = fs::read_to_string(&day).unwrap();
    assert!(text.starts_with(head) && text.contains("\ncall 20"), "{text}");
    for args in [
        &["recent"][..],
        &["stat", "-"],
        &["daily", "-l"],
        &["daily", "--last"],
        &["daily", "--check"],
        &["daily", "--fold"],
        &["note", "-l"],
        &["config"],
        &["init"],
        &["plugin"],
    ] {
        run(args);
    }
}

#[test]
fn a_fold_needs_one_before_it_writes() {
    let home = with_rc("sign-fold", "");
    home.write(&format!("{DAY}/2026-07-19T14.03.md"), "text\n");
    let before = held(&home);
    let err = fail(&mut home.plc(&["daily", "--fold"]));
    assert!(err.contains("no signature"), "{err}");
    assert_eq!(held(&home), before);
}

#[test]
fn stamps_are_signed_as_the_rc_says() {
    let home = with_rc("sign-bob", "sign = bob\n");
    let first = |args: &[&str]| {
        let path = ok(&mut home.plc(args));
        let text = fs::read_to_string(path).unwrap();
        text.split(' ').next().unwrap().to_string()
    };
    assert_eq!(first(&["note", "idea"]), "bob");
    assert_eq!(first(&["note", "plan", "-x", "a b"]), "bob+a+b");
    assert_eq!(first(&["top"]), "bob");
    assert_eq!(first(&["todo", "-n"]), "bob");
    assert_eq!(first(&["isg", "-n"]), "isg0");
    assert_eq!(first(&["shot", "-n", "-x", "r"]), "bob+r");

    let mut day = "bob 2026-07-19 08:00:00 +0200\n\n@daily\n".to_string();
    for sign in ["bob", "bob+r", "call", "isg"] {
        day += &format!("\n{sign} 2026-07-19 09:00:00 +0200\n\nx\n");
    }
    home.write(&format!("{DAY}/2026-07-19.md"), &day);
    let recent = ok(&mut home.plc(&["recent", "-n", "99", "-k", "ds"]));
    for name in ["  x", "+r  x", "+call  x", "+isg  x"] {
        let row = recent.lines().filter(|l| l.contains("2026-07-19T"));
        let named = |l: &str| {
            let (_, rest) = l.split_once("2026-07-19T").unwrap();
            let rest: Vec<_> = rest[5..].split_whitespace().collect();
            rest == name.split_whitespace().collect::<Vec<_>>()
        };
        assert_eq!(row.filter(|l| named(l)).count(), 1, "{name}: {recent}");
    }

    let shot = "bob+r 2026-07-20 14:03:09 +0200\n\n@shots\n\ntext\n";
    home.write(&format!("{DAY}/2026-07-20T14.03+r.md"), shot);
    home.write(&format!("{DAY}/2026-07-20T15.00.md"), "no stamp\n");
    let day = ok(&mut home.plc(&["daily", "--fold", "20", "7", "26"]));
    let day = fs::read_to_string(day).unwrap();
    assert!(day.contains("\nbob+r 2026-07-20 14:03:09 +0200\n\ntext"));
    assert!(day.contains("\nbob 2026-07-20 15:00:00 "), "{day}");
}

#[test]
fn a_signature_that_is_no_word_is_refused() {
    let home = with_rc("sign-bad", "sign = Bob B\n");
    let why = "~/.plc/.plcrc: sign: `Bob B` is not one word of letters, \
               digits, -, _ or .";
    let err = fail(&mut home.plc(&["note", "idea"]));
    assert_eq!(err, format!("note: {why}"));
    assert!(ok(&mut home.plc(&["doctor"])).contains(&format!("! {why}")));
}
