//! The kinds of note, a row each: what `plc <kind>` runs by, and where the
//! rest of plc looks up a kind's dir, tag and code.

use std::path::PathBuf;

use crate::dated;
use crate::rc::{self, Rc, NOTES};

/// A kind of note.
#[derive(Debug, PartialEq, Eq)]
pub struct Kind {
    /// Its command and config key. The notes plc names start with it.
    pub name: &'static str,
    /// Other names of the command.
    pub aliases: &'static [&'static str],
    /// Where its notes are, under the vault: see [`Kind::dir`].
    pub subdir: &'static str,
    /// The `@tag` a new one is seeded with.
    pub tag: &'static str,
    /// What `plc recent` shows one as.
    pub code: &'static str,
    pub naming: Naming,
}

/// How the notes of a kind get their names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Naming {
    /// By hand.
    Given,
    /// `<kind>-<YYYY-Www>`, one a week.
    Week,
    /// `<kind><N>`, then `<kind><N>a` and on for its follow-ups.
    Index,
    /// By the day or week they are for: see [`dated`].
    Dated,
}

pub const NOTE: Kind = Kind {
    name: "note",
    aliases: &["add", "no"],
    subdir: NOTES,
    tag: "triage",
    code: "nt",
    naming: Naming::Given,
};

pub const MURMUR: Kind = Kind {
    name: "murmur",
    aliases: &[],
    subdir: "notes/me/writing/murmur",
    tag: "murmur",
    code: "mm",
    naming: Naming::Given,
};

pub const TODO: Kind = Kind {
    name: "todo",
    aliases: &[],
    subdir: "notes/management/todo",
    tag: "todo",
    code: "td",
    naming: Naming::Week,
};

pub const ISG: Kind = Kind {
    name: "isg",
    aliases: &[],
    subdir: "notes/me/writing/isg",
    tag: "isg",
    code: "ig",
    naming: Naming::Index,
};

pub const DAILY: Kind = Kind {
    name: "daily",
    aliases: &[],
    subdir: dated::DAILY,
    tag: "daily",
    code: "dl",
    naming: Naming::Dated,
};

pub const WEEKLY: Kind = Kind {
    name: "weekly",
    aliases: &[],
    subdir: dated::WEEKLY,
    tag: "weekly",
    code: "wk",
    naming: Naming::Dated,
};

/// Every kind.
pub static KINDS: &[Kind] = &[DAILY, WEEKLY, TODO, MURMUR, ISG, NOTE];

impl Kind {
    /// Where its notes are: for [`NOTE`] the notes dir of `.plcrc`, which
    /// may be outside any vault, so `root` is resolved only when needed.
    pub fn dir<F>(&self, root: F) -> Result<PathBuf, String>
    where
        F: FnOnce() -> Result<PathBuf, String>,
    {
        if *self == NOTE {
            return Rc::read(&rc::path()?)?.notes_dir(root);
        }
        Ok(root()?.join(self.subdir))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn a_kind_shares_nothing_with_another() {
        let names = KINDS
            .iter()
            .flat_map(|k| k.aliases.iter().copied().chain([k.name]));
        let codes = KINDS.iter().map(|k| k.code);
        let dirs = KINDS.iter().map(|k| k.subdir);
        let all: [Vec<&str>; 3] =
            [names.collect(), codes.collect(), dirs.collect()];
        for values in all {
            let unique: HashSet<_> = values.iter().collect();
            assert_eq!(unique.len(), values.len(), "{values:?}");
        }
    }

    #[test]
    fn a_code_is_two_letters() {
        for Kind { name, code, .. } in KINDS {
            assert_eq!(code.len(), 2, "{name}: {code}");
        }
    }

    #[test]
    fn an_index_can_follow_the_name() {
        let indexed = KINDS.iter().filter(|k| k.naming == Naming::Index);
        for Kind { name, .. } in indexed {
            assert!(!name.ends_with(|c: char| c.is_ascii_digit()), "{name}");
        }
    }
}
