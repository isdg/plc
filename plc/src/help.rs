//! The help pages of plc, in `help/`. The kinds of note share one for each
//! way they are named.

use std::path::Path;
use std::sync::LazyLock;

use clap::Command;
use plc_cli::help::{self, Pages};
use plc_core::kind::{Kind, Naming, NOTE};
use plc_core::notes;
use plc_core::plugins::is_off;

use crate::cmd::kind;

macro_rules! pages {
    ($($command:literal: $file:literal,)*) => {
        &[$(($command, include_str!(concat!("help/", $file, ".txt")))),*]
    };
}

/// Each command that is no kind of note, as typed, with its page; `{kinds}`
/// in one is a line of its own.
/// What is of a plugin that is off is left out of them.
const PAGES: &Pages = pages! {
    "plc": "plc",
    "plc daily": "daily",
    "plc weekly": "weekly",
    "plc shot": "shot",
    "plc note": "note",
    "plc stat": "stat",
    "plc recent": "recent",
    "plc links": "links",
    "plc mv": "mv",
    "plc config": "config",
    "plc doctor": "doctor",
    "plc init": "init",
    "plc plugin": "plugin",
    "plc plugin enable": "plugin-enable",
    "plc plugin disable": "plugin-disable",
};

/// Each command, as typed, with its page.
pub fn pages() -> &'static Pages {
    static ALL: LazyLock<Vec<(&str, &str)>> = LazyLock::new(|| {
        let leak = |text: String| -> &'static str { text.leak() };
        let has = |kind: &&Kind| {
            !matches!(kind.naming, Naming::Dated(_)) && **kind != NOTE
        };
        let kinds: Vec<&Kind> = kind::all().iter().filter(has).collect();
        let dated: Vec<&Kind> = kind::all()
            .iter()
            .filter(|kind| matches!(kind.naming, Naming::Dated(_)))
            .collect();
        let own = PAGES.iter().map(|(command, page)| {
            let page = match *command {
                "plc" => of_those_on(page),
                "plc recent" => page
                    .replace("{dated}\n", &(types(&dated) + &shots(&dated)))
                    .replace("{kinds}\n", &types(&kinds)),
                "plc config" => {
                    of_those_on(page).replace("{kinds}\n", &keys(&kinds))
                }
                _ => return (*command, *page),
            };
            (*command, leak(page))
        });
        let of_kinds = kinds.iter().filter_map(|kind| {
            Some((leak(format!("plc {}", kind.name)), leak(of_kind(kind)?)))
        });
        own.chain(of_kinds).collect()
    });
    &ALL
}

/// The page of `plc <kind>`, `{k}` in it the name.
fn of_kind(kind: &Kind) -> Option<String> {
    let page = match kind.naming {
        Naming::Given => include_str!("help/given.txt"),
        Naming::Week => include_str!("help/week.txt"),
        Naming::Index => include_str!("help/index.txt"),
        Naming::One(_) => include_str!("help/one.txt"),
        Naming::Dated(_) | Naming::Own => return None,
    };
    let file = match kind.naming {
        Naming::One(file) => file,
        _ => "",
    };
    let place = match file.contains('/') {
        true => "in the vault",
        false => "at the vault's root",
    };
    let stem = notes::stem(Path::new(file)).unwrap_or_default();
    let title = format!("PLC {}", kind.name.to_uppercase());
    let rule = "=".repeat(title.len());
    let lines = page
        .replace("{k}", kind.name)
        .replace("{file}", file)
        .replace("{place}", place)
        .replace("{stem}", stem);
    let lines = lines.lines().map(|line| match line.split_once(" # ") {
        Some((command, what)) => {
            let below = format!("{:32}# ", "");
            fitted(&format!("{command:<31} # {what}"), &below)
        }
        None if line.starts_with(' ') => fitted(line, &" ".repeat(22)),
        None => fitted(line, ""),
    });
    Some(format!("{title}\n{rule}\n\n{}", lines.collect::<String>()))
}

/// `line` broken to 80 columns, as a long name may need, what is past them
/// led by `below`.
fn fitted(line: &str, below: &str) -> String {
    let at = line.get(..=80).and_then(|cut| cut.rfind(' '));
    match at.filter(|at| *at > below.len()) {
        Some(at) => {
            let rest = format!("{below}{}", &line[at + 1..]);
            format!("{}\n{}", &line[..at], fitted(&rest, below))
        }
        None => format!("{line}\n"),
    }
}

