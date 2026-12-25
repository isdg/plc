//! The cities: seven known ones, and those `.plcrc` adds.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, NaiveTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;

use crate::sun::{self, Day};

/// The city `plc earth` is asked from, by its key in `.plcrc`.
pub const CURR: &str = "curr";
/// One the board leaves out while it is not set.
pub const HOME: &str = "home";

/// Saransk and Chamzinka keep Moscow time, with no zone of their own.
const KNOWN: [(&str, f64, f64, Tz); 7] = [
    ("Paris", 48.8566, 2.3522, Tz::Europe__Paris),
    ("London", 51.5074, -0.1278, Tz::Europe__London),
    ("Amsterdam", 52.3676, 4.9041, Tz::Europe__Amsterdam),
    ("New York", 40.7128, -74.0060, Tz::America__New_York),
    ("Moscow", 55.7558, 37.6173, Tz::Europe__Moscow),
    ("Saransk", 54.1838, 45.1749, Tz::Europe__Moscow),
    ("Chamzinka", 54.4000, 45.7800, Tz::Europe__Moscow),
];

#[derive(Clone, Debug, PartialEq)]
pub struct City {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub zone: Tz,
}

impl City {
    pub fn date(&self, at: DateTime<Utc>) -> NaiveDate {
        at.with_timezone(&self.zone).date_naive()
    }

    pub fn time(&self, at: DateTime<Utc>) -> NaiveTime {
        at.with_timezone(&self.zone).time()
    }

    /// When its clocks show `time` on `date`: the first of two such times,
    /// and one a clock change skips counted on from before it.
    pub fn instant(&self, date: NaiveDate, time: NaiveTime) -> DateTime<Utc> {
        let wall = date.and_time(time);
        let read = |back: TimeDelta| {
            let at = self.zone.from_local_datetime(&(wall - back)).earliest();
            Some(at?.to_utc() + back)
        };
        let found = (0..48).map(TimeDelta::hours).find_map(read);
        found.unwrap_or_else(|| wall.and_utc())
    }

    /// The middle of each of `n` equal parts of `date` on its clocks.
    pub fn parts(
        &self,
        date: NaiveDate,
        n: i32,
    ) -> impl Iterator<Item = DateTime<Utc>> + '_ {
        let part = TimeDelta::days(1) / n;
        (0..n).map(move |i| {
            let time = NaiveTime::MIN + part * i + part / 2;
            self.instant(date, time)
        })
    }

    pub fn height(&self, at: DateTime<Utc>) -> f64 {
        sun::height(at, self.lat, self.lon)
    }

    pub fn day(&self, date: NaiveDate) -> Day {
        let noon = NaiveTime::from_hms_opt(12, 0, 0).expect("noon");
        Day::around(self.instant(date, noon), self.lat, self.lon)
    }
}

/// The cities there are, by the plugin's settings.
pub struct Cities {
    /// The names `earth.cities` lists.
    listed: Option<String>,
    /// The key and value of each `earth.city.NAME`, by its plain name.
    own: BTreeMap<String, (String, String)>,
}

impl Cities {
    /// `settings` are by key, `city.home` for `earth.city.home`.
    pub fn new(settings: &BTreeMap<String, String>) -> Cities {
        let own = settings.iter().filter_map(|(key, value)| {
            let name = plain(key.strip_prefix("city.")?);
            Some((name, (key.clone(), value.clone())))
        });
        Cities {
            listed: settings.get("cities").cloned(),
            own: own.collect(),
        }
    }

    /// The city `earth.city.curr` names, else Paris.
    pub fn curr(&self) -> Result<City, String> {
        self.find(CURR)
    }

    /// The city of this name, in any case, its words joined by spaces, `-`
    /// or `_`.
    pub fn find(&self, name: &str) -> Result<City, String> {
        self.follow(name, &mut Vec::new())
    }

    /// The cities to show: those `earth.cities` lists, else the current one
    /// and home when it is set, those `.plcrc` adds, then the known ones.
    pub fn shown(&self) -> Result<Vec<City>, String> {
        let names: Vec<String> = match &self.listed {
            Some(list) => list.split(',').map(plain).collect(),
            None => [CURR, HOME]
                .into_iter()
                .chain(self.own.keys().map(String::as_str))
                .chain(KNOWN.iter().map(|(name, ..)| *name))
                .map(plain)
                .collect(),
        };
        let mut shown: Vec<City> = Vec::new();
        for name in names.iter().filter(|name| !name.is_empty()) {
            if name == HOME && !self.own.contains_key(HOME) {
                continue;
            }
            let city = self.find(name)?;
            let at = (city.lat, city.lon);
            if !shown.iter().any(|c| (c.lat, c.lon) == at) {
                shown.push(city);
            }
        }
        match shown.is_empty() {
            true => Err("earth.cities names no city".to_string()),
            false => Ok(shown),
        }
    }

