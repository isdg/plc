//! End to end: `plc todo` and `plc isg` list with `-l`, mark the last note
//! with `-L NAME`, and open it with `--last`, as with no flag.

mod common;

use std::fs::File;
use std::time::{Duration, SystemTime};

use common::{display, fail, ok, Home};

fn with_vault(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.kinds();
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    home
}

#[test]
fn todo_lists_marks_and_opens_the_last() {
    let home = with_vault("last-todo");
    let dir = "palace/notes/management/todo";
    home.write(&format!("{dir}/todo-2026-W01.md"), "a\n");
    let new = ok(&mut home.plc(&["todo", "-n"]));
    let mark = ok(&mut home.plc(&["todo", "-L", "todo-2026-W01"]));
    assert_eq!(mark, "Marked as last: todo-2026-W01.md");
    let list = ok(&mut home.plc(&["todo", "-l"]));
    assert!(list.contains("* todo-2026-W01.md"), "{list}");
    let last = ok(&mut home.plc(&["todo", "--last"]));
    assert_eq!(last, ok(&mut home.plc(&["todo"])));
    assert!(last.ends_with("todo-2026-W01.md") && last != new, "{last}");
    let err = fail(&mut home.plc(&["todo", "-L", "nope"]));
    assert_eq!(err, "todo: no such note: nope.md");
    assert_eq!(ok(&mut home.plc(&["todo", "todo-2026-W01"])), last);
    let name = new.rsplit('/').next().unwrap();
    assert_eq!(ok(&mut home.plc(&["todo", name])), new);
    assert_eq!(ok(&mut home.plc(&["todo"])), new);
    assert!(fail(&mut home.plc(&["todo", "nope"])).contains("no such note"));
    let err = fail(&mut home.plc(&["todo", "-n", "-f"]));
    assert!(err.contains("unexpected argument '-f'"), "{err}");
    let old = fail(&mut home.plc(&["do", "-n"]));
    assert!(old.contains("unrecognized subcommand 'do'"), "{old}");
}

#[test]
fn with_no_pointer_the_last_todo_is_of_the_latest_week() {
    let home = with_vault("last-todo-none");
    let err = fail(&mut home.plc(&["todo"]));
    assert_eq!(err, "todo: no todo notes yet. Run 'plc todo -n' first.");
    let dir = "palace/notes/management/todo";
    let new = home.write(&format!("{dir}/todo-2026-W02.md"), "b\n");
    home.write(&format!("{dir}/todo-2025-W50.md"), "a\n");
    home.write(&format!("{dir}/x.md"), "x\n");
    assert_eq!(ok(&mut home.plc(&["todo"])), display(&new));
    // Opened as the last, it is not marked: a later week still takes over.
    assert!(!home.path(".plc/palace/last-todo").exists());
    home.write(".plc/palace/last-todo", "todo-2024-W01.md\n");
    assert_eq!(ok(&mut home.plc(&["todo"])), display(&new));
    let list = ok(&mut home.plc(&["todo", "-l"]));
    assert!(list.contains("* todo-2026-W02.md"), "{list}");
}

#[test]
fn isg_marks_and_opens_the_last() {
    let home = with_vault("last-isg");
    let first = ok(&mut home.plc(&["isg", "-n"]));
    let second = ok(&mut home.plc(&["isg", "-n"]));
    assert_eq!(ok(&mut home.plc(&["isg", "--last"])), second);
    let mark = ok(&mut home.plc(&["isg", "-L", "isg0"]));
    assert_eq!(mark, "Marked as last: isg0.md");
    assert_eq!(ok(&mut home.plc(&["isg", "--last"])), first);
    assert_eq!(ok(&mut home.plc(&["isg"])), first);
    let list = ok(&mut home.plc(&["isg", "-l"]));
    assert!(list.contains("* isg0.md"), "{list}");
    assert!(list.contains("    isg1.md"), "{list}");
    assert!(fail(&mut home.plc(&["isg", "-L", "isg9"])).contains("no such"));
    assert!(fail(&mut home.plc(&["isg", "--last", "-n"])).contains("cannot"));
}

#[test]
fn todo_lists_the_note_changed_last_first() {
    let home = with_vault("last-todo-order");
    let now = SystemTime::now();
    for (name, hours) in [("todo-2026-W01", 1), ("todo-2026-W02", 2), ("x", 3)]
    {
        let rel = format!("palace/notes/management/todo/{name}.md");
        let note = File::options().write(true).open(home.write(&rel, "a\n"));
        let changed = now - Duration::from_secs(hours * 3600);
        note.unwrap().set_modified(changed).unwrap();
    }
    let list = home.plc(&["todo", "-l"]).output().unwrap().stdout;
    assert_eq!(
        String::from_utf8(list).unwrap(),
        "    todo-2026-W01.md\n  * todo-2026-W02.md\n    x.md\n"
    );
}

#[test]
fn a_new_todo_is_the_last_with_its_postfix_too() {
    let home = with_vault("last-todo-postfix");
    let plain = ok(&mut home.plc(&["todo", "-n"]));
    for postfix in ["b", "a"] {
        let new = ok(&mut home.plc(&["todo", "-n", "-x", postfix]));
        assert_ne!(new, plain);
        assert_eq!(ok(&mut home.plc(&["todo"])), new);
    }
}

#[test]
fn a_name_is_a_note_of_the_kind() {
    let home = with_vault("last-escape");
    home.write("palace/notes/management/weekly/2026-W01.md", "a\n");
    home.write("palace/notes/me/writing/murmur/idea.md", "a\n");
    ok(&mut home.plc(&["isg", "-n"]));
    ok(&mut home.plc(&["todo", "-n"]));
    let last = [["isg"], ["todo"]].map(|args| ok(&mut home.plc(&args)));
    let what = "name must not contain a path separator";
    for (args, name) in [
        (&["isg"][..], "../murmur/idea"),
        (&["isg", "-L"], "../murmur/idea"),
        (&["todo", "-L"], "../weekly/2026-W01.md"),
    ] {
        let err = fail(&mut home.plc(&[args, &[name]].concat()));
        assert_eq!(err, format!("{}: {what}: {name}", args[0]));
    }
    assert_eq!(fail(&mut home.plc(&["todo", "-L", " "])), "todo: empty name");
    assert_eq!([["isg"], ["todo"]].map(|a| ok(&mut home.plc(&a))), last);
}

#[test]
fn a_last_note_outside_the_dir_is_stale() {
    let home = with_vault("last-outside");
    home.write("palace/notes/management/weekly/2026-W01.md", "a\n");
    home.write("palace/notes/me/writing/murmur/idea.md", "a\n");
    for (kind, last) in
        [("todo", "../weekly/2026-W01.md"), ("isg", "../murmur/idea.md")]
    {
        let made = ok(&mut home.plc(&[kind, "-n"]));
        home.write(&format!(".plc/palace/last-{kind}"), &format!("{last}\n"));
        assert_eq!(ok(&mut home.plc(&[kind])), made);
    }
}
