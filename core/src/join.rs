//! Words and speakers put together: who said what, in the order it was
//! said, and where there was speech that no model made words of.

use crate::{
    cut::{Span, together},
    talk::{Turn, Word},
    transcript::{Line, ME, Speaker},
};

/// A pause this long inside one person's words ends a sentence, full stop
/// or not.
const BREATH: i64 = 1_500;
/// A silence this long starts a new line, and so does a sentence that
/// starts when a line is this old.
const REST: i64 = 4_000;
const LINE: i64 = 60_000;
/// Speech without words counts as lost from here. (In 14 minutes of a real
/// meeting, all of it transcribed, no stretch without words was longer than
/// 1.4 seconds.)
pub const LOST: i64 = 1_500;
/// Words cover this much around them.
const AROUND: i64 = 300;

/// A track with everything found in it.
#[derive(Debug, Clone, Default)]
pub struct Voiced {
    /// The microphone of someone alone at it: every word is theirs.
    pub me: bool,
    /// Which of its voices are the person's, when others share it.
    pub own: Vec<u32>,
    pub words: Vec<Word>,
    pub turns: Vec<Turn>,
    /// Speech that has no words, also after asking again.
    pub lost: Vec<Span>,
}

/// Where a word ends for our purposes. A model often lets the last word
/// before a pause last until the next one begins.
fn end(w: &Word) -> i64 {
    w.to.min(w.from + 300 + 120 * w.text.chars().count() as i64)
}

/// The stretches of speech that no word covers.
pub fn without_words(speech: &[Span], words: &[Word]) -> Vec<Span> {
    let covered = together(words.iter().map(|w| Span { from: w.from - AROUND, to: end(w) + AROUND }).collect());
    let mut out = Vec::new();
    for s in speech {
        let mut at = s.from;
        for c in &covered[covered.partition_point(|c| c.to <= s.from)..] {
            if c.from >= s.to {
                break;
            }
            if c.from - at >= LOST {
                out.push(Span { from: at, to: c.from });
            }
            at = at.max(c.to);
        }
        if s.to - at >= LOST {
            out.push(Span { from: at, to: s.to });
        }
    }
    out
}

/// Whose turn a moment is in: the one that covers most of it, else the
/// nearest.
fn whose(turns: &[Turn], at: Span) -> Option<u32> {
    let far = |t: &Turn| (t.from - at.to).max(at.from - t.to).max(0);
    let shares = |t: &Turn| at.shares(&Span { from: t.from, to: t.to });
    turns.iter().max_by_key(|t| (shares(t), -far(t))).map(|t| t.who)
}

/// Something said without a stop, or lost.
struct Piece {
    /// The track, and the voice in it. None is the person themselves.
    who: Option<(usize, u32)>,
    from: i64,
    to: i64,
    words: Vec<Word>,
}

fn pieces(track: usize, v: &Voiced) -> Vec<Piece> {
    let who = |at: Span| {
        let voice = whose(&v.turns, at).unwrap_or(0);
        (!v.me && !v.own.contains(&voice)).then_some((track, voice))
    };
    let mut words: Vec<(Option<(usize, u32)>, &Word)> = v.words.iter().map(|w| (who(Span { from: w.from, to: end(w) }), w)).collect();
    words.sort_by_key(|(_, w)| w.from);
    let mut out: Vec<Piece> = Vec::new();
    // (Two people at once: each goes on with their own sentence.)
    let mut open: Vec<usize> = Vec::new();
    for (who, w) in words {
        open.retain(|&i| w.from - out[i].to < BREATH);
        match open.iter().copied().find(|&i| out[i].who == who) {
            Some(i) => {
                out[i].words.push(w.clone());
                out[i].to = out[i].to.max(end(w));
                if w.text.ends_with(['.', '?', '!', '…']) {
                    open.retain(|&o| o != i);
                }
            }
            None => {
                out.push(Piece { who, from: w.from, to: end(w), words: vec![w.clone()] });
                if !w.text.ends_with(['.', '?', '!', '…']) {
                    open.push(out.len() - 1);
                }
            }
        }
    }
    out.extend(v.lost.iter().map(|s| Piece { who: who(*s), from: s.from, to: s.to, words: Vec::new() }));
    out
}