/// The types of `plc recent` that `kinds` are, three to a line but for one
/// of a single note, named by its file.
fn types(kinds: &[&Kind]) -> String {
    let (many, one): (Vec<&Kind>, Vec<&Kind>) =
        kinds.iter().partition(|kind| kind.has_dir());
    let ones = one.iter().map(|kind| match kind.naming {
        Naming::One(file) => format!("    {:<17} {file}.\n", kind.code),
        _ => String::new(),
    });
    let rows = many.chunks(3).map(|kinds| {
        let codes: Vec<_> = kinds.iter().map(|kind| kind.code).collect();
        let names: Vec<_> = kinds.iter().map(|kind| kind.name).collect();
        let names = match names.split_last() {
            Some((last, rest)) if !rest.is_empty() => {
                format!("{} or {last}", rest.join(", "))
            }
            _ => names.concat(),
        };
        let article = match names.starts_with(['a', 'e', 'i', 'o', 'u']) {
            true => "An",
            false => "A",
        };
        format!("    {:<17} {article} {names} note.\n", codes.join("  "))
    });
    rows.chain(ones).collect()
}

/// The types of `plc recent` that the shots into notes of `kinds` are.
fn shots(kinds: &[&Kind]) -> String {
    let codes: Vec<_> =
        kinds.iter().filter_map(|kind| Some(kind.shots?.code)).collect();
    let what = match codes.len() {
        0 => return String::new(),
        1 => "A shot into one, with its first line of text.",
        _ => "A shot, or a weekly one, with its first line of text.",
    };
    format!("    {:<17} {what}\n", codes.join("  "))
}

/// `page` less the lines that start with a plugin that is off.
fn of_those_on(page: &str) -> String {
    let is_on = |line: &&str| {
        let first = line.split_whitespace().next().unwrap_or_default();
        cfg!(test) || !(line.starts_with("    ") && is_off(first))
    };
    page.split_inclusive('\n').filter(is_on).collect()
}

/// The keys of `plc config` that `kinds` are.
fn keys(kinds: &[&Kind]) -> String {
    let many = kinds.iter().filter(|kind| kind.has_dir());
    let rows = many.map(|Kind { name, .. }| {
        let (first, rest) = name.split_at(1);
        let first = first.to_uppercase();
        format!("    {name:<17} {first}{rest} notes.\n")
    });
    rows.collect()
}

/// `plc` with its pages as `-h` and `--help`, and `plugins`, each a name
/// and a path, listed on the first.
pub fn with_pages(plc: Command, plugins: &[(String, String)]) -> Command {
    let plc = help::with_pages(plc, "plc", pages());
    let Some(first) =
        help::page(pages(), "plc").filter(|_| !plugins.is_empty())
    else {
        return plc;
    };
    let rows = plugins
        .iter()
        .map(|(name, path)| format!("    {name:<17} {path}\n"))
        .collect::<String>();
    plc.override_help(format!("{first}\nPLUGINS\n\n{rows}"))
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn pages_are_those_of_the_commands() {
        help::check(&crate::Cli::command(), "plc", pages());
    }

    #[test]
    fn each_code_is_listed_as_a_word() {
        let page = help::page(pages(), "plc recent").unwrap();
        let (_, types) = page.split_once("TYPES").unwrap();
        for kind in kind::all() {
            let code = kind.code;
            assert!(types.split_whitespace().any(|w| w == code), "{code}");
        }
    }

    #[test]
    fn a_page_keeps_its_columns_for_any_name() {
        let (code, naming) = ("ig", Naming::Index);
        let kind = |name| Kind { name, code, naming, ..NOTE };
        let page = of_kind(&kind("experiment")).unwrap();
        assert!(page.starts_with("PLC EXPERIMENT\n==============\n\n"));
        let (pad, page) = (" ".repeat(32), format!("\n{page}"));
        for lines in [
            "\n    > plc experiment            # the last one\n".to_string(),
            format!("experiment4a, then\n{pad}# experiment4b\n"),
        ] {
            assert!(page.contains(&lines), "{page}");
        }
        assert!(page.lines().all(|l| l.len() <= 80), "{page}");
        let long = "x".repeat(90);
        assert_eq!(fitted(&long, ""), format!("{long}\n"));
        let (a, b) = (kind("recipe"), kind("idea"));
        assert_eq!(types(&[&a]), "    ig                A recipe note.\n");
        let want = "    ig  ig            An idea or recipe note.\n";
        assert_eq!(types(&[&b, &a]), want);
        assert_eq!(keys(&[&a]), "    recipe            Recipe notes.\n");
        assert_eq!(types(&[]), "");
    }
}
