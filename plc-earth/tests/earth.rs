//! End to end: `plc-earth` with its settings, and no vault.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

struct Home(PathBuf);

impl Home {
    fn new(tag: &str, rc: &str) -> Home {
        let name = format!("plc-earth-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(".plcrc"), rc).unwrap();
        Home(dir)
    }

    fn earth(&self, args: &str) -> Result<String, String> {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_plc-earth"));
        cmd.args(args.split_whitespace());
        cmd.env("HOME", &self.0).env("PLC_HOME", &self.0);
        cmd.env_remove("PALACE_DIR").env_remove("PLC_PLUGIN_API");
        let out = cmd.output().unwrap();
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        match out.status.success() {
            true => Ok(text(out.stdout)),
            false => Err(text(out.stderr)),
        }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const EMPTY_HOME: &str = "earth.city.home =\nearth.city.curr = paris\n";

#[test]
fn the_board_needs_no_vault_and_leaves_out_an_empty_home() {
    let out = Home::new("board", EMPTY_HOME).earth("").unwrap();
    for city in ["Paris", "New York", "Chamzinka"] {
        assert!(out.contains(&format!("\n  {city} ")), "{out}");
    }
    assert!(!out.contains("Home"), "{out}");
}

#[test]
fn a_date_moves_every_view() {
    let home = Home::new("date", EMPTY_HOME);
    let june = "Sunday 21 June 2026";
    for args in ["21 6 26", "sun 21 6 26", "map 21 6 26"] {
        let out = home.earth(args).unwrap();
        assert!(out.contains(june), "{args}: {out}");
    }
    let out = home.earth("sun new york 21 6 26").unwrap();
    assert!(out.starts_with("  New York, Sunday 21 June 2026\n"), "{out}");
    for args in ["year saransk - - 27", "year saransk 1 2 27"] {
        let out = home.earth(args).unwrap();
        assert!(out.starts_with("  Saransk, 2027\n"), "{out}");
    }
    assert!(home.earth("sun paris -1").is_ok());
    assert!(home.earth("+30").is_ok());
}

#[test]
fn settings_choose_the_cities_and_the_looks() {
    let rc = "earth.cities = home, moscow\n\
              earth.city.home = 48.11, -1.68, Europe/Paris\n\
              earth.city.curr = home\n\
              earth.bar = shades\nearth.map = blocks\n";
    let home = Home::new("settings", rc);
    let out = home.earth("21 6 26").unwrap();
    assert!(out.contains("\n  Home ") && !out.contains("\n  Paris "), "{out}");
    assert!(out.contains("Home spins at") && out.contains("▒█"), "{out}");
    let out = home.earth("--bar height 21 6 26").unwrap();
    assert!(!out.contains('▒'), "{out}");
    assert!(home.earth("map").unwrap().contains("█ night"));
    assert!(home.earth("map --style braille").unwrap().contains("⢕ night"));
}

#[test]
fn a_city_is_found_however_its_key_is_written() {
    let rc = "earth.city.Rennes = 48.11, -1.68, Europe/Paris\n";
    let home = Home::new("case", rc);
    for args in ["sun rennes", "sun Rennes"] {
        let out = home.earth(args).unwrap();
        assert!(out.starts_with("  Rennes, "), "{out}");
    }
}

#[test]
fn an_error_says_what_to_change() {
    let home = Home::new("errors", "earth.bar = x\nearth.map = x\n");
    for (args, says) in [
        ("", "earth: earth.bar: `x` is not height or shades\n"),
        ("map", "earth: earth.map: `x` is not braille or blocks\n"),
        ("sun home", "earth: earth.city.home is not set\n"),
        ("sun mars", "earth: unknown city: mars"),
        ("sun -", "earth: only plc earth year takes a whole month or year\n"),
        ("year - - 99999", "earth: invalid year: 99999 (1 to 9999)\n"),
    ] {
        let err = home.earth(args).unwrap_err();
        assert!(err.starts_with(says), "{args}: {err}");
    }
}
