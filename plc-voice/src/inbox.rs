//! The folder recordings made elsewhere are synced to: which are new, when
//! each was made, and where one goes once it is a note.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{
    DateTime, Datelike as _, Local, NaiveDate, NaiveDateTime, NaiveTime,
    TimeZone as _,
};
use plc_plugin::{expand_tilde, Context};

use crate::audio::Ffmpeg;

/// The dir in the inbox for recordings that are notes already.
const DONE: &str = "done";

pub struct Inbox {
    dir: PathBuf,
    /// The dir as the setting has it, for people.
    pub shown: String,
}

/// A recording in the inbox.
#[derive(Debug, PartialEq)]
pub struct Recording {
    pub path: PathBuf,
    pub made: DateTime<Local>,
}

impl Recording {
    /// Its file name, for people.
    pub fn name(&self) -> String {
        let name = self.path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }
}

impl Inbox {
    /// The one `voice.inbox` names, which must be there.
    pub fn of(ctx: &Context) -> Result<Inbox, String> {
        let Some(shown) = ctx.setting("inbox")? else {
            return Err("no inbox is set. In .plcrc, name the folder your \
                        recordings sync to:\n\n    voice.inbox = ~/voice"
                .into());
        };
        let dir = expand_tilde(&shown);
        if !dir.is_dir() {
            return Err(format!("voice.inbox: no folder {shown}"));
        }
        Ok(Inbox::new(dir, shown))
    }

    pub fn new(dir: PathBuf, shown: String) -> Inbox {
        Inbox { dir, shown }
    }

    /// The recordings in it, the first made first.
    pub fn recordings(
        &self,
        ffmpeg: &Ffmpeg,
    ) -> Result<Vec<Recording>, String> {
        let err = |e: std::io::Error| format!("{}: {e}", self.shown);
        let now = Local::now();
        let mut found = Vec::new();
        for entry in fs::read_dir(&self.dir).map_err(err)? {
            let path = entry.map_err(err)?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name.starts_with('.') || !path.is_file() {
                continue;
            }
            let tags = ffmpeg.tags(&path)?;
            let modified = fs::metadata(&path)
                .and_then(|m| m.modified())
                .map_or(now, DateTime::from);
            let made = made(&tags, &name, modified, now);
            found.push(Recording { path, made });
        }
        found.sort_by(|a, b| (a.made, &a.path).cmp(&(b.made, &b.path)));
        Ok(found)
    }

    /// Make the dir [`Inbox::put_away`] moves to, and try a move: a recording
    /// that is a note but can't be moved would be one again next time.
    pub fn prepare(&self) -> Result<(), String> {
        let name = format!(".plc-voice-{}", std::process::id());
        let (from, to) = (self.dir.join(&name), self.dir.join(DONE).join(name));
        let tried = fs::create_dir_all(self.dir.join(DONE))
            .and_then(|()| fs::write(&from, ""))
            .and_then(|()| fs::rename(&from, &to));
        let _ = fs::remove_file(if tried.is_ok() { to } else { from });
        tried.map_err(|e| format!("can't move to {}/{DONE}: {e}", self.shown))
    }

    /// Move `recording` to the dir of those done, over none that is there.
    pub fn put_away(&self, recording: &Path) -> Result<(), String> {
        let done = self.dir.join(DONE);
        let text = |s: Option<&OsStr>| {
            s.unwrap_or_default().to_string_lossy().into_owned()
        };
        let stem = text(recording.file_stem());
        let end = match recording.extension() {
            Some(extension) => format!(".{}", text(Some(extension))),
            None => String::new(),
        };
        let name = recording.file_name().unwrap_or_default();
        let others = (2..).map(|n| done.join(format!("{stem} {n}{end}")));
        let free = std::iter::once(done.join(name))
            .chain(others)
            .find(|path| path.symlink_metadata().is_err())
            .expect("there is always a next number");
        fs::rename(recording, free)
            .map_err(|e| format!("not moved to {DONE}: {e}"))
    }
}

/// When a recording was made: by its own `tags`, else by its `name`, else
/// when it was `modified`, which a sync may change, else `now`. A time before
/// 2000 or ahead of `now` is a clock never set, or no time at all, and is
/// passed over.
fn made(
    tags: &str,
    name: &str,
    modified: DateTime<Local>,
    now: DateTime<Local>,
) -> DateTime<Local> {
    let named = dates(name).filter_map(|(day, time)| match time {
        Some(time) => local(day.and_time(time)),
        None if modified.date_naive() == day => Some(modified),
        None => local(day.and_time(NaiveTime::MIN)),
    });
    let mut times = tagged(tags).chain(named).chain([modified]);
    times.find(|at| at.year() >= 2000 && *at <= now).unwrap_or(now)
}

