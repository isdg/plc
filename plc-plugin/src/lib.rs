//! What a plc plugin is written with.
//!
//! A plugin is a binary named `plc-<name>`: once enabled, `plc <name> …`
//! runs it with the rest of the arguments, and the terminal, stdin and exit
//! code are its own. It hands its work to [`run`] and writes notes through
//! the [`Context`] it is given:
//!
//! ```no_run
//! use std::process::ExitCode;
//!
//! fn main() -> ExitCode {
//!     plc_plugin::run("jot", |ctx| {
//!         let note = ctx.shot(&plc_plugin::Shot::daily().text("hello"))?;
//!         Ok(note.display().to_string())
//!     })
//! }
//! ```

use std::collections::BTreeMap;
use std::{env, fs};
use std::path::{absolute, Path, PathBuf};
use std::process::ExitCode;
use std::time::SystemTime;

use plc_core::kind::{self, Naming, DAILY, NOTE, WEEKLY};
use plc_core::note::NoteOpts;
use plc_core::rc::{self, Rc};
use plc_core::settings::{self, Kind, Settings};
use plc_core::vault::Palace;
use plc_core::{cli, notes, shot};

pub use plc_core::at::link;
pub use plc_core::complete;
pub use plc_core::edit::Open;
pub use plc_core::fold_name;
pub use plc_core::rc::expand_tilde;
pub use plc_core::wrap;

/// The version of what plc and its plugins share. Raise it when the format
/// of a note, or anything here, changes so that an older plugin would be
/// wrong: plc then has each one rebuilt.
pub const API: u32 = 4;

/// The variable plc passes a plugin its own [`API`] in.
pub const API_ENV: &str = "PLC_PLUGIN_API";

/// What leads the name of a plugin's binary.
pub const PREFIX: &str = "plc-";

/// What plc passes in [`API_ENV`] to have a plugin check its part of the
/// vault. One built before there were checks takes it for another [`API`],
/// and so writes nothing.
pub fn doctor_api() -> String {
    format!("{API}+doctor")
}

/// What plc passes in [`API_ENV`] to have a plugin declare its kind of note,
/// if it has one (see [`Plugin::kind`]), on stdout.
pub fn kind_api() -> String {
    format!("{API}+kind")
}

/// Run the plugin `name`, which has no checks, as [`Plugin::run`] does.
pub fn run<F>(name: &str, f: F) -> ExitCode
where
    F: FnOnce(&Context) -> Result<String, String>,
{
    Plugin::new(name).run(f)
}

type Doctor = Box<dyn FnOnce(&Context, bool) -> Result<String, String>>;

/// A plugin, and what it does besides its command.
pub struct Plugin {
    context: Context,
    doctor: Option<Doctor>,
    kind: String,
}

impl Plugin {
    pub fn new(name: &str) -> Plugin {
        let context = Context { name: name.to_string() };
        Plugin { context, doctor: None, kind: String::new() }
    }

    /// Have `plc doctor` print the section `f` returns, nothing when it is
    /// empty. `f` applies the safe repairs too when its flag, `--fix`, is
    /// set.
    pub fn doctor<F>(mut self, f: F) -> Plugin
    where
        F: FnOnce(&Context, bool) -> Result<String, String> + 'static,
    {
        self.doctor = Some(Box::new(f));
        self
    }

    /// Have plc know the notes the plugin makes in `dir`, under the vault:
    /// `plc recent` shows them as `code`, and `plc stat` leaves them out.
    pub fn kind(mut self, dir: &str, code: &str) -> Plugin {
        self.kind = format!("names = own\ndir = {dir}\ncode = {code}");
        self
    }

    /// Print what `f` returns on stdout, or its error, led by the plugin's
    /// name, on stderr with exit code 1. `f` is not run when plc speaks
    /// another [`API`], or asks for the plugin's checks or its kind.
    pub fn run<F>(self, f: F) -> ExitCode
    where
        F: FnOnce(&Context) -> Result<String, String>,
    {
        let Plugin { context, doctor, kind } = self;
        let theirs = env::var_os(API_ENV);
        let theirs = theirs.as_ref().map(|v| v.to_string_lossy());
        let result = if theirs.as_deref() == Some(&doctor_api()) {
            let fix = env::args_os().skip(1).any(|arg| arg == "--fix");
            doctor.map_or(Ok(String::new()), |f| f(&context, fix))
        } else if theirs.as_deref() == Some(&kind_api()) {
            Ok(kind)
        } else {
            check(theirs.as_deref()).and_then(|()| f(&context))
        };
        cli::finish(result.map_err(|e| lead(&context.name, e)))
    }
}

