//! `plc <kind>` — a command for each kind of note but the dated ones, `plc
//! daily` and `plc weekly`, whose commands read dates, and those a program
//! makes, which has its own.

use clap::error::ErrorKind;
use clap::{ArgMatches, Args, Command, Error, FromArgMatches, Subcommand};
use plc_core::kind::{self, Kind, Naming, NOTE};

use crate::cmd::made::{self, IndexArgs, MadeArgs};
use crate::cmd::named::{self, NamedArgs};
use crate::config::Palace;
use crate::note::{self, NoteArgs, NoteOpts};

pub struct KindCmd {
    kind: &'static Kind,
    args: KindArgs,
}

enum KindArgs {
    Given(NamedArgs),
    Week(MadeArgs),
    Index(IndexArgs),
    One(&'static str, NoteArgs),
}

impl KindCmd {
    pub fn note(&self) -> &NoteArgs {
        match &self.args {
            KindArgs::Given(args) => &args.note,
            KindArgs::Week(args) => &args.note,
            KindArgs::Index(args) => &args.made.note,
            KindArgs::One(_, args) => args,
        }
    }

    pub fn run(self, opts: &NoteOpts) -> Result<String, String> {
        match self.args {
            KindArgs::Given(args) => named::run(self.kind, args, opts),
            KindArgs::Week(args) => made::run(self.kind, args, None, opts),
            KindArgs::Index(args) => {
                made::run(self.kind, args.made, args.follow, opts)
            }
            KindArgs::One(file, _) => one(self.kind, file, opts),
        }
    }
}

/// Create/resolve the one note of `kind`, at `file` in the vault, and print
/// its path.
fn one(kind: &Kind, file: &str, opts: &NoteOpts) -> Result<String, String> {
    let palace = Palace::resolve()?;
    let (dir, name) = file.rsplit_once('/').unwrap_or(("", file));
    let (root, sign) = (palace.root(), note::SIGNATURE);
    note::ensure_note(root, dir, name, kind.tag, None, sign, opts)
        .map(|p| p.display().to_string())
        .map_err(|e| format!("{}: {e}", kind.name))
}

/// Every kind: in unit tests those in plc alone, whatever is enabled.
pub fn all() -> &'static [Kind] {
    if cfg!(test) {
        return kind::BUILT_IN;
    }
    kind::kinds()
}

/// The kinds with a command here.
fn kinds() -> impl Iterator<Item = &'static Kind> {
    let others = [Naming::Dated, Naming::Own];
    all().iter().filter(move |kind| !others.contains(&kind.naming))
}

fn command(kind: &'static Kind) -> Command {
    let command =
        Command::new(kind.name).visible_aliases(kind.aliases.iter().copied());
    let command = match kind.naming {
        Naming::Given => NamedArgs::augment_args(command),
        Naming::Week => MadeArgs::augment_args(command),
        Naming::Index => IndexArgs::augment_args(command),
        Naming::One(_) => NoteArgs::augment_args(command),
        Naming::Dated | Naming::Own => command,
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
            Naming::One(file) => {
                KindArgs::One(file, NoteArgs::from_arg_matches(matches)?)
            }
            Naming::Dated | Naming::Own => return Err(unknown()),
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
    use plc_core::kind::{BUILT_IN, RESERVED};

    #[test]
    fn each_kind_has_a_command_no_other_answers_to() {
        crate::Cli::command().debug_assert();
        let names = crate::builtins();
        for kind in BUILT_IN {
            assert!(names.iter().any(|n| n == kind.name), "{}", kind.name);
        }
        let unique: HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "{names:?}");
    }

    #[test]
    fn no_kind_can_take_the_name_of_a_command() {
        let of_kinds: Vec<_> = BUILT_IN
            .iter()
            .flat_map(|k| k.aliases.iter().copied().chain([k.name]))
            .collect();
        for name in crate::builtins() {
            let name = name.as_str();
            let taken = RESERVED.contains(&name) || of_kinds.contains(&name);
            assert!(taken, "{name}");
        }
    }
}
