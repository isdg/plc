//! Numbered note names: `isg0.md`, `isg1.md`, … `isg52.md`, led by the name
//! of their kind.
//!
//! The next index is one past the highest any note carries, postfixed or
//! followed up: a gap is never refilled, though deleting every note of the
//! top index frees it.
//!
//! A note is *followed up* with letters: `isg52a`, `isg52b`, … are follow-ups
//! of `isg52`. Letters use a bijective base-26 sequence (`a`…`z`, `aa`, `ab`,
//! …) so follow-ups never run out.
//!
//! The names of the notes there are may be paths: only the file counts.

use std::path::Path;

use crate::notes;

/// The file of the next note after `names`, led by `prefix`: one past the
/// highest index of any, or 0 if none.
pub fn next(prefix: &str, names: &[String]) -> String {
    let bases = names.iter().filter_map(|n| base_of(prefix, n));
    format!("{prefix}{}.md", bases.max().map_or(0, |m| m + 1))
}

/// The index a note belongs to: 52 for `isg52.md`, `isg52b.md` and
/// `isg52+review.md`. `None` for anything else.
pub fn base_of(prefix: &str, name: &str) -> Option<u64> {
    parse(prefix, name).map(|(base, _)| base)
}

/// The index and the follow-up letters, if any, in the name of a numbered
/// note, less its postfix: 52 and `b` for `isg52b+review.md`.
fn parse<'a>(prefix: &str, name: &'a str) -> Option<(u64, &'a str)> {
    let stem = notes::stem(Path::new(name))?.strip_prefix(prefix)?;
    let stem = stem.split('+').next().unwrap_or(stem);
    let split = stem
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(stem.len());
    let (digits, letters) = stem.split_at(split);
    if !letters.chars().all(|c| c.is_ascii_lowercase()) {
        return None;
    }
    Some((digits.parse().ok()?, letters))
}

/// The file of the next follow-up of `base`: `isg<base><letter>.md`, where the
/// letter is one past the highest existing follow-up of `base` (or `a`).
pub fn follow_up(prefix: &str, names: &[String], base: u64) -> String {
    let max = names
        .iter()
        .filter_map(|n| letters_of(prefix, n, base))
        .filter_map(letters_to_num)
        .max();
    let next = num_to_letters(max.map_or(1, |m| m + 1));
    format!("{prefix}{base}{next}.md")
}

/// The letters of `name` if it is a follow-up of `base`: `b` for 52 and
/// `isg52b.md`.
fn letters_of<'a>(prefix: &str, name: &'a str, base: u64) -> Option<&'a str> {
    let (of, letters) = parse(prefix, name)?;
    (of == base && !letters.is_empty()).then_some(letters)
}

/// Bijective base-26: "a"→1, "z"→26, "aa"→27. `None` if empty or non-lowercase.
fn letters_to_num(s: &str) -> Option<u64> {
    if s.is_empty() {
        return None;
    }
    let mut n = 0u64;
    for c in s.chars() {
        if !c.is_ascii_lowercase() {
            return None;
        }
        n = n * 26 + (c as u64 - 'a' as u64 + 1);
    }
    Some(n)
}

/// Inverse of [`letters_to_num`]: 1→"a", 26→"z", 27→"aa".
fn num_to_letters(mut n: u64) -> String {
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push((b'a' + (n % 26) as u8) as char);
        n /= 26;
    }
    out.iter().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn next_index_empty_is_zero() {
        assert_eq!(next("isg", &[]), "isg0.md");
    }

    #[test]
    fn next_index_is_max_plus_one() {
        let names = s(&["isg0.md", "isg1.md", "isg2.md"]);
        assert_eq!(next("isg", &names), "isg3.md");
    }

    #[test]
    fn next_index_respects_gaps() {
        // Highest is 52 even with holes → 53 (never reuse a deleted index).
        assert_eq!(next("isg", &s(&["isg3.md", "isg52.md"])), "isg53.md");
    }

    #[test]
    fn next_index_ignores_non_isg_and_malformed() {
        let names = s(&["foo.md", "isg.md", "isgX.md", "isg7.md", "notes.txt"]);
        assert_eq!(next("isg", &names), "isg8.md");
    }

    #[test]
    fn next_index_counts_postfixed_and_follow_ups() {
        assert_eq!(next("isg", &s(&["isg1.md", "isg2+review.md"])), "isg3.md");
        // isg4 itself deleted, its follow-up kept: 4 stays taken.
        assert_eq!(next("isg", &s(&["isg3.md", "isg4b.md"])), "isg5.md");
    }

    #[test]
    fn bijective_base26_roundtrip() {
        for (n, s) in [(1, "a"), (26, "z"), (27, "aa"), (52, "az"), (703, "aaa")] {
            assert_eq!(num_to_letters(n), s);
            assert_eq!(letters_to_num(s), Some(n));
        }
    }

    #[test]
    fn first_continuation_is_a() {
        // No continuations of 52 yet → isg52a.
        let names = s(&["isg52.md", "isg0.md"]);
        assert_eq!(follow_up("isg", &names, 52), "isg52a.md");
    }

    #[test]
    fn continuation_advances_letter() {
        let names = s(&["isg52.md", "isg52a.md", "isg52b.md"]);
        assert_eq!(follow_up("isg", &names, 52), "isg52c.md");
    }

    #[test]
    fn continuation_wraps_to_double_letters() {
        let names = s(&["isg52z.md"]);
        assert_eq!(follow_up("isg", &names, 52), "isg52aa.md");
    }

    #[test]
    fn continuation_is_per_base() {
        // isg5's continuations must not be confused with isg52's.
        let names = s(&["isg5a.md", "isg52a.md", "isg52b.md"]);
        assert_eq!(follow_up("isg", &names, 5), "isg5b.md");
        assert_eq!(follow_up("isg", &names, 52), "isg52c.md");
    }

    #[test]
    fn letters_of_a_follow_up() {
        let letters = |name| letters_of("isg", name, 52);
        assert_eq!(letters("isg52a.md"), Some("a"));
        assert_eq!(letters("sub/isg52a.md"), Some("a"));
        assert_eq!(letters("isg52a+rev.md"), Some("a"));
        assert_eq!(letters("isg52+rev.md"), None); // base, postfixed
        assert_eq!(letters("isg52.md"), None); // base, not a follow-up
        assert_eq!(letters("isg5a.md"), None); // wrong base
        assert_eq!(letters("isg52A.md"), None); // uppercase rejected
    }

    #[test]
    fn base_of_cases() {
        assert_eq!(base_of("isg", "isg52.md"), Some(52));
        assert_eq!(base_of("isg", "isg52b.md"), Some(52));
        assert_eq!(base_of("isg", "isg52aa.md"), Some(52));
        assert_eq!(base_of("isg", "isg52+review.md"), Some(52));
        assert_eq!(base_of("isg", "isg52b+review.md"), Some(52));
        assert_eq!(base_of("isg", "isg.md"), None);
        assert_eq!(base_of("isg", "isgfoo.md"), None);
        assert_eq!(base_of("isg", "isg52B.md"), None);
        assert_eq!(base_of("isg", "foo.md"), None);
    }

    #[test]
    fn any_kind_can_be_numbered() {
        let names = s(&["exp1.md", "sub/exp4a.md", "isg9.md"]);
        assert_eq!(next("exp", &names), "exp5.md");
        assert_eq!(follow_up("exp", &names, 4), "exp4b.md");
    }
}
