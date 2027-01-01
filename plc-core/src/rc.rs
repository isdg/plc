//! plc's home, `$PLC_HOME` or else `~/.plc`, and its settings file `.plcrc`:
//! the user's defaults, such as the vault. plc never writes `.plcrc`, so it
//! can be a link into a dotfiles repo.

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use chrono::Weekday;

/// The settings file's name inside the plc home.
pub const RC: &str = ".plcrc";

/// Where `plc note` puts notes when `.plcrc` sets no `notes`: the triage
/// category, under the vault.
pub const NOTES: &str = "notes/triage";

/// The parsed `.plcrc`. A missing file loads as [`Rc::default`].
#[derive(Debug, Default, PartialEq)]
pub struct Rc {
    /// The default vault, with a leading `~` expanded.
    pub vault: Option<PathBuf>,
    /// The directory `plc note` writes to, with a leading `~` expanded; a
    /// relative path is under the vault (see [`Rc::notes_dir`]).
    pub notes: Option<PathBuf>,
    /// Who signs the stamps of notes, as written (see [`Rc::sign`]).
    pub sign: Option<String>,
    /// The day weeks start on, as written (see [`Rc::week_start`]).
    pub week_start: Option<String>,
    /// The settings of plugins, by key: `<plugin>.<key>`.
    pub plugins: BTreeMap<String, String>,
    /// Keys plc does not recognise, as written; commands ignore them.
    pub unknown: Vec<String>,
}

/// plc's machine-local directory, outside every vault: `$PLC_HOME` (when
/// non-empty), else `~/.plc`.
pub fn home() -> Result<PathBuf, String> {
    match env::var_os("PLC_HOME").filter(|h| !h.is_empty()) {
        Some(h) => std::path::absolute(h).map_err(|e| format!("PLC_HOME: {e}")),
        None => Ok(user_home()?.join(".plc")),
    }
}

/// The settings file, `<plc home>/.plcrc`.
pub fn path() -> Result<PathBuf, String> {
    Ok(home()?.join(RC))
}

fn user_home() -> Result<PathBuf, String> {
    env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "$HOME is not set".to_string())
}

impl Rc {
    /// Read the settings at `path` (see [`path`]), or defaults when absent.
    pub fn read(path: &Path) -> Result<Rc, String> {
        match fs::read_to_string(path) {
            Ok(text) => Ok(Rc::parse(&text)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Rc::default()),
            Err(e) => Err(format!("read {}: {e}", tilde(path))),
        }
    }

    /// Parse the [`entries`] of `text`; a later key wins over an earlier one.
    pub fn parse(text: &str) -> Rc {
        let mut rc = Rc::default();
        for entry in entries(text) {
            match entry {
                ("vault", "") => rc.vault = None,
                ("vault", v) => rc.vault = Some(expand_tilde(v)),
                ("notes", "") => rc.notes = None,
                ("notes", v) => rc.notes = Some(expand_tilde(v)),
                ("sign", "") => rc.sign = None,
                ("sign", v) => rc.sign = Some(v.to_string()),
                ("week_start", "") => rc.week_start = None,
                ("week_start", v) => rc.week_start = Some(v.to_string()),
                (k, "") if is_plugins(k) => {
                    rc.plugins.remove(k);
                }
                (k, v) if is_plugins(k) => {
                    rc.plugins.insert(k.to_string(), v.to_string());
                }
                (k, _) => rc.unknown.push(k.to_string()),
            }
        }
        rc
    }

    /// The directory `plc note` writes to: `notes` as is when absolute, else
    /// under the vault `root`, which is only resolved then. Unset, it is
    /// `<root>/notes/triage`.
    pub fn notes_dir<F>(&self, root: F) -> Result<PathBuf, String>
    where
        F: FnOnce() -> Result<PathBuf, String>,
    {
        match &self.notes {
            Some(dir) if dir.is_absolute() => Ok(dir.clone()),
            dir => {
                let rel = dir.as_deref().unwrap_or(Path::new(NOTES));
                Ok(root()?.join(rel))
            }
        }
    }

