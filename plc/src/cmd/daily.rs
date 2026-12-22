//! `plc daily` — create/resolve a daily note and print its path.
//!
//! Ports `daily()` (palace.zsh): takes a date as `DD [MM [YY]]` or `+N`/`-N`
//! days, read as the stat commands read it (see [`when`]), defaults each
//! missing field to today, and marks a note for any other day with a `*`.

use std::fs;
use std::io;
use std::path::Path;

use chrono::{Datelike, Local, NaiveDate};
use clap::Args;

use crate::cmd::fold::{self, Target};
use crate::cmd::when::{self, Scope, Span};
use crate::config::Palace;
use crate::note::{self, NoteOpts};

/// The daily tree; each note goes in its `<YYYY>/<MM>` subdir.
pub(crate) const SUBDIR: &str = "notes/management/daily";

#[derive(Args)]
pub struct DailyArgs {
    /// Date as `DD [MM [YY|YYYY]]`, today's for any field left off, or
    /// `+N`/`-N` days from today.
    #[arg(value_name = "DD MM YY", allow_negative_numbers = true)]
    positional: Vec<String>,
    /// Resolve the note and report `new|old<TAB><path>` without creating it.
    /// Lets the shell prompt before a new note is actually written.
    #[arg(long = "check")]
    check: bool,
    /// Fold the day's shots into its note instead, and print the notes
    /// that took one: each moves in under its stamp, and links to it then
    /// name the note. With no date, every day's up to today; a month, year
    /// or `FROM .. TO`, as `plc stat` takes it, each day's.
    #[arg(long = "fold", conflicts_with_all = ["check", "new", "postfix"])]
    fold: bool,
    /// With `-x TEXT`, make or reopen a `…+TEXT.md` note of its own rather
    /// than leave a block in the day's note.
    #[arg(short = 'n', long = "new", requires = "postfix")]
    new: bool,
    #[command(flatten)]
    pub note: note::NoteArgs,
}

pub fn run(
    palace: &Palace,
    args: DailyArgs,
    opts: &NoteOpts,
) -> Result<String, String> {
    let today = Local::now().date_naive();
    if args.fold {
        return fold_days(palace.root(), &args.positional, today, opts);
    }
    let date = resolve(&args.positional, today)?;
    let daily = note_of(date, today);

    if args.check {
        let (new, path) = note::would_create_dated(
            palace.root(),
            &daily.subdir,
            &daily.filename,
            args.new,
            opts,
        );
        let status = if new { "new" } else { "old" };
        return Ok(format!("{status}\t{}", path.display()));
    }

    note::ensure_dated(
        palace.root(),
        &daily.subdir,
        &daily.filename,
        "daily",
        daily.marker,
        args.new,
        opts,
    )
    .map(|p| p.display().to_string())
    .map_err(|e| format!("daily: {e}"))
}

/// Fold the shots of the days `positional` names, or of every day up to
/// `today` when it names none, and list the notes that took one.
fn fold_days(
    root: &Path,
    positional: &[String],
    today: NaiveDate,
    opts: &NoteOpts,
) -> Result<String, String> {
    let err = |e: io::Error| format!("daily: {e}");
    let targets = if positional.is_empty() {
        backlog(root, today).map_err(err)?
    } else if let Some((first, last)) = span(positional, today)? {
        days_of(first, last, today)
    } else {
        vec![note_of(resolve(positional, today)?, today)]
    };
    fold::run(root, &targets, opts)
        .map(|into| fold::lines(&into))
        .map_err(err)
}

/// The daily note of `day`, marked with `*` unless it is `today`.
pub(crate) fn note_of(day: NaiveDate, today: NaiveDate) -> Target {
    let subdir = format!("{SUBDIR}/{:04}/{:02}", day.year(), day.month());
    Target {
        first: day,
        last: day,
        shots: subdir.clone(),
        subdir,
        filename: format!("{day}.md"),
        tag: "daily",
        marker: (day != today).then_some("*"),
    }
}

