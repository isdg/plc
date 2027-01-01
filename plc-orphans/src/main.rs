//! `plc orphans` — a plugin that lists the .md notes with no outbound
//! `[[link]]` and no inbound link from another note.
//!
//! It searches `<vault>/notes`; an explicit `-r DIR` searches any directory
//! and needs no vault.

mod report;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;

const HELP: &str = include_str!("help/orphans.txt");

#[derive(Parser)]
#[command(
    name = "plc-orphans",
    bin_name = "plc orphans",
    version,
    override_help = HELP
)]
struct Cli {
    /// Search root (default: <vault>/notes).
    #[arg(short = 'r', long = "root", value_name = "DIR")]
    root: Option<PathBuf>,
    /// Show mtime + size next to each path.
    #[arg(short = 'v', long = "verbose")]
    verbose: bool,
    /// List instead the notes no link leads to that others name in prose.
    #[arg(short = 'm', long = "mentions")]
    mentions: bool,
}

fn main() -> ExitCode {
    plc_plugin::run("orphans", |ctx| {
        let cli = Cli::parse();
        let root = match cli.root {
            Some(root) => root,
            None => ctx.vault()?.join("notes"),
        };
        let shown = root.to_string_lossy();
        report::report(&root, &shown, cli.verbose, cli.mentions)
    })
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_page_is_that_of_the_command() {
        let pages = [("plc orphans", HELP)];
        plc_cli::help::check(&Cli::command(), "plc orphans", &pages);
    }
}
