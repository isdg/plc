//! End to end: `plc plugin` turns plugins on and off, and `plc NAME` runs
//! an enabled one. The plugins here are shell scripts.

mod common;

use std::fs;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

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
    assert_eq!(out, "api 4\n<a b>\n<--help>\n<-->\n<-x>\n<>");
    let out = ok(&mut plc(&home, &["help", "echo"]));
    assert_eq!(out, "api 4\n<--help>");
    let out = ok(&mut plc(&home, &["help", "echo", "a", "b"]));
    assert_eq!(out, "api 4\n<a>\n<b>\n<--help>");
}

#[test]
fn a_plugin_can_have_another_name() {
    let home = Home::new("plugin-as");
    script(&home, "bin/plc-echo", ECHO);
    ok(&mut plc(&home, &["plugin", "enable", "echo"]));
    let short = ["plugin", "enable", "echo", "--as", "e"];
    assert_eq!(ok(&mut plc(&home, &short)), "Enabled e: ~/bin/plc-echo");
    for name in ["echo", "e"] {
        assert_eq!(ok(&mut plc(&home, &[name, "a"])), "api 4\n<a>");
    }
    for (name, want) in [("no", "a plc command already"), ("E", "lowercase")] {
        let args = ["plugin", "enable", "echo", "--as", name];
        let err = fail(&mut plc(&home, &args));
        assert!(err.contains(want), "{err}");
    }
    ok(&mut plc(&home, &["plugin", "disable", "e"]));
    assert_eq!(ok(&mut plc(&home, &["echo"])), "api 4");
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
    assert_eq!(stdout(&child.wait_with_output().unwrap()), "api 4\nhi");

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
    assert_eq!(ok(&mut plc(&home, &["echo"])), "api 4");
    let links = fs::read_dir(home.path(".plc/.plugins")).unwrap();
    let links = links.filter(|e| e.as_ref().unwrap().path().is_symlink());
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
        ("stat".to_string(), "stat is a plc command already"),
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
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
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
        "  daily    enabled    built in\n  \
         weekly   enabled    built in\n  \
         shot     enabled    built in\n  \
         daily    broken     ~/bin/plc-voice ({hidden})\n  \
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
    let rc = "vault = ~/palace\nsign = isg\nvoice.model = m\nmail.to = x\n";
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
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\necho.key = 1\n");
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
    let want = "api 4+doctor\n\n  ! plugin old: rebuild";
    assert!(doctor.ends_with(want), "{doctor}");
    assert_eq!(doctor.matches("api").count(), 1, "{doctor}");
    assert!(!doctor.contains("no plugin echo"), "{doctor}");
    let fixed = ok(&mut plc(&home, &["doctor", "--fix"]));
    assert!(fixed.contains("api 4+doctor\n<--fix>\n"), "{fixed}");
}

/// Makes notes of its own, and says so.
const MONEY: &str = "#!/bin/sh\n\
    case \"$PLC_PLUGIN_API\" in\n\
    *+kind) printf 'names = own\\ndir = notes/money\\ncode = mo\\n' ;;\n\
    *+doctor) ;;\n\
    *) echo ran ;;\n\
    esac\n";

/// A home with the plugin `money` enabled, and a note it made.
fn with_money(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    script(&home, "bin/plc-money", MONEY);
    ok(&mut plc(&home, &["plugin", "enable", "money"]));
    let note = "palace/notes/money/2026/2026-07-19+money.md";
    home.write(note, "isg 2026-07-19 09:00:00 +0200\n\n$ 5\n$ 6\n");
    home
}

