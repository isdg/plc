//! The kinds of note, a row each: what `plc <kind>` runs by, and where the
//! rest of plc looks up a kind's dir, tag and code.
//!
//! Some are in plc, [`BUILT_IN`]. The others are files the user enabled, each
//! named `<kind>.kind` and written as `.plcrc` is:
//!
//! ```text
//! names = index
//! dir = notes/cooking
//! code = re
//! ```

use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use crate::rc::{self, Rc, NOTES};
use crate::{dated, fold_name, index, note, notes, plugins};

/// A kind of note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// How they take shots, if they do.
    pub shots: Option<Shots>,
    pub naming: Naming,
}

/// How the notes of a kind take shots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shots {
    /// What `plc recent` shows one as.
    pub code: &'static str,
    /// Where the last one is recorded too, beside [`note::LAST_SHOT`].
    pub last: Option<&'static str>,
    /// The option that has a shot go to them, if it takes one.
    pub flag: Option<&'static str>,
}

/// How long a note named by date is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Day,
    Week,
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
    Dated(Period),
    /// Not at all: there is one, at this path in the vault.
    One(&'static str),
    /// By the program that makes them, so plc has no command for them. What
    /// they say is the program's too: no prose to count or to wrap.
    Own,
}

impl Naming {
    /// What a kind file calls it; `dated` is for those in plc alone.
    pub fn name(self) -> &'static str {
        match self {
            Naming::Given => "given",
            Naming::Week => "week",
            Naming::Index => "index",
            Naming::Dated(_) => "dated",
            Naming::One(_) => "one",
            Naming::Own => "own",
        }
    }
}

pub const NOTE: Kind = Kind {
    name: "note",
    aliases: &["add", "no"],
    subdir: NOTES,
    tag: "triage",
    code: "nt",
    shots: None,
    naming: Naming::Given,
};

pub const DAILY: Kind = Kind {
    name: "daily",
    aliases: &[],
    subdir: dated::DAILY,
    tag: "daily",
    code: "dl",
    shots: Some(Shots { code: "ds", last: None, flag: None }),
    naming: Naming::Dated(Period::Day),
};

pub const WEEKLY: Kind = Kind {
    name: "weekly",
    aliases: &[],
    subdir: dated::WEEKLY,
    tag: "weekly",
    code: "wk",
    shots: Some(Shots {
        code: "ws",
        last: Some(note::LAST_WEEKLY_SHOT),
        flag: Some("-w"),
    }),
    naming: Naming::Dated(Period::Week),
};

/// The kinds in plc itself.
pub static BUILT_IN: &[Kind] = &[DAILY, WEEKLY, NOTE];

/// The names in use that are no kind's: plc's commands, the keys of `plc
/// config`, and what else has a `last-<name>` file beside those of kinds.
pub const RESERVED: &[&str] = &[
    "shot", "stat", "recent", "doctor", "config", "init", "plugin", "help",
    "mv", "links", "vault", "cats", "notes", "weekly-shot", "transactions",
];

/// Every kind: those in plc that are not off, then the enabled ones that can
/// be used.
pub fn kinds() -> &'static [Kind] {
    static KINDS: LazyLock<Vec<Kind>> = LazyLock::new(|| {
        let files = enabled().iter();
        let usable = files.filter_map(|file| file.kind.as_ref().ok());
        let on = BUILT_IN.iter().filter(|k| !plugins::is_off(k.name));
        on.chain(usable).copied().collect()
    });
    &KINDS
}

/// The kind files that are enabled, by name.
pub fn enabled() -> &'static [KindFile] {
    static FILES: LazyLock<Vec<KindFile>> = LazyLock::new(|| {
        plugins::dir().map(|dir| load(&dir)).unwrap_or_default()
    });
    &FILES
}

/// The file of a kind of note.
#[derive(Debug)]
pub struct KindFile {
    pub name: String,
    pub path: PathBuf,
    /// Whether a plugin declared it, not a file the user enabled: plc keeps
    /// what it said.
    pub is_kept: bool,
    /// The kind it declares, or why plc can't use it.
    pub kind: Result<Kind, String>,
    /// How it clashes with another enabled one, if it does. Both are used:
    /// which of them to change is not plc's to say.
    pub clash: Option<String>,
    /// The keys in it that plc does not know; they are ignored.
    pub unknown: Vec<&'static str>,
}

