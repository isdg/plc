//! `plc plugin` — turn plugins on and off, and run them.
//!
//! A plugin is a binary named `plc-<name>`, or the file of a kind of note,
//! `<name>.kind` (see [`kind`]). Enabled, it is a link in [`plugins::dir`]:
//! `plc <name> …` then runs the binary (see [`dispatch`]), or is a command
//! of plc for the notes of that kind. Some are in plc itself, and on until
//! they are turned off: [`plugins::BUILT_IN`].
//!
//!   `plc plugin`                 list the plugins enabled or on PATH
//!   `plc plugin enable PLUGIN`   link the one on PATH, or at a path,
//!                                a binary by another name with `--as NAME`
//!   `plc plugin disable NAME`    drop the link, never what it leads to

use std::collections::HashSet;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read as _};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use clap::{Args, Subcommand, ValueEnum};
use plc_core::kind::{self, Kind, KindFile, Naming};
use plc_core::plugins::{self, is_name};
use plc_core::{rc, vault};
use plc_plugin::{doctor_api, kind_api, API, API_ENV, PREFIX};

/// Names of `plc-*` binaries that are no plugins.
const NOT_PLUGINS: &[&str] = &["lsp"];

/// How long a plugin has to say what its kind of note is.
const PATIENCE: Duration = Duration::from_secs(5);

/// How many bytes of it plc reads.
const LONGEST: u64 = 64 * 1024;

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct PluginArgs {
    /// How to list them: a `list`, or `tsv` with what each is, its type in
    /// plc recent and where its notes are.
    #[arg(
        short = 'f',
        long,
        value_enum,
        value_name = "FORMAT",
        default_value_t = Format::List
    )]
    format: Format,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    List,
    Tsv,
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
        None => Ok(match args.format {
            Format::List => list(),
            Format::Tsv => tsv(),
        }),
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
    let can_be = !(file.is_kept || is_reserved(name));
    let problem = file.kind.as_ref().err().filter(|_| can_be)?;
    let path = rc::tilde(&file.path);
    let fix = format!("mend it, or plc plugin disable {name}");
    Some(format!("plugin {name}: {path}: {problem}: {fix}"))
}

/// What each enabled plugin has to say of its part of the vault, which it
/// repairs too with `fix`.
pub fn doctor(fix: bool) -> Vec<String> {
    running().iter().filter_map(|plugin| ask(plugin, fix)).collect()
}

/// The enabled plugins that can run, one enabled under several names once.
fn running() -> Vec<Plugin> {
    let mut plugins = enabled();
    plugins.retain(|plugin| plugin.problem().is_none());
    let mut seen = HashSet::new();
    plugins.retain(|plugin| seen.insert(plugin.path.clone()));
    plugins
}

/// Ask each enabled plugin that is not the build it was, or `all` of them,
/// for its kind of note, before anything reads [`kind::kinds`]: they are read
/// once. One that runs plc is not asked by that, which would be without end.
pub fn learn(all: bool) {
    if env::var_os(API_ENV).is_some() {
        return;
    }
    let mut seen = HashSet::new();
    for plugin in enabled() {
        let name = plugin.own_name();
        if !is_executable(&plugin.path) || !seen.insert(name.to_string()) {
            continue;
        }
        let Ok(build) = build_of(&plugin.path) else { continue };
        let held = kept(name).and_then(|at| {
            fs::read_to_string(at).map_err(|e| e.to_string())
        });
        let held = held.unwrap_or_default();
        let (by, known) = held.split_once('\n').unwrap_or_default();
        if all || by != build {
            let said = declared(&plugin.path);
            // What can't be kept is asked for again the next time.
            let _ = keep(name, &build, said.as_deref().unwrap_or(known));
        }
    }
}

/// The file plc keeps of what the plugin `name` declared.
fn kept(name: &str) -> Result<PathBuf, String> {
    if !is_name(name) {
        return Err(format!("{name} is not enabled"));
    }
    Ok(plugins::kept_dir()?.join(format!("{name}.{}", plugins::KIND)))
}

