//! End to end: `plc doctor` reports what it finds in `.plcrc`.

mod common;

use common::{ok, Home};

#[test]
fn reports_unknown_keys() {
    let home = Home::new("doctor-keys");
    home.vault("palace");
    let rc = "vault = ~/palace\nsign = isg\nfoo = 1\nexport PALACE_DIR=/x\n";
    home.write(".plc/.plcrc", rc);
    let out = ok(&mut home.plc(&["doctor"]));
    let want = "
  ! ~/.plc/.plcrc: unknown key `foo` (ignored)
  ! ~/.plc/.plcrc: unknown key `export PALACE_DIR` (ignored)
  · vault OK → ";
    assert!(out.contains(want), "{out}");
}

#[test]
fn quiet_when_the_rc_is_clean() {
    let home = Home::new("doctor-clean");
    home.vault("palace");
    let rc = "# defaults\nvault = ~/palace\nsign = isg\nnotes = inbox\n";
    home.write(".plc/.plcrc", rc);
    let out = ok(&mut home.plc(&["doctor"]));
    assert!(!out.contains("  ! "), "{out}");
}
