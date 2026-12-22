//! End to end: the text piped to `plc voice` is a block in a dated note.

mod common;

use std::fs;

use plc_plugin::{API, API_ENV};

use common::{fail, ok, pipe, shape, Home};

#[test]
fn piped_texts_are_blocks_signed_voice() {
    let home = Home::new("blocks");
    let say = |args: &[&str], text: &str| {
        ok(pipe(home.voice(args), text.as_bytes()))
    };
    let day = say(&[], "позвонить Анне\n");
    assert!(day.contains("/management/daily/"), "{day}");
    assert_eq!(say(&["-x", "call"], "\n  two\nlines \n\n"), day);
    assert_eq!(say(&["-x", " code  review", "-t", "pr"], "three"), day);
    let want = [
        "isg <now>", "", "[[daily]]", "",
        "voice <now>", "", "позвонить Анне", "",
        "voice+call <now>", "", "two", "lines", "",
        "voice+code+review <now>", "", "[[pr]]", "three",
    ];
    assert_eq!(shape(&day), want);

    let week = say(&["-w"], "plan");
    assert!(week.contains("/management/weekly/"), "{week}");
    let want = ["isg <now>", "", "[[weekly]]", "", "voice <now>", "", "plan"];
    assert_eq!(shape(&week), want);
}

#[test]
fn what_is_no_text_writes_nothing() {
    let home = Home::new("refused");
    let cases: [(&[&str], &[u8], &str); 6] = [
        (&[], b"", "voice: no text"),
        (&[], b" \n\t\n", "voice: no text"),
        (&[], b"\xff\xfe", "voice: stdin is not UTF-8 text"),
        (&["-x", " "], b"x", "voice: --postfix must not be blank"),
        (&["-x", "a/b"], b"x", "voice: --postfix must not contain a path"),
        (&["-x", "ledger"], b"x", "voice: a +ledger postfix makes a file"),
    ];
    for (args, text, want) in cases {
        let err = fail(pipe(home.voice(args), text));
        assert!(err.starts_with(want), "{err}");
    }
    let mut old = home.voice(&[]);
    old.env(API_ENV, (API + 1).to_string());
    let err = fail(pipe(old, b"x"));
    assert!(err.ends_with("rebuild it"), "{err}");
    let notes = fs::read_dir(home.0.join("palace/notes")).unwrap();
    assert_eq!(notes.count(), 0);
}

#[test]
fn help_needs_no_vault() {
    let home = Home::new("help");
    home.write(".plc/.plcrc", "");
    let help = ok(home.voice(&["--help"]).output().unwrap());
    assert!(help.contains("Usage: plc voice"), "{help}");
}
