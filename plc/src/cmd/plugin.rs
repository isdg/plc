//! `plc plugin` — turn plugins on and off, and run them.
//!
//! A plugin is a binary named `plc-<name>`, or the file of a kind of note,
//! `<name>.kind` (see [`kind`]). Enabled, it is a link in [`plugins::dir`]:
//! `plc <name> …` then runs the binary (see [`dispatch`]), or is a command
//! of plc for the notes of that kind.
//!
//!   `plc plugin`                 list the plugins enabled or on PATH
//!   `plc plugin enable PLUGIN`   link the one on PATH, or at a path,
//!                                a binary by another name with `--as NAME`
//!   `plc plugin disable NAME`    drop the link, never what it leads to

use std::collections::HashSet;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use clap::{Args, Subcommand};
use plc_core::kind::{self, Kind, KindFile};
use plc_core::plugins::{self, is_name};
use plc_core::rc;
use plc_plugin::{doctor_api, API, API_ENV, PREFIX};

/// Names of `plc-*` binaries that are no plugins.
const NOT_PLUGINS: &[&str] = &["lsp"];

#[derive(Args)]
pub struct PluginArgs {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Have `plc NAME` run the plugin, or make notes of the kind.
    Enable {
        /// The NAME of a plc-NAME on PATH, or the path of one or of a
        /// NAME.kind.
        #[arg(value_name = "NAME|PATH")]
        plugin: OsString,
        /// Run it as `plc NAME`, not by its own name.
        #[arg(long = "as", value_name = "NAME")]
        name: Option<String>,
    },
    /// Take `plc NAME` away; its binary or file stays.
    Disable { name: String },
}

/// An enabled plugin: its link, and the binary that names.
pub struct Plugin {
    pub name: String,
    pub path: PathBuf,
}

impl Plugin {
    /// The name of its binary, which its settings go by: `name` may be one
    /// given with `--as`.
    pub fn own_name(&self) -> &str {
        let file = self.path.file_name().and_then(plugin_name);
        file.unwrap_or(&self.name)
    }

    /// What stops the plugin from running, if anything does.
    pub fn problem(&self) -> Option<&'static str> {
        if is_reserved(&self.name) {
            Some("hidden by the plc command of that name")
        } else if !self.path.exists() {
            Some("missing")
        } else if !is_executable(&self.path) {
            Some("not executable")
        } else {
            None
        }
    }
}

pub fn run(args: PluginArgs) -> Result<String, String> {
    match args.cmd {
        None => list(),
        Some(Cmd::Enable { plugin, name }) => enable(&plugin, name),
        Some(Cmd::Disable { name }) => disable(&name),
    }
    .map_err(|e| format!("plugin: {e}"))
}

/// Run `args`, plc's own, when they name an enabled plugin: `NAME …`, or
/// `help NAME …` for the `--help` of `NAME …`. It takes over the process,
/// so this returns only when they name none, or with why it can't run.
pub fn dispatch(args: &[OsString]) -> Option<String> {
    let (name, args) = match args {
        [first, name, args @ ..] if first == "help" => {
            (name, [args, &["--help".into()]].concat())
        }
        [name, args @ ..] => (name, args.to_vec()),
        [] => return None,
    };
    let name = name.to_str()?;
    let Some(plugin) = find(name) else { return refuse_kind(name) };
    let name = &plugin.name;
    if is_reserved(name) {
        return None;
    }
    if let Some(problem) = plugin.problem() {
        let path = rc::tilde(&plugin.path);
        let fix = format!("install it again, or plc plugin disable {name}");
        return Some(format!("plugin {name}: {path} is {problem}: {fix}"));
    }
    let mut command = Command::new(&plugin.path);
    let e = command.args(args).env(API_ENV, API.to_string()).exec();
    Some(format!("plugin {name}: {}: {e}", rc::tilde(&plugin.path)))
}

/// Why the enabled kind `name` has no command, if it can't be used.
fn refuse_kind(name: &str) -> Option<String> {
    let file = kind::enabled().iter().find(|file| file.name == name)?;
    let problem = file.kind.as_ref().err().filter(|_| !is_reserved(name))?;
    let path = rc::tilde(&file.path);
    let fix = format!("mend it, or plc plugin disable {name}");
    Some(format!("plugin {name}: {path}: {problem}: {fix}"))
}

/// What each enabled plugin has to say of its part of the vault, which it
/// repairs too with `fix`. One enabled under several names is asked once.
pub fn doctor(fix: bool) -> Vec<String> {
    let mut plugins = enabled();
    plugins.retain(|plugin| plugin.problem().is_none());
    let mut asked = HashSet::new();
    plugins.retain(|plugin| asked.insert(plugin.path.clone()));
    plugins.iter().filter_map(|plugin| ask(plugin, fix)).collect()
}

