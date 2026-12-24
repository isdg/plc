//! The world, with the land where it is day drawn apart from the rest.

use std::fmt::Write as _;

use chrono::{DateTime, Utc};
use clap::ValueEnum;

use crate::city::City;
use crate::show;
use crate::sun::{self, HORIZON};

/// How the map draws land.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Style {
    /// Eight dots a cell, every other one at night.
    #[default]
    Braille,
    /// A block a cell, darker at night.
    Blocks,
}

/// Where there is land, a character per braille dot: whether the middle of
/// the dot is in Natural Earth's 1:110m land, which is public domain.
const LAND: &str = include_str!("land.txt");

const COLS: usize = 72;
const ROWS: usize = 18;
const NORTH: f64 = 80.0;
const SOUTH: f64 = -60.0;
/// The bit of each dot of a braille character, by row then column.
const DOTS: [[u32; 2]; 4] = [[1, 8], [2, 16], [4, 32], [64, 128]];

/// The map at one instant, dated as in `curr`, the city asked from.
pub fn render(curr: &City, at: DateTime<Utc>, style: Style) -> String {
    let land: Vec<&[u8]> = LAND.lines().map(str::as_bytes).collect();
    let row = |row| -> String {
        let cell = |col| match style {
            Style::Braille => braille(&land, row, col, at),
            Style::Blocks => block(&land, row, col, at),
        };
        (0..COLS).map(cell).collect()
    };
    let mut out = format!(
        "  {}, {} in {}\n\n",
        curr.date(at).format(show::DATE),
        curr.time(at).format("%H:%M"),
        show::name(curr),
    );
    for line in (0..ROWS).map(row) {
        let _ = writeln!(out, "{}", format!("  {line}").trim_end());
    }
    out.truncate(out.trim_end().len());
    out.push_str(match style {
        Style::Braille => "\n\n  ⣿ day   ⢕ night",
        Style::Blocks => "\n\n  ▒ day   █ night",
    });
    out
}

/// The coordinates of a point of the map, `x` and `y` from 0 to 1.
fn point(x: f64, y: f64) -> (f64, f64) {
    (NORTH - y * (NORTH - SOUTH), x * 360.0 - 180.0)
}

/// The dots of a cell, as (row, column) in it.
fn dots() -> impl Iterator<Item = (usize, usize)> {
    (0..4).flat_map(|y| (0..2).map(move |x| (y, x)))
}

fn braille(
    land: &[&[u8]],
    row: usize,
    col: usize,
    at: DateTime<Utc>,
) -> char {
    let mut bits = 0;
    for (y, x) in dots() {
        let (down, right) = (row * 4 + y, col * 2 + x);
        if land[down][right] != b'#' {
            continue;
        }
        let (lat, lon) = point(
            (right as f64 + 0.5) / (COLS * 2) as f64,
            (down as f64 + 0.5) / (ROWS * 4) as f64,
        );
        if (y + x) % 2 == 0 || sun::height(at, lat, lon) > HORIZON {
            bits |= DOTS[y][x];
        }
    }
    match bits {
        0 => ' ',
        bits => char::from_u32(0x2800 + bits).unwrap_or(' '),
    }
}

fn block(land: &[&[u8]], row: usize, col: usize, at: DateTime<Utc>) -> char {
    let is_land =
        |(y, x): &(usize, usize)| land[row * 4 + y][col * 2 + x] == b'#';
    if dots().filter(is_land).count() < 4 {
        return ' ';
    }
    let (lat, lon) = point(
        (col as f64 + 0.5) / COLS as f64,
        (row as f64 + 0.5) / ROWS as f64,
    );
    if sun::height(at, lat, lon) > HORIZON {
        '▒'
    } else {
        '█'
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_land_has_a_character_for_each_dot() {
        let lines: Vec<&str> = LAND.lines().collect();
        assert_eq!(lines.len(), ROWS * 4);
        for line in lines {
            assert_eq!(line.len(), COLS * 2);
            assert!(line.bytes().all(|b| b == b'#' || b == b'.'));
        }
    }
}
