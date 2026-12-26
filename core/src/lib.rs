//! Carbon without its windows: recordings, models, providers, and the
//! joining of what was said with who said it.
//!
//! Times are whole milliseconds from the start of the recording.

pub mod assemblyai;
pub mod azure;
pub mod calendar;
pub mod calls;
pub mod cloud;
pub mod costs;
pub mod cut;
pub mod deepgram;
pub mod elevenlabs;
pub mod engine;
pub mod fault;
pub mod fetch;
pub mod google;
pub mod job;
pub mod join;
pub mod keys;
pub mod line;
pub mod mic;
pub mod models;
mod net;
pub mod player;
pub mod recorder;
pub mod service;
pub mod sound;
pub mod standin;
pub mod store;
pub mod talk;
pub mod terms;
pub mod transcript;
pub mod voice;

/// Samples a second in everything Carbon keeps and hears. Speech has
/// nothing for a transcriber above 8 kHz, and every model wants 16.
pub const RATE: usize = 16_000;

/// Samples in so many milliseconds.
pub fn samples(ms: i64) -> usize {
    ms.max(0) as usize * (RATE / 1000)
}

/// Milliseconds in so many samples.
pub fn millis(samples: usize) -> i64 {
    (samples / (RATE / 1000)) as i64
}
