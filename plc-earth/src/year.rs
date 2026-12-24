//! Daylight over a year in one city: a row for the 21st of each month,
//! which falls on or next to both solstices.

use std::fmt::Write as _;

use chrono::{Datelike, NaiveDate, TimeDelta};

use crate::city::City;
use crate::show;
use crate::sun::HORIZON;

pub fn render(city: &City, year: i32) -> String {
    let mut out = format!("  {}, {year}\n\n", show::name(city));
    out.push_str(
        "       0h          6h          12h         18h           \
         day    rise   set\n",
    );
    for month in 1..=12 {
        let date = NaiveDate::from_ymd_opt(year, month, 21).expect("a 21st");
        let day = city.day(date);
        let cells = city.parts(date, 48).map(|at| city.height(at));
        let cells: String = cells.map(show::shade).collect();
        let (rise, set) = show::edges(city, day.light(HORIZON));
        let _ = writeln!(
            out,
            "  {}  {cells}  {:>5}  {rise:<5}  {set}",
            date.format("%b"),
            show::length(day.length()),
        );
    }
    let first = NaiveDate::from_ymd_opt(year, 1, 1).expect("January 1");
    let days: Vec<(NaiveDate, TimeDelta)> = first
        .iter_days()
        .take_while(|date| date.year() == year)
        .map(|date| (date, city.day(date).length()))
        .collect();
    let lengths = || days.iter().map(|(_, length)| *length);
    let longest = lengths().max().unwrap_or_default();
    let shortest = lengths().min().unwrap_or_default();
    let _ = write!(
        out,
        "\n  longest day   {}\n  shortest day  {}",
        days_of(&days, longest),
        days_of(&days, shortest),
    );
    out
}

/// The day that lasts `length`, or how many do.
fn days_of(days: &[(NaiveDate, TimeDelta)], length: TimeDelta) -> String {
    let mut same = days.iter().filter(|(_, l)| *l == length);
    let first = same.next().map(|(date, _)| date.format("%-d %B"));
    let first = first.map(|date| date.to_string()).unwrap_or_default();
    let shown = show::length(length);
    match same.count() {
        0 => format!("{first}, {shown}"),
        more => format!("{shown} on {} days", more + 1),
    }
}
