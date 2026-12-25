//! The views at fixed instants, and the times in them against those the US
//! Naval Observatory publishes (https://aa.usno.navy.mil/data/RS_OneDay).

use chrono::{DateTime, NaiveDate, TimeDelta, TimeZone, Utc, Weekday};
use plc_earth::board::{self, Bar};
use plc_earth::city::{Cities, City};
use plc_earth::map::{self, Style};
use plc_earth::sun::{Light, HORIZON};
use plc_earth::{curve, year};

fn known() -> Vec<City> {
    Cities::new(&Default::default()).shown().unwrap()
}

fn city(name: &str) -> City {
    Cities::new(&Default::default()).find(name).unwrap()
}

fn long() -> City {
    let name = "Llanfairpwllgwyngyllgogerychwyrndrobwll 東京都".to_string();
    City { name, ..city("london") }
}

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn christmas_eve() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 24, 14, 32, 0).unwrap()
}

/// Rise, noon and set in UTC, at the equinoxes and solstices of 2026.
const PUBLISHED: [(&str, [[&str; 3]; 4]); 7] = [
    ("paris", [
        ["05:54", "11:58", "18:03"],
        ["03:47", "11:52", "19:58"],
        ["05:38", "11:43", "17:47"],
        ["07:41", "11:49", "15:56"],
    ]),
    ("london", [
        ["06:03", "12:08", "18:13"],
        ["03:43", "12:02", "20:22"],
        ["05:48", "11:53", "17:57"],
        ["08:04", "11:59", "15:53"],
    ]),
    ("amsterdam", [
        ["05:43", "11:48", "17:53"],
        ["03:18", "11:42", "20:06"],
        ["05:28", "11:33", "17:37"],
        ["07:48", "11:38", "15:29"],
    ]),
    ("new york", [
        ["10:59", "17:03", "23:08"],
        ["09:25", "16:58", "00:31"],
        ["10:45", "16:48", "22:51"],
        ["12:17", "16:54", "21:32"],
    ]),
    ("moscow", [
        ["03:32", "09:37", "15:43"],
        ["00:45", "09:31", "18:18"],
        ["03:16", "09:22", "15:26"],
        ["05:57", "09:28", "12:58"],
    ]),
    ("saransk", [
        ["03:02", "09:07", "15:12"],
        ["00:26", "09:01", "17:37"],
        ["02:46", "08:52", "14:56"],
        ["05:17", "08:57", "12:37"],
    ]),
    ("chamzinka", [
        ["03:00", "09:04", "15:10"],
        ["00:22", "08:59", "17:36"],
        ["02:44", "08:49", "14:54"],
        ["05:16", "08:55", "12:34"],
    ]),
];

#[test]
fn the_sun_keeps_the_published_times() {
    let dates = [(3, 20), (6, 21), (9, 23), (12, 21)];
    for (name, times) in PUBLISHED {
        let city = city(name);
        for ((m, d), want) in dates.into_iter().zip(times) {
            let day = city.day(date(2026, m, d));
            let Light::Between(rise, set) = day.light(HORIZON) else {
                panic!("{name}: no edges");
            };
            for (got, want) in [rise, day.noon, set].into_iter().zip(want) {
                let time = format!("{} {want}:00", got.format("%F"));
                let want: DateTime<Utc> =
                    format!("{time}Z").parse().unwrap();
                let off = (got - want).abs();
                assert!(off <= TimeDelta::minutes(2), "{name}: {got} {want}");
            }
        }
    }
}

