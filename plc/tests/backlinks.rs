//! End to end: `plc links` on a small vault.

mod common;

use chrono::{Local, NaiveDateTime, TimeZone};
use common::{display, fail, ok, Home};

fn stamp(time: &str) -> String {
    let time = NaiveDateTime::parse_from_str(time, "%Y-%m-%d %H:%M").unwrap();
    let at = Local.from_local_datetime(&time).unwrap();
    at.format("ada %Y-%m-%d %H:%M:%S %z").to_string()
}

fn sample(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = ada\n");
    home.write("palace/notes/triage/idea.md", "");
    home.write("palace/notes/triage/alone.md", "");
    let (head, shot) = (stamp("2026-12-23 08:00"), stamp("2026-12-23 11:42"));
    let daily = format!(
        "{head}\n\n@daily\n\n- tea\n- the @idea again,\n  and @idea\n\n\
         {shot}\n\n@review\n\nAda likes\n[[idea|it]]\n"
    );
    let day = "palace/notes/management/daily/2026/12/2026-12-23.md";
    home.write(day, &daily);
    let old = "palace/notes/projects/2026-12-01.md";
    home.write(old, "from @idea\n");
    home
}

#[test]
fn each_passage_is_listed_the_last_first() {
    let home = sample("links-list");
    let want = "2026-12-23 11:42  dl  2026-12-23\n    Ada likes\n    \
                [[idea|it]]\n\n\
                2026-12-23 08:00  dl  2026-12-23\n    - the @idea again,\n    \
                and @idea\n\n\
                2026-12-01        --  projects/2026-12-01\n    from @idea";
    for name in ["idea", "@Idea", "idea.md", "triage/idea"] {
        assert_eq!(ok(&mut home.plc(&["links", name])), want, "{name}");
    }
    let want = "2026-12-23 11:42  dl  2026-12-23\n    @review\n    \
                Ada likes\n    [[idea|it]]";
    assert_eq!(ok(&mut home.plc(&["links", "review"])), want);
}

#[test]
fn tsv_has_the_path_and_line() {
    let home = sample("links-tsv");
    let got = ok(&mut home.plc(&["links", "idea", "-f", "tsv"]));
    let day = "palace/notes/management/daily/2026/12/2026-12-23.md";
    let day = display(&home.path(day));
    let want = format!(
        "2026-12-23 08:00\tdl\t2026-12-23\t{day}\t6\t\
         - the @idea again, and @idea"
    );
    assert_eq!(got.lines().nth(1), Some(want.as_str()));
}

#[test]
fn a_note_with_no_link_is_not_an_error_but_no_note_is() {
    let home = sample("links-none");
    assert_eq!(ok(&mut home.plc(&["links", "alone"])), "");
    let err = fail(&mut home.plc(&["links", "gone"]));
    assert_eq!(err, "links: no note or link is named gone");
}