/// A line that tells the program at `path` from any other build of it, and
/// what this plc asks from what another did.
fn build_of(path: &Path) -> io::Result<String> {
    let path = fs::canonicalize(path)?;
    let meta = fs::metadata(&path)?;
    let at = meta.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default();
    let (size, at) = (meta.len(), at.as_nanos());
    Ok(format!("# {API} {} {size} {at}", path.display()))
}

/// The kind file the plugin at `path` declares, blank when it has no kind
/// of note. `None` from one that can't say, such as one built for another
/// plc. A program that does not name [`API_ENV`] is not run to find out: it
/// would do its work.
fn declared(path: &Path) -> Option<String> {
    let name = API_ENV.as_bytes();
    let program = fs::read(path).ok()?;
    if !program.windows(name.len()).any(|held| held == name) {
        return None;
    }
    let text = answer(Command::new(path).env(API_ENV, kind_api()))?;
    let declares = rc::entries(&text).any(|(key, _)| key == "names");
    Some(if declares { text } else { String::new() })
}

/// What `command` prints, unless it fails or takes over [`PATIENCE`] to end,
/// its output closed or not: every command of plc waits for it.
fn answer(command: &mut Command) -> Option<String> {
    let until = Instant::now() + PATIENCE;
    let quiet = command.stdin(Stdio::null()).stderr(Stdio::null());
    let mut child = quiet.stdout(Stdio::piped()).spawn().ok()?;
    let out = child.stdout.take()?;
    let (send, said) = mpsc::channel();
    thread::spawn(move || {
        let mut text = Vec::new();
        let read = out.take(LONGEST).read_to_end(&mut text);
        let _ = send.send(read.map(|_| text));
    });
    let said = said.recv_timeout(PATIENCE);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if said.is_ok() && Instant::now() < until => {
                thread::sleep(Duration::from_millis(1));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let text = said.ok()?.ok().filter(|_| status.success())?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

/// Keep what the plugin `name`, of this `build`, declared. It stays once that
/// is disabled: its notes are still there.
fn keep(name: &str, build: &str, said: &str) -> Result<(), String> {
    let at = kept(name)?;
    let shown = |e: io::Error| format!("{}: {e}", rc::tilde(&at));
    if let Some(dir) = at.parent() {
        fs::create_dir_all(dir).map_err(shown)?;
    }
    let new = at.with_extension(format!("new-{}", std::process::id()));
    fs::write(&new, format!("{build}\n{said}"))
        .and_then(|()| fs::rename(&new, &at))
        .inspect_err(|_| {
            let _ = fs::remove_file(&new);
        })
        .map_err(shown)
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
    plugins::is_off(name) || is_installed(name)
}

/// Whether a program on PATH can be enabled as `name`, and is not.
fn is_installed(name: &str) -> bool {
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

/// A plugin, as it is listed.
struct Row {
    name: String,
    state: &'static str,
    /// What `plc NAME` is: how the notes of its kind are named, a `program`,
    /// or a `command` of plc for no kind.
    what: &'static str,
    /// The type of its notes in `plc recent`, if it has any.
    code: &'static str,
    /// Where its notes are, or the program is, in full.
    place: String,
    /// What is said of it to people.
    shown: String,
}

impl Row {
    fn program(name: String, path: &Path, problem: Option<&str>) -> Row {
        let shown = rc::tilde(path);
        Row {
            name,
            state: if problem.is_some() { "broken" } else { "enabled" },
            what: "program",
            code: "",
            place: path.display().to_string(),
            shown: match problem {
                Some(what) => format!("{shown} ({what})"),
                None => shown,
            },
        }
    }

    /// One whose command is for the notes of `kind`. With no vault to find
    /// them in, it has no place.
    fn of_kind(name: &str, kind: Option<&Kind>, shown: String) -> Row {
        let place = kind.and_then(|kind| {
            let root = vault::palace_dir().ok()?;
            Some(match kind.naming {
                Naming::One(file) => root.join(file),
                _ => kind.dir(|| Ok(root)).ok()?,
            })
        });
        Row {
            name: name.to_string(),
            state: "enabled",
            what: kind.map_or("command", |kind| kind.naming.name()),
            code: kind.map_or("", |kind| kind.code),
            place: place.map(|p| p.display().to_string()).unwrap_or_default(),
            shown,
        }
    }
}

fn rows() -> Vec<Row> {
    let mut rows: Vec<Row> = enabled()
        .into_iter()
        .map(|plugin| {
            let (own, problem) = (plugin.own_name(), plugin.problem());
            let is_its = |file: &&KindFile| file.is_kept && file.name == own;
            let kept = kind::enabled().iter().find(is_its);
            let kind = kept.and_then(|file| file.kind.as_ref().ok());
            let code = kind.map_or("", |kind| kind.code);
            let row =
                Row::program(plugin.name.clone(), &plugin.path, problem);
            Row { code, ..row }
        })
        .collect();
    let files = kind::enabled().iter().filter(|file| !file.is_kept);
    for KindFile { name, path, kind, clash, .. } in files {
        let file = rc::tilde(path);
        let shown = match kind.as_ref().err().or(clash.as_ref()) {
            Some(why) => format!("{file} ({why})"),
            None => file,
        };
        let row = Row::of_kind(name, kind.as_ref().ok(), shown);
        rows.push(match kind {
            Ok(_) => row,
            Err(_) => Row { state: "broken", what: "kind", ..row },
        });
    }
    rows.sort_by(|a, b| (&a.name, a.state).cmp(&(&b.name, b.state)));
    rows.extend(available().into_iter().map(|(name, path)| Row {
        state: "available",
        ..Row::program(name, &path, None)
    }));
    let built_in = plugins::BUILT_IN.iter().map(|name| {
        let kind = kind::BUILT_IN.iter().find(|kind| kind.name == *name);
        let state =
            if plugins::is_off(name) { "available" } else { "enabled" };
        Row { state, ..Row::of_kind(name, kind, "built in".to_string()) }
    });
    built_in.chain(rows).collect()
}

fn list() -> String {
    let rows = rows();
    let width = rows.iter().map(|row| row.name.len()).max().unwrap_or(0);
    let lines = rows.iter().map(|Row { name, state, shown, .. }| {
        format!("  {name:<width$}  {state:<9}  {shown}")
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// `name<TAB>state<TAB>what<TAB>type<TAB>place` for each plugin, a tab in a
/// path a space.
fn tsv() -> String {
    let lines = rows().into_iter().map(|row| {
        let place = row.place.replace('\t', " ");
        [&row.name, row.state, row.what, row.code, &place].join("\t")
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// The plugins on PATH that are not enabled, by name.
fn available() -> Vec<(String, PathBuf)> {
    let mut names: Vec<String> = path_dirs()
        .filter_map(|dir| fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .filter_map(|e| plugin_name(&e.file_name()).map(str::to_string))
        .filter(|name| is_installed(name))
        .collect();
    names.sort();
    names.dedup();
    names
        .into_iter()
        .filter_map(|name| on_path(&name).map(|path| (name, path)))
        .collect()
}

fn enable(plugin: &OsStr, name: Option<String>) -> Result<String, String> {
    if let Some(built_in) = built_in(plugin) {
        return match name {
            None => turn_on(built_in),
            Some(_) => Err(format!("{built_in} is in plc, by that name")),
        };
    }
    if let Some(kind) = plugins::kind_name(Path::new(plugin)) {
        return match name {
            None => enable_kind(kind, Path::new(plugin)),
            Some(_) => Err("a kind of note goes by its file's name".into()),
        };
    }
    let (own, path) = locate(plugin)?;
    let name = name.unwrap_or_else(|| own.clone());
    check(&name)?;
    let link = link(&name)?;
    let shown = rc::tilde(&path);
    let said = declared(&path);
    if let Some(said) = said.as_ref().filter(|said| !said.is_empty()) {
        kind::declared(&own, said, &others(&own))
            .map_err(|e| format!("{shown}: its kind of note: {e}"))?;
    }
    let build = build_of(&path).map_err(|e| format!("{shown}: {e}"))?;
    if let Some(said) = said {
        keep(&own, &build, &said)?;
    }
    replace_link(&path, &link)
        .map_err(|e| format!("{}: {e}", rc::tilde(&link)))?;
    Ok(format!("Enabled {name}: {shown}"))
}

/// The plugin in plc itself that `plugin` names, if it is one's name.
fn built_in(plugin: &OsStr) -> Option<&'static str> {
    plugins::BUILT_IN.iter().copied().find(|name| plugin == *name)
}

fn turn_on(name: &str) -> Result<String, String> {
    let mark = plugins::off_mark(name)?;
    match fs::remove_file(&mark) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            Err(format!("{}: {e}", rc::tilde(&mark)))
        }
        _ => Ok(format!("Enabled {name}: built in")),
    }
}

fn turn_off(name: &str) -> Result<String, String> {
    if plugins::is_off(name) {
        return Err(format!("{name} is not enabled"));
    }
    let mark = plugins::off_mark(name)?;
    fs::create_dir_all(plugins::dir()?)
        .and_then(|()| fs::write(&mark, ""))
        .map_err(|e| format!("{}: {e}", rc::tilde(&mark)))?;
    Ok(format!("Disabled {name}"))
}

/// The kinds one `name` is to be used beside: those in plc, off or not, and
/// the enabled ones but itself, which may be read anew, or moved.
fn others(name: &str) -> Vec<Kind> {
    let in_plc = kind::BUILT_IN;
    let enabled = kind::kinds().iter().filter(|k| !in_plc.contains(k));
    in_plc.iter().chain(enabled.filter(|k| k.name != name)).copied().collect()
}

fn enable_kind(name: &str, path: &Path) -> Result<String, String> {
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let shown = rc::tilde(&path);
    let file = KindFile::read(name, path, &others(name));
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
    let place = |path: &Path| {
        let dir = fs::canonicalize(path.parent()?).ok()?;
        Some(dir.join(path.file_name()?))
    };
    if place(path) == place(link) {
        return Err(io::Error::other("leads there already"));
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

/// Drop what plc keeps of the plugin `name`, no longer enabled, and say
/// whether it was a kind of note.
fn forget(name: &str) -> Result<bool, String> {
    let is_it = |file: &&KindFile| file.is_kept && file.name == name;
    let had = kind::enabled().iter().any(|file| is_it(&file));
    if had {
        let at = kept(name)?;
        fs::remove_file(&at)
            .map_err(|e| format!("{}: {e}", rc::tilde(&at)))?;
    }
    Ok(had)
}

fn disable(name: &str) -> Result<String, String> {
    if let Some(built_in) = built_in(OsStr::new(name)) {
        return turn_off(built_in);
    }
    if !is_name(name) {
        return Err(format!("{name} is not enabled"));
    }
    let link = match find(name) {
        Some(_) => link(name)?,
        None => kind_link(name)?,
    };
    if !link.is_symlink() {
        // Once more, and plc forgets its notes too, but not those of a
        // plugin enabled by another name.
        let runs = running().iter().any(|plugin| plugin.own_name() == name);
        return match !runs && forget(name)? {
            true => Ok(format!("Forgot {name}: its notes are any others")),
            false => Err(format!("{name} is not enabled")),
        };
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

/// Whether plc itself has a command `name`, one that is off too.
fn is_reserved(name: &str) -> bool {
    plugins::BUILT_IN.contains(&name)
        || crate::builtins().iter().any(|builtin| builtin == name)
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
