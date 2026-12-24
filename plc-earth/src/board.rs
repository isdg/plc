//! The board: the date, the Earth's place around the Sun, and a row for
//! each city.

use std::fmt::Write as _;

use chrono::{DateTime, Datelike, NaiveTime, Timelike, Utc, Weekday};
use clap::ValueEnum;
use plc_core::week;
use unicode_width::UnicodeWidthStr;

use crate::city::City;
use crate::show;
use crate::sun::{self, Sun, HORIZON};

/// What a city's bar draws of each hour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Bar {
    /// How high the Sun is, next to the highest on the board.
    #[default]
    Height,
    /// Daylight, twilight or night.
    Shades,
}

const LEVELS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
/// Kilometres an hour the equator turns.
const SPIN: f64 = 1674.4;

/// The board at one instant, `curr` being the city asked from and `start`
/// the day weeks start on.
pub fn render(
    cities: &[City],
    curr: &City,
    at: DateTime<Utc>,
    start: Weekday,
    bar: Bar,
) -> String {
    let mut out = head(curr, at, start);
    let names = cities.iter().map(|city| city.name.width());
    let wide = names.max().unwrap_or(0).clamp(10, show::NAME);
    let _ = writeln!(
        out,
        "\n  {}  time   0h    6h    12h   18h       day   change   height",
        show::fit("city", wide),
    );
    let noons = cities.iter().map(|c| c.day(c.date(at)).noon_height());
    let top = noons.fold(1.0, f64::max);
    for city in cities {
        let date = city.date(at);
        let day = city.day(date).length();
        let before = date.pred_opt().map(|date| city.day(date).length());
        let _ = writeln!(
            out,
            "  {}  {:02}:{:02}  {}  {:>5}  {:>7}  {:>+6.1}°",
            show::fit(&city.name, wide),
            city.time(at).hour(),
            city.time(at).minute(),
            hours(city, at, bar, top),
            show::length(day),
            show::change(day - before.unwrap_or(day)),
            city.height(at),
        );
    }
    out + &foot(curr, at)
}

fn head(curr: &City, at: DateTime<Utc>, start: Weekday) -> String {
    let date = curr.date(at);
    let days = if date.leap_year() { 366 } else { 365 };
    let label = week::label(date, start);
    let week = label.rsplit('W').next().unwrap_or_default();
    let sun = Sun::at(at);
    format!(
        "  {}   day {} of {days}   week {week}\n  \
         Earth  {:.2} M km from the Sun, {:.2} km/s, declination {:+.2}°\n",
        date.format(show::DATE),
        date.ordinal(),
        sun.distance / 1e6,
        sun.speed,
        sun.declination,
    )
}

/// A cell for each hour of the day in `city`, the present one marked.
fn hours(city: &City, at: DateTime<Utc>, bar: Bar, top: f64) -> String {
    let now = city.time(at).hour() as usize;
    let cell = |(hour, part): (usize, DateTime<Utc>)| {
        let height = city.height(part);
        match bar {
            _ if hour == now => '┃',
            Bar::Shades => show::shade(height),
            Bar::Height if height <= HORIZON => '·',
            Bar::Height => {
                let level = (height / top * 8.0).ceil().clamp(1.0, 8.0);
                LEVELS[level as usize - 1]
            }
        }
    };
    city.parts(city.date(at), 24).enumerate().map(cell).collect()
}

fn foot(curr: &City, at: DateTime<Utc>) -> String {
    let date = curr.date(at);
    let first = date.with_ordinal(1).expect("January 1");
    let year = curr.instant(first, NaiveTime::MIN);
    let mut out = format!(
        "\n  {:.0} M km around the Sun since New Year\n  \
         {} spins at {:.0} km/h",
        sun::travelled(year, at) / 1e6,
        show::name(curr),
        SPIN * curr.lat.to_radians().cos(),
    );
    let noon = curr.day(date).noon_height();
    if noon > 0.0 {
        let shadow = 1.0 / noon.to_radians().tan();
        let _ = write!(
            out,
            "\n  At noon there, a 1 m stick casts a {shadow:.1} m shadow"
        );
    }
    out
}
