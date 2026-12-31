//! `plc <kind>` — a command for each kind of note in [`KINDS`] but the dated
//! ones, `plc daily` and `plc weekly`, whose commands read dates.

use clap::error::ErrorKind;
use clap::{ArgMatches, Args, Command, Error, FromArgMatches, Subcommand};
use plc_core::kind::{Kind, Naming, KINDS, NOTE};

use crate::cmd::named::{self, NamedArgs};
use crate::note::{NoteArgs, NoteOpts};

pub struct KindCmd {
    kind: &'static Kind,
    args: NamedArgs,
}

impl KindCmd {
    pub fn note(&self) -> &NoteArgs {
        &self.args.note
    }

    pub fn run(self, opts: &NoteOpts) -> Result<String, String> {
        named::run(self.kind, self.args, opts)
    }
}

/// The kinds with a command here.
fn kinds() -> impl Iterator<Item = &'static Kind> {
    KINDS.iter().filter(|kind| kind.naming == Naming::Given)
}

fn command(kind: &'static Kind) -> Command {
    let command =
        Command::new(kind.name).visible_aliases(kind.aliases.iter().copied());
    let command = NamedArgs::augment_args(command);
    if *kind != NOTE {
        return command;
    }
    let or = ["new", "list", "last"];
    command.mut_arg("name", |name| name.required_unless_present_any(or))
}

impl Subcommand for KindCmd {
    fn augment_subcommands(cmd: Command) -> Command {
        kinds().fold(cmd, |cmd, kind| cmd.subcommand(command(kind)))
    }

    fn augment_subcommands_for_update(cmd: Command) -> Command {
        Self::augment_subcommands(cmd)
    }

    fn has_subcommand(name: &str) -> bool {
        kinds().any(|kind| kind.name == name)
    }
}

impl FromArgMatches for KindCmd {
    fn from_arg_matches(matches: &ArgMatches) -> Result<KindCmd, Error> {
        let given = matches.subcommand();
        given
            .and_then(|(name, matches)| {
                let kind = kinds().find(|kind| kind.name == name)?;
                Some((kind, matches))
            })
            .ok_or_else(|| Error::new(ErrorKind::InvalidSubcommand))
            .and_then(|(kind, matches)| {
                let args = NamedArgs::from_arg_matches(matches)?;
                Ok(KindCmd { kind, args })
            })
    }

    fn update_from_arg_matches(
        &mut self,
        matches: &ArgMatches,
    ) -> Result<(), Error> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}