impl KindFile {
    /// Read the file at `path` of the kind `name`, to be used beside
    /// `others`.
    pub fn read(name: &str, path: PathBuf, others: &[Kind]) -> KindFile {
        let mut unknown = Vec::new();
        let text = fs::read_to_string(&path).map_err(|e| match e.kind() {
            ErrorKind::NotFound => "missing".to_string(),
            _ => e.to_string(),
        });
        let kind = text.and_then(|text| {
            let kind = parse(leak(name), leak(&text), &mut unknown)?;
            check(&kind, others).map(|()| kind)
        });
        let (name, clash) = (name.to_string(), None);
        KindFile { name, path, is_kept: false, kind, clash, unknown }
    }
}

/// The kind `name` that `text` declares, to be used beside `others`.
pub fn declared(
    name: &str,
    text: &str,
    others: &[Kind],
) -> Result<Kind, String> {
    let kind = parse(leak(name), leak(text), &mut Vec::new())?;
    check(&kind, others).map(|()| kind)
}

/// A kind lasts as long as the process: each file is read once.
fn leak(text: &str) -> &'static str {
    Box::leak(text.into())
}

/// The kind files linked in `dir`, by name, then those kept there of plugins.
/// The user's comes before a plugin's of the same name.
fn load(dir: &Path) -> Vec<KindFile> {
    let mut files: Vec<KindFile> = Vec::new();
    for link in listed(dir) {
        let Some(name) = plugins::kind_name(&link) else { continue };
        let leads_to = fs::read_link(&link).map(|path| dir.join(path));
        let path = leads_to.unwrap_or(link.clone());
        files.push(KindFile::read(name, path, BUILT_IN));
    }
    for path in listed(&dir.join(plugins::KEPT)) {
        let Some(name) = plugins::kind_name(&path) else { continue };
        if declares(&path) && files.iter().all(|file| file.name != name) {
            let file = KindFile::read(name, path.clone(), BUILT_IN);
            files.push(KindFile { is_kept: true, ..file });
        }
    }
    let kinds: Vec<Kind> =
        files.iter().filter_map(|file| file.kind.clone().ok()).collect();
    for file in &mut files {
        let Ok(kind) = &file.kind else { continue };
        let others: Vec<Kind> =
            kinds.iter().filter(|k| k.name != kind.name).copied().collect();
        file.clash = check(kind, &others).err();
    }
    files
}

/// What is in `dir`, by name.
fn listed(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = entries.map(|e| e.path()).collect();
    paths.sort();
    paths
}

/// Whether the file plc keeps for a plugin at `path` has a kind of note:
/// there is one too for a plugin that has none, to know that it was asked.
fn declares(path: &Path) -> bool {
    let text = fs::read_to_string(path).unwrap_or_default();
    let mut entries = rc::entries(&text);
    entries.next().is_some()
}

fn parse(
    name: &'static str,
    text: &'static str,
    unknown: &mut Vec<&'static str>,
) -> Result<Kind, String> {
    let [mut names, mut dir, mut file, mut code, mut tag] = [None; 5];
    for (key, value) in rc::entries(text) {
        let slot = match key {
            "names" => &mut names,
            "dir" => &mut dir,
            "file" => &mut file,
            "code" => &mut code,
            "tag" => &mut tag,
            _ => {
                unknown.push(key);
                continue;
            }
        };
        *slot = Some(value).filter(|value| !value.is_empty());
    }
    let set = |key: &str, value: Option<&'static str>| {
        value.ok_or_else(|| format!("{key} is not set"))
    };
    let naming = match set("names", names)? {
        "given" => Naming::Given,
        "week" => Naming::Week,
        "index" => Naming::Index,
        "one" => Naming::One(set("file", file)?),
        "own" => Naming::Own,
        other => {
            let what = "is not given, week, index, one or own";
            return Err(format!("names: `{other}` {what}"));
        }
    };
    let is_one = matches!(naming, Naming::One(_));
    if is_one && dir.is_some() || !is_one && file.is_some() {
        return Err("names = one goes with file, the others with dir".into());
    }
    let subdir = if is_one { "" } else { set("dir", dir)? };
    Ok(Kind {
        name,
        aliases: &[],
        subdir: subdir.trim_end_matches('/'),
        tag: tag.unwrap_or(name),
        code: set("code", code)?,
        shots: None,
        naming,
    })
}