/// The times in `tags`, `key=value` lines as ffmpeg writes them, the surest
/// first.
fn tagged(tags: &str) -> impl Iterator<Item = DateTime<Local>> + '_ {
    let tag = |key: &str| {
        let mut pairs = tags.lines().filter_map(|l| l.split_once('='));
        Some(pairs.find(|(k, _)| k.eq_ignore_ascii_case(key))?.1)
    };
    let zoned = |at: &str| {
        let at = DateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%S%.f%#z");
        Some(DateTime::<Local>::from(at.ok()?))
    };
    // A WAV recorder splits the two, and has no zone.
    let split = || {
        let time = tag("creation_time").filter(|t| zoned(t).is_none())?;
        let both = format!("{} {time}", tag("date")?);
        let (day, time) = dates(&both).next()?;
        local(day.and_time(time?))
    };
    let own = tag("com.apple.quicktime.creationdate").and_then(zoned);
    let made = tag("creation_time").and_then(zoned);
    [own, made, split()].into_iter().flatten()
}

/// The dates in a file's `name`, each with the time after it, as recorders
/// write them: `2026-12-21 21.40.05`, `20261221_214005`,
/// `PTT-20261221-WA0001`. A phone number may look like one too.
fn dates(
    name: &str,
) -> impl Iterator<Item = (NaiveDate, Option<NaiveTime>)> + '_ {
    let digit = |c: char| c.is_ascii_digit();
    let starts = name.char_indices().filter(move |(i, c)| {
        digit(*c) && !name[..*i].ends_with(digit)
    });
    starts.filter_map(|(i, _)| {
        let (year, rest) = digits(&name[i..], 4)?;
        let (month, rest) = digits(after(rest), 2)?;
        let (day, rest) = digits(after(rest), 2)?;
        let date = NaiveDate::from_ymd_opt(year as i32, month, day)?;
        Some((date, clock(rest)))
    })
}

/// The time `rest` of a name starts with, past what sets it off.
fn clock(rest: &str) -> Option<NaiveTime> {
    let rest = rest.strip_prefix(" at ").unwrap_or(rest);
    let rest = rest.trim_start_matches(['T', ' ', '_', '-', '.', ',']);
    let (hour, rest) = digits(rest, 2)?;
    let (minute, rest) = digits(after(rest), 2)?;
    let second = digits(after(rest), 2).map_or(0, |(second, _)| second);
    NaiveTime::from_hms_opt(hour, minute, second)
        .or_else(|| NaiveTime::from_hms_opt(hour, minute, 0))
}

/// `rest` past the one mark that may be between two numbers.
fn after(rest: &str) -> &str {
    rest.strip_prefix(['-', '.', ':', '_']).unwrap_or(rest)
}

/// The number the first `n` characters of `rest` are, and what follows.
fn digits(rest: &str, n: usize) -> Option<(u32, &str)> {
    let number = rest.get(..n)?;
    let all = number.bytes().all(|b| b.is_ascii_digit());
    Some((all.then(|| number.parse().ok())??, &rest[n..]))
}