    /// Who signs the stamps of notes, if that is set: one word, with no `+`,
    /// which joins a postfix to it, nor what could open a link or an entry.
    pub fn sign(&self) -> Result<Option<&str>, String> {
        let fits = |c: char| c.is_alphanumeric() || "-_.".contains(c);
        match self.sign.as_deref() {
            Some(sign) if !sign.chars().all(fits) => Err(format!(
                "sign: `{sign}` is not one word of letters, digits, -, _ or ."
            )),
            sign => Ok(sign),
        }
    }

    /// The day weeks start on: `week_start`, a weekday name in full or
    /// cut to three letters, in any case. Unset, it is Monday, as in ISO.
    pub fn week_start(&self) -> Result<Weekday, String> {
        let Some(day) = &self.week_start else {
            return Ok(Weekday::Mon);
        };
        day.parse().map_err(|_| {
            format!("week_start: `{day}` is not a weekday (monday … sunday)")
        })
    }
}

/// The keys and values of `key = value` lines, a value blank when there is
/// none; `#` comments and blank lines are skipped.
pub fn entries(text: &str) -> impl Iterator<Item = (&str, &str)> {
    let lines = text.lines().map(str::trim);
    lines.filter(|l| !l.is_empty() && !l.starts_with('#')).map(|line| {
        let (key, value) = line.split_once('=').unwrap_or((line, ""));
        (key.trim(), value.trim())
    })
}

/// Whether `key` is a plugin's: `<plugin>.<key>`, neither empty.
fn is_plugins(key: &str) -> bool {
    let parts = key.split_once('.');
    parts.is_some_and(|(plugin, key)| !plugin.is_empty() && !key.is_empty())
}

/// The `week_start` of the settings file (see [`path`]).
pub fn week_start() -> Result<Weekday, String> {
    Rc::read(&path()?)?.week_start()
}

/// The `sign` of the settings file (see [`path`]), which has to be set. Unit
/// tests have one, whatever this machine's is.
pub fn sign() -> Result<String, String> {
    if cfg!(test) {
        return Ok("isg".to_string());
    }
    let path = path()?;
    let shown = tilde(&path);
    match Rc::read(&path)?.sign() {
        Ok(Some(sign)) => Ok(sign.to_string()),
        Ok(None) => {
            Err(format!("no signature: add `sign = NAME` to {shown}"))
        }
        Err(e) => Err(format!("{shown}: {e}")),
    }
}

/// Expand a leading `~` / `~/` to `$HOME`; otherwise the path as-is.
pub fn expand_tilde(s: &str) -> PathBuf {
    expand_tilde_home(s, env::var_os("HOME").as_deref())
}

/// [`expand_tilde`] with an injected home, so it is testable without touching
/// the process environment.
fn expand_tilde_home(s: &str, home: Option<&OsStr>) -> PathBuf {
    let s = s.trim();
    match s.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => match home {
            Some(h) => Path::new(h).join(rest.trim_start_matches('/')),
            None => PathBuf::from(s),
        },
        _ => PathBuf::from(s),
    }
}

/// `path` for display, with a leading `$HOME` shortened to `~`.
pub fn tilde(path: &Path) -> String {
    tilde_home(path, env::var_os("HOME").as_deref())
}

