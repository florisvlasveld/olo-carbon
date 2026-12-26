//! What Carbon and its engine say to each other: a line of JSON each, on
//! the engine's standard input and output. One question at a time. When its
//! input ends, the engine does too.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::cut::{Part, Span};

/// A word and when it was said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    pub from: i64,
    pub to: i64,
    pub text: String,
}

/// Someone talking, by a number that means nothing outside this track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub from: i64,
    pub to: i64,
    pub who: u32,
}

/// A question to the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// Where there is speech in a track, and with a `diarizer` whose.
    Hear { track: PathBuf, detector: PathBuf, diarizer: Option<PathBuf> },
    /// The words in these parts of a track.
    Write { track: PathBuf, model: PathBuf, parts: Vec<Part>, names: Vec<String> },
    /// What the voices in these stretches of a track sound like, one for
    /// each list.
    Voices { track: PathBuf, model: PathBuf, whose: Vec<Vec<Span>> },
}

/// What the engine says. All but `Words` end a question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Say {
    Heard {
        ms: i64,
        speech: Vec<Span>,
        turns: Vec<Turn>,
    },
    /// The words of the part with this number, in times of the track.
    Words {
        part: usize,
        words: Vec<Word>,
        language: Option<String>,
        /// The model gave up before the end of the part.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        broken: bool,
    },
    Written,
    /// None where there was too little to hear.
    Voices(Vec<Option<Vec<f32>>>),
    Trouble(String),
}