#[test]
fn a_plugin_can_have_a_kind_of_note() {
    let home = with_money("plugin-kind");
    let run = |args: &[&str]| ok(&mut plc(&home, args));
    assert_eq!(run(&["money"]), "ran");
    let list = run(&["plugin"]);
    let rows = list.lines().skip(3).collect::<Vec<_>>();
    assert_eq!(rows, ["  money   enabled    ~/bin/plc-money"]);

    let recent = run(&["recent", "-k", "mo"]);
    assert!(recent.ends_with("  mo  2026-07-19+money"), "{recent}");
    let types = run(&["recent", "-h"]);
    assert!(types.contains("    mo                A money note."), "{types}");
    let dir = display(&home.path("palace/notes/money"));
    assert_eq!(run(&["config", "money"]), dir);
    let stat = run(&["stat", "19", "07", "26"]);
    assert!(!stat.contains("money"), "{stat}");
    fs::remove_dir_all(&dir).unwrap();
    run(&["init"]);
    assert!(home.path("palace/notes/money").is_dir());
}

#[test]
fn the_kind_of_a_plugin_outlives_it() {
    let home = with_money("plugin-kind-off");
    ok(&mut plc(&home, &["plugin", "enable", "money", "--as", "m"]));
    let kept = fs::read_dir(home.path(".plc/.plugins/.kept")).unwrap();
    assert_eq!(kept.count(), 1);
    for name in ["money", "m"] {
        ok(&mut plc(&home, &["plugin", "disable", name]));
    }
    let recent = ok(&mut plc(&home, &["recent"]));
    assert!(recent.contains("  mo  "), "{recent}");
    let out = plc(&home, &["money"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let list = ok(&mut plc(&home, &["plugin"]));
    assert!(list.ends_with("\n  money   available  ~/bin/plc-money"), "{list}");
    let disable = ["plugin", "disable", "money"];
    let out = ok(&mut plc(&home, &disable));
    assert_eq!(out, "Forgot money: its notes are any others");
    let recent = ok(&mut plc(&home, &["recent"]));
    assert!(recent.contains("  --  money/2026/"), "{recent}");
    let err = fail(&mut plc(&home, &disable));
    assert_eq!(err, "plugin: money is not enabled");
}

#[test]
fn a_kind_of_the_users_takes_the_place_of_one_kept() {
    let home = with_money("plugin-kind-own");
    let kind = "names = given\ndir = notes/money\ncode = mo\n";
    let kind = display(&home.write("kinds/money.kind", kind));
    let enable = ["plugin", "enable", kind.as_str()];
    let err = fail(&mut plc(&home, &enable));
    assert_eq!(err, "plugin: money is a plugin already");
    ok(&mut plc(&home, &["plugin", "disable", "money"]));
    ok(&mut plc(&home, &enable));
    let made = ok(&mut plc(&home, &["money", "rent"]));
    assert!(made.ends_with("/notes/money/rent.md"), "{made}");
}

#[test]
fn a_new_build_of_a_plugin_is_asked_again() {
    let home = Home::new("plugin-kind-build");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    home.write("palace/notes/money/a.md", "isg 1\n");
    // As enabled before plugins had kinds.
    let log = home.path("log");
    let counted = |text: &str| {
        let logs = format!("#!/bin/sh\\necho x >> '{}'\\n", log.display());
        text.replacen("#!/bin/sh\n", &logs.replace("\\n", "\n"), 1)
    };
    let asked = || fs::read_to_string(&log).unwrap_or_default().len() / 2;
    script(&home, "bin/plc-money", "#!/bin/sh\n");
    ok(&mut plc(&home, &["plugin", "enable", "money"]));
    let recent = || ok(&mut plc(&home, &["recent"]));
    assert!(recent().contains("  --  money/a"));

    script(&home, "bin/plc-money", &counted(MONEY));
    for _ in 0..3 {
        assert!(recent().contains("  mo  a"));
        assert_eq!(asked(), 1);
    }
    let moved = MONEY.replace("code = mo", "code = my");
    script(&home, "bin/plc-money", &counted(&moved));
    assert!(recent().contains("  my  a"));
    // One that can't answer, as built for another plc, takes nothing away.
    script(&home, "bin/plc-money", "#!/bin/sh\n# PLC_PLUGIN_API\nexit 1\n");
    assert!(recent().contains("  my  a"));
    // One that has none any more does.
    script(&home, "bin/plc-money", "#!/bin/sh\n# PLC_PLUGIN_API\n");
    assert!(recent().contains("  --  money/a"));
}

#[test]
fn a_program_that_knows_no_plc_is_not_run_to_be_asked() {
    let home = Home::new("plugin-stranger");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    let log = home.path("log");
    let text = format!("#!/bin/sh\necho x >> '{}'\n", log.display());
    script(&home, "bin/plc-stranger", &text);
    ok(&mut plc(&home, &["plugin", "enable", "stranger"]));
    ok(&mut plc(&home, &["daily"]));
    assert!(!log.exists());
    // One that runs plc whatever it is asked does not set off another.
    let bin = env!("CARGO_BIN_EXE_plc");
    let text = format!(
        "#!/bin/sh\necho \"$PLC_PLUGIN_API\" >> '{}'\n'{bin}' daily\n",
        log.display()
    );
    script(&home, "bin/plc-loop", &text);
    ok(&mut plc(&home, &["plugin", "enable", "loop"]));
    ok(&mut plc(&home, &["daily"]));
    let asked = fs::read_to_string(&log).unwrap();
    assert!(asked.lines().count() <= 2, "{asked}");
}

#[test]
fn a_plugin_whose_kind_clashes_is_refused() {
    let home = Home::new("plugin-kind-clash");
    script(&home, "bin/plc-money", &MONEY.replace("mo\\n", "dl\\n"));
    let err = fail(&mut plc(&home, &["plugin", "enable", "money"]));
    let want = "plugin: ~/bin/plc-money: its kind of note: \
                code: `dl` is that of daily";
    assert_eq!(err, want);
    assert!(!home.path(".plc/.plugins").exists());
}

#[test]
fn a_file_of_the_users_is_never_plcs_to_change() {
    let home = with_money("plugin-users-file");
    let run = |args: &[&str]| plc(&home, args).output().unwrap();
    // One made from what plc keeps, and one that reads like it.
    let kept = home.path(".plc/.plugins/.kept/money.kind");
    let text = fs::read_to_string(kept).unwrap();
    let copy = home.write("kinds/money.kind", &text);
    let text = "# /notes/cooking\nnames = given\ndir = notes/c\ncode = re\n";
    let recipe = home.write("kinds/recipe.kind", text);
    for file in [&copy, &recipe] {
        let path = display(&file.with_extension(""));
        for name in [&path, "./../../kinds/recipe", "../../kinds/money"] {
            let out = run(&["plugin", "disable", name]);
            assert_eq!(out.status.code(), Some(1));
        }
    }
    assert!(copy.exists() && recipe.exists());

    // A kind put there by hand, beside a program of its name.
    let soup = MONEY.replace("money", "soup").replace("= mo", "= so");
    script(&home, "bin/plc-soup", &soup);
    ok(&mut plc(&home, &["plugin", "enable", "soup", "--as", "s"]));
    let by_hand = home.write(".plc/.plugins/soup.kind", text);
    let made = ok(&mut plc(&home, &["soup", "leek"]));
    assert!(made.ends_with("/notes/c/leek.md"), "{made}");
    for _ in 0..2 {
        run(&["plugin", "disable", "soup"]);
        run(&["plugin", "disable", "s"]);
    }
    assert_eq!(fs::read_to_string(&by_hand).unwrap(), text);
    fs::remove_file(by_hand).unwrap();

    // Enabling a link by its own path would have it lead to itself.
    let path = display(&recipe);
    ok(&mut plc(&home, &["plugin", "enable", &path]));
    let link = home.path(".plc/.plugins/recipe.kind");
    let dir = display(&home.path(".plc/../.plc/.plugins"));
    for path in [display(&link), format!("{dir}/recipe.kind")] {
        fail(&mut plc(&home, &["plugin", "enable", &path]));
        assert_eq!(fs::read_link(&link).unwrap(), recipe);
    }
}

#[test]
fn a_plugin_that_hangs_is_waited_for_once() {
    // With its output open, closed, and held by another program.
    for (n, hang) in [
        "exec sleep 60",
        "exec sleep 60 >/dev/null",
        "sleep 60 & exit 0",
        "while :; do echo x; done",
    ]
    .iter()
    .enumerate()
    {
        let home = Home::new(&format!("plugin-hang-{n}"));
        home.vault("palace");
        home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
        script(&home, "bin/plc-hang", "#!/bin/sh\n");
        ok(&mut plc(&home, &["plugin", "enable", "hang"]));
        let text = format!(
            "#!/bin/sh\ncase $PLC_PLUGIN_API in *+kind) {hang} ;; esac\n"
        );
        script(&home, "bin/plc-hang", &text);
        let start = Instant::now();
        ok(&mut plc(&home, &["daily"]));
        assert!(start.elapsed() < Duration::from_secs(30), "{hang}");
        let start = Instant::now();
        ok(&mut plc(&home, &["daily"]));
        ok(&mut plc(&home, &["plugin", "disable", "hang"]));
        assert!(start.elapsed() < Duration::from_secs(4), "{hang}");
    }
}

#[test]
fn doctor_asks_one_that_could_not_answer_again() {
    let home = Home::new("plugin-again");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    home.write("palace/notes/money/a.md", "isg 1\n");
    let fails = "#!/bin/sh\n[ -e \"$HOME/well\" ] || exit 1\n";
    let text = MONEY.replacen("#!/bin/sh\n", fails, 1);
    script(&home, "bin/plc-money", &text);
    ok(&mut plc(&home, &["plugin", "enable", "money"]));
    let recent = || ok(&mut plc(&home, &["recent"]));
    assert!(recent().contains("  --  money/a"));
    home.write("well", "");
    assert!(recent().contains("  --  money/a"));
    ok(&mut plc(&home, &["doctor"]));
    assert!(recent().contains("  mo  a"));
}

#[test]
fn two_builds_of_a_plugin_are_not_asked_in_turn() {
    let home = Home::new("plugin-two-builds");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    let log = home.path("log");
    let text = format!(
        "#!/bin/sh\necho \"$PLC_PLUGIN_API\" >> '{}'\n",
        log.display()
    );
    script(&home, "bin/plc-two", &text);
    let other = script(&home, "other/plc-two", &format!("{text}#\n"));
    ok(&mut plc(&home, &["plugin", "enable", "two"]));
    let other = display(&other);
    ok(&mut plc(&home, &["plugin", "enable", &other, "--as", "t"]));
    ok(&mut plc(&home, &["daily"]));
    let asked = || fs::read_to_string(&log).unwrap().lines().count();
    let once = asked();
    for _ in 0..3 {
        ok(&mut plc(&home, &["daily"]));
    }
    assert_eq!(asked(), once);
}

#[test]
fn a_script_can_tell_what_each_plugin_is() {
    let home = with_money("plugin-tsv");
    home.kinds();
    home.write(".plc/.plugins/bad.kind", "names = week\n");
    let tsv = || {
        let out = ok(&mut plc(&home, &["plugin", "-f", "tsv"]));
        let root = display(&home.path(""));
        out.replace(&root, "").replace('\t', " ")
    };
    let notes = "palace/notes";
    let want = [
        format!("daily enabled dated dl {notes}/management/daily"),
        format!("weekly enabled dated wk {notes}/management/weekly"),
        "shot enabled command  ".to_string(),
        "bad broken kind  ".to_string(),
        format!("isg enabled index ig {notes}/me/writing/isg"),
        "money enabled program mo bin/plc-money".to_string(),
        format!("murmur enabled given mm {notes}/me/writing/murmur"),
        format!("todo enabled week td {notes}/management/todo"),
        "top enabled one pt palace/TOP.md".to_string(),
    ];
    assert_eq!(tsv().lines().collect::<Vec<_>>(), want);
    ok(&mut plc(&home, &["plugin", "disable", "weekly"]));
    assert!(tsv().contains("weekly available dated wk"));
    // With no vault the rest is still known.
    home.write(".plc/.plcrc", "sign = isg\n");
    assert!(tsv().contains("\nisg enabled index ig \n"), "{}", tsv());
    let both = ["plugin", "-f", "tsv", "enable", "money"];
    assert_eq!(plc(&home, &both).output().unwrap().status.code(), Some(2));
}
