//! What `plc bar` saves of what is typed in it, in a terminal.
#![cfg(unix)]

use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use rustix::io::{fcntl_setfd, FdFlags};
use rustix::pty::{grantpt, openpt, ptsname, unlockpt, OpenptFlags};
use rustix::termios::{tcsetwinsize, Winsize};

const WAIT: Duration = Duration::from_secs(20);

struct Home(PathBuf);

impl Home {
    fn new(tag: &str) -> Home {
        let name = format!("plc-bar-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(dir.join("palace/notes")).unwrap();
        fs::create_dir_all(dir.join(".plc")).unwrap();
        let rc = "vault = ~/palace\nsign = isg\nnotes = notes/triage\n";
        fs::write(dir.join(".plc/.plcrc"), rc).unwrap();
        fs::create_dir_all(dir.join(".plc/.plugins")).unwrap();
        let murmur = "names = given\ndir = notes/murmur\ncode = mm\n";
        fs::write(dir.join(".plc/.plugins/murmur.kind"), murmur).unwrap();
        Home(dir)
    }

    fn bar(&self, args: &[&str], tty: OwnedFd) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_plc-bar"));
        cmd.args(args).env("HOME", &self.0).env("TERM", "xterm-256color");
        for var in ["PALACE_DIR", "PLC_HOME", plc_plugin::API_ENV] {
            cmd.env_remove(var);
        }
        cmd.stdin(tty.try_clone().unwrap()).stderr(tty);
        cmd.stdout(Stdio::piped());
        cmd
    }

