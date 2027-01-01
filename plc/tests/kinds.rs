//! End to end: a kind of note from a file, enabled as a plugin.

mod common;

use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};

use common::{display, fail, ok, Home};

const RECIPE: &str = "names = index\ndir = notes/cooking\ncode = re\n";

/// A home whose vault is scaffolded, with `text` in `~/kinds/recipe.kind`.
fn with_file(tag: &str, text: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    home.write("kinds/recipe.kind", text);
    home
}

fn enable(home: &Home, file: &str) -> std::process::Command {
    home.plc(&["plugin", "enable", &display(&home.path(file))])
}

/// What `plc plugin` lists, with no plugin on PATH.
fn plugins(home: &Home) -> String {
    ok(home.plc(&["plugin"]).env("PATH", home.path("none")))
}

fn enabled(tag: &str, text: &str) -> Home {
    let home = with_file(tag, text);
    let out = ok(&mut enable(&home, "kinds/recipe.kind"));
    assert_eq!(out, "Enabled recipe: ~/kinds/recipe.kind");
    home
}

#[test]
fn an_enabled_kind_is_known_everywhere() {
    let home = enabled("kinds-all", RECIPE);
    let dir = home.path("palace/notes/cooking");
    assert_eq!(ok(&mut home.plc(&["config", "recipe"])), display(&dir));
    ok(&mut home.plc(&["init"]));
    assert!(dir.is_dir());

    let first = ok(&mut home.plc(&["recipe", "-n"]));
    assert_eq!(first, display(&dir.join("recipe0.md")));
    let text = fs::read_to_string(first).unwrap();
    assert!(text.starts_with("recipe0 ") && text.ends_with("\n\n@recipe\n"));
    let follow = ok(&mut home.plc(&["recipe", "-nf", "0"]));
    assert_eq!(follow, display(&dir.join("recipe0a.md")));
    assert_eq!(ok(&mut home.plc(&["recipe"])), follow);
    let recent = ok(&mut home.plc(&["recent", "-k", "re"]));
    assert_eq!(recent.lines().count(), 2, "{recent}");

    let help = ok(&mut home.plc(&["-h"]));
    let row = "PLUGINS\n\n    recipe            ~/kinds/recipe.kind";
    assert!(help.ends_with(row), "{help}");
    assert!(ok(&mut home.plc(&["help", "recipe"])).starts_with("PLC RECIPE"));
    let keys = ok(&mut home.plc(&["config", "-h"]));
    assert!(keys.ends_with("    recipe            Recipe notes."), "{keys}");
    let types = ok(&mut home.plc(&["recent", "-h"]));
    let row = "\n    re                A recipe note.\n";
    assert!(types.contains(row), "{types}");
}

#[test]
fn a_kind_is_named_as_its_file_says() {
    for (names, args, want) in [
        ("given", ["recipe", "soup"], "soup.md"),
        ("week", ["recipe", "-n"], "recipe-20"),
    ] {
        let text = format!("{RECIPE}names = {names}\ntag = food\n");
        let home = enabled(&format!("kinds-{names}"), &text);
        let path = ok(&mut home.plc(&args));
        assert!(path.contains(&format!("/cooking/{want}")), "{path}");
        let text = fs::read_to_string(path).unwrap();
        assert!(text.contains("\n\n@food\n"), "{text}");
    }
}

