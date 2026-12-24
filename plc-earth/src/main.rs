//! `plc earth` — a plugin that shows the date, the Earth's place around the
//! Sun, and day and night in a few cities. It needs no vault.

use std::process::ExitCode;

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use clap::{Args, CommandFactory, FromArgMatches, Parser, ValueEnum};
use plc_cli::help::{self, Pages};
use plc_core::rc;
use plc_core::when::{self, Scope};
use plc_earth::board::{self, Bar};
use plc_earth::city::{Cities, City};
use plc_plugin::Context;

const NAME: &str = "plc earth";

/// Each command, as typed, with its page.
const PAGES: &Pages = &[
    ("plc earth", include_str!("help/earth.txt")),
];

#[derive(Parser)]
#[command(
    name = "plc-earth",
    bin_name = "plc earth",
    version
)]
struct Cli {
    #[command(flatten)]
    date: DateArgs,
    /// What a city's bar draws (default: `earth.bar`, else height).
    #[arg(long, value_enum, value_name = "STYLE")]
    bar: Option<Bar>,
}

#[derive(Args)]
struct DateArgs {
    /// A date as `plc daily` reads it (default: today).
    #[arg(value_name = "DATE", allow_negative_numbers = true)]
    date: Vec<String>,
}

fn main() -> ExitCode {
    plc_plugin::run("earth", |ctx| {
        let matches =
            help::with_pages(Cli::command(), NAME, PAGES).get_matches();
        let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
        run(ctx, cli, Utc::now())
    })
}

fn run(ctx: &Context, cli: Cli, now: DateTime<Utc>) -> Result<String, String> {
    let get = |key: &str| ctx.setting(key);
    let cities = Cities::new(&get);
    let curr = cities.curr()?;
    let at = moment(&curr, &cli.date.date, now)?;
    let bar = choice(ctx, cli.bar, "bar")?;
    let start = rc::week_start()?;
    Ok(board::render(&cities.shown()?, &curr, at, start, bar))
}

/// `now`, moved to the date `fields` name in `city`.
fn moment(
    city: &City,
    fields: &[String],
    now: DateTime<Utc>,
) -> Result<DateTime<Utc>, String> {
    if fields.is_empty() {
        return Ok(now);
    }
    let date = day(fields, city.date(now))?;
    Ok(city.instant(date, city.time(now)))
}

fn day(fields: &[String], today: NaiveDate) -> Result<NaiveDate, String> {
    match scope(fields, today)? {
        Scope::Day(day) => Ok(day),
        _ => Err("a view is of one day".into()),
    }
}

/// The date `fields` name, in a year of four digits at most.
fn scope(fields: &[String], today: NaiveDate) -> Result<Scope, String> {
    let scope = when::parse(fields, today)?;
    match scope.span().0.year() {
        1..=9999 => Ok(scope),
        year => Err(format!("invalid year: {year} (1 to 9999)")),
    }
}

/// The flag as given, else the setting `key`, else the default.
fn choice<T: ValueEnum + Default>(
    ctx: &Context,
    flag: Option<T>,
    key: &str,
) -> Result<T, String> {
    if let Some(flag) = flag {
        return Ok(flag);
    }
    let Some(value) = ctx.setting(key)? else {
        return Ok(T::default());
    };
    T::from_str(&value, true).map_err(|_| {
        let all = T::value_variants().iter();
        let names = all.filter_map(|v| v.to_possible_value());
        let names: Vec<_> =
            names.map(|v| v.get_name().to_string()).collect();
        format!("earth.{key}: `{value}` is not {}", names.join(" or "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_those_of_the_commands() {
        help::check(&Cli::command(), NAME, PAGES);
    }
}
