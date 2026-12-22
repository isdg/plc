//! End to end: `plc plugin` turns plugins on and off, and `plc NAME` runs
//! an enabled one. The plugins here are shell scripts.

mod common;

use std::fs;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use common::{display, fail, ok, stderr, stdout, Home};

/// Prints the API, then its arguments one per line, then its stdin, with
/// builtins alone: a Nix build has no `cat` in /bin.
const ECHO: &str = "#!/bin/sh\n\
    echo \"api $PLC_PLUGIN_API\"\n\
    for arg in \"$@\"; do echo \"<$arg>\"; done\n\
    while IFS= read -r line; do echo \"$line\"; done\n";

fn script(home: &Home, rel: &str, text: &str) -> PathBuf {
    let path = home.write(rel, text);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// `plc` with only `~/bin` and the system's tools on PATH.
fn plc(home: &Home, args: &[&str]) -> Command {
    let mut cmd = home.plc(args);
    let bin = display(&home.path("bin"));
    cmd.env("PATH", format!("{bin}:/usr/bin:/bin"));
    cmd.stdin(Stdio::null());
    cmd
}

#[test]
fn an_enabled_plugin_gets_the_arguments_as_they_are() {
    let home = Home::new("plugin-args");
    script(&home, "bin/plc-echo", ECHO);
    let out = ok(&mut plc(&home, &["plugin", "enable", "echo"]));
    assert_eq!(out, "Enabled echo: ~/bin/plc-echo");

    let args = ["echo", "a b", "--help", "--", "-x", ""];
    let out = ok(&mut plc(&home, &args));
    assert_eq!(out, "api 1\n<a b>\n<--help>\n<-->\n<-x>\n<>");
    let out = ok(&mut plc(&home, &["help", "echo"]));
    assert_eq!(out, "api 1\n<--help>");
    let out = ok(&mut plc(&home, &["help", "echo", "a", "b"]));
    assert_eq!(out, "api 1\n<a>\n<b>\n<--help>");
}

#[test]
fn a_plugin_can_have_another_name() {
    let home = Home::new("plugin-as");
    script(&home, "bin/plc-echo", ECHO);
    ok(&mut plc(&home, &["plugin", "enable", "echo"]));
    let short = ["plugin", "enable", "echo", "--as", "e"];
    assert_eq!(ok(&mut plc(&home, &short)), "Enabled e: ~/bin/plc-echo");
    for name in ["echo", "e"] {
        assert_eq!(ok(&mut plc(&home, &[name, "a"])), "api 1\n<a>");
    }
    for (name, want) in [("no", "a plc command already"), ("E", "lowercase")] {
        let args = ["plugin", "enable", "echo", "--as", name];
        let err = fail(&mut plc(&home, &args));
        assert!(err.contains(want), "{err}");
    }
    ok(&mut plc(&home, &["plugin", "disable", "e"]));
    assert_eq!(ok(&mut plc(&home, &["echo"])), "api 1");
}

#[test]
fn a_plugin_has_plcs_stdin_and_exit_code() {
    let home = Home::new("plugin-stdin");
    script(&home, "bin/plc-echo", ECHO);
    script(&home, "bin/plc-three", "#!/bin/sh\necho no >&2\nexit 3\n");
    for name in ["echo", "three"] {
        ok(&mut plc(&home, &["plugin", "enable", name]));
    }
    let mut cmd = plc(&home, &["echo"]);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"hi\n").unwrap();
    assert_eq!(stdout(&child.wait_with_output().unwrap()), "api 1\nhi");

    let out = plc(&home, &["three"]).output().unwrap();
    assert_eq!((out.status.code(), stderr(&out)), (Some(3), "no".into()));
}