/// `error` led by the plugin's `name`, unless it is already, as in
/// `ledger add: …`.
fn lead(name: &str, error: String) -> String {
    let rest = error.strip_prefix(name);
    match rest.is_some_and(|rest| rest.starts_with([' ', ':'])) {
        true => error,
        false => format!("{name}: {error}"),
    }
}

/// Whether a plc speaking `theirs` can run this plugin; run with no plc,
/// it speaks for itself.
fn check(theirs: Option<&str>) -> Result<(), String> {
    match theirs {
        Some(v) if v != API.to_string() => Err(format!(
            "built for plugin API {API}, plc has {v}: rebuild it"
        )),
        _ => Ok(()),
    }
}

/// The plugin's way to plc: its vault, settings and notes.
pub struct Context {
    name: String,
}

impl Context {
    /// The vault's root, found and checked as plc does.
    pub fn vault(&self) -> Result<PathBuf, String> {
        Ok(Palace::resolve()?.root().to_path_buf())
    }

    /// Whether `shot` can be taken, to find out before the work it is for.
    pub fn check(&self, shot: &Shot) -> Result<(), String> {
        self.check_marks(shot)?;
        let palace = Palace::resolve()?;
        match &shot.target {
            Target::Note(name) => {
                shot::named(&palace, &NOTE, name).map(drop)
            }
            Target::Named(kind, name) => {
                shot::named(&palace, given(kind)?, name).map(drop)
            }
            Target::Daily => shot::check(&DAILY),
            Target::Weekly => shot::check(&WEEKLY),
        }
    }

    /// [`Context::check`] but for where `shot` goes, when that is still to be
    /// asked: its postfix and its tag, and that there is a vault and a
    /// signature for a new note.
    pub fn check_marks(&self, shot: &Shot) -> Result<(), String> {
        shot.opts()?;
        rc::sign()?;
        Palace::resolve().map(drop)
    }

    /// Take a shot, as `plc shot` does, and return the path of its note.
    pub fn shot(&self, shot: &Shot) -> Result<PathBuf, String> {
        let opts = shot.opts()?;
        let palace = Palace::resolve()?;
        let text = shot.text.as_deref();
        match &shot.target {
            Target::Daily | Target::Weekly => {
                let kind = match shot.target {
                    Target::Weekly => &WEEKLY,
                    _ => &DAILY,
                };
                if shot.new {
                    shot::leave_file(&palace, kind, text, true, &opts)
                } else {
                    shot::leave(&palace, kind, text, &opts)
                }
            }
            Target::Note(name) => {
                shot::leave_named(&palace, &NOTE, name, text, &opts)
            }
            Target::Named(kind, name) => {
                shot::leave_named(&palace, given(kind)?, name, text, &opts)
            }
        }
    }

    /// Open the note at `path` to change its text: one of the vault's.
    pub fn open(&self, path: &Path) -> Result<Open, String> {
        let shown = path.display();
        if !notes::is_note(&real(&self.vault()?)?, &real(path)?) {
            return Err(format!("{shown}: not a note of the vault"));
        }
        Open::read(&absolute(path).map_err(|e| format!("{shown}: {e}"))?)
    }

    /// Whether `note` is one that a plugin makes, such as a ledger: its lines
    /// have a format of their own, which [`wrap`] does not know.
    pub fn is_own(&self, note: &Open) -> Result<bool, String> {
        let (root, path) = (real(&self.vault()?)?, real(note.path())?);
        Ok(kind::is_own(kind::kinds(), &root, &path))
    }

