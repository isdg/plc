//! Help pages laid out by hand: clap neither groups flags nor aligns what
//! they take. [`check`] holds them to the commands and flags there are.

use clap::Command;

/// Each command, as typed, with its page.
pub type Pages = [(&'static str, &'static str)];

/// The page of `command`, as typed.
pub fn page(pages: &Pages, command: &str) -> Option<&'static str> {
    pages.iter().find(|(name, _)| *name == command).map(|(_, page)| *page)
}

/// `command`, typed as `name`, with `pages` as the `-h` and `--help` of it
/// and of its subcommands.
pub fn with_pages(command: Command, name: &str, pages: &Pages) -> Command {
    let command = command.mut_subcommands(|sub| {
        let name = format!("{name} {}", sub.get_name());
        with_pages(sub, &name, pages)
    });
    match page(pages, name) {
        Some(page) => command.override_help(page),
        None => command,
    }
}

/// For tests: panics unless `pages` are those of `command`, typed as `name`,
/// and of its subcommands, each listing just the commands, flags and values
/// there are, on one screen of 80 columns.
pub fn check(command: &Command, name: &str, pages: &Pages) {
    let commands = walk(name, command);
    let mut names: Vec<_> = commands.iter().map(|(n, _)| n.as_str()).collect();
    let mut paged: Vec<_> = pages.iter().map(|(n, _)| *n).collect();
    names.sort();
    paged.sort();
    assert_eq!(names, paged, "commands, and those with a page");
    for (name, command) in &commands {
        let page = page(pages, name).expect("a page");
        check_layout(name, page);
        check_lists_all(name, command, page);
        check_lists_no_more(name, command, page);
    }
}

/// `command` and the commands under it, each as typed.
fn walk<'a>(name: &str, command: &'a Command) -> Vec<(String, &'a Command)> {
    let mut all = vec![(name.to_string(), command)];
    for sub in command.get_subcommands() {
        all.extend(walk(&format!("{name} {}", sub.get_name()), sub));
    }
    all
}

fn check_layout(name: &str, page: &str) {
    let title = name.to_uppercase();
    let rule = "=".repeat(title.len());
    let head = format!("{title}\n{rule}\n\n");
    assert!(page.starts_with(&head), "{name}: no title:\n{page}");
    for line in page.lines() {
        assert!(line.chars().count() <= 80, "{name}: {line}");
        assert_eq!(line, line.trim_end(), "{name}");
    }
    assert!(page.lines().count() <= 50, "{name}: over a screen");
}

fn check_lists_all(name: &str, command: &Command, page: &str) {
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

fn check_lists_no_more(name: &str, command: &Command, page: &str) {
    for line in page.lines().map(str::trim_start) {
        if !line.starts_with('-') {
            continue;
        }
        let mut words = line.split_whitespace().take(2);
        let Some(long) = words.find_map(|w| w.strip_prefix("--")) else {
            continue;
        };
        let mut flags = command.get_arguments().filter_map(|a| a.get_long());
        let known = ["help", "version"].contains(&long)
            || flags.any(|flag| flag == long);
        assert!(known, "{name}: no such flag: {line}");
    }
}

/// Whether a line of `page` starts with `entry`, as a flag's or a
/// command's does.
fn lists(page: &str, entry: &str) -> bool {
    page.lines().any(|line| {
        let rest = line.trim_start().strip_prefix(entry);
        rest.is_some_and(|r| r.is_empty() || r.starts_with(' '))
    })
}

#[cfg(test)]
mod tests {
    use clap::Arg;

    use super::*;

    const X: &str = "X\n=\n\n    y\n    -a, --all\n";
    const Y: &str = "X Y\n===\n\n    --by   day or week\n";

    fn command() -> Command {
        let all = Arg::new("all").short('a').long("all").num_args(0);
        let by = Arg::new("by").long("by").value_parser(["day", "week"]);
        Command::new("x").arg(all).subcommand(Command::new("y").arg(by))
    }

    fn holds(pages: &'static Pages) -> bool {
        std::panic::catch_unwind(|| check(&command(), "x", pages)).is_ok()
    }

    #[test]
    fn check_finds_what_is_missing_and_what_is_not_there() {
        assert!(holds(&[("x", X), ("x y", Y)]));
        for pages in [
            &[("x", X)][..],
            &[("x", X), ("x y", Y), ("x z", Y)],
            &[("x", "X\n=\n\n    y\n"), ("x y", Y)],
            &[("x", "X\n=\n\n    -a, --all\n"), ("x y", Y)],
            &[("x", "X\n=\n\n    y\n    -a, --all\n    --no\n"), ("x y", Y)],
            &[("x", X), ("x y", "X Y\n===\n\n    --by   day\n")],
            &[("x", X), ("x y", "Y\n=\n\n    --by   day or week\n")],
        ] {
            assert!(!holds(pages), "{pages:?}");
        }
    }

    #[test]
    fn each_command_prints_its_page() {
        let mut x = with_pages(command(), "x", &[("x", X), ("x y", Y)]);
        assert_eq!(x.render_help().to_string(), X);
        let y = x.find_subcommand_mut("y").unwrap();
        assert_eq!(y.render_long_help().to_string(), Y);
    }
}
