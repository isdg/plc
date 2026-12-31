//! The daily and weekly notes: which note a day or a week has, and where.

use chrono::{Datelike, Days, NaiveDate, Weekday};

use crate::{kind, week};

/// The daily tree; each note goes in its `<YYYY>/<MM>` subdir.
pub const DAILY: &str = "notes/management/daily";

/// The dir of the weekly notes.
pub const WEEKLY: &str = "notes/management/weekly";

/// The note of the days `first` to `last`, `<subdir>/<filename>` under the
/// vault, with the dir its shot files are in.
pub struct Target {
    pub first: NaiveDate,
    pub last: NaiveDate,
    pub shots: String,
    pub subdir: String,
    pub filename: String,
    pub tag: &'static str,
    pub marker: Option<&'static str>,
}

/// The daily note of `day`, marked with `*` unless it is `today`.
pub fn daily(day: NaiveDate, today: NaiveDate) -> Target {
    let subdir = format!("{DAILY}/{:04}/{:02}", day.year(), day.month());
    Target {
        first: day,
        last: day,
        shots: subdir.clone(),
        subdir,
        filename: format!("{day}.md"),
        tag: kind::DAILY.tag,
        marker: (day != today).then_some("*"),
    }
}

/// The note of the week holding `day`, marked with `*` unless it is the
/// week of `today`. Weeks start on `start`.
pub fn weekly(day: NaiveDate, today: NaiveDate, start: Weekday) -> Target {
    let first = week::first_day(day, start);
    let last = first.checked_add_days(Days::new(6)).unwrap_or(NaiveDate::MAX);
    let label = week::label(day, start);
    let marker = (label != week::label(today, start)).then_some("*");
    Target {
        first,
        last,
        shots: WEEKLY.to_string(),
        subdir: WEEKLY.to_string(),
        filename: format!("{label}.md"),
        tag: kind::WEEKLY.tag,
        marker,
    }
}
