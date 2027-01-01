//! The plugins that are in plc itself: on unless turned off, by `plc plugin
//! disable`. What is in `cmd` does not know them: it reads the kinds of note
//! there are, as it does those of any plugin.

pub mod daily;
pub mod fold;
pub mod shot;
pub mod weekly;

use clap::{ArgMatches, Command, Error, FromArgMatches, Subcommand};
use plc_core::plugins::is_off;

use crate::config::Palace;
use crate::note::{NoteArgs, NoteOpts};

#[derive(Subcommand)]
pub enum BuiltIn {
    /// Create/resolve today's (or a given date's) daily note.
    Daily(daily::DailyArgs),
    /// Create/resolve this week's (or +N/-N weeks') note.
    Weekly(weekly::WeeklyArgs),
    /// Create a timestamped snapshot note in the daily dir (or a chosen path).
    Shot(shot::ShotArgs),
}

/// A command of [`BuiltIn`] that is on.
pub struct BuiltInCmd(BuiltIn);

impl BuiltInCmd {
    pub fn note(&self) -> &NoteArgs {
        match &self.0 {
            BuiltIn::Daily(args) => &args.note,
            BuiltIn::Weekly(args) => &args.note,
            BuiltIn::Shot(args) => &args.note,
        }
    }

    pub fn run(self, opts: &NoteOpts) -> Result<String, String> {
        match self.0 {
            BuiltIn::Daily(args) => {
                daily::run(&Palace::resolve()?, args, opts)
            }
            BuiltIn::Weekly(args) => {
                weekly::run(&Palace::resolve()?, args, opts)
            }
            BuiltIn::Shot(args) => shot::run(args, opts),
        }
    }
}

/// Whether the command `name` is on: in unit tests each is, whatever is off
/// on this machine.
fn is_on(name: &str) -> bool {
    cfg!(test) || !is_off(name)
}

impl Subcommand for BuiltInCmd {
    fn augment_subcommands(cmd: Command) -> Command {
        let all = BuiltIn::augment_subcommands(Command::new("plc"));
        let on = all.get_subcommands().filter(|c| is_on(c.get_name()));
        cmd.subcommands(on.cloned())
    }

    fn augment_subcommands_for_update(cmd: Command) -> Command {
        Self::augment_subcommands(cmd)
    }

    fn has_subcommand(name: &str) -> bool {
        BuiltIn::has_subcommand(name) && is_on(name)
    }
}

impl FromArgMatches for BuiltInCmd {
    fn from_arg_matches(matches: &ArgMatches) -> Result<BuiltInCmd, Error> {
        BuiltIn::from_arg_matches(matches).map(BuiltInCmd)
    }

    fn update_from_arg_matches(
        &mut self,
        matches: &ArgMatches,
    ) -> Result<(), Error> {
        self.0.update_from_arg_matches(matches)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use plc_core::plugins::BUILT_IN;

    use super::*;

    #[test]
    fn each_is_one_that_can_be_turned_off() {
        let all = BuiltIn::augment_subcommands(Command::new("plc"));
        let mut names: Vec<_> =
            all.get_subcommands().map(Command::get_name).collect();
        let mut listed = BUILT_IN.to_vec();
        names.sort();
        listed.sort();
        assert_eq!(names, listed);
    }

    #[test]
    fn the_core_does_not_know_them() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cmd");
        for file in fs::read_dir(dir).unwrap() {
            let path = file.unwrap().path();
            let text = fs::read_to_string(&path).unwrap();
            assert!(!text.contains("crate::plugins"), "{}", path.display());
        }
    }
}