/// Refuse a `kind` that can't be used beside `others`.
fn check(kind: &Kind, others: &[Kind]) -> Result<(), String> {
    let Kind { name, subdir, tag, code, naming, .. } = *kind;
    if !plugins::is_name(name) {
        let what = "a kind's name is lowercase letters, digits and -";
        return Err(format!("`{name}`: {what}"));
    }
    let has = |k: &Kind| k.name == name || k.aliases.contains(&name);
    if RESERVED.contains(&name) || others.iter().any(has) {
        return Err(format!("{name} is a name plc has already"));
    }
    if naming == Naming::Index && name.ends_with(|c: char| c.is_ascii_digit())
    {
        return Err(format!("`{name}`: a number can't follow a digit"));
    }
    let fits = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    if code.len() != 2 || !code.bytes().all(fits) {
        let what = "is not two lowercase letters or digits";
        return Err(format!("code: `{code}` {what}"));
    }
    let has = |k: &&Kind| {
        k.code == code || k.shots.is_some_and(|shots| shots.code == code)
    };
    if let Some(other) = others.iter().find(has) {
        return Err(format!("code: `{code}` is that of {}", other.name));
    }
    if !note::is_tag(tag) {
        return Err(format!("tag: `{tag}` must not contain brackets"));
    }
    if let Naming::One(file) = naming {
        if !is_inside(file) || !file.ends_with(".md") {
            return Err(format!("file: `{file}` is not a note in the vault"));
        }
        let is_same = |k: &&Kind| {
            let theirs = match k.naming {
                Naming::One(theirs) => theirs,
                _ => return false,
            };
            fold_name(theirs) == fold_name(file)
        };
        return match others.iter().find(is_same) {
            Some(k) => Err(format!("file: `{file}` is that of {}", k.name)),
            None => Ok(()),
        };
    }
    if !is_inside(subdir) {
        return Err(format!("dir: `{subdir}` is not a dir in the vault"));
    }
    match others.iter().find(|other| meets(kind, other)) {
        Some(Kind { name, subdir: theirs, .. }) => Err(format!(
            "dir: `{subdir}` overlaps {theirs}, the dir of {name}"
        )),
        None => Ok(()),
    }
}

/// Whether `subdir` leads somewhere in a vault that holds its notes: none
/// are in hidden dirs, and a `~` would be one of that name.
fn is_inside(subdir: &str) -> bool {
    let normal = |part| match part {
        Component::Normal(name) => !name.as_encoded_bytes().starts_with(b"."),
        _ => false,
    };
    let is_home = subdir.starts_with('~');
    !(subdir.is_empty() || is_home)
        && Path::new(subdir).components().all(normal)
}

/// Whether a note can be in the dirs of both `kind` and `other`, by case
/// too, which some file systems ignore. The dir of [`NOTE`] may hold that of
/// another: see `plc recent`.
fn meets(kind: &Kind, other: &Kind) -> bool {
    if !other.has_dir() {
        return false;
    }
    let [ours, theirs] =
        [kind, other].map(|k| PathBuf::from(fold_name(k.subdir)));
    (theirs.starts_with(&ours) && *kind != NOTE)
        || (ours.starts_with(&theirs) && *other != NOTE)
        || ours == theirs
}

/// The kind, of `kinds`, of the note at `path` in the vault at `root`, whose
/// notes dir is `triage`; none when it is where plc keeps no such note.
pub fn of<'a>(
    kinds: &'a [Kind],
    root: &Path,
    triage: &Path,
    path: &Path,
) -> Option<&'a Kind> {
    let is_it = |k: &&Kind| match k.naming {
        Naming::One(file) => path == root.join(file),
        _ => false,
    };
    let holds = |k: &&Kind| {
        k.has_dir() && **k != NOTE && path.starts_with(root.join(k.subdir))
    };
    let is_first =
        |k: &&Kind| matches!(k.naming, Naming::Dated(_) | Naming::Own);
    let found = kinds.iter().find(is_it);
    found
        .or_else(|| kinds.iter().filter(is_first).find(holds))
        .or_else(|| kinds.iter().find(holds))
        // The notes dir comes after the others: it may be one they are in.
        .or_else(|| path.starts_with(triage).then_some(&NOTE))
}

