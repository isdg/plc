//! The help pages, as the binary prints them.

mod common;

use common::{ok, Home};

const NOTE: &str = include_str!("../src/help/note.txt");
const DAILY: &str = include_str!("../src/help/daily.txt");
const ENABLE: &str = include_str!("../src/help/plugin-enable.txt");

#[test]
fn every_way_to_ask_prints_the_page() {
    let home = Home::new("help");
    for (args, page) in [
        (&["daily", "-h"][..], DAILY),
        (&["daily", "--help"], DAILY),
        (&["help", "daily"], DAILY),
        (&["note", "-h"], NOTE),
        (&["add", "-h"], NOTE),
        (&["plugin", "enable", "-h"], ENABLE),
        (&["help", "plugin", "enable"], ENABLE),
    ] {
        let out = home.plc(args).output().unwrap();
        assert!(out.status.success(), "{args:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), page, "{args:?}");
    }
}

#[test]
fn plugins_are_listed_only_when_there_are_some() {
    let home = Home::new("help-plugins");
    assert!(!ok(&mut home.plc(&["-h"])).contains("PLUGINS"));
    let plugin = home.write("bin/plc-echo", "#!/bin/sh\n");
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&plugin, mode).unwrap();
    let path = common::display(&plugin);
    ok(&mut home.plc(&["plugin", "enable", &path]));
    let help = ok(&mut home.plc(&["-h"]));
    let row = "\n\nPLUGINS\n\n    echo              ~/bin/plc-echo";
    assert!(help.ends_with(row), "{help}");
}