/// [`tilde`] with an injected home.
fn tilde_home(path: &Path, home: Option<&OsStr>) -> String {
    let home = home.filter(|h| !h.is_empty());
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_tilde_cases() {
        let home = Some(OsStr::new("/home/x"));
        let expand = |s| expand_tilde_home(s, home);
        assert_eq!(expand("~/vault"), PathBuf::from("/home/x/vault"));
        assert_eq!(expand("~"), PathBuf::from("/home/x"));
        assert_eq!(expand("/abs/path"), PathBuf::from("/abs/path"));
        // `~user` (no slash) is left untouched.
        assert_eq!(expand("~bob/x"), PathBuf::from("~bob/x"));
        assert_eq!(expand_tilde_home("~/v", None), PathBuf::from("~/v"));
    }

    #[test]
    fn tilde_cases() {
        let home = Some(OsStr::new("/home/x"));
        let short = |p: &str| tilde_home(Path::new(p), home);
        assert_eq!(short("/home/x/.plc/.plcrc"), "~/.plc/.plcrc");
        assert_eq!(short("/home/x"), "~");
        assert_eq!(short("/home/xy/.plcrc"), "/home/xy/.plcrc");
        assert_eq!(tilde_home(Path::new("/a"), None), "/a");
    }

    #[test]
    fn parse_keys() {
        let text = "# defaults\n\nvault = /v\nfoo = 1\nbare\nvault=/w\n";
        let rc = Rc::parse(text);
        assert_eq!(rc.vault, Some(PathBuf::from("/w")));
        assert_eq!(rc.unknown, ["foo", "bare"]);
        assert_eq!(Rc::parse("vault = /v\nvault =\n").vault, None);
    }

    #[test]
    fn parse_notes() {
        let rc = Rc::parse("notes = inbox\n");
        assert_eq!(rc.notes, Some(PathBuf::from("inbox")));
        assert!(rc.unknown.is_empty());
        assert_eq!(Rc::parse("notes = /n\nnotes =\n").notes, None);
    }

    #[test]
    fn parse_plugin_keys() {
        let rc = Rc::parse("voice.model = ~/m = 1\nvoice.a.b = x\n.x = 1\n");
        let get = |k: &str| rc.plugins.get(k).map(String::as_str);
        assert_eq!(get("voice.model"), Some("~/m = 1"));
        assert_eq!(get("voice.a.b"), Some("x"));
        assert_eq!(rc.unknown, [".x"]);
        let rc = Rc::parse("voice.model = a\nvoice.model =\n");
        assert!(rc.plugins.is_empty() && rc.unknown.is_empty());
    }

    #[test]
    fn week_start_cases() {
        let start = |text: &str| Rc::parse(text).week_start();
        assert_eq!(start(""), Ok(Weekday::Mon));
        assert_eq!(start("week_start = sunday"), Ok(Weekday::Sun));
        assert_eq!(start("week_start = Sat"), Ok(Weekday::Sat));
        assert_eq!(start("week_start = sun\nweek_start ="), Ok(Weekday::Mon));
        for bad in ["su", "sundays", "7"] {
            let err = start(&format!("week_start = {bad}")).unwrap_err();
            assert!(err.contains(&format!("`{bad}`")), "{err}");
        }
        assert!(Rc::parse("week_start = x").unknown.is_empty());
    }

    #[test]
    fn a_signature_is_one_word() {
        let sign = |value: &str| {
            let rc = Rc::parse(&format!("sign = {value}"));
            assert!(rc.unknown.is_empty());
            rc.sign().map(|sign| sign.map(str::to_string))
        };
        for name in ["isg", "Дар", "j.doe-2_x"] {
            assert_eq!(sign(name), Ok(Some(name.to_string())));
        }
        assert_eq!(sign(""), Ok(None));
        assert_eq!(Rc::default().sign(), Ok(None));
        for bad in ["a b", "a+b", "@a", "$", "[a]", "#"] {
            assert!(sign(bad).unwrap_err().contains(&format!("`{bad}`")));
        }
    }

    #[test]
    fn notes_dir_cases() {
        let root = || Ok(PathBuf::from("/v"));
        let dir = |text| Rc::parse(text).notes_dir(root).unwrap();
        assert_eq!(dir(""), PathBuf::from("/v/notes/triage"));
        assert_eq!(dir("notes = inbox/q"), PathBuf::from("/v/inbox/q"));
        assert_eq!(dir("notes = /abs"), PathBuf::from("/abs"));
    }

    #[test]
    fn absolute_notes_need_no_vault() {
        let no_vault = || Err("no vault".to_string());
        let rc = Rc::parse("notes = /abs");
        assert_eq!(rc.notes_dir(no_vault), Ok(PathBuf::from("/abs")));
        let rc = Rc::parse("notes = rel");
        assert_eq!(rc.notes_dir(no_vault), Err("no vault".to_string()));
    }
}
