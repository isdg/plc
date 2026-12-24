//! The Sun's height over one day in one city.

use std::fmt::Write as _;

use chrono::NaiveDate;

use crate::city::City;
use crate::show;
use crate::sun::{ASTRONOMICAL, CIVIL, HORIZON, NAUTICAL};

/// Degrees a row covers.
const ROW: f64 = 10.0;

pub fn render(city: &City, date: NaiveDate) -> String {
    let (name, title) = (show::name(city), date.format(show::DATE));
    let mut out = format!("  {name}, {title}\n\n");
    let rows: Vec<i32> = city
        .parts(date, 48)
        .map(|at| (city.height(at) / ROW).round() as i32)
        .collect();
    let top = rows.iter().copied().max().unwrap_or(0).max(0);
    let bottom = rows.iter().copied().min().unwrap_or(0).min(0);
    for row in (bottom..=top).rev() {
        let blank = if row == 0 { '─' } else { ' ' };
        let dots = rows.iter().map(|r| if *r == row { '•' } else { blank });
        let line: String = dots.collect();
        let label = match row * ROW as i32 {
            0 => "0".to_string(),
            degrees => format!("{degrees:+}"),
        };
        let line = format!("  {label:>3}°  {line}");
        let _ = writeln!(out, "{}", line.trim_end());
    }
    out.push_str("        0h          6h          12h         18h\n\n");
    out + &times(city, date)
}

fn times(city: &City, date: NaiveDate) -> String {
    let day = city.day(date);
    let edges = |angle| show::edges(city, day.light(angle));
    let (rise, set) = edges(HORIZON);
    let mut out = format!(
        "  rise {rise}   noon {} at {:.1}°   set {set}   day {}\n\n  \
         twilight  civil  nautical  astronomical\n",
        show::clock(city, day.noon),
        day.noon_height(),
        show::length(day.length()),
    );
    let [civil, nautical, astronomical] =
        [CIVIL, NAUTICAL, ASTRONOMICAL].map(edges);
    let _ = write!(
        out,
        "  from      {:<5}  {:<8}  {}\n  to        {:<5}  {:<8}  {}",
        civil.0, nautical.0, astronomical.0, civil.1, nautical.1,
        astronomical.1,
    );
    out
}
