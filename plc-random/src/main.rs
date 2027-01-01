//! `plc random` — a plugin that prints the path of a note picked at random.

use std::process::ExitCode;

use clap::Parser;

const HELP: &str = include_str!("help/random.txt");

#[derive(Parser)]
#[command(
    name = "plc-random",
    bin_name = "plc random",
    version,
    override_help = HELP
)]
struct Cli {
    /// Only a note of this kind.
    #[arg(short = 'k', long = "kind", value_name = "KIND")]
    kind: Option<String>,
}

fn main() -> ExitCode {
    plc_plugin::run("random", |ctx| {
        let kind = Cli::parse().kind;
        let notes = ctx.notes(kind.as_deref())?;
        let note = fastrand::choice(&notes).ok_or_else(|| match &kind {
            Some(kind) => format!("no notes of kind {kind} yet"),
            None => "no notes yet".to_string(),
        })?;
        Ok(note.display().to_string())
    })
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_page_is_that_of_the_command() {
        let pages = [("plc random", HELP)];
        plc_cli::help::check(&Cli::command(), "plc random", &pages);
    }
}
