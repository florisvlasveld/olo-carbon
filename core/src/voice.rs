//! The person's own voice. In a room everybody shares a microphone, and
//! "Me" can only be told from the others by how they sound.
//!
//! One voice is remembered, on this computer, after its owner asked for it:
//! some numbers in a file of its own, and no sound. The voices of others
//! are compared with it while a transcript is made, and are written down
//! nowhere.

use serde::{Deserialize, Serialize};

use crate::{
    cut::{Span, together},
    talk::Turn,
};

/// The voice, as it is kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Voice {
    /// The file of the model that made the numbers. Those of another one
    /// can't be compared.
    pub model: String,
    /// In seconds since 1970.
    pub made: i64,
    /// The recording it was learnt from. None: the person spoke for it.
    pub from: Option<String>,
    pub print: Vec<f32>,
}

/// So much of somebody's speech is listened to, and more adds nothing.
pub const ENOUGH: i64 = 60_000;
/// Less than this isn't enough to learn a voice from. (It is enough to
/// recognise one that is known.)
pub const LEAST: i64 = 12_000;
/// Shorter stretches hold more of the room than of a voice.
const STRETCH: i64 = 1_000;

/// Scores from here are the person, whoever else is there. In 85 meetings
/// they weren't in, nobody came higher than 0.49. (docs/MEASURED.md)
const SURE: f32 = 0.60;
/// From here they are when the next one is this far behind.
const LIKELY: f32 = 0.50;
const AHEAD: f32 = 0.10;

/// Where only this one speaks: the longest stretches, up to
/// [`ENOUGH`], in the order they were said.
pub fn alone(turns: &[Turn], who: u32) -> Vec<Span> {
    let spans = |mine: bool| together(turns.iter().filter(|t| (t.who == who) == mine).map(|t| Span { from: t.from, to: t.to }).collect());
    let others = spans(false);
    let mut out = Vec::new();
    for mut s in spans(true) {
        for o in &others {
            if o.from < s.to && s.from < o.to {
                out.push(Span { from: s.from, to: o.from });
                s.from = s.to.min(o.to);
            }
        }
        out.push(s);
    }
    out.retain(|s| s.to - s.from >= STRETCH);
    out.sort_by_key(|s| s.from - s.to);
    let mut room = ENOUGH;
    out.retain_mut(|s| {
        s.to = s.to.min(s.from + room);
        room -= s.to - s.from;
        s.to > s.from
    });
    out.sort_by_key(|s| s.from);
    out
}

/// Who speaks most, and how much of all speech is theirs, from 0 to 1.
pub fn most(turns: &[Turn]) -> Option<(u32, f64)> {
    let of = |who: Option<u32>| turns.iter().filter(|t| who.is_none_or(|w| t.who == w)).map(|t| t.to - t.from).sum::<i64>();
    let who = turns.iter().map(|t| t.who).max_by_key(|w| of(Some(*w)))?;
    Some((who, of(Some(who)) as f64 / of(None).max(1) as f64))
}

/// How much two voices are alike: 1 for the same, about 0 for strangers.
pub fn alike(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() { 0.0 } else { a.iter().zip(b).map(|(a, b)| a * b).sum() }
}

/// Which of the voices in a room are the person's, by how much each is
/// like theirs. Mostly one, or none. Two when one person was taken for two.
pub fn mine(scores: &[(u32, f32)]) -> Vec<u32> {
    let sure: Vec<u32> = scores.iter().filter(|s| s.1 >= SURE).map(|s| s.0).collect();
    if !sure.is_empty() {
        return sure;
    }
    let mut by = scores.to_vec();
    by.sort_by(|a, b| b.1.total_cmp(&a.1));
    let next = by.get(1).map_or(0.0, |s| s.1);
    by.first().filter(|s| s.1 >= LIKELY && s.1 - next >= AHEAD).map(|s| s.0).into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(from: i64, to: i64, who: u32) -> Turn {
        Turn { from, to, who }
    }

    #[test]
    fn only_what_someone_says_alone_counts() {
        let turns = [turn(0, 5_000, 0), turn(4_000, 9_000, 1), turn(8_500, 12_000, 0), turn(13_000, 13_500, 0)];
        assert_eq!(alone(&turns, 0), [Span { from: 0, to: 4_000 }, Span { from: 9_000, to: 12_000 }]);
        assert_eq!(alone(&turns, 1), [Span { from: 5_000, to: 8_500 }]);
        assert_eq!(alone(&turns, 7), []);
        // Someone who talks through what the other says.
        assert_eq!(alone(&[turn(0, 10_000, 0), turn(3_000, 4_000, 1)], 0), [Span { from: 0, to: 3_000 }, Span { from: 4_000, to: 10_000 }]);
    }

    #[test]
    fn a_minute_is_enough_and_the_longest_go_first() {
        let turns = [turn(0, 2_000, 0), turn(10_000, 50_000, 0), turn(60_000, 90_000, 0)];
        assert_eq!(alone(&turns, 0), [Span { from: 10_000, to: 50_000 }, Span { from: 60_000, to: 80_000 }]);
    }

    #[test]
    fn who_speaks_most() {
        assert_eq!(most(&[turn(0, 9_000, 3), turn(9_000, 10_000, 1)]), Some((3, 0.9)));
        assert_eq!(most(&[]), None);
    }

    #[test]
    fn nobody_is_me_without_certainty() {
        assert_eq!(mine(&[(0, 0.21), (1, 0.72), (2, 0.30)]), [1]);
        // Less sure, and nobody comes near.
        assert_eq!(mine(&[(0, 0.54), (1, 0.31)]), [0]);
        assert_eq!(mine(&[(0, 0.54), (1, 0.47)]), [0; 0]);
        assert_eq!(mine(&[(0, 0.49), (1, 0.05)]), [0; 0]);
        // One person whom the diarizer took for two.
        assert_eq!(mine(&[(0, 0.70), (1, 0.64), (2, 0.11)]), [0, 1]);
        assert_eq!(mine(&[(4, 0.55)]), [4]);
        assert_eq!(mine(&[]), [0; 0]);
    }

    #[test]
    fn numbers_of_another_kind_are_like_nothing() {
        assert_eq!(alike(&[1.0, 0.0], &[1.0]), 0.0);
        assert!((alike(&[0.6, 0.8], &[0.6, 0.8]) - 1.0).abs() < 1e-6);
    }
}