#[test]
fn a_kind_is_gone_once_disabled_but_for_its_notes() {
    let home = enabled("kinds-off", RECIPE);
    let note = ok(&mut home.plc(&["recipe", "-n"]));
    let out = ok(&mut home.plc(&["plugin", "disable", "recipe"]));
    assert_eq!(out, "Disabled recipe");
    assert!(home.path("kinds/recipe.kind").exists());
    let out = home.plc(&["recipe"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let recent = ok(&mut home.plc(&["recent", "-f", "tsv"]));
    assert!(recent.contains("\t--\tcooking/recipe0\t"), "{recent}");
    assert!(fs::metadata(note).is_ok());
    let err = fail(&mut home.plc(&["plugin", "disable", "recipe"]));
    assert_eq!(err, "plugin: recipe is not enabled");
}

#[test]
fn what_is_no_kind_is_refused() {
    let home = with_file("kinds-refused", RECIPE);
    home.write("kinds/weekly.kind", RECIPE);
    home.write("kinds/typo.kind", &format!("{RECIPE}tga = x\n"));
    home.write("kinds/out.kind", &format!("{RECIPE}dir = ../x\n"));
    for (name, want) in [
        ("weekly", "weekly.kind: weekly is a name plc has already"),
        ("typo", "typo.kind: unknown key `tga`"),
        ("out", "out.kind: dir: `../x` is not a dir in the vault"),
        ("gone", "gone.kind: missing"),
    ] {
        let err = fail(&mut enable(&home, &format!("kinds/{name}.kind")));
        assert_eq!(err, format!("plugin: ~/kinds/{want}"));
    }
    let mut named = enable(&home, "kinds/recipe.kind");
    let err = fail(named.args(["--as", "r"]));
    assert_eq!(err, "plugin: a kind of note goes by its file's name");
    assert!(!home.path(".plc/.plugins").exists());

    ok(&mut enable(&home, "kinds/recipe.kind"));
    home.write("kinds/soup.kind", "names = week\ndir = notes/s\ncode = re");
    let err = fail(&mut enable(&home, "kinds/soup.kind"));
    assert!(err.ends_with("code: `re` is that of recipe"), "{err}");
    home.write("moved/recipe.kind", &format!("{RECIPE}code = rc\n"));
    ok(&mut enable(&home, "moved/recipe.kind"));
    let list = plugins(&home);
    assert!(list.contains("recipe  enabled    ~/moved/recipe.kind"), "{list}");
}

#[test]
fn a_kind_and_a_program_cant_share_a_name() {
    let home = with_file("kinds-program", RECIPE);
    let program = home.write("bin/plc-recipe", "#!/bin/sh\n");
    fs::set_permissions(program, fs::Permissions::from_mode(0o755)).unwrap();
    ok(&mut enable(&home, "bin/plc-recipe"));
    let err = fail(&mut enable(&home, "kinds/recipe.kind"));
    assert_eq!(err, "plugin: recipe is a plugin already");
    ok(&mut home.plc(&["plugin", "disable", "recipe"]));
    ok(&mut enable(&home, "kinds/recipe.kind"));
    let err = fail(&mut enable(&home, "bin/plc-recipe"));
    assert_eq!(err, "plugin: recipe is a plc command already");
}

#[test]
fn a_kind_changed_into_another_stops_neither() {
    let home = enabled("kinds-clash", RECIPE);
    let soup = "names = week\ndir = notes/soup\ncode = so\n";
    home.write("kinds/soup.kind", soup);
    ok(&mut enable(&home, "kinds/soup.kind"));
    for (key, of_recipe, of_soup) in [
        ("code = so", "code: `so` is that of soup", "is that of recipe"),
        ("dir = notes/soup/x", "the dir of soup", "the dir of recipe"),
    ] {
        home.write("kinds/recipe.kind", &format!("{RECIPE}{key}\n"));
        for command in ["soup", "recipe"] {
            ok(&mut home.plc(&[command, "-n"]));
            ok(&mut home.plc(&["config", command]));
        }
        ok(&mut home.plc(&["recent", "-k", "so"]));
        ok(&mut home.plc(&["recent", "-h"]));
        for out in [ok(&mut home.plc(&["doctor"])), plugins(&home)] {
            assert!(out.contains(of_recipe), "{out}");
            assert!(out.contains(of_soup), "{out}");
        }
        let err = fail(&mut enable(&home, "kinds/recipe.kind"));
        assert!(err.contains(of_recipe), "{err}");
    }
}

#[test]
fn a_kind_that_breaks_later_stops_nothing_else() {
    let home = enabled("kinds-broken", RECIPE);
    home.write("kinds/recipe.kind", "names = index\ncode = re\nx = 1\n");
    let why = "~/kinds/recipe.kind (dir is not set)";
    let err = fail(&mut home.plc(&["recipe", "-n"]));
    let want = "plc: plugin recipe: ~/kinds/recipe.kind: dir is not set: \
                mend it, or plc plugin disable recipe";
    assert_eq!(err, want);
    let link = home.path(".plc/.plugins/daily.kind");
    symlink(home.path("kinds/recipe.kind"), &link).unwrap();
    ok(&mut home.plc(&["daily"]));
    fs::remove_file(link).unwrap();
    let list = plugins(&home);
    assert!(list.contains(&format!("recipe  broken     {why}")), "{list}");
    let doctor = ok(&mut home.plc(&["doctor"]));
    for line in [
        &format!("  ! plugin recipe: {why}"),
        "  ! ~/kinds/recipe.kind: unknown key `x` (ignored)",
    ] {
        assert!(doctor.contains(line), "{doctor}");
    }
    fs::remove_file(home.path("kinds/recipe.kind")).unwrap();
    let list = plugins(&home);
    assert!(list.contains("~/kinds/recipe.kind (missing)"), "{list}");
    ok(&mut home.plc(&["plugin", "disable", "recipe"]));
}

#[test]
fn a_kind_can_be_a_single_note() {
    let text = "names = one\nfile = notes/menu.md\ncode = re\n";
    let home = enabled("kinds-one", text);
    let menu = home.path("palace/notes/menu.md");
    assert_eq!(ok(&mut home.plc(&["recipe"])), display(&menu));
    let text = fs::read_to_string(&menu).unwrap();
    assert!(text.ends_with("\n\n@recipe\n"), "{text}");
    let recent = ok(&mut home.plc(&["recent", "-k", "re"]));
    assert!(recent.ends_with("  re  menu"), "{recent}");
    let help = ok(&mut home.plc(&["recipe", "-h"]));
    assert!(help.contains("Create notes/menu.md in the vault, or find it"));
    assert!(help.contains("menu+TEXT.md"), "{help}");
    let types = ok(&mut home.plc(&["recent", "-h"]));
    assert!(types.contains("    re                notes/menu.md.\n"));
    fail(&mut home.plc(&["config", "recipe"]));
}

#[test]
fn a_kind_another_program_makes_has_no_command() {
    let home = enabled("kinds-own", &format!("{RECIPE}names = own\n"));
    home.write("palace/notes/cooking/a/soup.md", "1 onion\n");
    let recent = ok(&mut home.plc(&["recent", "-k", "re"]));
    assert!(recent.ends_with("  re  soup"), "{recent}");
    assert!(!ok(&mut home.plc(&["stat"])).contains("soup"));
    let out = home.plc(&["recipe"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(!ok(&mut home.plc(&["-h"])).contains("recipe"));
    assert!(plugins(&home).contains("recipe  enabled    ~/kinds/recipe.kind"));
    ok(&mut home.plc(&["plugin", "disable", "recipe"]));
}
