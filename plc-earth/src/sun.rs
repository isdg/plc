//! Where the Sun is, by the equations of NOAA's solar calculator: good to
//! about a minute of time away from the poles.
//! https://gml.noaa.gov/grad/solcalc/calcdetails.html

use chrono::{DateTime, TimeDelta, TimeZone, Utc};

/// The height of the Sun's centre as its rim meets the horizon: half its
/// width, and what the air bends.
pub const HORIZON: f64 = -0.833;
pub const CIVIL: f64 = -6.0;
pub const NAUTICAL: f64 = -12.0;
pub const ASTRONOMICAL: f64 = -18.0;

const AU: f64 = 149_597_870.7;
/// The orbit's semi-major axis, in km.
const AXIS: f64 = 1.000_001_018 * AU;
/// The Sun's gravitational parameter, in km³/s².
const GM: f64 = 132_712_440_018.0;

/// The Sun as seen from the Earth's centre.
#[derive(Clone, Copy, Debug)]
pub struct Sun {
    /// Degrees north of the equator.
    pub declination: f64,
    /// Minutes a sundial is ahead of a clock.
    pub equation: f64,
    /// Kilometres from the Earth.
    pub distance: f64,
    /// The Earth's speed around it, in km/s.
    pub speed: f64,
}

impl Sun {
    pub fn at(at: DateTime<Utc>) -> Sun {
        let j2000 = Utc.with_ymd_and_hms(2000, 1, 1, 12, 0, 0).unwrap();
        let t = days(at - j2000) / 36_525.0;
        let mean = 280.46646 + t * (36000.76983 + t * 0.0003032);
        let anomaly = 357.52911 + t * (35999.05029 - t * 0.0001537);
        let (l, m) = (mean.to_radians(), anomaly.to_radians());
        let e = 0.016708634 - t * (0.000042037 + t * 0.0000001267);
        let center = m.sin() * (1.914602 - t * (0.004817 + t * 0.000014))
            + (2.0 * m).sin() * (0.019993 - t * 0.000101)
            + (3.0 * m).sin() * 0.000289;
        let node = (125.04 - 1934.136 * t).to_radians();
        let apparent = mean + center - 0.00569 - 0.00478 * node.sin();
        let tilt = 23.439291 - t * 0.0130042 + 0.00256 * node.cos();
        let tilt = tilt.to_radians();
        let y = (tilt / 2.0).tan().powi(2);
        let equation = y * (2.0 * l).sin() - 2.0 * e * m.sin()
            + 4.0 * e * y * m.sin() * (2.0 * l).cos()
            - 0.5 * y * y * (4.0 * l).sin()
            - 1.25 * e * e * (2.0 * m).sin();
        let angle = m + center.to_radians();
        let distance = AXIS * (1.0 - e * e) / (1.0 + e * angle.cos());
        Sun {
            declination: (tilt.sin() * apparent.to_radians().sin())
                .asin()
                .to_degrees(),
            equation: 4.0 * equation.to_degrees(),
            distance,
            speed: (GM * (2.0 / distance - 1.0 / AXIS)).sqrt(),
        }
    }
}

/// Degrees the Sun has turned past its noon at `lon`, from -180 to 180.
fn hour_angle(sun: &Sun, at: DateTime<Utc>, lon: f64) -> f64 {
    let minutes = at.timestamp().rem_euclid(86_400) as f64 / 60.0;
    let turned = (minutes + sun.equation) / 4.0 + lon;
    turned.rem_euclid(360.0) - 180.0
}

/// Degrees the Sun's centre stands over the horizon.
pub fn height(at: DateTime<Utc>, lat: f64, lon: f64) -> f64 {
    let sun = Sun::at(at);
    let turned = hour_angle(&sun, at, lon).to_radians();
    let (lat, tilt) = (lat.to_radians(), sun.declination.to_radians());
    let sine =
        lat.sin() * tilt.sin() + lat.cos() * tilt.cos() * turned.cos();
    sine.clamp(-1.0, 1.0).asin().to_degrees()
}

/// Kilometres the Earth travels around the Sun between two instants.
pub fn travelled(from: DateTime<Utc>, to: DateTime<Utc>) -> f64 {
    let steps = days(to - from).ceil().max(1.0) as i32;
    let step = (to - from) / steps;
    let middles = (0..steps).map(|i| from + step * i + step / 2);
    let speeds: f64 = middles.map(|at| Sun::at(at).speed).sum();
    speeds * step.as_seconds_f64()
}

/// When, around one noon, the Sun is over some height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Light {
    Never,
    Always,
    Between(DateTime<Utc>, DateTime<Utc>),
}

/// The half turn before a noon, and the one after.
#[derive(Clone, Copy, Debug)]
pub struct Day {
    pub noon: DateTime<Utc>,
    lat: f64,
    lon: f64,
}