fn ask(plugin: &Plugin, fix: bool) -> Option<String> {
    let name = plugin.own_name();
    let mut command = Command::new(&plugin.path);
    command.args(fix.then_some("--fix")).env(API_ENV, doctor_api());
    let problem = match command.stdin(Stdio::null()).output() {
        Ok(out) if out.status.success() => {
            let section = String::from_utf8_lossy(&out.stdout);
            let section = section.trim_end();
            return (!section.is_empty()).then(|| section.to_string());
        }
        Ok(out) => String::from_utf8_lossy(&out.stderr).trim().to_string(),
        Err(e) => e.to_string(),
    };
    let led = format!("{name}: ");
    let problem = problem.strip_prefix(&led).unwrap_or(&problem);
    Some(format!("\n  ! plugin {name}: {problem}"))
}

/// The enabled plugins, by name. None when plc has no home to keep them in.
pub fn enabled() -> Vec<Plugin> {
    let entries = plugins::dir().ok().and_then(|dir| fs::read_dir(dir).ok());
    let mut found: Vec<Plugin> = entries
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| find(plugin_name(&entry.file_name())?))
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// Whether a plugin `name`, not enabled, is there to be.
pub fn is_available(name: &str) -> bool {
    check(name).is_ok() && find(name).is_none() && on_path(name).is_some()
}

fn link(name: &str) -> Result<PathBuf, String> {
    Ok(plugins::dir()?.join(format!("{PREFIX}{name}")))
}

fn kind_link(name: &str) -> Result<PathBuf, String> {
    Ok(plugins::dir()?.join(format!("{name}.{}", plugins::KIND)))
}

fn find(name: &str) -> Option<Plugin> {
    if !is_name(name) {
        return None;
    }
    let path = fs::read_link(link(name).ok()?).ok()?;
    Some(Plugin { name: name.to_string(), path })
}

fn list() -> Result<String, String> {
    let mut rows: Vec<(String, &str, String)> = Vec::new();
    for plugin in enabled() {
        let path = rc::tilde(&plugin.path);
        rows.push(match plugin.problem() {
            None => (plugin.name, "enabled", path),
            Some(what) => (plugin.name, "broken", format!("{path} ({what})")),
        });
    }
    for KindFile { name, path, kind, clash, .. } in kind::enabled() {
        let state = if kind.is_ok() { "enabled" } else { "broken" };
        let path = rc::tilde(path);
        let shown = match kind.as_ref().err().or(clash.as_ref()) {
            Some(why) => format!("{path} ({why})"),
            None => path,
        };
        rows.push((name.clone(), state, shown));
    }
    rows.sort();
    for (name, path) in available() {
        rows.push((name, "available", rc::tilde(&path)));
    }
    if rows.is_empty() {
        return Ok("  no plugins: none enabled, no plc-NAME on PATH".into());
    }
    let width = rows.iter().map(|(name, ..)| name.len()).max().unwrap_or(0);
    let lines: Vec<String> = rows
        .iter()
        .map(|(name, state, path)| {
            format!("  {name:<width$}  {state:<9}  {path}")
        })
        .collect();
    Ok(lines.join("\n"))
}

