//! `plc weekly` — create/resolve a week's note and print its path.
//!
//! Ports `weekly()` (palace.zsh): target
//! `notes/management/weekly/<YYYY-Www>.md`, tag `weekly`, the week starting
//! on `week_start` (see [`week::label`]), this week or `+N`/`-N` weeks off,
//! marking a note for any other week with a `*`. `--fold` folds the shots
//! written beside the weekly notes instead, each into its own week's.

use std::io;
use std::path::Path;

use chrono::{Local, NaiveDate, Weekday};
use clap::Args;
use plc_core::dated::{self, Target, WEEKLY};
use plc_core::{rc, week, when};

use crate::cmd::fold;
use crate::cmd::list::{self, ListArgs};
use crate::cmd::recent::Kind;
use crate::config::Palace;
use crate::note::{self, NoteOpts};

#[derive(Args)]
pub struct WeeklyArgs {
    /// `+N`/`-N` weeks from this week.
    #[arg(
        value_name = "+N",
        allow_negative_numbers = true,
        value_parser = when::offset
    )]
    offset: Option<i64>,
    /// Fold the shots written beside the weekly notes into the note of
    /// their week instead, and print the notes that took one: with no
    /// offset, every week's up to this one.
    #[arg(long = "fold", conflicts_with_all = ["new", "postfix"])]
    fold: bool,
    /// With `-x TEXT`, make or reopen a `…+TEXT.md` note of its own rather
    /// than leave a block in the week's note.
    #[arg(short = 'n', long = "new", requires = "postfix")]
    new: bool,
    #[command(flatten)]
    listed: ListArgs,
    #[command(flatten)]
    pub note: note::NoteArgs,
}

pub fn run(
    palace: &Palace,
    args: WeeklyArgs,
    opts: &NoteOpts,
) -> Result<String, String> {
    let start = rc::week_start().map_err(|e| format!("weekly: {e}"))?;
    let today = Local::now().date_naive();
    let (root, dir) = (palace.root(), palace.root().join(WEEKLY));
    let this = week::label(today, start);
    let answer = args.listed.answer(
        &dir,
        || list::dated(root, &dir, Kind::Weekly, list::is_week),
        |note| list::date(note) <= this.as_str(),
    );
    if let Some(answer) = answer {
        return answer.map_err(|e| format!("weekly: {e}"));
    }
    let day = resolve(args.offset.unwrap_or(0), today)
        .map_err(|e| format!("weekly: {e}"))?;
    let target = dated::weekly(day, today, start);
    if args.fold {
        let targets = match args.offset {
            Some(_) => Ok(vec![target]),
            None => backlog(palace.root(), today, start),
        };
        return targets
            .and_then(|targets| fold::run(palace.root(), &targets, opts))
            .map(|into| fold::lines(&into))
            .map_err(|e| format!("weekly: {e}"));
    }
    note::ensure_dated(
        palace.root(),
        &target.subdir,
        &target.filename,
        target.tag,
        target.marker,
        args.new,
        opts,
    )
    .map(|p| p.display().to_string())
    .map_err(|e| format!("weekly: {e}"))
}

/// The notes of the weeks up to the one of `today` that have a shot
/// beside the weekly notes of the vault at `root`.
fn backlog(
    root: &Path,
    today: NaiveDate,
    start: Weekday,
) -> io::Result<Vec<Target>> {
    let this = week::first_day(today, start);
    let mut firsts: Vec<NaiveDate> = fold::shot_days(&root.join(WEEKLY))?
        .into_iter()
        .map(|day| week::first_day(day, start))
        .filter(|first| *first <= this)
        .collect();
    firsts.dedup();
    Ok(firsts.into_iter().map(|f| dated::weekly(f, today, start)).collect())
}

/// A day of the week `weeks` after the one holding `today`.
fn resolve(weeks: i64, today: NaiveDate) -> Result<NaiveDate, String> {
    let days = weeks
        .checked_mul(7)
        .ok_or_else(|| format!("offset out of range: {weeks:+}"))?;
    when::shift(today, days)
}

#[cfg(test)]
mod tests {
    use chrono::Weekday;

    use super::*;

    fn label(weeks: i64, today: NaiveDate, start: Weekday) -> String {
        week::label(resolve(weeks, today).unwrap(), start)
    }

    #[test]
    fn an_offset_counts_weeks_from_this_one() {
        let fri = NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
        assert_eq!(label(0, fri, Weekday::Mon), "2026-W47");
        assert_eq!(label(1, fri, Weekday::Mon), "2026-W48");
        assert_eq!(label(-1, fri, Weekday::Mon), "2026-W46");
        assert_eq!(label(6, fri, Weekday::Mon), "2026-W53");
        assert_eq!(label(7, fri, Weekday::Mon), "2027-W01");
        let sat = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
        assert_eq!(label(0, sat, Weekday::Sat), "2026-W53");
        assert_eq!(label(1, sat, Weekday::Sat), "2027-W01");
        assert_eq!(label(-1, sat, Weekday::Sat), "2026-W52");
    }

    #[test]
    fn a_far_offset_is_refused() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
        let err = resolve(i64::MAX, today).unwrap_err();
        assert_eq!(err, format!("offset out of range: +{}", i64::MAX));
        let err = resolve(1 << 50, today).unwrap_err();
        assert_eq!(err, format!("offset out of range: +{}", 7_i64 << 50));
    }
}