impl Day {
    /// The day whose noon is the nearest to `at`.
    pub fn around(at: DateTime<Utc>, lat: f64, lon: f64) -> Day {
        let mut noon = at;
        for _ in 0..3 {
            let turned = hour_angle(&Sun::at(noon), noon, lon);
            noon -= minutes(turned * 4.0);
        }
        Day { noon, lat, lon }
    }

    pub fn noon_height(&self) -> f64 {
        height(self.noon, self.lat, self.lon)
    }

    /// When the Sun is over `angle` degrees.
    pub fn light(&self, angle: f64) -> Light {
        match (self.cross(angle, -1.0), self.cross(angle, 1.0)) {
            (Some(up), Some(down)) => Light::Between(up, down),
            _ if self.noon_height() > angle => Light::Always,
            _ => Light::Never,
        }
    }

    /// How long the Sun is up.
    pub fn length(&self) -> TimeDelta {
        match self.light(HORIZON) {
            Light::Never => TimeDelta::zero(),
            Light::Always => TimeDelta::days(1),
            Light::Between(rise, set) => set - rise,
        }
    }

    /// When the Sun crosses `angle` before noon, `side` -1, or after it, 1.
    fn cross(&self, angle: f64, side: f64) -> Option<DateTime<Utc>> {
        let lat = self.lat.to_radians();
        let mut at = self.noon;
        for _ in 0..5 {
            let sun = Sun::at(at);
            let tilt = sun.declination.to_radians();
            let cosine = (angle.to_radians().sin() - lat.sin() * tilt.sin())
                / (lat.cos() * tilt.cos());
            if !(-1.0..=1.0).contains(&cosine) {
                return None;
            }
            let turn = side * cosine.acos().to_degrees();
            // Not the angle between the two, which wraps at midnight.
            let drift = sun.equation - Sun::at(self.noon).equation;
            at = self.noon + minutes(turn * 4.0 - drift);
        }
        Some(at)
    }
}

fn days(span: TimeDelta) -> f64 {
    span.as_seconds_f64() / 86_400.0
}

fn minutes(n: f64) -> TimeDelta {
    TimeDelta::milliseconds((n * 60_000.0).round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, h, min, 0).unwrap()
    }

    fn near(got: f64, want: f64, by: f64) {
        assert!((got - want).abs() <= by, "{got}, not {want}");
    }

    #[test]
    fn the_sun_turns_back_at_the_solstices() {
        near(Sun::at(utc(2026, 6, 21, 8, 24)).declination, 23.44, 0.01);
        near(Sun::at(utc(2026, 12, 21, 20, 50)).declination, -23.44, 0.01);
        near(Sun::at(utc(2026, 3, 20, 14, 46)).declination, 0.0, 0.01);
    }

    #[test]
    fn the_earth_is_nearest_and_fastest_in_january() {
        let (near_sun, far) =
            (Sun::at(utc(2026, 1, 3, 17, 0)), Sun::at(utc(2026, 7, 6, 17, 0)));
        near(near_sun.distance / 1e6, 147.10, 0.02);
        near(far.distance / 1e6, 152.09, 0.02);
        near(near_sun.speed, 30.29, 0.01);
        near(far.speed, 29.29, 0.01);
    }

    #[test]
    fn a_year_is_one_orbit() {
        let year = travelled(utc(2026, 1, 1, 0, 0), utc(2027, 1, 1, 0, 0));
        near(year / 1e6, 939.9, 1.0);
        let now = utc(2026, 1, 1, 0, 0);
        assert_eq!(travelled(now, now), 0.0);
    }

    #[test]
    fn polar_days_and_nights_have_no_edges() {
        let tromso = |at| Day::around(at, 69.65, 18.96);
        let summer = tromso(utc(2026, 6, 21, 11, 0));
        assert_eq!(summer.light(HORIZON), Light::Always);
        assert_eq!(summer.length(), TimeDelta::days(1));
        let winter = tromso(utc(2026, 12, 21, 11, 0));
        assert_eq!(winter.light(HORIZON), Light::Never);
        assert_eq!(winter.length(), TimeDelta::zero());
        assert!(matches!(winter.light(CIVIL), Light::Between(..)));
    }

    #[test]
    fn the_sun_is_at_the_height_it_crosses() {
        for lat in [-89.0, -54.8, 0.0, 48.86, 65.0, 69.65, 90.0] {
            for lon in [-179.9, -74.0, 0.0, 45.78, 179.9] {
                for day in 0..365 {
                    let at = utc(2026, 1, 1, 12, 0) + TimeDelta::days(day);
                    let day = Day::around(at, lat, lon);
                    assert!((day.noon - at).abs() <= TimeDelta::hours(13));
                    let Light::Between(up, down) = day.light(HORIZON) else {
                        continue;
                    };
                    assert!(up <= day.noon && day.noon <= down);
                    near(height(up, lat, lon), HORIZON, 0.05);
                    near(height(down, lat, lon), HORIZON, 0.05);
                }
            }
        }
    }
}
