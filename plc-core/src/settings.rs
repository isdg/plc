//! Per-vault `plc` settings, this machine's own: plain text at
//! `<plc home>/<vault name>/ledger.conf` (see [`Settings::path`]).
//!
//! The format is deliberately minimal and hand-editable: `key = value` lines at
//! the top, then `[categories]` / `[accounts]` sections with one normalized name
//! per line. `#` starts a comment; blank lines are ignored.
//!
//! ```text
//! # plc settings
//! currency = EUR
//!
//! [categories]
//! food/groceries
//! rent
//!
//! [accounts]
//! revolut
//! cash
//! ```
//!
//! Names are normalized with [`normalize_name`], the same rule
//! `plc ledger` uses, so declared names match how transactions store them.

use std::fs;
use std::path::{Path, PathBuf};

use crate::{ascii_lower, vault};

const CONFIG: &str = "ledger.conf";

/// Its name before 0.2.18, in the vault and then in the state dir.
const OLD_CONFIG: &str = "config";

/// Normalize a ledger name — an account (`@`), category (`#`), or tag (`~`):
/// drop any `|alias`/`#heading`/`^block` suffix, then ASCII-lowercase, trim
/// and join its words with `_`, so it can stand bare after its sigil,
/// but **preserve `/`** so a nested name like `bank/checking` or
/// `japan-trip/work` stays whole (for tree rollup). Differs from
/// `crate::normalize_target`, which additionally strips a `/`-path to its
/// basename for the notes/orphans link graph.
pub fn normalize_name(s: &str) -> String {
    let s = s.trim();
    let end = s.find(['|', '#', '^']).unwrap_or(s.len());
    let words: Vec<&str> = s[..end].split_whitespace().collect();
    ascii_lower(&words.join("_"))
}

/// The parsed config. A missing file loads as [`Settings::default`].
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Vault default currency (already upper-cased); `None` → fall back to `EUR`.
    pub currency: Option<String>,
    /// Declared expense/income categories (`#`), sorted, de-duplicated.
    pub categories: Vec<String>,
    /// Declared accounts (`@`), sorted, de-duplicated.
    pub accounts: Vec<String>,
}

/// The kind of ledger name a config line declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Category,
    Account,
}

/// A declared name, normalized, with its 0-based line in the config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    pub name: String,
    pub kind: Kind,
    pub line: usize,
}

