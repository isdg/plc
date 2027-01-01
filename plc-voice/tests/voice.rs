//! End to end: the text piped to `plc voice` is a block in a
//! dated or named note, or a file of its own.

mod common;

use std::fs;
use std::process::Stdio;
use std::time::UNIX_EPOCH;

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
        "isg <now>", "", "@daily", "",
        "voice <now>", "", "позвонить Анне", "",
        "voice+call <now>", "", "two", "lines", "",
        "voice+code+review <now>", "", "@pr", "three",
    ];
    assert_eq!(shape(&day), want);

    let week = say(&["-w"], "plan");
    assert!(week.contains("/management/weekly/"), "{week}");
    let want = ["isg <now>", "", "@weekly", "", "voice <now>", "", "plan"];
    assert_eq!(shape(&week), want);
}

#[test]
fn a_name_takes_the_text_into_that_note() {
    let home = Home::new("named");
    let say = |args: &[&str], text: &str| {
        ok(pipe(home.voice(args), text.as_bytes()))
    };
    let made = say(&["lease"], "one");
    assert!(made.ends_with("/palace/notes/triage/lease.md"), "{made}");
    assert_eq!(say(&["-x", "call", "-t", "home", "lease"], "two"), made);
    let want = [
        "isg <now>", "", "@triage", "", "lease", "",
        "voice <now>", "", "one", "",
        "voice+call <now>", "", "@home", "two",
    ];
    assert_eq!(shape(&made), want);

    let kept = home.write("palace/notes/Plan.md", "kept\n");
    assert_eq!(say(&["plan"], "three"), kept.display().to_string());
    assert_eq!(
        shape(kept.to_str().unwrap()),
        ["kept", "", "voice <now>", "", "three"],
    );
}

#[test]
fn a_new_note_is_a_file_beside_the_dated_one() {
    let home = Home::new("new");
    let say = |args: &[&str]| ok(pipe(home.voice(args), b"one"));
    for (args, dir, name, sign) in [
        (&["-n"][..], "/daily/", "+voice.md", "isg+voice <now>"),
        (&["-n", "-w"], "/weekly/", "+voice.md", "isg+voice <now>"),
        (&["-nx", "a b"], "/daily/", "+voice+a+b.md", "isg+voice+a+b <now>"),
    ] {
        let note = say(args);
        assert!(note.contains(dir) && note.ends_with(name), "{note}");
        assert_eq!(shape(&note), [sign, "", "one"]);
    }
    let note = say(&["-nx", "tagged", "-t", "pr"]);
    assert_eq!(shape(&note)[2..], ["@pr", "one"]);
    let last = home.0.join(".plc/palace/last-shot");
    let last = fs::read_to_string(last).unwrap();
    assert!(note.ends_with(last.lines().next().unwrap()), "{last}");
}

#[test]
fn a_name_is_no_recording_and_picks_the_note_alone() {
    let home = Home::new("name");
    for file in ["memo.m4a", "memo", "lease", " a.m4a", "b.m4a "] {
        home.write(file, "sound");
    }
    let here = |name: &str| {
        let mut cmd = home.voice(&[name]);
        cmd.current_dir(&home.0);
        pipe(cmd, b"x")
    };
    for name in ["memo.m4a", " memo.m4a", "./memo"] {
        let err = fail(here(name));
        let name = name.trim();
        let want = format!("voice: {name} is a file: plc voice -f '{name}'");
        assert_eq!(err, want);
    }
    for name in [" a.m4a", "b.m4a "] {
        let want = format!("voice: {name} is a file: plc voice -f '{name}'");
        assert_eq!(fail(here(name)), want);
    }
    for flag in ["-w", "-n"] {
        let out = pipe(home.voice(&["lease", flag]), b"x");
        assert_eq!(out.status.code(), Some(2));
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(err.contains("cannot be used with"), "{err}");
    }
    for name in ["", "a/b"] {
        fail(pipe(home.voice(&[name]), b"x"));
    }
    let notes = fs::read_dir(home.0.join("palace/notes")).unwrap();
    assert_eq!(notes.count(), 0);
    assert!(ok(here("lease")).ends_with("/triage/lease.md"));
}