    fn follow(
        &self,
        name: &str,
        seen: &mut Vec<String>,
    ) -> Result<City, String> {
        let name = plain(name);
        if seen.contains(&name) {
            return Err(format!("earth.city.{name} leads back to itself"));
        }
        if let Some((key, value)) = self.own.get(&name) {
            if value.contains(',') {
                return place(&name, value)
                    .map_err(|e| format!("earth.{key}: {e}"));
            }
            seen.push(name);
            return self.follow(value, seen);
        }
        let known = |name: &str| {
            let mut all = KNOWN.iter();
            let found = all.find(|(known, ..)| plain(known) == name)?;
            let (name, lat, lon, zone) = *found;
            Some(City { name: name.to_string(), lat, lon, zone })
        };
        match name.as_str() {
            CURR => Ok(known("paris").expect("Paris is known")),
            HOME => Err("earth.city.home is not set".to_string()),
            name => known(name).ok_or_else(|| {
                let all = KNOWN.map(|(name, ..)| name).join(", ");
                format!(
                    "unknown city: {name} (not {all}, nor an \
                     earth.city.NAME in .plcrc)"
                )
            }),
        }
    }
}

/// `name` as names are compared: lower case, its words a space apart.
fn plain(name: &str) -> String {
    let name = name.to_lowercase().replace(['-', '_'], " ");
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Read `LAT, LON, ZONE`.
fn place(name: &str, value: &str) -> Result<City, String> {
    let fields: Vec<&str> = value.split(',').map(str::trim).collect();
    let [lat, lon, zone] = fields[..] else {
        return Err(format!("`{value}` is not a city or LAT, LON, ZONE"));
    };
    let degrees = |what: &str, s: &str, most: f64| {
        let n: Option<f64> = s.parse().ok();
        n.filter(|n| n.abs() <= most).ok_or_else(|| {
            format!("`{s}` is not a {what} (-{most} to {most})")
        })
    };
    Ok(City {
        name: capital(name),
        lat: degrees("latitude", lat, 90.0)?,
        lon: degrees("longitude", lon, 180.0)?,
        zone: zone.parse().map_err(|_| {
            format!("`{zone}` is not a time zone, as Europe/Paris is")
        })?,
    })
}

/// `name` with each word's first letter in upper case.
fn capital(name: &str) -> String {
    let words = name.split(' ').map(|word| {
        let mut chars = word.chars();
        let first = chars.next().map(|c| c.to_uppercase().to_string());
        first.unwrap_or_default() + chars.as_str()
    });
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use chrono::Timelike;

    use super::*;
    use crate::sun::{Light, HORIZON};

    fn with<T>(rc: &[(&str, &str)], f: impl FnOnce(Cities) -> T) -> T {
        let own = |(k, v): &(&str, &str)| (k.to_string(), v.to_string());
        f(Cities::new(&rc.iter().map(own).collect()))
    }

    fn find(rc: &[(&str, &str)], name: &str) -> Result<String, String> {
        with(rc, |c| c.find(name)).map(|city| city.name)
    }

    fn shown(rc: &[(&str, &str)]) -> Result<Vec<String>, String> {
        let names = |all: Vec<City>| all.into_iter().map(|c| c.name).collect();
        with(rc, |c| c.shown()).map(names)
    }

    #[test]
    fn a_name_is_found_however_it_is_joined() {
        for name in ["new york", "New-York", "NEW_YORK", " new  york "] {
            assert_eq!(find(&[], name).unwrap(), "New York");
        }
        let rc = [("city.saint-malo", "48.65, -2.03, Europe/Paris")];
        assert_eq!(find(&rc, "saint malo").unwrap(), "Saint Malo");
        let rc = [("city.Rennes", "48.11, -1.68, Europe/Paris")];
        assert_eq!(find(&rc, "rennes").unwrap(), "Rennes");
        assert!(find(&[], "mars").unwrap_err().contains("Chamzinka"));
    }

    #[test]
    fn curr_is_paris_until_it_is_set() {
        assert_eq!(find(&[], "curr").unwrap(), "Paris");
        assert_eq!(find(&[("city.curr", "moscow")], "curr").unwrap(), "Moscow");
        let home = ("city.home", "48.11, -1.68, Europe/Paris");
        let rc = [("city.curr", "home"), home];
        assert_eq!(find(&rc, "curr").unwrap(), "Home");
        let err = find(&[("city.curr", "home")], "curr").unwrap_err();
        assert_eq!(err, "earth.city.home is not set");
        let rc = [("city.curr", "home"), ("city.home", "curr")];
        assert!(find(&rc, "curr").unwrap_err().ends_with("back to itself"));
    }

    #[test]
    fn the_cities_shown_are_each_there_once() {
        let all = shown(&[]).unwrap();
        assert_eq!((all.len(), all[0].as_str()), (7, "Paris"));
        let all = shown(&[("city.curr", "saransk")]).unwrap();
        assert_eq!((all.len(), all[0].as_str()), (7, "Saransk"));
        let all = shown(&[("city.home", "1, 2, UTC")]).unwrap();
        assert_eq!((all.len(), all[1].as_str()), (8, "Home"));
        let tokyo = ("city.Tokyo", "35.68, 139.69, Asia/Tokyo");
        let all = shown(&[tokyo]).unwrap();
        assert_eq!((all.len(), all[1].as_str()), (8, "Tokyo"));
        assert_eq!(shown(&[tokyo, ("cities", "paris")]).unwrap(), ["Paris"]);
        let rc = [("cities", "curr, new_york, home, paris,")];
        assert_eq!(shown(&rc).unwrap(), ["Paris", "New York"]);
        assert!(shown(&[("cities", "paris, mars")]).is_err());
        assert!(shown(&[("cities", "home")]).is_err());
    }

    #[test]
    fn a_bad_place_names_its_key() {
        for (value, says) in [
            ("91, 0, UTC", "`91` is not a latitude (-90 to 90)"),
            ("nan, 0, UTC", "`nan` is not a latitude (-90 to 90)"),
            ("0, -180.5, UTC", "`-180.5` is not a longitude (-180 to 180)"),
            ("0, 0, Mars", "`Mars` is not a time zone, as Europe/Paris is"),
            ("0, 0", "`0, 0` is not a city or LAT, LON, ZONE"),
        ] {
            let err = find(&[("city.x", value)], "x").unwrap_err();
            assert_eq!(err, format!("earth.city.x: {says}"));
        }
    }

    #[test]
    fn a_skipped_time_counts_on_and_a_doubled_one_is_the_first() {
        let paris = with(&[], |c| c.curr()).unwrap();
        let at = |m, d, h, min| {
            let date = NaiveDate::from_ymd_opt(2026, m, d).unwrap();
            let time = NaiveTime::from_hms_opt(h, min, 0).unwrap();
            paris.instant(date, time).format("%H:%M").to_string()
        };
        assert_eq!(at(3, 29, 1, 30), "00:30");
        assert_eq!(at(3, 29, 2, 30), "01:30");
        assert_eq!(at(3, 29, 3, 30), "01:30");
        assert_eq!(at(10, 25, 2, 30), "00:30");
    }

    #[test]
    fn noon_is_on_its_own_date_in_every_zone() {
        for (lon, zone) in [
            (-157.4, Tz::Pacific__Kiritimati),
            (-172.0, Tz::Pacific__Apia),
            (179.9, Tz::Pacific__Fiji),
            (-179.9, Tz::Asia__Kamchatka),
            (87.6, Tz::Asia__Shanghai),
        ] {
            let city = City { name: "x".into(), lat: 0.0, lon, zone };
            for d in 1..=28 {
                let date = NaiveDate::from_ymd_opt(2026, 2, d).unwrap();
                assert_eq!(city.date(city.day(date).noon), date, "{zone}");
            }
        }
    }

    #[test]
    fn a_summer_sun_can_set_after_midnight() {
        let rc = [("city.x", "65.68, -18.1, Atlantic/Reykjavik")];
        let city = with(&rc, |c| c.find("x")).unwrap();
        let date = NaiveDate::from_ymd_opt(2026, 6, 21).unwrap();
        let Light::Between(rise, set) = city.day(date).light(HORIZON) else {
            panic!("no edges");
        };
        assert_eq!(city.date(rise), date);
        assert_eq!(city.date(set), date.succ_opt().unwrap());
        assert_eq!(city.time(set).hour(), 0);
    }
}