/// The lines of a transcript and who is in them. The others are numbered
/// in the order they first speak.
pub fn lines(tracks: &[Voiced]) -> (Vec<Speaker>, Vec<Line>) {
    let mut all: Vec<Piece> = tracks.iter().enumerate().flat_map(|(i, v)| pieces(i, v)).collect();
    all.sort_by_key(|p| (p.from, p.to));
    let mut known: Vec<(usize, u32)> = Vec::new();
    let mut speakers = Vec::new();
    if tracks.iter().any(|t| t.me) || all.iter().any(|p| p.who.is_none()) {
        speakers.push(Speaker { id: ME.into(), name: "Me".into() });
    }
    let mut out: Vec<Line> = Vec::new();
    for p in all {
        let who = match p.who {
            None => ME.to_owned(),
            Some(v) => {
                let n = known.iter().position(|k| *k == v).unwrap_or_else(|| {
                    known.push(v);
                    speakers.push(Speaker { id: known.len().to_string(), name: format!("Speaker {}", known.len()) });
                    known.len() - 1
                });
                (n + 1).to_string()
            }
        };
        let lost = p.words.is_empty();
        match out.last_mut() {
            Some(l) if l.who == who && l.lost == lost && !lost && p.from - l.to < REST && p.from - l.from < LINE => {
                l.words.extend(p.words);
                l.to = l.to.max(p.to);
            }
            _ => out.push(Line { who, from: p.from, to: p.to, words: p.words, lost }),
        }
    }
    (speakers, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "0 Hello there. 900 Yes" said word by word, 300 ms each.
    fn said(s: &str) -> Vec<Word> {
        let (mut at, mut out) = (0, Vec::new());
        for w in s.split(' ') {
            match w.parse::<i64>() {
                Ok(t) => at = t,
                Err(_) => {
                    out.push(Word { from: at, to: at + 300, text: w.into() });
                    at += 300;
                }
            }
        }
        out
    }

    fn told(tracks: &[Voiced]) -> Vec<String> {
        let (speakers, lines) = lines(tracks);
        let name = |id: &str| speakers.iter().find(|s| s.id == id).unwrap().name.clone();
        lines.iter().map(|l| format!("{}: {}", name(&l.who), if l.lost { "(lost)".into() } else { l.text() })).collect()
    }

    fn me(s: &str) -> Voiced {
        Voiced { me: true, words: said(s), ..Voiced::default() }
    }

    #[test]
    fn a_call_reads_as_a_conversation() {
        let them = Voiced {
            words: said("2000 Good morning. How are you? 5000 I am here too."),
            turns: vec![Turn { from: 1900, to: 3500, who: 3 }, Turn { from: 4900, to: 6300, who: 1 }],
            ..Voiced::default()
        };
        assert_eq!(told(&[me("0 Hello everyone. 3600 Fine, thanks."), them]), ["Me: Hello everyone.", "Speaker 1: Good morning. How are you?", "Me: Fine, thanks.", "Speaker 2: I am here too."]);
    }

    #[test]
    fn a_known_voice_in_a_room_is_me() {
        let turns = vec![Turn { from: 0, to: 900, who: 4 }, Turn { from: 1000, to: 1900, who: 2 }, Turn { from: 2000, to: 2900, who: 0 }];
        let room = |own: &[u32]| Voiced { words: said("0 Who starts? 1000 I will. 2000 Go on."), turns: turns.clone(), own: own.to_vec(), ..Voiced::default() };
        assert_eq!(told(&[room(&[2])]), ["Speaker 1: Who starts?", "Me: I will.", "Speaker 2: Go on."]);
        // Taken for two by the diarizer.
        assert_eq!(told(&[room(&[2, 0])]), ["Speaker 1: Who starts?", "Me: I will. Go on."]);
        assert_eq!(told(&[room(&[])]), ["Speaker 1: Who starts?", "Speaker 2: I will.", "Speaker 3: Go on."]);
    }

    #[test]
    fn a_yes_in_between_goes_between_sentences() {
        let them = Voiced { words: said("1000 Yes."), turns: vec![Turn { from: 900, to: 1400, who: 0 }], ..Voiced::default() };
        assert_eq!(told(&[me("0 We start on Monday morning. 1600 Then we see."), them]), ["Me: We start on Monday morning.", "Speaker 1: Yes.", "Me: Then we see."]);
    }

    #[test]
    fn two_at_once_keep_their_own_sentences() {
        let both = Voiced {
            words: said("0 One 400 een 700 two 1100 twee 1400 three. 1800 drie."),
            turns: (0..3).flat_map(|i| [Turn { from: i * 700, to: i * 700 + 300, who: 0 }, Turn { from: i * 700 + 400, to: i * 700 + 690, who: 1 }]).collect(),
            ..Voiced::default()
        };
        assert_eq!(told(&[both]), ["Speaker 1: One two three.", "Speaker 2: een twee drie."]);
    }

    #[test]
    fn a_word_outside_every_turn_goes_to_the_nearest() {
        let turns = [Turn { from: 0, to: 1000, who: 5 }, Turn { from: 3000, to: 4000, who: 6 }];
        assert_eq!(whose(&turns, Span { from: 1200, to: 1500 }), Some(5));
        assert_eq!(whose(&turns, Span { from: 2700, to: 2900 }), Some(6));
        // Of two that cover it, the one that covers more.
        assert_eq!(whose(&[Turn { from: 0, to: 1100, who: 1 }, Turn { from: 1000, to: 4000, who: 2 }], Span { from: 1000, to: 1400 }), Some(2));
        assert_eq!(whose(&[], Span { from: 0, to: 1 }), None);
    }

    #[test]
    fn speech_without_words_is_found_and_told() {
        let speech = [Span { from: 0, to: 9000 }, Span { from: 20_000, to: 21_000 }];
        let mut v = me("0 One two three. 7000 And on.");
        assert_eq!(without_words(&speech, &v.words), [Span { from: 1200, to: 6700 }]);
        v.lost = without_words(&speech, &v.words);
        assert_eq!(told(&[v]), ["Me: One two three.", "Me: (lost)", "Me: And on."]);
        // Nothing at all came back.
        assert_eq!(without_words(&speech, &[]), [Span { from: 0, to: 9000 }]);
    }

    #[test]
    fn a_word_that_lasts_through_a_pause_hides_nothing() {
        let words = [Word { from: 0, to: 9000, text: "fly.".into() }];
        assert_eq!(without_words(&[Span { from: 0, to: 9000 }], &words), [Span { from: 1080, to: 9000 }]);
    }

    #[test]
    fn a_long_silence_and_a_long_line_start_a_new_one() {
        assert_eq!(told(&[me("0 First. 9000 Second.")]), ["Me: First.", "Me: Second."]);
        let long: String = (0..90).map(|i| format!("{} Word. ", i * 1000)).collect();
        assert_eq!(told(&[me(long.trim())]).len(), 2);
    }
}