/// The daily notes from `first` to `last`, both included.
fn days_of(first: NaiveDate, last: NaiveDate, today: NaiveDate) -> Vec<Target> {
    let days = first.iter_days().take_while(|day| *day <= last);
    days.map(|day| note_of(day, today)).collect()
}

/// The daily notes up to `today` of every month the daily tree of the
/// vault at `root` has a `YYYY/MM` dir for.
fn backlog(root: &Path, today: NaiveDate) -> io::Result<Vec<Target>> {
    let tree = root.join(SUBDIR);
    let mut days = Vec::new();
    for (year, y) in numbered(&tree, 4)? {
        for (_, m) in numbered(&tree.join(year), 2)? {
            if !(1..=12).contains(&m) {
                continue;
            }
            let (first, last) = Scope::Month(y as i32, m).span();
            days.extend(days_of(first, last.min(today), today));
        }
    }
    days.sort_by_key(|target| target.first);
    Ok(days)
}

/// The dirs in `dir` named by a number `width` digits wide, with it.
pub(crate) fn numbered(
    dir: &Path,
    width: usize,
) -> io::Result<Vec<(String, u32)>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let digits = name.bytes().all(|b| b.is_ascii_digit());
        if name.len() == width && digits && entry.file_type()?.is_dir() {
            let n = name.parse().expect("digits");
            found.push((name, n));
        }
    }
    Ok(found)
}

/// The first and last day `positional` names for `--fold`, read as `plc
/// stat` reads it, when it is more than one day.
fn span(
    positional: &[String],
    today: NaiveDate,
) -> Result<Option<(NaiveDate, NaiveDate)>, String> {
    match when::parse_span(positional, today) {
        Ok(Span::Scope(Scope::Day(_))) => Ok(None),
        Ok(Span::Scope(scope)) => Ok(Some(scope.span())),
        Ok(Span::Days(first, last)) => Ok(Some((first, last))),
        Err(e) => Err(format!("daily: {e}")),
    }
}

/// The day `positional` names against `today`: one day, never a whole
/// month or year.
fn resolve(
    positional: &[String],
    today: NaiveDate,
) -> Result<NaiveDate, String> {
    match when::parse(positional, today) {
        Ok(Scope::Day(day)) => Ok(day),
        Ok(_) => Err("daily: a daily note is one day: DD MM YY".to_string()),
        Err(e) => Err(format!("daily: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 6, 20).unwrap()
    }

    fn day(fields: &[&str]) -> Result<NaiveDate, String> {
        let fields: Vec<String> =
            fields.iter().map(|f| f.to_string()).collect();
        resolve(&fields, today())
    }

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn defaults_to_today() {
        assert_eq!(day(&[]), Ok(today()));
    }

    #[test]
    fn fields_left_off_are_today() {
        assert_eq!(day(&["05"]), Ok(ymd(2026, 6, 5)));
        assert_eq!(day(&["05", "05"]), Ok(ymd(2026, 5, 5)));
        assert_eq!(day(&["05", "05", "25"]), Ok(ymd(2025, 5, 5)));
        assert_eq!(day(&["12", "3", "2019"]), Ok(ymd(2019, 3, 12)));
    }

    #[test]
    fn an_offset_is_days_from_today() {
        assert_eq!(day(&["+1"]), Ok(ymd(2026, 6, 21)));
        assert_eq!(day(&["-20"]), Ok(ymd(2026, 5, 31)));
    }

    #[test]
    fn bad_dates_are_refused() {
        let err = day(&["31", "2"]).unwrap_err();
        assert_eq!(err, "daily: no such day: 31 02 2026");
        let err = day(&["1", "2", "3", "4"]).unwrap_err();
        assert_eq!(err, "daily: a date is at most DD MM YY");
        let err = day(&["-", "05"]).unwrap_err();
        assert_eq!(err, "daily: a daily note is one day: DD MM YY");
    }
}