#[test]
fn the_board_has_a_row_for_each_city() {
    let (cities, paris) = (known(), city("paris"));
    let at = christmas_eve();
    let show =
        |bar| board::render(&cities, &paris, at, Weekday::Mon, bar);
    let out = show(Bar::Height);
    for line in [
        "  Thursday 24 December 2026   day 358 of 365   week 52",
        "  Earth  147.14 M km from the Sun, 30.28 km/s, declination -23.41°",
        "  920 M km around the Sun since New Year",
        "  Paris spins at 1102 km/h",
        "  At noon there, a 1 m stick casts a 3.1 m shadow",
    ] {
        assert!(out.lines().any(|l| l == line), "no {line}:\n{out}");
    }
    assert_eq!(out.lines().count(), 3 + 1 + 7 + 4);
    let row = |out: &str, name: &str| {
        let mut lines = out.lines().map(str::trim_start);
        lines.find(|l| l.starts_with(name)).unwrap().to_string()
    };
    assert!(row(&out, "New York").contains("09:32  ·······▁▄┃"), "{out}");
    assert!(row(&out, "Moscow").contains("17:32"), "{out}");
    let out = show(Bar::Shades);
    let paris = row(&out, "Paris ");
    assert!(paris.contains("········▒██████┃█▒······"), "{out}");
}

#[test]
fn each_city_is_on_its_own_date() {
    let cities = [city("new york"), city("moscow")];
    let at = Utc.with_ymd_and_hms(2026, 6, 21, 2, 0, 0).unwrap();
    let out =
        board::render(&cities, &cities[1], at, Weekday::Mon, Bar::Height);
    assert!(out.contains("Sunday 21 June"), "{out}");
    assert!(out.contains("New York    22:00"), "{out}");
}

#[test]
fn a_polar_night_casts_no_shadow() {
    let tromso = City { lat: 69.65, lon: 18.96, ..city("paris") };
    let at = christmas_eve();
    let all = [tromso.clone()];
    let out = board::render(&all, &tromso, at, Weekday::Mon, Bar::Height);
    assert!(out.contains(" 0h00 "), "{out}");
    assert!(!out.contains("shadow"), "{out}");
    let out = curve::render(&tromso, date(2026, 12, 24));
    assert!(out.contains("rise -   noon"), "{out}");
    let out = year::render(&tromso, 2026);
    let june = out.lines().find(|l| l.starts_with("  Jun")).unwrap();
    assert_eq!(june, format!("  Jun  {}  24h00  -      -", "█".repeat(48)));
    assert!(out.contains("longest day   24h00 on "), "{out}");
}

#[test]
fn the_year_has_its_solstices() {
    let out = year::render(&city("paris"), 2026);
    assert!(out.contains("longest day   21 June, 16h1"), "{out}");
    assert!(out.contains("shortest day  21 December, 8h1"), "{out}");
    assert_eq!(out.lines().count(), 3 + 12 + 3);
}

#[test]
fn the_map_draws_day_and_night_apart() {
    let (paris, at) = (city("paris"), christmas_eve());
    let out = map::render(&paris, at, Style::Blocks);
    let title = "  Thursday 24 December 2026, 15:32 in Paris\n\n";
    assert!(out.starts_with(title), "{out}");
    let europe = out.lines().nth(2 + 4).unwrap();
    let (west, east) = (europe.find('▒'), europe.rfind('█'));
    assert!(west.is_some() && west < east, "{out}");
    let out = map::render(&paris, at, Style::Braille);
    assert!(out.contains('⣿') && out.contains('⢕'), "{out}");
}

#[test]
fn every_view_fits_80_columns_with_no_trailing_space() {
    use unicode_width::UnicodeWidthStr;
    let mut cities = known();
    cities.push(long());
    let tidy = |out: String| {
        for line in out.lines() {
            assert!(line.width() <= 80, "{line}");
            assert_eq!(line, line.trim_end());
        }
    };
    let polar = City { lat: -89.0, lon: 179.9, ..city("paris") };
    for month in [3, 6, 9, 12] {
        let day = date(2028, month, 21);
        for curr in cities.iter().chain([&polar]) {
            tidy(curve::render(curr, day));
            let at = christmas_eve() + TimeDelta::days(30 * month as i64);
            for bar in [Bar::Height, Bar::Shades] {
                tidy(board::render(&cities, curr, at, Weekday::Sat, bar));
            }
        }
        for style in [Style::Braille, Style::Blocks] {
            tidy(map::render(&cities[7], christmas_eve(), style));
        }
    }
    for city in [&cities[0], &cities[7], &polar] {
        for of in [1, 2028, 9999] {
            tidy(year::render(city, of));
        }
    }
}
