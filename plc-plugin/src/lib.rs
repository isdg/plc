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

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use plc_core::note::NoteOpts;
use plc_core::rc::{self, Rc};
use plc_core::vault::Palace;
use plc_core::{cli, shot};

pub use plc_core::rc::expand_tilde;

/// The version of what plc and its plugins share. Raise it when the format
/// of a note, or anything here, changes so that an older plugin would be
/// wrong: plc then has each one rebuilt.
pub const API: u32 = 1;

/// The variable plc passes a plugin its own [`API`] in.
pub const API_ENV: &str = "PLC_PLUGIN_API";

/// What leads the name of a plugin's binary.
pub const PREFIX: &str = "plc-";

/// Run the plugin `name`: print what `f` returns on stdout, or its error,
/// led by `name`, on stderr with exit code 1. When plc speaks another
/// [`API`], `f` is not run.
pub fn run<F>(name: &str, f: F) -> ExitCode
where
    F: FnOnce(&Context) -> Result<String, String>,
{
    let context = Context { name: name.to_string() };
    let theirs = env::var_os(API_ENV);
    let theirs = theirs.as_ref().map(|v| v.to_string_lossy());
    let result = check(theirs.as_deref()).and_then(|()| f(&context));
    cli::finish(result.map_err(|e| format!("{name}: {e}")))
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
        shot::check(&shot.opts()?)?;
        Palace::resolve().map(drop)
    }

    /// Take a shot, as `plc shot` does, and return the path of its note.
    pub fn shot(&self, shot: &Shot) -> Result<PathBuf, String> {
        let opts = shot.opts()?;
        let palace = Palace::resolve()?;
        shot::leave(&palace, shot.weekly, shot.text.as_deref(), &opts)
    }

    /// The plugin's own setting `key`, `<name>.<key> = …` in `.plcrc`, as
    /// written. A path in it may need [`expand_tilde`].
    pub fn setting(&self, key: &str) -> Result<Option<String>, String> {
        let rc = Rc::read(&rc::path()?)?;
        Ok(rc.plugins.get(&format!("{}.{key}", self.name)).cloned())
    }

    /// The dir for what the plugin keeps on this machine for the vault, not
    /// yet made: `<plc home>/<vault>/<name>`.
    pub fn state_dir(&self) -> Result<PathBuf, String> {
        Ok(Palace::resolve()?.state_dir()?.join(&self.name))
    }
}

/// A shot to take: a block in the daily or the weekly note.
#[derive(Clone, Debug, Default)]
pub struct Shot {
    weekly: bool,
    text: Option<String>,
    postfix: Option<String>,
    tag: Option<String>,
}

impl Shot {
    /// A shot into today's note.
    pub fn daily() -> Shot {
        Shot::default()
    }

    /// A shot into this week's note.
    pub fn weekly() -> Shot {
        Shot { weekly: true, ..Shot::default() }
    }

    /// The text under its stamp.
    pub fn text(mut self, text: impl Into<String>) -> Shot {
        self.text = Some(text.into());
        self
    }

    /// What signs the stamp in place of `isg`, as `plc shot -x`.
    pub fn postfix(mut self, postfix: impl Into<String>) -> Shot {
        self.postfix = Some(postfix.into());
        self
    }

    fn opts(&self) -> Result<NoteOpts, String> {
        NoteOpts::new(self.postfix.clone(), self.tag.clone())
    }

    /// A `[[tag]]` line above the text, as `plc shot -t`.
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
        for other in ["0", "2", ""] {
            let err = check(Some(other)).unwrap_err();
            assert!(err.ends_with("rebuild it"), "{err}");
        }
    }
}
