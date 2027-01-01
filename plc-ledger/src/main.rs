//! `plc ledger` — a plugin that keeps double-entry ledgers in the vault.

mod commands;
mod config;
mod place;

use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches};
use plc_cli::help::{self, Pages};
use plc_core::vault::Palace;
use plc_plugin::Plugin;

use commands::Cli;

const NAME: &str = "plc ledger";

/// Each command, as typed, with its page.
const PAGES: &Pages = &[
    ("plc ledger", include_str!("help/ledger.txt")),
    ("plc ledger add", include_str!("help/add.txt")),
    ("plc ledger edit", include_str!("help/edit.txt")),
    ("plc ledger undo", include_str!("help/undo.txt")),
    ("plc ledger rm", include_str!("help/rm.txt")),
    ("plc ledger report", include_str!("help/report.txt")),
    ("plc ledger reg", include_str!("help/reg.txt")),
    ("plc ledger balance", include_str!("help/balance.txt")),
    ("plc ledger last", include_str!("help/last.txt")),
    ("plc ledger stat", include_str!("help/stat.txt")),
    ("plc ledger account", include_str!("help/account.txt")),
    ("plc ledger check", include_str!("help/check.txt")),
    ("plc ledger fmt", include_str!("help/fmt.txt")),
];

fn main() -> ExitCode {
    let ledger = Plugin::new("ledger")
        .kind(place::LEDGER, "lr")
        .doctor(|_, fix| commands::doctor(&Palace::resolve()?, fix));
    ledger.run(|_| {
        let matches =
            help::with_pages(Cli::command(), NAME, PAGES).get_matches();
        let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
        commands::run(&Palace::resolve()?, cli)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_those_of_the_commands() {
        help::check(&Cli::command(), NAME, PAGES);
    }
}
