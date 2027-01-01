//! End to end: `plc note NAME` (aliases `add`, `no`) seeds a stamped note in
//! the notes dir, which `plc config notes` prints.

mod common;

use std::fs;

use common::{display, fail, ok, Home, NO_VAULT};

/// The stamp line, e.g. `isg 2026-11-12 19:42:00 +0100`, the tag, then
/// the note's `name`.
fn seeded(text: &str, name: &str) -> bool {
    let tail = format!("\n\n@triage\n\n{name}\n");
    text.starts_with("isg 20") && text.ends_with(&tail)
}

#[test]
fn defaults_to_triage() {
    let home = Home::new("add-default");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    let dir = home.path("palace/notes/triage");
    assert_eq!(ok(&mut home.plc(&["config", "notes"])), display(&dir));

    let out = ok(&mut home.plc(&["note", "idea"]));
    assert_eq!(out, display(&dir.join("idea.md")));
    let text = fs::read_to_string(&out).unwrap();
    assert!(seeded(&text, "idea"), "{text:?}");
}

#[test]
fn the_name_is_seeded_as_typed() {
    let home = Home::new("add-name");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    let out = ok(&mut home.plc(&["note", " My idea.md "]));
    let text = fs::read_to_string(&out).unwrap();
    assert!(out.ends_with("/notes/triage/My_idea.md"), "{out}");
    assert!(seeded(&text, "My idea"), "{text:?}");
    assert_eq!(ok(&mut home.plc(&["note", "My  idea"])), out);
}

#[test]
fn a_note_named_with_spaces_is_still_opened() {
    let home = Home::new("add-spaced");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    for dir in ["triage", "me"] {
        let name = format!("{dir} idea");
        let path = format!("palace/notes/{dir}/{name}.md");
        let note = home.write(&path, "mine\n");
        home.write(&format!("palace/notes/{dir}/{dir}_idea.md"), "b\n");
        let got = ok(&mut home.plc(&["note", &name]));
        assert_eq!(got, display(&note));
    }
}

#[test]
fn relative_notes_key_is_under_the_vault() {
    let home = Home::new("add-rel");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\nnotes = notes/inbox\n");
    let dir = home.path("palace/notes/inbox");
    assert_eq!(ok(&mut home.plc(&["config", "notes"])), display(&dir));
    let out = ok(&mut home.plc(&["note", "idea.md"]));
    assert_eq!(out, display(&dir.join("idea.md")));
}

#[test]
fn relative_notes_follow_palace_dir() {
    let home = Home::new("add-env");
    let vault = home.vault("other");
    home.write(".plc/.plcrc", "notes = inbox\n");
    let mut cmd = home.plc(&["config", "notes"]);
    cmd.env("PALACE_DIR", &vault);
    assert_eq!(ok(&mut cmd), display(&vault.join("inbox")));
}

#[test]
fn absolute_notes_need_no_vault() {
    let home = Home::new("add-abs");
    home.write(".plc/.plcrc", "notes = ~/loose\nsign = isg\n");
    let dir = home.path("loose");
    assert_eq!(ok(&mut home.plc(&["config", "notes"])), display(&dir));
    let out = ok(&mut home.plc(&["no", "idea"]));
    assert_eq!(out, display(&dir.join("idea.md")));
}

#[test]
fn relative_notes_need_a_valid_vault() {
    let home = Home::new("add-novault");
    let want = format!("config: {NO_VAULT} ~/.plc/.plcrc");
    assert_eq!(fail(&mut home.plc(&["config", "notes"])), want);
    let want = format!("palace: {NO_VAULT} ~/.plc/.plcrc");
    assert_eq!(fail(&mut home.plc(&["note", "idea"])), want);

    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    fs::create_dir_all(home.path("palace")).unwrap();
    let err = fail(&mut home.plc(&["note", "idea"]));
    assert!(err.contains("has no 'notes/'"), "{err}");
    assert!(!home.path("palace/notes").exists());
}

#[test]
fn an_existing_note_is_kept() {
    let home = Home::new("add-keep");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    let note = home.write("palace/notes/triage/idea.md", "mine\n");
    for name in ["note", "add", "no"] {
        let got = ok(&mut home.plc(&[name, "idea"]));
        assert_eq!(got, display(&note));
    }
    assert_eq!(fs::read_to_string(&note).unwrap(), "mine\n");
}

#[test]
fn global_tag_and_postfix_apply() {
    let home = Home::new("add-tag");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    let out = ok(&mut home.plc(&["note", "idea", "-t", "review", "-x", "v2"]));
    assert!(out.ends_with("/notes/triage/idea+v2.md"), "{out}");
    let text = fs::read_to_string(&out).unwrap();
    assert!(text.starts_with("isg+v2 20"), "{text:?}");
    let tail = "\n\n@triage\n@review\n\nidea\n";
    assert!(text.ends_with(tail), "{text:?}");
}

#[test]
fn postfix_spaces_become_plus() {
    let home = Home::new("add-plus");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    let out = ok(&mut home.plc(&["note", "idea", "-x", " code  review "]));
    assert!(out.ends_with("/notes/triage/idea+code+review.md"), "{out}");
}

#[test]
fn bad_names_are_refused() {
    let home = Home::new("add-bad");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    fail(&mut home.plc(&["note"]));
    assert_eq!(fail(&mut home.plc(&["note", " "])), "note: empty name");
    let err = fail(&mut home.plc(&["note", "../escape"]));
    let want = "note: name must not contain a path separator: ../escape";
    assert_eq!(err, want);
    assert!(!home.path("palace/escape.md").exists());
}

#[test]
fn a_note_elsewhere_in_the_vault_is_opened() {
    let home = Home::new("add-elsewhere");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    let note = home.write("palace/notes/me/Idea.md", "mine\n");
    home.write("palace/.git/idea.md", "hidden\n");
    assert_eq!(ok(&mut home.plc(&["note", "idea"])), display(&note));
    assert_eq!(fs::read_to_string(&note).unwrap(), "mine\n");
    assert!(!home.path("palace/notes/triage/idea.md").exists());

    let out = ok(&mut home.plc(&["note", "idea", "-x", "v2"]));
    assert!(out.ends_with("/notes/triage/idea+v2.md"), "{out}");
}

#[test]
fn a_name_two_notes_share_is_refused() {
    let home = Home::new("add-twins");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    home.write("palace/notes/me/idea.md", "a\n");
    home.write("palace/notes/work/idea.md", "b\n");
    let err = fail(&mut home.plc(&["note", "idea"]));
    let want = "note: 2 notes share the name: \
                notes/me/idea.md, notes/work/idea.md";
    assert_eq!(err, want);
    assert!(!home.path("palace/notes/triage/idea.md").exists());
}