enum Entry<'a> {
    Currency(&'a str),
    Name(Kind, &'a str),
}

/// Every meaningful line of a config text with its 0-based line number: the
/// one walker [`Settings::parse`] and [`declarations`] share. An unknown
/// `[section]` returns to top-level `key = value` parsing.
fn entries(text: &str) -> impl Iterator<Item = (usize, Entry<'_>)> {
    let mut section: Option<Kind> = None;
    text.lines().enumerate().filter_map(move |(n, raw)| {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let header = line.strip_prefix('[').and_then(|l| l.strip_suffix(']'));
        if let Some(inner) = header {
            section = match inner.trim() {
                "categories" => Some(Kind::Category),
                "accounts" => Some(Kind::Account),
                _ => None,
            };
            return None;
        }
        if let Some(kind) = section {
            return Some((n, Entry::Name(kind, line)));
        }
        let (k, v) = line.split_once('=')?;
        let v = v.trim();
        (k.trim() == "currency" && !v.is_empty())
            .then_some((n, Entry::Currency(v)))
    })
}

/// The declared accounts and categories of a config text, in file order.
/// Names that normalize to nothing are skipped.
pub fn declarations(text: &str) -> Vec<Declaration> {
    entries(text)
        .filter_map(|(line, entry)| {
            let Entry::Name(kind, raw) = entry else {
                return None;
            };
            let name = normalize_name(raw);
            (!name.is_empty()).then_some(Declaration { name, kind, line })
        })
        .collect()
}

impl Settings {
    /// The config in use for a vault root: the one in its state dir, or an
    /// [outdated](Settings::outdated) one until `plc doctor --fix` moves it.
    /// A vault that can have no state dir keeps its own.
    pub fn path(root: &Path) -> PathBuf {
        let old = || Self::outdated(root).into_iter().find(|p| p.is_file());
        match Self::in_state(root) {
            Ok(path) if path.exists() => path,
            Ok(path) => old().unwrap_or(path),
            Err(_) => Self::in_vault(root),
        }
    }

    /// Where the config belongs: this machine's state dir for the vault.
    pub fn in_state(root: &Path) -> Result<PathBuf, String> {
        Ok(vault::state_dir(root)?.join(CONFIG))
    }

    /// Where older plc kept it, the latest place first.
    pub fn outdated(root: &Path) -> Vec<PathBuf> {
        let state = vault::state_dir(root).ok();
        let state = state.map(|dir| dir.join(OLD_CONFIG));
        state.into_iter().chain([Self::in_vault(root)]).collect()
    }

    fn in_vault(root: &Path) -> PathBuf {
        root.join(".plc").join(OLD_CONFIG)
    }

    /// Load the config at [`Settings::path`], or defaults when it is
    /// absent/unreadable.
    pub fn load(root: &Path) -> Settings {
        fs::read_to_string(Self::path(root))
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    /// Parse a config text; unknown keys and sections are ignored.
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for (_, entry) in entries(text) {
            match entry {
                Entry::Currency(v) => s.currency = Some(v.to_uppercase()),
                Entry::Name(Kind::Category, raw) => {
                    insert_name(&mut s.categories, raw)
                }
                Entry::Name(Kind::Account, raw) => {
                    insert_name(&mut s.accounts, raw)
                }
            }
        }
        s
    }

    /// Write the config to [`Settings::path`] in canonical form, creating its
    /// dir. Comments a user may have added are not preserved — this is a
    /// managed file.
    pub fn save(&self, root: &Path) -> Result<(), String> {
        let path = Self::path(root);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("settings: {e}"))?;
        }
        fs::write(path, self.render()).map_err(|e| format!("settings: {e}"))
    }

    fn render(&self) -> String {
        let mut out = String::from("# plc settings — managed by `plc ledger` (safe to hand-edit)\n");
        if let Some(c) = &self.currency {
            out.push_str(&format!("currency = {c}\n"));
        }
        out.push_str("\n[categories]\n");
        for c in &self.categories {
            out.push_str(c);
            out.push('\n');
        }
        out.push_str("\n[accounts]\n");
        for a in &self.accounts {
            out.push_str(a);
            out.push('\n');
        }
        out
    }
}

/// Normalize `raw` and insert into a sorted, de-duplicated name list.
fn insert_name(list: &mut Vec<String>, raw: &str) {
    let name = normalize_name(raw);
    if name.is_empty() {
        return;
    }
    if let Err(pos) = list.binary_search(&name) {
        list.insert(pos, name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_currency_and_sections() {
        let s = Settings::parse(
            "# a comment\ncurrency = usd\n\n[categories]\n\
             Food/Groceries\nrent\n\n[accounts]\nRevolut\ncash\n",
        );
        assert_eq!(s.currency.as_deref(), Some("USD"));
        assert_eq!(s.categories, vec!["food/groceries", "rent"]); // normalized
        assert_eq!(s.accounts, vec!["cash", "revolut"]); // sorted
    }

    #[test]
    fn declarations_carry_kind_and_line() {
        let text = "currency = EUR\n\n[categories]\nFood/Groceries\n\
                    # note\n[accounts]\nRevolut\n";
        let got: Vec<_> = declarations(text)
            .into_iter()
            .map(|d| (d.name, d.kind, d.line))
            .collect();
        assert_eq!(
            got,
            [
                ("food/groceries".to_string(), Kind::Category, 3),
                ("revolut".to_string(), Kind::Account, 6),
            ]
        );
    }

    #[test]
    fn unknown_section_returns_to_keys() {
        let s = Settings::parse("[accounts]\ncash\n[x]\ncurrency = usd\n");
        assert_eq!(s.currency.as_deref(), Some("USD"));
        assert_eq!(s.accounts, vec!["cash"]);
    }

    #[test]
    fn render_parse_round_trip_and_dedup() {
        let s = Settings {
            currency: Some("EUR".into()),
            categories: {
                let mut v = Vec::new();
                insert_name(&mut v, "rent");
                insert_name(&mut v, "food");
                insert_name(&mut v, "rent"); // dup dropped
                v
            },
            accounts: vec!["cash".into()],
        };
        assert_eq!(Settings::parse(&s.render()), s);
        assert_eq!(s.categories, vec!["food", "rent"]);
    }
}