/// Whether the note at `path` of the vault at `root` is one that a program
/// makes: see [`Naming::Own`].
pub fn is_own(kinds: &[Kind], root: &Path, path: &Path) -> bool {
    let mut own = kinds.iter().filter(|kind| kind.naming == Naming::Own);
    own.any(|kind| path.starts_with(root.join(kind.subdir)))
}

/// The kind, of `kinds`, that gave the note at `path` its name, which plc
/// then finds it by. One named by hand has none, in whatever dir it is.
pub fn names<'a>(
    kinds: &'a [Kind],
    root: &Path,
    path: &Path,
) -> Option<&'a Kind> {
    let stem = notes::stem(path)?;
    let file = path.file_name()?.to_str()?;
    kinds.iter().find(|kind| {
        let within = path.starts_with(root.join(kind.subdir));
        match kind.naming {
            Naming::Given => false,
            Naming::One(one) => path == root.join(one),
            Naming::Dated(_) | Naming::Own => within,
            Naming::Index => {
                within && index::base_of(kind.name, file).is_some()
            }
            Naming::Week => {
                let week = stem.strip_prefix(kind.name);
                within && week.is_some_and(|w| w.starts_with('-'))
            }
        }
    })
}

impl Kind {
    /// Whether its notes are in a dir of theirs.
    pub fn has_dir(&self) -> bool {
        !matches!(self.naming, Naming::One(_))
    }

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
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    const RECIPE: &str = "names = index\ndir = notes/cooking/\ncode = re\n";

    fn read(name: &str, text: &str) -> KindFile {
        let dir = Dir::new(&format!("read-{name}"));
        let path = dir.0.join("x.kind");
        fs::write(&path, text).unwrap();
        KindFile::read(name, path, BUILT_IN)
    }

    /// A dir of its own, removed when dropped.
    struct Dir(PathBuf);

