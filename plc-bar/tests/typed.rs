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
        let rc = "vault = ~/palace\nnotes = notes/triage\n";
        fs::write(dir.join(".plc/.plcrc"), rc).unwrap();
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
    // 120 keys, a quarter of a second each, would take 30.
    assert!(from.elapsed() < Duration::from_secs(10));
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
    for flag in ["-e", "-m"] {
        let steps = &[
            ("name", "odd\r"),
            ("  \u{1b}[38;5;11mholds control characters, open it in an editor", "\x15idea\r"),
            ("editing", "\r"),
        ];
        assert_eq!(home.typed(&[flag], steps), "one\n");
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
    let new = home.typed(&["-m"], &[name, ("enter create", "It rai\r")]);
    assert!(new.ends_with("It rai\n"), "{new}");
    let changed = home.typed(&["-m"], &[name, ("editing", "ns.\r")]);
    assert_eq!(changed, new.replace("It rai\n", "It rains.\n"));
}