#[test]
fn a_plugin_is_off_until_enabled() {
    let home = Home::new("plugin-off");
    let bin = script(&home, "bin/plc-echo", ECHO);
    let out = plc(&home, &["echo"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let err = stderr(&out);
    assert!(err.contains("unrecognized subcommand 'echo'"), "{err}");
    assert!(err.ends_with("run: plc plugin enable echo"), "{err}");

    ok(&mut plc(&home, &["plugin", "enable", "echo"]));
    let out = ok(&mut plc(&home, &["plugin", "disable", "echo"]));
    assert_eq!(out, "Disabled echo");
    assert_eq!(plc(&home, &["echo"]).output().unwrap().status.code(), Some(2));
    assert!(bin.exists());
    let err = fail(&mut plc(&home, &["plugin", "disable", "echo"]));
    assert_eq!(err, "plugin: echo is not enabled");
}

#[test]
fn a_typo_is_still_pointed_out() {
    let home = Home::new("plugin-typo");
    script(&home, "bin/plc-voice", ECHO);
    ok(&mut plc(&home, &["plugin", "enable", "voice"]));
    for (typo, want) in [("dialy", "daily"), ("voise", "voice")] {
        let out = plc(&home, &[typo]).output().unwrap();
        let err = stderr(&out);
        assert_eq!(out.status.code(), Some(2));
        assert!(err.contains(&format!("'{want}'")), "{err}");
        assert!(!err.contains("plc plugin enable"), "{err}");
    }
    let help = ok(&mut plc(&home, &["--help"]));
    assert!(help.contains("voice"), "{help}");
}

#[test]
fn a_path_enables_a_plugin_too() {
    let home = Home::new("plugin-path");
    let there = script(&home, "src/plc-echo", ECHO);
    script(&home, "bin/plc-echo", "#!/bin/sh\necho other\n");
    ok(&mut plc(&home, &["plugin", "enable", "echo"]));
    assert_eq!(ok(&mut plc(&home, &["echo"])), "other");
    let mut cmd = plc(&home, &["plugin", "enable", "./plc-echo"]);
    cmd.current_dir(there.parent().unwrap());
    ok(&mut cmd);
    assert_eq!(ok(&mut plc(&home, &["echo"])), "api 1");
    let links = fs::read_dir(home.path(".plc/.plugins")).unwrap();
    assert_eq!(links.count(), 1);
}

#[test]
fn what_is_no_plugin_is_refused() {
    let home = Home::new("plugin-refused");
    script(&home, "bin/plc-daily", ECHO);
    script(&home, "bin/plc-lsp", ECHO);
    script(&home, "bin/voice", ECHO);
    home.write("bin/plc-text", "no program\n");
    let path = |rel: &str| display(&home.path(rel));
    let cases = [
        ("daily".to_string(), "daily is a plc command already"),
        ("no".to_string(), "no is a plc command already"),
        ("lsp".to_string(), "plc-lsp is not a plugin"),
        ("Voice".to_string(), "lowercase letters, digits and -"),
        ("gone".to_string(), "no plc-gone on PATH"),
        ("text".to_string(), "no plc-text on PATH"),
        (path("bin/plc-text"), "no such program"),
        (path("bin/voice"), "a plugin is named plc-NAME"),
        (path("bin/plc-daily"), "daily is a plc command already"),
    ];
    for (plugin, want) in &cases {
        let err = fail(&mut plc(&home, &["plugin", "enable", plugin]));
        assert!(err.starts_with("plugin: ") && err.contains(want), "{err}");
    }
    assert!(!home.path(".plc/.plugins").exists());

    let own = home.write(".plc/.plugins/plc-echo", "a file\n");
    script(&home, "bin/plc-echo", ECHO);
    let err = fail(&mut plc(&home, &["plugin", "enable", "echo"]));
    assert!(err.contains("not a link"), "{err}");
    fail(&mut plc(&home, &["plugin", "disable", "echo"]));
    assert_eq!(fs::read_to_string(own).unwrap(), "a file\n");
}

#[test]
fn the_list_shows_what_is_wrong() {
    let home = Home::new("plugin-list");
    let none = "  no plugins: none enabled, no plc-NAME on PATH";
    let out = plc(&home, &["plugin"]).output().unwrap();
    assert_eq!(stdout(&out), none);

    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    for name in ["voice", "todoist", "mail", "lsp"] {
        script(&home, &format!("bin/plc-{name}"), ECHO);
    }
    for name in ["voice", "todoist"] {
        ok(&mut plc(&home, &["plugin", "enable", name]));
    }
    fs::remove_file(home.path("bin/plc-todoist")).unwrap();
    let link = home.path(".plc/.plugins/plc-daily");
    std::os::unix::fs::symlink(home.path("bin/plc-voice"), link).unwrap();
    let out = plc(&home, &["plugin"]).output().unwrap();
    let hidden = "hidden by the plc command of that name";
    let want = format!(
        "  daily    broken     ~/bin/plc-voice ({hidden})\n  \
         todoist  broken     ~/bin/plc-todoist (missing)\n  \
         voice    enabled    ~/bin/plc-voice\n  \
         mail     available  ~/bin/plc-mail"
    );
    assert_eq!(stdout(&out), want);

    let err = fail(&mut plc(&home, &["todoist"]));
    let want = "plc: plugin todoist: ~/bin/plc-todoist is missing: \
                install it again, or plc plugin disable todoist";
    assert_eq!(err, want);
    let daily = ok(&mut plc(&home, &["daily"]));
    assert!(daily.contains("/management/daily/"), "{daily}");
}

#[test]
fn doctor_reports_what_no_plugin_can_use() {
    let home = Home::new("plugin-doctor");
    home.vault("palace");
    let rc = "vault = ~/palace\nvoice.model = m\nmail.to = x\n";
    home.write(".plc/.plcrc", rc);
    for name in ["voice", "todoist"] {
        script(&home, &format!("bin/plc-{name}"), ECHO);
        ok(&mut plc(&home, &["plugin", "enable", name]));
    }
    fs::remove_file(home.path("bin/plc-todoist")).unwrap();
    let doctor = ok(&mut plc(&home, &["doctor"]));
    for line in [
        "  ! ~/.plc/.plcrc: `mail.to`: no plugin mail is enabled",
        "  ! plugin todoist: ~/bin/plc-todoist (missing)",
    ] {
        assert!(doctor.contains(line), "{doctor}");
    }
    assert!(!doctor.contains("voice"), "{doctor}");
}

#[test]
fn doctor_asks_each_plugin_once() {
    let home = Home::new("plugin-ask");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\necho.key = 1\n");
    script(&home, "bin/plc-echo", ECHO);
    script(&home, "bin/plc-quiet", "#!/bin/sh\n");
    script(&home, "bin/plc-old", "#!/bin/sh\necho old: rebuild >&2\nexit 1\n");
    for name in ["quiet", "old"] {
        ok(&mut plc(&home, &["plugin", "enable", name]));
    }
    for name in ["e", "f"] {
        ok(&mut plc(&home, &["plugin", "enable", "echo", "--as", name]));
    }
    let doctor = ok(&mut plc(&home, &["doctor"]));
    let want = "api 1+doctor\n\n  ! plugin old: rebuild";
    assert!(doctor.ends_with(want), "{doctor}");
    assert_eq!(doctor.matches("api").count(), 1, "{doctor}");
    assert!(!doctor.contains("no plugin echo"), "{doctor}");
    let fixed = ok(&mut plc(&home, &["doctor", "--fix"]));
    assert!(fixed.contains("api 1+doctor\n<--fix>\n"), "{fixed}");
}