    /// Run the bar, typing each step's keys once its text is on screen, and
    /// return the text of the note it prints.
    fn typed(&self, args: &[&str], steps: &[(&str, &str)]) -> String {
        let (mut keys, tty) = terminal();
        let mut cmd = self.bar(args, tty);
        let child = cmd.spawn().unwrap();
        drop(cmd);

        let screen = read(keys.try_clone().unwrap());
        let mut shown = String::new();
        for (text, typed) in steps {
            while !shown.contains(text) && !plain(&shown).contains(text) {
                let more = screen.recv_timeout(WAIT);
                shown += &more.unwrap_or_else(|_| panic!("{text}: {shown:?}"));
            }
            if typed.is_empty() {
                continue;
            }
            shown.clear();
            keys.write_all(typed.as_bytes()).unwrap();
        }
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        let path = String::from_utf8(out.stdout).unwrap();
        fs::read_to_string(path.trim()).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `shown` less its styles and moves.
fn plain(shown: &str) -> String {
    let mut pieces = shown.split("\x1b[");
    let mut plain = pieces.next().unwrap_or_default().to_string();
    for piece in pieces {
        let end = piece.find(|c: char| c.is_ascii_alphabetic());
        plain += end.map_or("", |end| &piece[end + 1..]);
    }
    plain
}

/// Both ends of a terminal: the one the keys go in, and the bar's.
fn terminal() -> (File, OwnedFd) {
    let ours = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    // Held by the bar too, it would never close.
    fcntl_setfd(&ours, FdFlags::CLOEXEC).unwrap();
    grantpt(&ours).unwrap();
    unlockpt(&ours).unwrap();
    let path = ptsname(&ours, Vec::new()).unwrap();
    let bars = File::options()
        .read(true)
        .write(true)
        .open(path.to_str().unwrap())
        .unwrap();
    let size =
        Winsize { ws_row: 30, ws_col: 90, ws_xpixel: 0, ws_ypixel: 0 };
    tcsetwinsize(&bars, size).unwrap();
    (File::from(ours), OwnedFd::from(bars))
}

/// What the bar draws, its questions answered as a terminal answers them.
fn read(mut tty: File) -> Receiver<String> {
    let (send, screen) = channel();
    thread::spawn(move || {
        let mut buf = [0; 4096];
        while let Ok(n @ 1..) = tty.read(&mut buf) {
            let text = String::from_utf8_lossy(&buf[..n]).into_owned();
            for (asked, answer) in
                [("\x1b[6n", "\x1b[1;1R"), ("\x1b[c", "\x1b[?62c")]
            {
                if text.contains(asked) {
                    let _ = tty.write_all(answer.as_bytes());
                }
            }
            if send.send(text).is_err() {
                break;
            }
        }
    });
    screen
}

#[test]
fn a_closed_terminal_ends_the_bar() {
    let home = Home::new("typed-closed");
    let (mut keys, tty) = terminal();
    let mut cmd = home.bar(&[], tty);
    let mut child = cmd.spawn().unwrap();
    drop(cmd);
    let mut shown: Vec<u8> = Vec::new();
    while !shown.windows(5).any(|w| w == b"daily") {
        let mut buf = [0; 4096];
        let n = keys.read(&mut buf).unwrap();
        shown.extend(&buf[..n]);
        if buf[..n].windows(3).any(|w| w == b"\x1b[c") {
            keys.write_all(b"\x1b[?62c").unwrap();
        }
    }
    drop(keys);
    let from = Instant::now();
    let ended = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if from.elapsed() > WAIT {
            child.kill().unwrap();
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(ended.and_then(|status| status.code()), Some(1));
}

#[test]
fn keys_typed_at_once_do_not_wait_for_each_other() {
    let home = Home::new("typed-burst");
    let from = Instant::now();
    let burst = format!("{}\r", "ab ".repeat(40));
    let note = home.typed(&[], &[("daily", &burst)]);
    assert!(note.contains("ab ab ab"), "{note}");
    // 120 keys, a quarter of a second each, would take 30. With no terminal
    // of its own, as here, the bar runs tput at each: 4 or more.
    assert!(from.elapsed() < Duration::from_secs(25));
}

#[test]
fn a_note_is_named_then_takes_the_shot() {
    let home = Home::new("typed-note");
    let note = home.typed(
        &["-n", "-x", "call", "-t", "pr"],
        &[
            ("note name", "a/b\r"),
            ("path separator", "\x15idea\r"),
            ("idea   call   @pr   new", "ring Anna\r"),
        ],
    );
    let end = note.split("call 20").nth(1).unwrap();
    assert!(end.contains("@pr") && end.ends_with("ring Anna\n"), "{note}");
    assert!(home.0.join("palace/notes/triage/idea.md").is_file());

    let there = ("notes/triage/idea.md   10 lines   changed just now", "");
    let after = &["-n", "-x", "call", "idea"];
    let again = home.typed(after, &[there, ("enter append", "twice\r")]);
    assert!(again.starts_with(&note) && again.ends_with("twice\n"), "{again}");
}

#[test]
fn a_note_that_cannot_be_opened_is_named_again() {
    let home = Home::new("typed-odd");
    fs::write(home.0.join("palace/notes/odd.md"), "a\x07b\n").unwrap();
    fs::write(home.0.join("palace/notes/idea.md"), "one\n").unwrap();
    for args in [&["-e"][..], &["-k", "murmur"]] {
        let steps = &[
            ("name", "odd\r"),
            ("  \u{1b}[38;5;11mholds control characters, open it in an editor", "\x15idea\r"),
            ("editing", "\r"),
        ];
        assert_eq!(home.typed(args, steps), "one\n");
    }
}

#[test]
fn an_empty_note_is_new() {
    let home = Home::new("typed-empty");
    let note = home.0.join("palace/notes/idea.md");
    fs::write(&note, "").unwrap();
    let args = &["-n", "idea"];
    let new = home.typed(args, &[("enter create", "one\r")]);
    assert!(new.starts_with("isg 20") && new.ends_with("one\n"), "{new}");
    fs::write(&note, "").unwrap();
    let steps = &[("editing", "two\r")];
    assert_eq!(home.typed(&["-e", "idea"], steps), "two\n");
}

#[test]
fn a_note_is_named_then_edited() {
    let home = Home::new("typed-edit");
    let note = home.0.join("palace/notes/work/idea.md");
    fs::create_dir_all(note.parent().unwrap()).unwrap();
    fs::write(&note, "It rai\n").unwrap();
    let there = ("notes/work/idea.md   1 line   changed just now", "");
    let edited = home.typed(
        &["-e"],
        &[
            ("note name", "ide\r"),
            ("no note named ide", "a"),
            there,
            ("exists", "\r"),
            ("editing", "ns.\r"),
        ],
    );
    assert_eq!(edited, "It rains.\n");
    let steps = &[there, ("editing", " Hard.\r")];
    assert_eq!(home.typed(&["-e", "idea"], steps), "It rains. Hard.\n");
}

#[test]
fn a_murmur_is_named_then_written_then_changed() {
    let home = Home::new("typed-murmur");
    let name = ("murmur name", "rain\r");
    let new = home.typed(&["-k", "murmur"], &[name, ("enter create", "It rai\r")]);
    assert!(new.ends_with("It rai\n"), "{new}");
    let changed = home.typed(&["-k", "murmur"], &[name, ("editing", "ns.\r")]);
    assert_eq!(changed, new.replace("It rai\n", "It rains.\n"));
    let spaced = home.typed(&["-k", "murmur", "two words"], &[("two words", "x\r")]);
    assert!(spaced.contains("\n\ntwo words\n"), "{spaced}");
    let dir = home.0.join("palace/notes/murmur");
    assert!(dir.join("two_words.md").is_file());
    // It is no shot, so `plc shot --last` is not it.
    let last = home.0.join(".plc/palace/last-shot");
    assert!(!last.exists());
    home.typed(&[], &[(DAILY, "hi\r")]);
    assert!(last.exists());
}

const ALT_X: &str = "\x1bx";
const ALT_T: &str = "\x1bt";
const ALT_N: &str = "\x1bn";
const ALT_W: &str = "\x1bw";
/// The status with no flag on, up to where the keys are.
const DAILY: &str = "  daily          ";
const WEEKLY: &str = "  weekly          ";

#[test]
fn flags_are_turned_on_under_the_text() {
    let home = Home::new("typed-on");
    let note = home.typed(
        &[],
        &[
            (DAILY, "ring"),
            ("> ring", ALT_X),
            ("postfix: ", "call"),
            ("postfix: call", "\r"),
            ("daily   call     ", ALT_T),
            ("tag: ", "pr\r"),
            ("daily   call   @pr    enter save", " Anna\r"),
        ],
    );
    let end = note.split("call 20").nth(1).unwrap();
    assert!(end.contains("@pr") && end.ends_with("ring Anna\n"), "{note}");
}

#[test]
fn a_flag_turned_off_asks_with_what_it_had() {
    let home = Home::new("typed-off");
    let note = home.typed(
        &["-x", "call"],
        &[
            ("daily   call     ", ALT_X),
            (DAILY, ALT_X),
            ("postfix: call   ", "s\r"),
            ("daily   calls     ", ALT_X),
            (DAILY, ALT_X),
            // Left blank, it is off and has nothing to begin with.
            ("postfix: calls", "\x15\r"),
            (DAILY, ALT_X),
            ("postfix:                ", "mail\r"),
            ("daily   mail     ", "one\r"),
        ],
    );
    assert!(note.contains("mail 20") && !note.contains("call"), "{note}");
}

#[test]
fn leaving_a_prompt_changes_nothing() {
    let home = Home::new("typed-back");
    let note = home.typed(
        &[],
        &[
            (DAILY, "one"),
            ("> one", ALT_T),
            ("tag: ", "pr"),
            ("tag: pr", "\x1b[27u"),
            (DAILY, ALT_T),
            // What was typed then is not what the flag had.
            ("tag:                ", "\x03"),
            (DAILY, " two\r"),
        ],
    );
    assert!(note.ends_with("one two\n") && !note.contains("@pr"), "{note}");
}

#[test]
fn what_a_flag_cannot_take_is_asked_again() {
    let home = Home::new("typed-refused");
    let note = home.typed(
        &[],
        &[
            (DAILY, ALT_X),
            ("postfix: ", "a/b\r"),
            ("a/b   --postfix must not contain a path", "\x15a\nb\r"),
            ("a b   a postfix is one line", "\x03mail\r"),
            ("daily   mail     ", ALT_T),
            ("tag: ", "a]\r"),
            ("a]   --tag must not contain brackets", "\x15pr\r"),
            ("daily   mail   @pr    enter save", ALT_N),
            ("note: ", "a/b\r"),
            ("a/b   name must not contain a path", "\x15idea"),
            ("note: idea   new", "\r"),
            ("idea   mail   @pr   new", "one\r"),
        ],
    );
    assert!(note.contains("mail 20") && note.ends_with("one\n"), "{note}");
}

#[test]
fn a_shot_goes_where_the_last_key_says() {
    let home = Home::new("typed-where");
    fs::write(home.0.join("palace/notes/idea.md"), "held\n").unwrap();
    let to_idea = [
        (DAILY, "one"),
        ("> one", ALT_N),
        ("note: ", "idea"),
        ("note: idea   exists", ""),
        ("notes/idea.md   1 line", "\r"),
        ("idea   append", ALT_W),
        (WEEKLY, ALT_N),
        ("note: idea   exists", "\r"),
        ("idea   append", ALT_N),
        // Off, it is back to the week it came from.
        (WEEKLY, ALT_W),
        (DAILY, ALT_W),
        (WEEKLY, ALT_N),
        ("note: idea", "\r"),
        ("idea   append", "\r"),
    ];
    let note = home.typed(&[], &to_idea);
    assert!(note.starts_with("held\n") && note.ends_with("one\n"), "{note}");

    let steps = &[("idea   append", ALT_N), (DAILY, "two\r")];
    let daily = home.typed(&["-n", "idea"], steps);
    assert!(!daily.contains("held") && daily.ends_with("two\n"), "{daily}");
}

#[test]
fn a_note_of_any_kind_is_written_then_changed() {
    let home = Home::new("typed-kind");
    let plugins = home.0.join(".plc/.plugins");
    fs::create_dir_all(&plugins).unwrap();
    let kind = "names = given\ndir = notes/cooking\ncode = re\n";
    fs::write(plugins.join("recipe.kind"), kind).unwrap();
    let name = ("recipe name", "soup\r");
    let args = &["-k", "recipe"];
    let new = home.typed(args, &[name, ("recipe   soup   new", "lee\r")]);
    assert!(new.contains("\n\n@recipe\n") && new.ends_with("\nlee\n"));
    let args = &["-k", "recipe", "soup"];
    let changed = home.typed(args, &[("soup   editing", "k\r")]);
    assert_eq!(changed, new.replace("\nlee\n", "\nleek\n"));
    assert!(home.0.join("palace/notes/cooking/soup.md").is_file());
    let same = home.typed(&["-k", "murmur", "rain"], &[("new", "x\r")]);
    assert!(same.contains("\n\n@murmur\n"), "{same}");
}

#[test]
fn a_new_murmur_takes_no_flag() {
    let home = Home::new("typed-murmur-flags");
    let all = [ALT_X, ALT_T, ALT_N, ALT_W].concat() + "it rains";
    let steps = &[("enter create", &*all), ("> it rains", "\r")];
    let note = home.typed(&["-k", "murmur", "rain"], steps);
    assert!(note.ends_with("it rains\n"), "{note}");
    assert!(home.0.join("palace").join("notes").is_dir());
}

#[test]
fn flags_turn_on_from_a_russian_layout() {
    let home = Home::new("typed-russian");
    let note = home.typed(
        &[],
        &[
            // As tmux sends Alt and a letter, and as kitty's protocol does.
            (DAILY, "\x1bч"),
            ("postfix: ", "звонок\r"),
            ("daily   звонок     ", "\x1b[1077;3u"),
            ("tag: ", "pr\r"),
            ("daily   звонок   @pr  enter save", "раз\r"),
        ],
    );
    assert!(note.contains("звонок 20") && note.contains("@pr"), "{note}");
}

#[test]
fn a_prompt_has_the_keys_of_a_text() {
    let home = Home::new("typed-keys");
    let note = home.typed(
        &[],
        &[
            (DAILY, "all calls"),
            ("> all calls", ALT_X),
            // Alt-r goes nowhere, and a search looks at what is asked.
            ("postfix: ", "cal\x1br\x12"),
            ("cal   search up: ", "ca"),
            ("cal   search up: ca", "\r"),
            ("postfix: cal   ", "\x05l\r"),
            ("daily   call     ", "\r"),
        ],
    );
    assert!(note.contains("call 20"), "{note}");
    assert!(note.ends_with("all calls\n"), "{note}");
}

#[test]
fn a_note_of_a_plugins_own_is_not_wrapped() {
    let home = Home::new("typed-own");
    let kept = home.0.join(".plc/.plugins");
    fs::create_dir_all(&kept).unwrap();
    let kind = "names = own\ndir = notes/money\ncode = mo\n";
    fs::write(kept.join("money.kind"), kind).unwrap();
    let long = format!("a{}", " word".repeat(20));
    for (dir, lines) in [("money", 1), ("other", 2)] {
        let dir = home.0.join("palace/notes").join(dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.md");
        fs::write(&path, "x\n").unwrap();
        let typed = format!("\x15{long}\r");
        let steps = [("a   editing", typed.as_str())];
        let note = home.typed(&["-e", path.to_str().unwrap()], &steps);
        assert_eq!(note.lines().count(), lines, "{note}");
    }
}

#[test]
fn a_shot_is_not_lost_to_a_note_that_is_off() {
    let home = Home::new("typed-disabled");
    let plugins = home.0.join(".plc/.plugins");
    fs::create_dir_all(&plugins).unwrap();
    fs::write(plugins.join("weekly.off"), "").unwrap();
    let off = "weekly is off: run plc plugin enable weekly";
    let steps = [
        (DAILY, "one\t"),
        ("weekly", ALT_X),
        ("postfix: ", "call\r"),
        ("weekly   call", "\r"),
        (off, "\t"),
        ("daily   call", "\r"),
    ];
    let note = home.typed(&[], &steps);
    assert!(note.contains("call 20") && note.ends_with("one\n"), "{note}");

    // A note of its own name is no daily note, asked for or not.
    fs::write(plugins.join("daily.off"), "").unwrap();
    for (args, asks) in
        [(&["-n"][..], "note name"), (&["-k", "murmur"], "murmur name")]
    {
        let steps = [(asks, "idea\r"), ("idea", "two\r")];
        let note = home.typed(args, &steps);
        assert!(note.ends_with("two\n"), "{note}");
        fs::remove_dir_all(home.0.join("palace/notes")).unwrap();
        fs::create_dir(home.0.join("palace/notes")).unwrap();
    }
}

#[test]
fn a_jump_goes_to_its_label_and_saves_nothing() {
    let home = Home::new("typed-jump");
    let note = home.typed(
        &[],
        &[
            (DAILY, "the lease he leaves"),
            ("he leaves", "\x1bj"),
            ("jump: ", "le"),
            ("the ledse he lesves", "s"),
            ("the lease he leaves", "\x1bj"),
            ("jump: ", "he"),
            ("jump: he", "\r"),
            // The nearest is the last word but one.
            (DAILY, "if \r"),
        ],
    );
    assert!(note.ends_with("the lease if he leaves\n"), "{note}");
}

#[test]
fn a_link_is_completed_from_the_vault() {
    let home = Home::new("typed-link");
    let notes = home.0.join("palace/notes");
    for name in ["lease_paris", "lease_renewal", "idea"] {
        fs::write(notes.join(name).with_extension("md"), "one\n").unwrap();
    }
    fs::create_dir_all(home.0.join("palace/.plc")).unwrap();
    let config = home.0.join("palace/.plc/config");
    fs::write(config, "[accounts]\nbank\n").unwrap();
    let note = home.typed(
        &[],
        &[
            (DAILY, "ask @lea"),
            ("> ask @lea", "\t"),
            ("lease_renewal   notes/lease_renewal.md", "\t"),
            ("2/2", "\r"),
            ("> ask @lease_renewal", " @id\t"),
            ("@idea", " @zz\t"),
            ("nothing to link named zz", "\x7f\x7fba\t"),
            // Away from a link, Tab switches notes as before.
            ("@bank", " \t"),
            (WEEKLY, "\r"),
        ],
    );
    let want = "ask @lease_renewal @idea @bank\n";
    assert!(note.ends_with(want), "{note}");
}
