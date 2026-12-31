//! `plc <kind>` — a command for each kind of note in [`KINDS`] but the dated
//! ones, `plc daily` and `plc weekly`, whose commands read dates.

use clap::error::ErrorKind;
use clap::{ArgMatches, Args, Command, Error, FromArgMatches, Subcommand};
use plc_core::kind::{Kind, Naming, KINDS, NOTE};

use crate::cmd::made::{self, IndexArgs, MadeArgs};
use crate::cmd::named::{self, NamedArgs};
use crate::note::{NoteArgs, NoteOpts};

pub struct KindCmd {
    kind: &'static Kind,
    args: KindArgs,
}

enum KindArgs {
    Given(NamedArgs),
    Week(MadeArgs),
    Index(IndexArgs),
}

impl KindCmd {
    pub fn note(&self) -> &NoteArgs {
        match &self.args {
            KindArgs::Given(args) => &args.note,
            KindArgs::Week(args) => &args.note,
            KindArgs::Index(args) => &args.made.note,
        }
    }

    pub fn run(self, opts: &NoteOpts) -> Result<String, String> {
        match self.args {
            KindArgs::Given(args) => named::run(self.kind, args, opts),
            KindArgs::Week(args) => made::run(self.kind, args, None, opts),
            KindArgs::Index(args) => {
                made::run(self.kind, args.made, args.follow, opts)
            }
        }
    }
}

/// The kinds with a command here.
fn kinds() -> impl Iterator<Item = &'static Kind> {
    KINDS.iter().filter(|kind| kind.naming != Naming::Dated)
}

fn command(kind: &'static Kind) -> Command {
    let command =
        Command::new(kind.name).visible_aliases(kind.aliases.iter().copied());
    let command = match kind.naming {
        Naming::Given => NamedArgs::augment_args(command),
        Naming::Week => MadeArgs::augment_args(command),
        Naming::Index => IndexArgs::augment_args(command),
        Naming::Dated => command,
    };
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
        let unknown = || Error::new(ErrorKind::InvalidSubcommand);
        let (name, matches) = matches.subcommand().ok_or_else(unknown)?;
        let kind = kinds().find(|k| k.name == name).ok_or_else(unknown)?;
        let args = match kind.naming {
            Naming::Given => {
                KindArgs::Given(NamedArgs::from_arg_matches(matches)?)
            }
            Naming::Week => {
                KindArgs::Week(MadeArgs::from_arg_matches(matches)?)
            }
            Naming::Index => {
                KindArgs::Index(IndexArgs::from_arg_matches(matches)?)
            }
            Naming::Dated => return Err(unknown()),
        };
        Ok(KindCmd { kind, args })
    }

    fn update_from_arg_matches(
        &mut self,
        matches: &ArgMatches,
    ) -> Result<(), Error> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use clap::CommandFactory;
    use plc_core::kind::KINDS;

    #[test]
    fn each_kind_has_a_command_no_other_answers_to() {
        crate::Cli::command().debug_assert();
        let names = crate::builtins();
        for kind in KINDS {
            assert!(names.iter().any(|n| n == kind.name), "{}", kind.name);
        }
        let unique: HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "{names:?}");
    }
}
