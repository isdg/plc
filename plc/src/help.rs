//! The help pages of plc, in `help/`.

use clap::Command;
use plc_cli::help::{self, Pages};

macro_rules! pages {
    ($($command:literal: $file:literal,)*) => {
        &[$(($command, include_str!(concat!("help/", $file, ".txt")))),*]
    };
}

/// Each command, as typed, with its page.
const PAGES: &Pages = pages! {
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

/// `plc` with its pages as `-h` and `--help`, and `plugins`, each a name
/// and a path, listed on the first.
pub fn with_pages(plc: Command, plugins: &[(String, String)]) -> Command {
    let plc = help::with_pages(plc, "plc", PAGES);
    let Some(first) =
        help::page(PAGES, "plc").filter(|_| !plugins.is_empty())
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
        help::check(&crate::Cli::command(), "plc", PAGES);
    }
}
