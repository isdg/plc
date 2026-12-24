//! How the views write times, lengths and light.

use chrono::{DateTime, TimeDelta, Timelike, Utc};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::city::City;
use crate::sun::{Light, CIVIL, HORIZON};

pub const DATE: &str = "%A %-d %B %Y";

/// The time on the clocks of `city`, to the nearest minute.
pub fn clock(city: &City, at: DateTime<Utc>) -> String {
    let time = city.time(at + TimeDelta::seconds(30));
    format!("{:02}:{:02}", time.hour(), time.minute())
}

/// The times `light` starts and ends in `city`, `-` when it does neither.
pub fn edges(city: &City, light: Light) -> (String, String) {
    match light {
        Light::Between(up, down) => (clock(city, up), clock(city, down)),
        _ => ("-".to_string(), "-".to_string()),
    }
}

/// A length of time to the nearest minute, as `8h15`.
pub fn length(span: TimeDelta) -> String {
    let minutes = (span + TimeDelta::seconds(30)).num_minutes();
    format!("{}h{:02}", minutes / 60, minutes % 60)
}

/// How much longer, or shorter, as `+12s`, `-3m05s` or `+1h02m`.
pub fn change(span: TimeDelta) -> String {
    let sign = if span < TimeDelta::zero() { '-' } else { '+' };
    let s = (span.abs() + TimeDelta::milliseconds(500)).num_seconds();
    match s {
        0..60 => format!("{sign}{s}s"),
        60..3600 => format!("{sign}{}m{:02}s", s / 60, s % 60),
        _ => format!("{sign}{}h{:02}m", s / 3600, s % 3600 / 60),
    }
}

/// Daylight, civil twilight or night, for the Sun at `height`.
pub fn shade(height: f64) -> char {
    match height {
        h if h > HORIZON => '█',
        h if h > CIVIL => '▒',
        _ => '·',
    }
}

/// The columns a city's name takes at most.
pub const NAME: usize = 20;

/// The name of `city`, cut when it is long.
pub fn name(city: &City) -> String {
    fit(&city.name, city.name.width().min(NAME)).trim_end().to_string()
}

/// `text` in just `width` columns, cut with an ellipsis when it is wider.
pub fn fit(text: &str, width: usize) -> String {
    let mut out = String::new();
    if text.width() <= width {
        out.push_str(text);
    } else {
        for c in text.chars() {
            if out.width() + c.width().unwrap_or(0) + 1 > width {
                break;
            }
            out.push(c);
        }
        out.push('…');
    }
    out.push_str(&" ".repeat(width.saturating_sub(out.width())));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_round_to_the_unit_they_show() {
        let s = TimeDelta::seconds;
        assert_eq!(length(s(8 * 3600 + 14 * 60 + 59)), "8h15");
        assert_eq!(length(s(86_400)), "24h00");
        assert_eq!(length(s(0)), "0h00");
        for (secs, want) in
            [(12, "+12s"), (0, "+0s"), (-185, "-3m05s"), (3720, "+1h02m")]
        {
            assert_eq!(change(s(secs)), want);
        }
    }

    #[test]
    fn a_name_takes_its_columns_and_no_more() {
        assert_eq!(fit("Home", 6), "Home  ");
        assert_eq!(fit("Saint Malo", 6), "Saint…");
        assert_eq!(fit("東京都庁", 6), "東京… ");
    }
}