/// `at` on this machine's clock, unless it skipped that time.
fn local(at: NaiveDateTime) -> Option<DateTime<Local>> {
    Local.from_local_datetime(&at).earliest()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(time: &str) -> DateTime<Local> {
        let format = "%Y-%m-%d %H:%M:%S";
        local(NaiveDateTime::parse_from_str(time, format).unwrap()).unwrap()
    }

    #[test]
    fn a_name_may_hold_when_it_was_made() {
        let of = |name| {
            let (day, time) = dates(name).next()?;
            Some(match time {
                Some(time) => format!("{day} {time}"),
                None => day.to_string(),
            })
        };
        for (name, want) in [
            ("2026-12-21T21.40.m4a", Some("2026-12-21 21:40:00")),
            ("20261221 214005-1A2B3C4D.m4a", Some("2026-12-21 21:40:05")),
            ("REC20261221214005.wav", Some("2026-12-21 21:40:05")),
            ("audio_2026-12-21_21-40-05.ogg", Some("2026-12-21 21:40:05")),
            ("Audio 2026-12-21 at 21.40.05.mp4", Some("2026-12-21 21:40:05")),
            ("PTT-20261221-WA0001.opus", Some("2026-12-21")),
            ("2026-12-21 10 ideas.m4a", Some("2026-12-21")),
            ("2026-12-21 99.99.m4a", Some("2026-12-21")),
            ("дом 2026.12.21.m4a", Some("2026-12-21")),
            ("2026-13-45.m4a", None),
            ("+49120261221.m4a", None),
            ("Recording 12.m4a", None),
            ("", None),
        ] {
            assert_eq!(of(name).as_deref(), want, "{name}");
        }
    }

    #[test]
    fn its_own_date_is_before_its_name_and_the_files() {
        let now = at("2026-12-24 12:00:00");
        let modified = at("2026-12-23 09:00:00");
        let made = |tags: &str, name: &str| made(tags, name, modified, now);
        let zulu = "creation_time=2026-12-20T08:15:00.000000Z";
        let instant = DateTime::parse_from_rfc3339("2026-12-20T08:15:00Z");
        let instant = instant.unwrap();
        assert_eq!(made(zulu, "2026-12-21.m4a"), instant);
        let apple = "com.apple.quicktime.creationdate=\
                     2026-12-20T09:15:00+0100\ncreation_time=junk";
        assert_eq!(made(apple, "a.mov"), instant);
        let wav = "date=2026-12-20\ncreation_time=08:15:00";
        assert_eq!(made(wav, "a.wav"), at("2026-12-20 08:15:00"));

        let named = at("2026-12-21 21:40:00");
        assert_eq!(made("", "2026-12-21 21.40.m4a"), named);
        for unset in ["1904-01-01T00:00:00Z", "2030-01-01T00:00:00Z"] {
            let tags = format!("creation_time={unset}");
            assert_eq!(made(&tags, "2026-12-21 21.40.m4a"), named);
        }
        assert_eq!(made("", "2026-12-21.m4a"), at("2026-12-21 00:00:00"));
        assert_eq!(made("", "2026-12-23.m4a"), modified);
        assert_eq!(made("", "2031-01-01.m4a"), modified);
        assert_eq!(made("encoder=x", "memo.m4a"), modified);
        let ahead = "date=2026-12-01\ncreation_time=2030-01-01T09:10:11Z";
        assert_eq!(made(ahead, "a 2026-12-21 21.40.m4a"), named);
        for call in [
            "2125101234_20261221_214000.m4a",
            "0612101234 2026-12-21 21.40.m4a",
        ] {
            assert_eq!(made("", call), named, "{call}");
        }
        assert_eq!(made("", "2026-12-25 09.00.m4a"), modified);
        let both = "com.apple.quicktime.creationdate=1904-01-01T00:00:00Z\n\
                    creation_time=2026-12-20T08:15:00Z";
        assert_eq!(made(both, "a.mov"), instant);
        for unset in ["1990-01-01 00:00:00", "2030-01-01 00:00:00"] {
            assert_eq!(super::made("", "a.wav", at(unset), now), now);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_done_that_takes_nothing_is_found_first() {
        use std::os::unix::fs::PermissionsExt as _;
        let name = format!("plc-voice-locked-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let done = dir.join(DONE);
        fs::create_dir_all(&done).unwrap();
        let mode = |mode| {
            fs::set_permissions(&done, fs::Permissions::from_mode(mode))
        };
        mode(0o555).unwrap();
        let tried = Inbox::new(dir.clone(), "~/in".into()).prepare();
        mode(0o755).unwrap();
        let left = fs::read_dir(&dir).unwrap().count();
        fs::remove_dir_all(&dir).unwrap();
        let err = tried.unwrap_err();
        assert!(err.starts_with("can't move to ~/in/done: "), "{err}");
        assert_eq!(left, 1);
    }

    #[test]
    fn one_put_away_replaces_none() {
        let name = format!("plc-voice-inbox-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(&dir).unwrap();
        let inbox = Inbox::new(dir.clone(), "x".into());
        inbox.prepare().unwrap();
        for text in ["one", "two", "three"] {
            fs::write(dir.join("a.m4a"), text).unwrap();
            inbox.put_away(&dir.join("a.m4a")).unwrap();
        }
        let read = |name| fs::read_to_string(dir.join(DONE).join(name));
        let done = ["a.m4a", "a 2.m4a", "a 3.m4a"].map(|n| read(n).unwrap());
        assert!(!dir.join("a.m4a").exists());
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(done, ["one", "two", "three"]);
    }
}
