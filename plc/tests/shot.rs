//! End to end: `plc shot --last` resolves the shot taken last.

mod common;

use common::{display, fail, ok, Home};

const TREE: &str = "palace/notes/management/daily";

fn with_rc(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    home
}

#[test]
fn the_last_shot_is_the_newest_in_the_daily_tree() {
    let home = with_rc("shot-last");
    home.write(&format!("{TREE}/2025/12/2025-12-31T23.59.md"), "a\n");
    home.write(&format!("{TREE}/2026/10/2026-10-02T08.00.md"), "b\n");
    let want = format!("{TREE}/2026/10/2026-10-02T09.15+r.md");
    let want = home.write(&want, "c\n");
    home.write(&format!("{TREE}/2026/11/2026-11-30.md"), "daily\n");
    home.write(&format!("{TREE}/2026/11/2026-11+ledger.md"), "$\n");
    home.write(&format!("{TREE}/2026/misc/2026-12-01T09.00.md"), "x\n");
    let got = ok(&mut home.plc(&["shot", "--last"]));
    assert_eq!(got, display(&want));
}

#[test]
fn with_a_path_the_last_shot_is_the_newest_there() {
    let home = with_rc("shot-last-path");
    let weekly = "palace/notes/management/weekly";
    home.write(&format!("{weekly}/2026-11-10T09.00.md"), "a\n");
    let want = home.write(&format!("{weekly}/2026-11-12T09.00.md"), "b\n");
    home.write(&format!("{weekly}/2026-W46.md"), "week\n");
    home.write(&format!("{TREE}/2026/11/2026-11-29T09.00.md"), "c\n");
    let args = ["shot", "--last", "-p", "@notes/management/weekly"];
    assert_eq!(ok(&mut home.plc(&args)), display(&want));
}

#[test]
fn with_no_shot_there_is_no_last() {
    let home = with_rc("shot-last-none");
    let err = fail(&mut home.plc(&["shot", "--last"]));
    assert_eq!(err, "shot: no shot yet");
}

#[test]
fn the_last_shot_writes_nothing() {
    let home = with_rc("shot-last-flags");
    for flag in [["-i", "x"], ["-x", "r"], ["-t", "r"]] {
        let err = fail(&mut home.plc(&["shot", "--last", flag[0], flag[1]]));
        assert!(err.contains("cannot be used with"), "{err}");
    }
    let err = fail(&mut home.plc(&["shot", "--last", "-H"]));
    assert!(err.contains("cannot be used with"), "{err}");
}
