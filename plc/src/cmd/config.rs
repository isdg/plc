//! `plc config [KEY]` — show resolved locations.
//!
//! Prints the paths a key names, with a leading `~` expanded, for editors and
//! scripts: `vault` (the default), `cats`, one line per category, or the dir
//! of a kind of note by its name, `notes` for the one `plc note` writes to.
//! None validates the vault, so they work before it is decrypted.

use std::sync::LazyLock;

use clap::builder::PossibleValue;
use clap::{Args, ValueEnum};
use plc_core::kind::{Kind, NOTE};

use crate::cmd::kind;
use crate::config;

#[derive(Args)]
pub struct ConfigArgs {
    /// The location to print.
    #[arg(value_enum, default_value_t = Key::Vault)]
    key: Key,
}

/// A location: a kind's is where its notes are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Key {
    Vault,
    /// The categories: the dirs in <vault>/notes, one per line.
    Cats,
    Kind(&'static Kind),
}

impl ValueEnum for Key {
    fn value_variants<'a>() -> &'a [Key] {
        static KEYS: LazyLock<Vec<Key>> = LazyLock::new(|| {
            let own = [Key::Vault, Key::Cats];
            let kinds = kind::all().iter().filter(|kind| kind.has_dir());
            own.into_iter().chain(kinds.map(Key::Kind)).collect()
        });
        &KEYS
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        Some(match self {
            Key::Vault => PossibleValue::new("vault"),
            Key::Cats => PossibleValue::new("cats"),
            // As .plcrc names it.
            Key::Kind(&NOTE) => PossibleValue::new("notes").alias(NOTE.name),
            Key::Kind(kind) => PossibleValue::new(kind.name),
        })
    }
}

pub fn run(args: ConfigArgs) -> Result<String, String> {
    let dirs = match args.key {
        Key::Vault => config::palace_dir().map(|d| vec![d]),
        Key::Cats => config::palace_dir()
            .and_then(|root| config::categories(&root)),
        Key::Kind(kind) => kind.dir(config::palace_dir).map(|d| vec![d]),
    };
    let lines: Vec<String> = dirs
        .map_err(|e| format!("config: {e}"))?
        .iter()
        .map(|p| p.display().to_string())
        .collect();
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use plc_core::kind::RESERVED;

    use super::*;

    #[test]
    fn no_two_keys_share_a_name() {
        let values: Vec<_> = Key::value_variants()
            .iter()
            .filter_map(Key::to_possible_value)
            .collect();
        let names: Vec<_> =
            values.iter().flat_map(|v| v.get_name_and_aliases()).collect();
        let unique: HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "{names:?}");
        for key in ["vault", "cats", "notes"] {
            assert!(names.contains(&key) && RESERVED.contains(&key), "{key}");
        }
    }
}