    /// The notes of the vault but those a program makes, or all those of
    /// `kind`, in no order. A shot's file is a note, but of no kind.
    pub fn notes(&self, kind: Option<&str>) -> Result<Vec<PathBuf>, String> {
        let kind = kind.map(known).transpose()?;
        let root = self.vault()?;
        let triage = NOTE.dir(|| Ok(root.clone()))?;
        let within = match kind {
            Some(kind) if kind.has_dir() => kind.dir(|| Ok(root.clone()))?,
            _ => root.clone(),
        };
        let is_wanted = |path: &PathBuf| {
            let of = kind::of(kind::kinds(), &root, &triage, path);
            let Some(kind) = kind else {
                return of.is_none_or(|k| k.naming != Naming::Own);
            };
            let is_shot = || {
                let stem = notes::stem(path).unwrap_or_default();
                kind.shots.is_some() && shot::file_name(stem).is_some()
            };
            of == Some(kind) && !is_shot()
        };
        Ok(notes::walk(&within).filter(is_wanted).collect())
    }

    /// The note `plc note` finds by this name, an empty one too.
    pub fn find(&self, name: &str) -> Result<Option<PathBuf>, String> {
        let path = shot::named(&Palace::resolve()?, &NOTE, name)?;
        Ok(path.is_file().then_some(path))
    }

    /// The note a [`Shot::note`] `name` goes to, when it holds something.
    pub fn note(&self, name: &str) -> Result<Option<PathBuf>, String> {
        Ok(self.find(name)?.filter(|path| holds(path)))
    }

    /// The note a [`Shot::named`] `name` of `kind` goes to, when it holds
    /// something.
    pub fn named(
        &self,
        kind: &str,
        name: &str,
    ) -> Result<Option<PathBuf>, String> {
        let path = shot::named(&Palace::resolve()?, given(kind)?, name)?;
        Ok(holds(&path).then_some(path))
    }

    /// Whether notes of `kind` are named by hand, as [`Context::named`] and
    /// [`Shot::named`] need.
    pub fn check_kind(&self, kind: &str) -> Result<(), String> {
        given(kind).map(drop)
    }

    /// All a link can name, by name: the vault's notes, and the accounts and
    /// categories declared. One no terminal can show is left out.
    pub fn links(&self) -> Result<Vec<Linked>, String> {
        let root = self.vault()?;
        let notes = notes::walk(&root).filter_map(|path| {
            let at = path.strip_prefix(&root).unwrap_or(&path);
            let of = at.display().to_string();
            Some(Linked { name: notes::stem(&path)?.to_string(), of })
        });
        // As plc-lsp has it: no config is one that declares nothing.
        let config = fs::read_to_string(Settings::path(&root));
        let declared = settings::declarations(&config.unwrap_or_default());
        let declared = declared.into_iter().map(|d| {
            let of = match d.kind {
                Kind::Account => "account",
                Kind::Category => "category",
            };
            Linked { name: d.name, of: of.to_string() }
        });
        let shown = |l: &Linked| !l.of.contains(char::is_control);
        let mut links: Vec<_> = notes.chain(declared).filter(shown).collect();
        links.sort();
        Ok(links)
    }

    /// The plugin's own setting `key`, `<name>.<key> = …` in `.plcrc`, as
    /// written. A path in it may need [`expand_tilde`].
    pub fn setting(&self, key: &str) -> Result<Option<String>, String> {
        self.setting_of(&self.name, key)
    }

    /// All the plugin's own settings that have a value, by key.
    pub fn settings(&self) -> Result<BTreeMap<String, String>, String> {
        let rc = Rc::read(&rc::path()?)?;
        let own = rc.plugins.into_iter().filter_map(|(key, value)| {
            let (plugin, key) = key.split_once('.')?;
            (plugin == self.name).then(|| (key.to_string(), value))
        });
        Ok(own.collect())
    }

    /// The setting `key` of another `plugin`, for what the two share.
    pub fn setting_of(
        &self,
        plugin: &str,
        key: &str,
    ) -> Result<Option<String>, String> {
        let rc = Rc::read(&rc::path()?)?;
        Ok(rc.plugins.get(&format!("{plugin}.{key}")).cloned())
    }

    /// The dir for what the plugin keeps on this machine for the vault, not
    /// yet made: `<plc home>/<vault>/<name>`.
    pub fn state_dir(&self) -> Result<PathBuf, String> {
        Ok(Palace::resolve()?.state_dir()?.join(&self.name))
    }
}

