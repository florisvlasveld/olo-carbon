//! Which sound goes to a model, and in what pieces.
//!
//! A local model that gets Dutch and English in one go keeps one of them
//! and says nothing about the other (measured: half of the English gone).
//! It gets pieces of a sentence or so, cut at pauses. A cloud model gets
//! parts of about ten minutes with the long silences taken out.

use serde::{Deserialize, Serialize};

/// From one time to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "(i64, i64)", into = "(i64, i64)")]
pub struct Span {
    pub from: i64,
    pub to: i64,
}

impl From<(i64, i64)> for Span {
    fn from((from, to): (i64, i64)) -> Span {
        Span { from, to }
    }
}

impl From<Span> for (i64, i64) {
    fn from(s: Span) -> (i64, i64) {
        (s.from, s.to)
    }
}

impl Span {
    pub fn ms(&self) -> i64 {
        self.to - self.from
    }

    /// How much of it lies in the other.
    pub fn shares(&self, other: &Span) -> i64 {
        (self.to.min(other.to) - self.from.max(other.from)).max(0)
    }
}

/// The spans in order, those that touch or overlap made one.
pub fn together(mut spans: Vec<Span>) -> Vec<Span> {
    spans.retain(|s| s.to > s.from);
    spans.sort_by_key(|s| s.from);
    let mut out: Vec<Span> = Vec::with_capacity(spans.len());
    for s in spans {
        match out.last_mut() {
            Some(l) if s.from <= l.to => l.to = l.to.max(s.to),
            _ => out.push(s),
        }
    }
    out
}

/// What a model hears in one go: stretches of the track, one right after
/// the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part(pub Vec<Span>);

impl Part {
    pub fn ms(&self) -> i64 {
        self.0.iter().map(Span::ms).sum()
    }

    /// A time in the part, as a time in the track.
    pub fn place(&self, mut at: i64) -> i64 {
        let last = self.0.len().saturating_sub(1);
        for (i, s) in self.0.iter().enumerate() {
            if at < s.ms() || i == last {
                return (s.from + at.max(0)).min(s.to);
            }
            at -= s.ms();
        }
        0
    }
}

/// How sound is cut for a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cut {
    /// No part is longer.
    pub longest: i64,
    /// Speech is joined over a pause shorter than this.
    pub pause: i64,
    /// Heard before and after speech: a word's first and last sound are soft.
    pub margin: i64,
    /// Whether a part may hold several stretches with the silence between
    /// them left out.
    pub packed: bool,
}

/// For local models. (The measured setting: 8.4 and 6.4% wrong words where
/// uncut sound gave 34 and 30.)
pub const SHORT: Cut = Cut { longest: 20_000, pause: 350, margin: 150, packed: false };

/// For cloud models that take long sound. Speech goes with half a second
/// around it, and only silences over two seconds are left out.
pub const LONG: Cut = Cut { longest: 600_000, pause: 1_000, margin: 500, packed: true };

/// The parts to hear, from where there is speech in a track of `end` ms.
pub fn parts(speech: &[Span], end: i64, cut: Cut) -> Vec<Part> {
    let mut joined: Vec<Span> = Vec::new();
    for s in speech {
        match joined.last_mut() {
            Some(l) if s.from - l.to < cut.pause && s.to - l.from + 2 * cut.margin <= cut.longest => l.to = l.to.max(s.to),
            _ => joined.push(*s),
        }
    }
    // The margins, never twice the same sound: where they would meet, the
    // pause is shared.
    let bare = joined.clone();
    for (i, s) in joined.iter_mut().enumerate() {
        let before = if i == 0 { 0 } else { (bare[i - 1].to + bare[i].from) / 2 };
        let after = bare.get(i + 1).map_or(end, |n| (bare[i].to + n.from) / 2);
        s.from = (s.from - cut.margin).max(before);
        s.to = (s.to + cut.margin).min(after.max(s.to));
    }
    // Speech without a pause for longer than fits is cut all the same.
    let mut out: Vec<Part> = Vec::new();
    for s in joined {
        let many = (s.ms() + cut.longest - 1) / cut.longest;
        for i in 0..many {
            let piece = Span { from: s.from + s.ms() * i / many, to: s.from + s.ms() * (i + 1) / many };
            match out.last_mut() {
                Some(p) if cut.packed && p.ms() + piece.ms() <= cut.longest => match p.0.last_mut() {
                    Some(l) if l.to == piece.from => l.to = piece.to,
                    _ => p.0.push(piece),
                },
                _ => out.push(Part(vec![piece])),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(s: &[(i64, i64)]) -> Vec<Span> {
        s.iter().map(|s| Span::from(*s)).collect()
    }

    fn cut(s: &[(i64, i64)], end: i64, c: Cut) -> Vec<Vec<(i64, i64)>> {
        parts(&spans(s), end, c).into_iter().map(|p| p.0.into_iter().map(Into::into).collect()).collect()
    }

    #[test]
    fn short_parts_end_at_pauses() {
        // A breath of 200 ms joins, a pause of 600 ms cuts.
        assert_eq!(cut(&[(1000, 3000), (3200, 5000), (5600, 7000)], 9000, SHORT), [[(850, 5150)], [(5450, 7150)]]);
        // Margins that would meet share the pause.
        assert_eq!(cut(&[(100, 19_000), (19_200, 30_000)], 30_050, SHORT), [[(0, 19_100)], [(19_100, 30_050)]]);
        assert!(cut(&[], 5000, SHORT).is_empty());
    }

    #[test]
    fn no_part_is_too_long_and_no_speech_is_left_out() {
        let speech = [(0, 47_000), (47_100, 66_000), (90_000, 90_400), (90_500, 112_000)];
        for c in [SHORT, LONG, Cut { longest: 30_000, ..LONG }] {
            let p = parts(&spans(&speech), 112_000, c);
            assert!(p.iter().all(|p| p.ms() <= c.longest), "{p:?}");
            for s in spans(&speech) {
                let heard: i64 = p.iter().flat_map(|p| &p.0).map(|h| h.shares(&s)).sum();
                assert_eq!(heard, s.ms(), "{c:?} {s:?}");
            }
        }
    }

    #[test]
    fn long_parts_leave_out_only_long_silence() {
        let p = cut(&[(1000, 4000), (4900, 6000), (30_000, 31_000)], 60_000, LONG);
        assert_eq!(p, [[(500, 6500), (29_500, 31_500)]]);
        // Two stretches 1.8 s apart: nothing between them is lost.
        assert_eq!(cut(&[(1000, 2000), (3000, 4000)], 5000, LONG), [[(500, 4500)]]);
    }

    #[test]
    fn spans_are_put_together() {
        assert_eq!(together(spans(&[(500, 900), (100, 300), (300, 400), (600, 700), (950, 950)])), spans(&[(100, 400), (500, 900)]));
    }

    #[test]
    fn a_time_finds_its_place_again() {
        let p = Part(spans(&[(500, 6500), (29_500, 31_500)]));
        assert_eq!(p.ms(), 8000);
        for (at, place) in [(0, 500), (5999, 6499), (6000, 29_500), (7000, 30_500), (8000, 31_500), (9000, 31_500), (-5, 500)] {
            assert_eq!(p.place(at), place, "{at}");
        }
    }
}