/// The plugins on PATH that are not enabled, by name.
fn available() -> Vec<(String, PathBuf)> {
    let mut names: Vec<String> = path_dirs()
        .filter_map(|dir| fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .filter_map(|e| plugin_name(&e.file_name()).map(str::to_string))
        .filter(|name| is_available(name))
        .collect();
    names.sort();
    names.dedup();
    names
        .into_iter()
        .filter_map(|name| on_path(&name).map(|path| (name, path)))
        .collect()
}

fn enable(plugin: &OsStr, name: Option<String>) -> Result<String, String> {
    if let Some(kind) = plugins::kind_name(Path::new(plugin)) {
        return match name {
            None => enable_kind(kind, Path::new(plugin)),
            Some(_) => Err("a kind of note goes by its file's name".into()),
        };
    }
    let (own, path) = locate(plugin)?;
    let name = name.unwrap_or(own);
    check(&name)?;
    let link = link(&name)?;
    let shown = rc::tilde(&path);
    replace_link(&path, &link)
        .map_err(|e| format!("{}: {e}", rc::tilde(&link)))?;
    Ok(format!("Enabled {name}: {shown}"))
}

fn enable_kind(name: &str, path: &Path) -> Result<String, String> {
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let shown = rc::tilde(&path);
    // One enabled already may be read anew, or moved.
    let stays = |k: &&Kind| k.name != name || kind::BUILT_IN.contains(k);
    let others: Vec<_> = kind::kinds().iter().filter(stays).copied().collect();
    let file = KindFile::read(name, path, &others);
    file.kind.map_err(|e| format!("{shown}: {e}"))?;
    if let Some(key) = file.unknown.first() {
        return Err(format!("{shown}: unknown key `{key}`"));
    }
    if find(name).is_some() {
        return Err(format!("{name} is a plugin already"));
    }
    let link = kind_link(name)?;
    replace_link(&file.path, &link)
        .map_err(|e| format!("{}: {e}", rc::tilde(&link)))?;
    Ok(format!("Enabled {name}: {shown}"))
}

/// The name and binary of `plugin`: a path when it holds a `/`, else the
/// name of one on PATH.
fn locate(plugin: &OsStr) -> Result<(String, PathBuf), String> {
    if !plugin.as_encoded_bytes().contains(&b'/') {
        let name = plugin.to_string_lossy();
        check(&name)?;
        let path = on_path(&name).ok_or_else(|| {
            format!("no {PREFIX}{name} on PATH: install it, or give its path")
        })?;
        return Ok((name.into_owned(), path));
    }
    let path = Path::new(plugin);
    let shown = path.display();
    let name = path.file_name().and_then(|n| n.to_str());
    let name = name
        .and_then(|n| n.strip_prefix(PREFIX))
        .ok_or_else(|| format!("{shown}: a plugin is named {PREFIX}NAME"))?;
    check(name)?;
    if !is_executable(path) {
        return Err(format!("{shown}: no such program"));
    }
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    Ok((name.to_string(), path))
}

/// Point `link` at `path` in one step, so it always names a plugin. Only a
/// link is replaced.
fn replace_link(path: &Path, link: &Path) -> io::Result<()> {
    if let Some(dir) = link.parent() {
        fs::create_dir_all(dir)?;
    }
    if link.symlink_metadata().is_ok_and(|m| !m.is_symlink()) {
        return Err(io::Error::other("in the way, and not a link"));
    }
    let new = link.with_extension(format!("new-{}", std::process::id()));
    symlink(path, &new)?;
    fs::rename(&new, link).inspect_err(|_| {
        let _ = fs::remove_file(&new);
    })
}

fn disable(name: &str) -> Result<String, String> {
    let link = match find(name) {
        Some(_) => link(name)?,
        None => kind_link(name)?,
    };
    if !is_name(name) || !link.is_symlink() {
        return Err(format!("{name} is not enabled"));
    }
    fs::remove_file(&link)
        .map_err(|e| format!("{}: {e}", rc::tilde(&link)))?;
    Ok(format!("Disabled {name}"))
}

/// Refuse a name no plugin can have.
fn check(name: &str) -> Result<(), String> {
    if !is_name(name) {
        let what = "a plugin's name is lowercase letters, digits and -";
        return Err(format!("`{name}`: {what}"));
    }
    if NOT_PLUGINS.contains(&name) {
        return Err(format!("{PREFIX}{name} is not a plugin"));
    }
    if is_reserved(name) {
        return Err(format!("{name} is a plc command already"));
    }
    Ok(())
}

fn is_reserved(name: &str) -> bool {
    crate::builtins().iter().any(|builtin| builtin == name)
}

/// The plugin a file is the binary of, by its name.
fn plugin_name(file: &OsStr) -> Option<&str> {
    let name = file.to_str()?.strip_prefix(PREFIX)?;
    is_name(name).then_some(name)
}

fn on_path(name: &str) -> Option<PathBuf> {
    path_dirs()
        .map(|dir| dir.join(format!("{PREFIX}{name}")))
        .find(|path| is_executable(path))
}

/// The dirs of PATH, made absolute: a link must hold from anywhere.
fn path_dirs() -> impl Iterator<Item = PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = env::split_paths(&path).collect();
    dirs.into_iter().filter_map(|dir| std::path::absolute(dir).ok())
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_plain_and_free() {
        for name in ["voice", "to-do2", "0"] {
            assert_eq!(check(name), Ok(()), "{name}");
        }
        let bad = ["", "-x", "Voice", "a b", "a/b", "дар", "a.b"];
        let taken = ["daily", "note", "no", "help", "plugin", "lsp"];
        for name in bad.iter().chain(&taken) {
            assert!(check(name).is_err(), "{name}");
        }
    }

    #[test]
    fn a_plugin_is_named_by_its_file() {
        assert_eq!(plugin_name(OsStr::new("plc-voice")), Some("voice"));
        for file in ["plc", "plc-", "voice", "plc-voice.new-1"] {
            assert_eq!(plugin_name(OsStr::new(file)), None, "{file}");
        }
    }
}