/// The kind of note `name`, or one with that alias.
fn known(name: &str) -> Result<&'static kind::Kind, String> {
    let is_it = |k: &&kind::Kind| k.name == name || k.aliases.contains(&name);
    let found = kind::kinds().iter().find(is_it);
    found.ok_or_else(|| format!("no kind of note is named {name}"))
}

/// The kind of note `name`, whose notes are named by hand.
fn given(name: &str) -> Result<&'static kind::Kind, String> {
    match known(name)? {
        kind if kind.naming == Naming::Given => Ok(kind),
        _ => Err(format!("{name} notes are not named by hand")),
    }
}

fn real(path: &Path) -> Result<PathBuf, String> {
    fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// What a link can name.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Linked {
    pub name: String,
    /// What it is, for people: a note's path in the vault, or `account` or
    /// `category`.
    pub of: String,
}

fn holds(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.len() > 0)
}

/// The note a shot goes to.
#[derive(Clone, Debug, Default)]
enum Target {
    #[default]
    Daily,
    Weekly,
    Note(String),
    /// Of a kind whose notes are named by hand, by its name.
    Named(String, String),
}

/// A shot to take: a block in the daily, the weekly or a named note, or a
/// file beside one of the first two.
#[derive(Clone, Debug, Default)]
pub struct Shot {
    target: Target,
    new: bool,
    text: Option<String>,
    postfix: Option<String>,
    tag: Option<String>,
    at: Option<SystemTime>,
}

impl Shot {
    /// A shot into today's note.
    pub fn daily() -> Shot {
        Shot::default()
    }

    /// A shot into this week's note.
    pub fn weekly() -> Shot {
        Shot { target: Target::Weekly, ..Shot::default() }
    }

    /// A shot into the note `plc note` finds or makes by this name.
    pub fn note(name: impl Into<String>) -> Shot {
        Shot { target: Target::Note(name.into()), ..Shot::default() }
    }

    /// A shot into the note `plc <kind>` finds or makes by this `name`. It is
    /// the text of a new one, and a block at the end of one there already.
    pub fn named(kind: impl Into<String>, name: impl Into<String>) -> Shot {
        let target = Target::Named(kind.into(), name.into());
        Shot { target, ..Shot::default() }
    }

    /// Make a file of it beside the daily or weekly note, as `plc shot -n`.
    /// One into a named note, which has no place for such files, ignores it.
    pub fn new_file(mut self) -> Shot {
        self.new = matches!(self.target, Target::Daily | Target::Weekly);
        self
    }

    /// The text under its stamp.
    pub fn text(mut self, text: impl Into<String>) -> Shot {
        self.text = Some(text.into());
        self
    }

    /// What signs the stamp in place of the user, as `plc shot -x`.
    pub fn postfix(mut self, postfix: impl Into<String>) -> Shot {
        self.postfix = Some(postfix.into());
        self
    }

    fn opts(&self) -> Result<NoteOpts, String> {
        let opts = NoteOpts::new(self.postfix.clone(), self.tag.clone())?;
        Ok(match self.at {
            Some(at) => opts.stamped(at.into()),
            None => opts,
        })
    }

    /// Take it `at` that time rather than now: its stamp says so, and one
    /// into a daily or weekly note goes to that day's or that week's.
    pub fn at(mut self, at: SystemTime) -> Shot {
        self.at = Some(at);
        self
    }

    /// A `@tag` line above the text, as `plc shot -t`.
    pub fn tag(mut self, tag: impl Into<String>) -> Shot {
        self.tag = Some(tag.into());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_api_runs() {
        assert_eq!(check(None), Ok(()));
        assert_eq!(check(Some(&API.to_string())), Ok(()));
        for other in ["0", "3", "", "4+other"] {
            let err = check(Some(other)).unwrap_err();
            assert!(err.ends_with("rebuild it"), "{err}");
        }
    }

    #[test]
    fn an_error_is_led_by_the_name_once() {
        for (error, want) in [
            ("no text", "jot: no text"),
            ("jot: no text", "jot: no text"),
            ("jot add: no text", "jot add: no text"),
            ("jotted", "jot: jotted"),
        ] {
            assert_eq!(lead("jot", error.to_string()), want);
        }
    }
}
