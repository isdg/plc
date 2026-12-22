//! The help pages, laid out by hand: clap neither groups flags nor aligns
//! what they take. Tests hold them to the commands and flags there are.

use clap::Command;

macro_rules! pages {
    ($($command:literal: $file:literal,)*) => {
        &[$(($command, include_str!(concat!("help/", $file, ".txt")))),*]
    };
}

/// Each command, as typed, with its page.
const PAGES: &[(&str, &str)] = pages! {
    "plc": "plc",
    "plc daily": "daily",
    "plc weekly": "weekly",
    "plc shot": "shot",
    "plc todo": "todo",
    "plc add": "add",
    "plc murmur": "murmur",
    "plc isg": "isg",
    "plc top": "top",
    "plc stat": "stat",
    "plc graph": "graph",
    "plc orphans": "orphans",
    "plc config": "config",
    "plc doctor": "doctor",
    "plc init": "init",
    "plc plugin": "plugin",
    "plc plugin enable": "plugin-enable",
    "plc plugin disable": "plugin-disable",
    "plc ledger": "ledger",
    "plc ledger add": "ledger-add",
    "plc ledger edit": "ledger-edit",
    "plc ledger undo": "ledger-undo",
    "plc ledger rm": "ledger-rm",
    "plc ledger report": "ledger-report",
    "plc ledger reg": "ledger-reg",
    "plc ledger balance": "ledger-balance",
    "plc ledger last": "ledger-last",
    "plc ledger stat": "ledger-stat",
    "plc ledger account": "ledger-account",
    "plc ledger check": "ledger-check",
    "plc ledger fmt": "ledger-fmt",
};

fn page(command: &str) -> Option<&'static str> {
    PAGES.iter().find(|(name, _)| *name == command).map(|(_, page)| *page)
}

/// `plc` with its pages as `-h` and `--help`, and `plugins`, each a name
/// and a path, listed on the first.
pub fn with_pages(plc: Command, plugins: &[(String, String)]) -> Command {
    let plc = set_pages(plc, "plc");
    let Some(first) = page("plc").filter(|_| !plugins.is_empty()) else {
        return plc;
    };
    let rows = plugins
        .iter()
        .map(|(name, path)| format!("    {name:<17} {path}\n"))
        .collect::<String>();
    plc.override_help(format!("{first}\nPLUGINS\n\n{rows}"))
}

fn set_pages(command: Command, name: &str) -> Command {
    let command = command.mut_subcommands(|sub| {
        let name = format!("{name} {}", sub.get_name());
        set_pages(sub, &name)
    });
    match page(name) {
        Some(page) => command.override_help(page),
        None => command,
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;
    use crate::Cli;

    /// Each command, as typed.
    fn commands() -> Vec<(String, Command)> {
        fn walk(name: String, c: &Command, all: &mut Vec<(String, Command)>) {
            for sub in c.get_subcommands() {
                walk(format!("{name} {}", sub.get_name()), sub, all);
            }
            all.push((name, c.clone()));
        }
        let mut all = Vec::new();
        walk("plc".into(), &Cli::command(), &mut all);
        all
    }

    /// The commands that have a page, with it.
    fn paged() -> Vec<(String, Command, &'static str)> {
        let paged = |(name, c): (String, Command)| {
            let page = page(&name)?;
            Some((name, c, page))
        };
        commands().into_iter().filter_map(paged).collect()
    }

    /// Whether a line of `page` starts with `entry`, as a flag's or a
    /// command's does.
    fn lists(page: &str, entry: &str) -> bool {
        page.lines().any(|line| {
            let rest = line.trim_start().strip_prefix(entry);
            rest.is_some_and(|r| r.is_empty() || r.starts_with(' '))
        })
    }

    #[test]
    fn every_command_has_a_page_and_every_page_a_command() {
        let mut names: Vec<_> =
            commands().into_iter().map(|(name, _)| name).collect();
        let mut pages: Vec<_> = PAGES.iter().map(|(name, _)| *name).collect();
        names.sort();
        pages.sort();
        assert_eq!(names, pages);
    }

    #[test]
    fn a_page_is_titled_by_its_command() {
        for (name, page) in PAGES {
            let title = name.to_uppercase();
            let rule = "=".repeat(title.len());
            let head = format!("{title}\n{rule}\n\n");
            assert!(page.starts_with(&head), "{name}:\n{page}");
        }
    }

    #[test]
    fn every_flag_command_and_value_is_on_its_page() {
        for (name, command, page) in paged() {
            for arg in command.get_arguments() {
                if let Some(long) = arg.get_long() {
                    let entry = match arg.get_short() {
                        Some(short) => format!("-{short}, --{long}"),
                        None => format!("--{long}"),
                    };
                    assert!(lists(page, &entry), "{name}: no {entry}");
                }
                if !arg.get_action().takes_values() {
                    continue;
                }
                for value in arg.get_possible_values() {
                    let value = value.get_name();
                    assert!(page.contains(value), "{name}: no {value}");
                }
            }
            for sub in command.get_subcommands() {
                let sub = sub.get_name();
                assert!(lists(page, sub), "{name}: no {sub}");
            }
        }
    }

    #[test]
    fn a_page_lists_no_flag_there_is_not() {
        for (name, command, page) in paged() {
            for line in page.lines().map(str::trim_start) {
                if !line.starts_with('-') {
                    continue;
                }
                let mut words = line.split_whitespace().take(2);
                let Some(long) = words.find_map(|w| w.strip_prefix("--"))
                else {
                    continue;
                };
                let mut flags =
                    command.get_arguments().filter_map(|a| a.get_long());
                let known = ["help", "version"].contains(&long)
                    || flags.any(|flag| flag == long);
                assert!(known, "{name}: {line}");
            }
        }
    }

    #[test]
    fn a_page_fits_80_columns_and_a_screen() {
        for (name, page) in PAGES {
            for line in page.lines() {
                assert!(line.chars().count() <= 80, "{name}: {line}");
                assert_eq!(line, line.trim_end(), "{name}");
            }
            assert!(page.lines().count() <= 50, "{name}");
        }
    }
}