    impl Dir {
        fn new(tag: &str) -> Dir {
            static MADE: AtomicU32 = AtomicU32::new(0);
            let n = MADE.fetch_add(1, Ordering::Relaxed);
            let name = format!("plc-kind-{tag}-{}-{n}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_built_in_kind_passes_the_checks_of_a_file() {
        for (i, kind) in BUILT_IN.iter().enumerate() {
            let others = [&BUILT_IN[..i], &BUILT_IN[i + 1..]].concat();
            assert_eq!(check(kind, &others), Ok(()), "{}", kind.name);
        }
    }

    #[test]
    fn a_file_declares_a_kind() {
        let recipe = Kind {
            name: "recipe",
            aliases: &[],
            subdir: "notes/cooking",
            tag: "recipe",
            code: "re",
            shots: None,
            naming: Naming::Index,
        };
        assert_eq!(read("recipe", RECIPE).kind, Ok(recipe));
        let text = format!("# mine\n{RECIPE}tag = food\nnames = given\nx=1\n");
        let file = read("recipe", &text);
        let food = Kind { tag: "food", naming: Naming::Given, ..recipe };
        assert_eq!(file.kind, Ok(food));
        assert_eq!(file.unknown, ["x"]);
        let text = "names = one\nfile = notes/a.md\ncode = re\n";
        let naming = Naming::One("notes/a.md");
        let one = Kind { subdir: "", naming, ..recipe };
        assert_eq!(read("recipe", text).kind, Ok(one));
        let own = Kind { naming: Naming::Own, ..recipe };
        let text = format!("{RECIPE}names = own\n");
        assert_eq!(declared("recipe", &text, BUILT_IN), Ok(own));
    }

    #[test]
    fn a_naming_is_called_what_a_file_calls_it() {
        for name in ["given", "week", "index", "one", "own"] {
            let place = if name == "one" { "file = a.md" } else { "dir = a" };
            let text = format!("names = {name}\n{place}\ncode = re\n");
            let kind = declared("recipe", &text, &[]).unwrap();
            assert_eq!(kind.naming.name(), name);
        }
    }

    #[test]
    fn a_kind_plc_cant_use_says_why() {
        for (name, text, want) in [
            ("recipe", "dir = a\ncode = re", "names is not set"),
            ("recipe", "names = week\ncode = re", "dir is not set"),
            ("recipe", "names = week\ndir = a", "code is not set"),
            ("recipe", "names =\ndir = a\ncode = re", "names is not set"),
            ("recipe", "names = dated\ndir = a\ncode = re", "`dated` is not"),
            ("Recipe", RECIPE, "lowercase letters, digits and -"),
            ("a.b", RECIPE, "lowercase letters, digits and -"),
            ("weekly", RECIPE, "weekly is a name plc has already"),
            ("add", RECIPE, "add is a name plc has already"),
            ("stat", RECIPE, "stat is a name plc has already"),
            ("cats", RECIPE, "cats is a name plc has already"),
            ("weekly-shot", RECIPE, "weekly-shot is a name plc has"),
            ("mp3", RECIPE, "`mp3`: a number can't follow a digit"),
        ] {
            let err = read(name, text).kind.unwrap_err();
            assert!(err.contains(want), "{name}: {err}");
        }
        let with = |key: &str, value: &str| {
            let text = format!("{RECIPE}{key} = {value}\n");
            read("recipe", &text).kind.map(drop)
        };
        for code in ["r", "rec", "RE", "r-", "é", "wk", "ds", "nt"] {
            assert!(with("code", code).is_err(), "{code}");
        }
        for dir in [
            "/", "/a", "~", "~/a", ".", "./a", "..", "a/../b", "notes/.a",
            "notes",
            "notes/management/weekly", "notes/management/Weekly",
            "notes/management/daily/x", "notes/triage",
        ] {
            let err = with("dir", dir).unwrap_err();
            assert!(err.starts_with("dir: "), "{err}");
        }
        for dir in ["a", "notes/triage/a", "notes/management/todo"] {
            assert_eq!(with("dir", dir), Ok(()), "{dir}");
        }
        let both = "names = one goes with file";
        assert!(with("file", "a.md").unwrap_err().starts_with(both));
        assert!(with("names", "one").unwrap_err() == "file is not set");
        for (file, want) in [
            ("../a.md", "file: `../a.md` is not a note in the vault"),
            ("a", "file: `a` is not a note in the vault"),
            ("notes/management/daily/a.md", ""),
        ] {
            let text = format!("names = one\nfile = {file}\ncode = re\n");
            let err = read("recipe", &text).kind.err().unwrap_or_default();
            assert_eq!(err, want);
        }
        let one = "names = one\nfile = a.md\ncode = re\n";
        let others = [declared("menu", one, BUILT_IN).unwrap()];
        let same = one.replace("a.md", "A.md").replace("re", "ru");
        let err = declared("recipe", &same, &others).unwrap_err();
        assert_eq!(err, "file: `A.md` is that of menu");
        let text = "names = one\nfile = a.md\ncode = re\ndir = a";
        assert!(read("recipe", text).kind.unwrap_err().starts_with(both));
        assert!(with("tag", "[a]").unwrap_err().starts_with("tag: "));
        let digit = with("names", "given").and(
            read("mp3", &format!("{RECIPE}names = given")).kind.map(drop),
        );
        assert_eq!(digit, Ok(()));
    }

    #[test]
    fn two_that_clash_are_both_used_and_say_so() {
        let dir = Dir::new("load");
        let write = |name: &str, text: &str| {
            fs::write(dir.0.join(name), text).unwrap();
        };
        let week = |dir| format!("names = week\ndir = {dir}\ncode = xx\n");
        write("a.kind", &week("notes/a"));
        write("b.kind", &week("notes/b"));
        write("plc-voice", "a program\n");
        write("a.new-1", "");
        symlink("gone.kind", dir.0.join("c.kind")).unwrap();
        let files = load(&dir.0);
        let found: Vec<_> = files
            .iter()
            .map(|f| (f.name.as_str(), f.kind.is_ok(), f.clash.as_deref()))
            .collect();
        let with = |other| format!("code: `xx` is that of {other}");
        let (a, b) = (with("a"), with("b"));
        let want = [
            ("a", true, Some(b.as_str())),
            ("b", true, Some(a.as_str())),
            ("c", false, None),
        ];
        assert_eq!(found, want);
        assert_eq!(files[2].kind, Err("missing".to_string()));
        assert_eq!(files[2].path, dir.0.join("gone.kind"));
        assert!(load(&dir.0.join("none")).is_empty());
    }
}
