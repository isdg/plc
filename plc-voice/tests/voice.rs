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
    let page = include_str!("../src/help/voice.txt");
    for args in [&["-h"][..], &["--help"], &["rec", "-h"], &["file", "-h"]] {
        let help = ok(home.voice(args).output().unwrap());
        assert_eq!(help, page.trim_end(), "{args:?}");
    }
}

#[test]
fn a_recording_is_refused_before_it_starts() {
    let home = Home::new("before");
    let run = |args: &[&str]| fail(home.voice(args).output().unwrap());
    let memo = home.write("memo.m4a", "sound");
    let memo = memo.to_str().unwrap();
    let mac = cfg!(target_os = "macos");
    let rec = mac.then_some(&["rec"][..]);
    for cmd in rec.into_iter().chain([&["file", memo][..]]) {
        let with = |more: &[&str]| run(&[cmd, more].concat());
        let err = with(&["-x", "ledger"]);
        assert!(err.contains("+ledger postfix makes a file"), "{err}");
        home.write(".plc/.plcrc", "vault = ~/palace\n");
        let err = with(&[]);
        assert!(err.starts_with("voice: no speech model is set"), "{err}");
        assert!(err.contains("\n    curl -L --fail "), "{err}");
        let rc = "vault = ~/palace\nvoice.model = ~/none.gguf\n";
        home.write(".plc/.plcrc", rc);
        let err = with(&[]);
        assert!(err.starts_with("voice: voice.model: no ~/none"), "{err}");
    }
    let rc = "vault = ~/palace\nvoice.model = ~/model.gguf\n";
    home.write(".plc/.plcrc", rc);
    home.write("model.gguf", "no model\n");
    let want = match mac {
        true => "voice: rec needs a terminal: Enter stops it",
        false => "voice: rec is for macOS only; plc voice file is not",
    };
    assert_eq!(run(&["rec"]), want);
    assert_eq!(run(&["file", "none"]), "voice: none: no such file");
}

/// With `PLC_VOICE_MODEL` and `PLC_VOICE_CLIP`, a model and some speech.
#[test]
fn a_real_model_hears_a_clip_but_not_silence() {
    let var = |name: &str| std::env::var(name).ok();
    let (Some(model), Some(clip)) =
        (var("PLC_VOICE_MODEL"), var("PLC_VOICE_CLIP"))
    else {
        return;
    };
    let home = Home::new("real");
    let rc = format!("vault = ~/palace\nvoice.model = {model}\n");
    home.write(".plc/.plcrc", &rc);
    let before = fs::read(&clip).unwrap();
    let note = ok(home.voice(&["file", &clip]).output().unwrap());
    let said = shape(&note);
    assert_eq!(said[4], "voice <now>");
    assert!(!said[6].trim().is_empty(), "{said:?}");
    assert_eq!(fs::read(&clip).unwrap(), before);

    // One second of 16-bit silence at 16 kHz.
    let mut wav = b"RIFF\x24\x7d\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    wav.extend(b"\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\0\x7d\0\0");
    wav.extend([0; 32_000]);
    let silent = home.0.join("silent.wav");
    fs::write(&silent, wav).unwrap();
    let silent = silent.to_str().unwrap();
    let err = fail(home.voice(&["file", silent]).output().unwrap());
    assert_eq!(err, "voice: no text");
    let left = fs::read_dir(home.0.join(".plc/palace/voice")).unwrap();
    assert_eq!(left.count(), 0);
}