#[test]
fn what_is_no_text_writes_nothing() {
    let home = Home::new("refused");
    let cases: [(&[&str], &[u8], &str); 5] = [
        (&[], b"", "voice: no text"),
        (&[], b" \n\t\n", "voice: no text"),
        (&[], b"\xff\xfe", "voice: stdin is not UTF-8 text"),
        (&["-x", " "], b"x", "voice: --postfix must not be blank"),
        (&["-x", "a/b"], b"x", "voice: --postfix must not contain a path"),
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
fn a_note_that_is_off_is_refused_before_a_word_is_said() {
    let home = Home::new("off");
    home.write(".plc/.plugins/daily.off", "");
    let memo = home.write("memo.m4a", "sound");
    let memo = memo.to_str().unwrap();
    let off = "voice: daily is off: use -w, or run plc plugin enable daily";
    for args in [&[][..], &["-n"]] {
        assert_eq!(fail(pipe(home.voice(args), b"x")), off, "{args:?}");
    }
    assert_eq!(fail(home.voice(&["-f", memo]).output().unwrap()), off);
    ok(pipe(home.voice(&["-w"]), b"x"));
    ok(pipe(home.voice(&["idea"]), b"x"));
}

#[test]
fn what_cannot_be_kept_is_refused_before_it_is_read() {
    let home = Home::new("unread");
    let refused = |args: &[&str], want: &str| {
        let mut cmd = home.voice(args);
        cmd.stdin(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        // Whoever speaks is not done: waiting for that would hang here.
        let speaking = child.stdin.take().unwrap();
        let out = child.wait_with_output().unwrap();
        drop(speaking);
        let err = fail(out);
        assert!(err.starts_with(want), "{err}");
    };
    let mark = home.write(".plc/.plugins/daily.off", "");
    refused(&[], "voice: daily is off");
    fs::remove_file(mark).unwrap();
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    refused(&[], "voice: no signature: add `sign = NAME` to ~/.plc/.plcrc");
    let rc = "vault = ~/palace\nsign = isg\nweek_start = xx\n";
    home.write(".plc/.plcrc", rc);
    refused(&["-w"], "voice: week_start: `xx` is not a weekday");
}

#[test]
fn help_needs_no_vault() {
    let home = Home::new("help");
    home.write(".plc/.plcrc", "");
    let page = include_str!("../src/help/voice.txt");
    for args in [&["-h"][..], &["--help"], &["idea", "-h"]] {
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
    let err = run(&["-f", memo, "-x", "a/b"]);
    assert!(err.contains("must not contain a path separator"), "{err}");
    let err = run(&["-f", memo]);
    assert!(err.starts_with("voice: no speech model is set"), "{err}");
    assert!(err.contains("\n    curl -L --fail "), "{err}");
    let rc = "vault = ~/palace\nsign = isg\nvoice.model = ~/none.gguf\n";
    home.write(".plc/.plcrc", rc);
    let err = run(&["-f", memo]);
    assert!(err.starts_with("voice: voice.model: no ~/none"), "{err}");
    let rc = "vault = ~/palace\nsign = isg\nvoice.model = ~/model.gguf\n";
    home.write(".plc/.plcrc", rc);
    home.write("model.gguf", "no model\n");
    assert_eq!(run(&["-f", "none"]), "voice: none: no such file");
}

/// Where stdin is a terminal it would record: with no model, it says so.
#[cfg(target_os = "macos")]
#[test]
fn at_a_terminal_it_records() {
    let home = Home::new("terminal");
    for args in [&[][..], &["lease"], &["-n"], &["-w"]] {
        let voice = home.voice(args);
        let mut script = std::process::Command::new("script");
        script.args(["-q", "/dev/null"]).arg(voice.get_program());
        script.args(args).env("HOME", &home.0);
        for (var, _) in voice.get_envs().filter(|(_, v)| v.is_none()) {
            script.env_remove(var);
        }
        let out = pipe(script, b"");
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(said.contains("no speech model is set"), "{args:?}: {said}");
    }
}

#[test]
fn an_inbox_is_refused_before_anything_moves() {
    let home = Home::new("inbox");
    let run = |args: &[&str]| home.voice(args).output().unwrap();
    let rc = |more: &str| {
        home.write(".plc/.plcrc", &format!("vault = ~/palace\nsign = isg\n{more}"));
    };
    let err = fail(run(&["-i"]));
    assert!(err.starts_with("voice: no inbox is set"), "{err}");
    rc("voice.inbox = ~/in\n");
    assert_eq!(fail(run(&["-i"])), "voice: voice.inbox: no folder ~/in");
    let memo = home.write("in/memo.m4a", "sound");
    let err = fail(run(&["-i"]));
    assert!(err.starts_with("voice: no speech model is set"), "{err}");
    let out = run(&["-i", "-f", "memo.m4a"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(memo.exists() && !home.0.join("in/done").exists());

    fs::remove_file(memo).unwrap();
    rc("voice.inbox = ~/in\nvoice.model = ~/model.gguf\n");
    home.write("model.gguf", "no model\n");
    let out = run(&["-i"]);
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(said, "voice: nothing new in ~/in\n");
    assert_eq!(ok(out), "");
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
    let rc = format!("vault = ~/palace\nsign = isg\nvoice.model = {model}\n");
    home.write(".plc/.plcrc", &rc);
    let before = fs::read(&clip).unwrap();
    let note = ok(home.voice(&["-f", &clip]).output().unwrap());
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
    let err = fail(home.voice(&["-f", silent]).output().unwrap());
    assert_eq!(err, "voice: no text");

    let rc = format!("{rc}voice.inbox = ~/in\n");
    home.write(".plc/.plcrc", &rc);
    let memo = home.0.join("in/2020-02-03 04.05.06.m4a");
    fs::create_dir(memo.parent().unwrap()).unwrap();
    fs::copy(&clip, &memo).unwrap();
    fs::File::open(&memo).unwrap().set_modified(UNIX_EPOCH).unwrap();
    fs::copy(silent, home.0.join("in/silent.wav")).unwrap();
    let ogg = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-i", &clip, "-metadata:s:a"])
        .args(["creation_time=2020-02-03T12:00:00Z", "-c:a", "libopus"])
        .arg(home.0.join("in/memo.ogg"))
        .status();
    assert!(ogg.unwrap().success());
    let out = home.voice(&["-i"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let note = String::from_utf8_lossy(&out.stdout).trim_end().to_string();
    assert!(note.ends_with("/2020/02/2020-02-03.md"), "{note}");
    let text = fs::read_to_string(&note).unwrap();
    assert!(text.contains("\nvoice 2020-02-03 04:05:06 "), "{text}");
    assert!(text.lines().next().unwrap().ends_with(" *"), "{text}");
    assert_eq!(text.matches("\nvoice 2020-02-03 ").count(), 2, "{text}");
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    let want = "voice: silent.wav: no text\n\
                voice: 1 of 3 recordings stay in ~/in\n";
    assert_eq!(err, want);
    assert!(home.0.join("in/done/2020-02-03 04.05.06.m4a").exists());

    let left = fs::read_dir(home.0.join(".plc/palace/voice")).unwrap();
    assert_eq!(left.count(), 0);
}
