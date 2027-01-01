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
use crate::{dated, fold_name, note, plugins};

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

/// The kinds in plc itself.
pub static BUILT_IN: &[Kind] = &[DAILY, WEEKLY, TODO, MURMUR, ISG, NOTE];

/// The names in use that are no kind's: plc's commands, the keys of `plc
/// config`, and what else has a `last-<name>` file beside those of kinds.
pub const RESERVED: &[&str] = &[
    "shot", "top", "stat", "recent", "doctor", "config", "init", "plugin",
    "help", "vault", "cats", "notes", "weekly-shot", "transactions",
];

/// The codes `plc recent` shows what is no kind of note as.
pub const OTHER_CODES: &[&str] = &["ds", "ws", "pt", "lr"];

/// Every kind: those in plc, then the enabled ones that can be used.
pub fn kinds() -> &'static [Kind] {
    static KINDS: LazyLock<Vec<Kind>> = LazyLock::new(|| {
        let files = enabled().iter();
        let usable = files.filter_map(|file| file.kind.as_ref().ok());
        BUILT_IN.iter().chain(usable).copied().collect()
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
        KindFile { name, path, kind, clash, unknown }
    }
}

/// A kind lasts as long as the process: each file is read once.
fn leak(text: &str) -> &'static str {
    Box::leak(text.into())
}

/// The kind files linked in `dir`, by name.
fn load(dir: &Path) -> Vec<KindFile> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut links: Vec<PathBuf> = entries.map(|e| e.path()).collect();
    links.sort();
    let mut files = Vec::new();
    for link in links {
        let Some(name) = plugins::kind_name(&link) else { continue };
        let path = match fs::read_link(&link) {
            Ok(path) => dir.join(path),
            Err(_) => link.clone(),
        };
        files.push(KindFile::read(name, path, BUILT_IN));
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

fn parse(
    name: &'static str,
    text: &'static str,
    unknown: &mut Vec<&'static str>,
) -> Result<Kind, String> {
    let (mut names, mut dir, mut code, mut tag) = (None, None, None, None);
    for (key, value) in rc::entries(text) {
        let slot = match key {
            "names" => &mut names,
            "dir" => &mut dir,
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
    Ok(Kind {
        name,
        aliases: &[],
        subdir: set("dir", dir)?.trim_end_matches('/'),
        tag: tag.unwrap_or(name),
        code: set("code", code)?,
        naming: match set("names", names)? {
            "given" => Naming::Given,
            "week" => Naming::Week,
            "index" => Naming::Index,
            other => {
                let what = "is not given, week or index";
                return Err(format!("names: `{other}` {what}"));
            }
        },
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
    if OTHER_CODES.contains(&code) {
        return Err(format!("code: `{code}` is taken"));
    }
    if let Some(other) = others.iter().find(|k| k.code == code) {
        return Err(format!("code: `{code}` is that of {}", other.name));
    }
    if !note::is_tag(tag) {
        return Err(format!("tag: `{tag}` must not contain brackets"));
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
    let [ours, theirs] =
        [kind, other].map(|k| PathBuf::from(fold_name(k.subdir)));
    (theirs.starts_with(&ours) && *kind != NOTE)
        || (ours.starts_with(&theirs) && *other != NOTE)
        || ours == theirs
}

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
            naming: Naming::Index,
        };
        assert_eq!(read("recipe", RECIPE).kind, Ok(recipe));
        let text = format!("# mine\n{RECIPE}tag = food\nnames = given\nx=1\n");
        let file = read("recipe", &text);
        let food = Kind { tag: "food", naming: Naming::Given, ..recipe };
        assert_eq!(file.kind, Ok(food));
        assert_eq!(file.unknown, ["x"]);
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
            ("todo", RECIPE, "todo is a name plc has already"),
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
        for code in ["r", "rec", "RE", "r-", "é", "td", "ds", "lr"] {
            assert!(with("code", code).is_err(), "{code}");
        }
        for dir in [
            "/", "/a", "~", "~/a", ".", "./a", "..", "a/../b", "notes/.a",
            "notes",
            "notes/management/todo", "notes/management/Todo",
            "notes/management/daily/x", "notes/triage",
        ] {
            let err = with("dir", dir).unwrap_err();
            assert!(err.starts_with("dir: "), "{err}");
        }
        for dir in ["a", "notes/triage/a", "notes/management/todos"] {
            assert_eq!(with("dir", dir), Ok(()), "{dir}");
        }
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
