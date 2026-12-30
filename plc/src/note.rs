//! The flags of the note commands, over the note writing of `plc_core`.

pub use plc_core::note::*;

/// The flags of every command that creates a note.
#[derive(clap::Args, Default)]
pub struct NoteArgs {
    /// Append a postfix to the created note's filename, before the extension
    /// (e.g. `--postfix review` → `2026-07-14T20.28+review.md`).
    #[arg(short = 'x', long = "postfix", value_name = "TEXT")]
    pub postfix: Option<String>,
    /// Seed an extra `@TAG` wikilink line into the new note's body (e.g.
    /// `--tag review`). Only under a stamp, so not with
    /// `shot --no-header`.
    #[arg(short = 't', long = "tag", value_name = "TAG")]
    pub tag: Option<String>,
}

/// Have the flags of [`NoteArgs`] go with `--new` alone, in a command that
/// opens notes too: for its `mut_args`.
pub fn only_new(arg: clap::Arg) -> clap::Arg {
    match arg.get_id().as_str() {
        // clap waives a requirement that conflicts with a flag given.
        "postfix" | "tag" => arg
            .requires("new")
            .conflicts_with_all(["list", "mark", "last"]),
        _ => arg,
    }
}

impl NoteArgs {
    pub fn opts(&self) -> Result<NoteOpts, String> {
        NoteOpts::new(self.postfix.clone(), self.tag.clone())
    }
}
