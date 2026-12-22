//! plc — palace notes manager.
//!
//! Each subcommand creates or resolves a file in the palace vault and prints
//! its absolute path to stdout. The binary never opens an editor and is never
//! interactive: the zsh wrappers call `plc`, then open the printed path with
//! `$EDITOR` (and pipe list output through fzf where a picker is wanted).

mod cmd;
mod note;

use std::io::{self, Write as _};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use plc_core::{settings, vault as config};

use config::Palace;
use note::NoteArgs;

#[derive(Parser)]
#[command(
    name = "plc",
    version,
    about = "palace notes manager — creates files, prints their paths"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create/resolve today's (or a given date's) daily note.
    Daily(cmd::daily::DailyArgs),
    /// Create/resolve this week's (or +N/-N weeks') note.
    Weekly(cmd::weekly::WeeklyArgs),
    /// Create a timestamped snapshot note in the daily dir (or a chosen path).
    Shot(cmd::shot::ShotArgs),
    /// Create/resolve a stamped note NAME in the notes dir.
    #[command(visible_aliases = ["note", "no"])]
    Add(cmd::add::AddArgs),
    /// Create/resolve TOP.md at the vault root (the palace landing page).
    Top(NoteArgs),
    /// Manage todo notes (week-based) with a "last" pointer.
    Todo(cmd::todo::TodoArgs),
    /// Plain-text double-entry ledger: append transactions to `+ledger` notes.
    #[command(visible_alias = "lr")]
    Ledger(cmd::ledger::LedgerArgs),
    /// Render the bytes written each day as a calendar heatmap + stats.
    Stat(cmd::stat::StatArgs),
    /// Manage free-form murmur notes.
    Murmur(cmd::murmur::MurmurArgs),
    /// Create/resolve enumerated isg notes (isg0, isg1, …).
    Isg(cmd::isg::IsgArgs),
    /// List orphan notes (no outbound and no inbound links).
    Orphans(cmd::orphans::OrphansArgs),
    /// Draw the notes and their links the way `git log --graph` draws
    /// history.
    Graph(cmd::graph::GraphArgs),
    /// Check vault health and propose repairs (`--fix`).
    Doctor(cmd::doctor::DoctorArgs),
    /// Show a resolved location: the vault, or the notes dir.
    Config(cmd::config::ConfigArgs),
    /// Scaffold the canonical vault directory tree.
    Init(cmd::init::InitArgs),
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    // A postfix ends up in a filename, and a tag in a `[[…]]` wikilink, so
    // validate both before they reach the note layer.
    let flags = match &cli.cmd {
        Cmd::Daily(a) => Some(&a.note),
        Cmd::Weekly(a) => Some(&a.note),
        Cmd::Top(n) => Some(n),
        Cmd::Shot(a) => Some(&a.note),
        Cmd::Add(a) => Some(&a.note),
        Cmd::Todo(a) => Some(&a.note),
        Cmd::Murmur(a) => Some(&a.note),
        Cmd::Isg(a) => Some(&a.note),
        _ => None,
    };
    let opts = match flags.map(NoteArgs::opts).transpose() {
        Ok(opts) => opts.unwrap_or_default(),
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };

    // Note commands need a validated vault; `orphans` resolves its own root
    // (and can run without a vault when given `-r`).
    let result = match cli.cmd {
        Cmd::Daily(args) => with_palace(|p| cmd::daily::run(p, args, &opts)),
        Cmd::Weekly(args) => with_palace(|p| cmd::weekly::run(p, args, &opts)),
        Cmd::Shot(args) => cmd::shot::run(args, &opts),
        Cmd::Add(args) => cmd::add::run(args, &opts),
        Cmd::Top(_) => with_palace(|p| cmd::top::run(p, &opts)),
        Cmd::Todo(args) => with_palace(|p| cmd::todo::run(p, args, &opts)),
        Cmd::Ledger(args) => with_palace(|p| cmd::ledger::run(p, args)),
        Cmd::Stat(args) => with_palace(|p| cmd::stat::run(p, args)),
        Cmd::Murmur(args) => with_palace(|p| cmd::murmur::run(p, args, &opts)),
        Cmd::Isg(args) => with_palace(|p| cmd::isg::run(p, args, &opts)),
        Cmd::Orphans(args) => cmd::orphans::run(args),
        Cmd::Graph(args) => with_palace(|p| cmd::graph::run(p, args)),
        Cmd::Doctor(args) => cmd::doctor::run(args),
        Cmd::Config(args) => cmd::config::run(args),
        Cmd::Init(args) => cmd::init::run(args),
    };

    match result {
        Ok(out) => {
            if out.is_empty() {
                return ExitCode::SUCCESS;
            }
            // A pager or `head` closing the pipe early is not a failure.
            match writeln!(io::stdout().lock(), "{out}") {
                Err(e) if e.kind() != io::ErrorKind::BrokenPipe => {
                    eprintln!("plc: {e}");
                    ExitCode::from(1)
                }
                _ => ExitCode::SUCCESS,
            }
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

/// Resolve the vault, then run `f` against it. Centralizes the vault
/// validation shared by every note-creating command.
fn with_palace<F>(f: F) -> Result<String, String>
where
    F: FnOnce(&Palace) -> Result<String, String>,
{
    let palace = Palace::resolve()?;
    f(&palace)
}
