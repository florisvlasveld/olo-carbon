//! `carbon-engine`: the local models, in a process of its own. It is
//! started for a job and ends after it, which gives back the gigabytes a
//! model takes, and a fault in a model can't reach a recording.
//!
//! It reads questions from its standard input and answers on its standard
//! output ([`carbon_core::talk`]). It opens no connection and writes no
//! file.

mod voice;

use std::{
    io::{BufRead as _, Write as _},
    path::{Path, PathBuf},
};

use carbon_core::{
    cut::{Part, Span, together},
    millis, samples,
    sound::Track,
    talk::{Ask, Say, Turn, Word},
};
use transcribe_cpp::{DiarizeOptions, DiarizeSessionOptions, Error, Feature, Model, RunOptions, SessionOptions, TimestampKind, Transcript, VadOptions, VadSessionOptions};

fn main() {
    transcribe_cpp::disable_logging();
    // What the person does goes first, a call above all, and nothing is
    // left running for nobody.
    let _ = rustix::process::nice(10);
    let _ = rustix::process::set_parent_process_death_signal(Some(rustix::process::Signal::KILL));
    let (able, mut engine) = (able(), Engine::default());
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let done = match serde_json::from_str(&line) {
            Ok(_) if !able => Err("this processor is too old for it".into()),
            Ok(Ask::Hear { track, detector, diarizer }) => engine.hear(&track, &detector, diarizer.as_deref()),
            Ok(Ask::Write { track, model, parts, names }) => engine.write(&track, &model, &parts, names),
            Ok(Ask::Voices { track, model, whose }) => engine.voices(&track, &model, &whose),
            Err(e) => Err(format!("a question that can't be read: {e}")),
        };
        say(&done.unwrap_or_else(Say::Trouble));
    }
}

/// Whether this processor has what a release's C++ is compiled for
/// (tools/build). On an older one a model's first step would end the
/// process, without a word about why.
fn able() -> bool {
    #[cfg(target_arch = "x86_64")]
    return is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") && is_x86_feature_detected!("f16c") && is_x86_feature_detected!("bmi2");
    #[cfg(target_arch = "aarch64")]
    return std::arch::is_aarch64_feature_detected!("dotprod") && std::arch::is_aarch64_feature_detected!("fp16");
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    true
}

fn say(what: &Say) {
    let line = serde_json::to_string(what).expect("plain data");
    // Whoever asked is gone: so is the reason to go on.
    if writeln!(std::io::stdout().lock(), "{line}").is_err() {
        std::process::exit(0);
    }
}

/// The fast cores. With the slow ones in, each step waits for the slowest.
fn threads() -> i32 {
    if let Some(n) = std::env::var("CARBON_THREADS").ok().and_then(|n| n.parse().ok()) {
        return n;
    }
    let all = std::thread::available_parallelism().map_or(4, |n| n.get());
    let speed = |i: usize| std::fs::read_to_string(format!("/sys/devices/system/cpu/cpu{i}/cpu_capacity")).ok().and_then(|s| s.trim().parse::<u32>().ok());
    let speeds: Vec<u32> = (0..all).filter_map(speed).collect();
    let top = speeds.iter().max().copied().unwrap_or(0);
    let fast = speeds.iter().filter(|s| **s * 10 >= top * 8).count();
    (if fast == 0 { all } else { fast }).clamp(1, 16) as i32
}

/// The voice detector, set to hear more than it would by itself. In a room,
/// with one microphone on the table, its own setting missed 63 of 1,922
/// words. This one with the diarizer's turns misses none that a cloud model
/// is sent, and 4 that a local one is.
const KEEN: VadOptions = VadOptions { threshold: 0.2, neg_threshold: 0.1, min_speech_ms: 100, min_silence_ms: 100, speech_pad_ms: 30, max_speech_ms: 0 };

#[derive(Default)]
struct Engine {
    /// The track asked about last, and the model used last.
    track: Option<(PathBuf, Track)>,
    model: Option<(PathBuf, Model)>,
}

fn load(path: &Path) -> Result<Model, String> {
    Model::load(path).map_err(|e| e.to_string())
}

impl Engine {
    fn track(&mut self, path: &Path) -> Result<&Track, String> {
        if self.track.as_ref().is_none_or(|(p, _)| p != path) {
            let track = Track::open(path).map_err(|e| format!("the sound can't be read: {e}"))?;
            self.track = Some((path.to_owned(), track));
        }
        Ok(&self.track.as_ref().unwrap().1)
    }

    fn hear(&mut self, track: &Path, detector: &Path, diarizer: Option<&Path>) -> Result<Say, String> {
        let sound = self.track(track)?.all().map_err(|e| e.to_string())?;
        let wrong = |e: Error| e.to_string();
        if sound.is_empty() {
            return Ok(Say::Heard { ms: 0, speech: Vec::new(), turns: Vec::new() });
        }
        let mut session = load(detector)?.vad_session_with(&VadSessionOptions { n_threads: 1 }).map_err(wrong)?;
        let found = session.run(&sound, &KEEN).map_err(wrong)?;
        let mut speech: Vec<Span> = found.segments.iter().map(|s| Span { from: millis(s.start_sample as usize), to: millis(s.end_sample as usize) }).collect();
        let mut turns = Vec::new();
        if let Some(diarizer) = diarizer {
            let mut session = load(diarizer)?.diarize_session_with(&DiarizeSessionOptions { n_threads: threads() }).map_err(wrong)?;
            let found = session.run(&sound, &DiarizeOptions::default()).map_err(wrong)?;
            turns = found.iter().map(|s| Turn { from: s.t0_ms, to: s.t1_ms, who: s.speaker_id.max(0) as u32 }).collect();
            speech.extend(turns.iter().map(|t| Span { from: t.from, to: t.to }));
            speech = together(speech);
        }
        Ok(Say::Heard { ms: millis(sound.len()), speech, turns })
    }

    fn voices(&mut self, track: &Path, model: &Path, whose: &[Vec<Span>]) -> Result<Say, String> {
        let voices = voice::Voices::load(model)?;
        let track = self.track(track)?;
        let one = |spans: &Vec<Span>| {
            let mut sound = Vec::new();
            for s in spans {
                sound.extend(track.read(s.from, s.to).map_err(|e| e.to_string())?);
            }
            voices.of(&sound, threads() as usize)
        };
        whose.iter().map(one).collect::<Result<_, _>>().map(Say::Voices)
    }

    fn write(&mut self, track: &Path, model: &Path, parts: &[Part], names: Vec<String>) -> Result<Say, String> {
        if self.model.as_ref().is_none_or(|(p, _)| p != model) {
            // (The one before goes first: two don't have to fit.)
            self.model = None;
            self.model = Some((model.to_owned(), load(model)?));
        }
        let model = self.model.as_ref().unwrap().1.clone();
        let wrong = |e: Error| e.to_string();
        let timestamps = match model.capabilities().map_err(wrong)?.max_timestamp_kind {
            TimestampKind::Token => TimestampKind::Word,
            kind => kind,
        };
        let vocabulary = if model.supports(Feature::Vocabulary) { names } else { Vec::new() };
        let options = RunOptions { timestamps, vocabulary, ..Default::default() };
        let mut session = model.session_with(&SessionOptions { n_threads: threads(), ..Default::default() }).map_err(wrong)?;
        let track = self.track(track)?;
        for (i, part) in parts.iter().enumerate() {
            let mut sound = Vec::with_capacity(samples(part.ms()));
            for s in &part.0 {
                sound.extend(track.read(s.from, s.to).map_err(|e| e.to_string())?);
            }
            let (found, broken) = match session.run(&sound, &options) {
                Ok(t) => (t, false),
                // What it had until then counts.
                Err(Error::OutputTruncated { partial, .. } | Error::OutputRepetition { partial, .. }) => (partial.map(|p| *p).unwrap_or_default(), true),
                Err(Error::InputTooShort(_)) => (Transcript::default(), false),
                Err(e) => return Err(e.to_string()),
            };
            say(&Say::Words { part: i, words: words(&found, part), language: found.language.clone(), broken });
        }
        Ok(Say::Written)
    }
}

/// The words with their times in the track. A model that gives no times
/// for words has them spread over what it does give, by their length.
fn words(found: &Transcript, part: &Part) -> Vec<Word> {
    let word = |from: i64, to: i64, text: &str| Word { from: part.place(from), to: part.place(to.max(from)), text: text.trim().to_owned() };
    if !found.words.is_empty() {
        return found.words.iter().filter(|w| !w.text.trim().is_empty()).map(|w| word(w.t0_ms, w.t1_ms, &w.text)).collect();
    }
    let whole = [(0, part.ms(), found.text.as_str())];
    let stretches: Vec<(i64, i64, &str)> = if found.segments.is_empty() { whole.to_vec() } else { found.segments.iter().map(|s| (s.t0_ms, s.t1_ms, s.text.as_str())).collect() };
    let mut out = Vec::new();
    for (from, to, text) in stretches {
        let all = text.split_whitespace().map(|w| w.chars().count() as i64 + 1).sum::<i64>().max(1);
        let mut at = 0;
        for w in text.split_whitespace() {
            let next = at + w.chars().count() as i64 + 1;
            out.push(word(from + (to - from) * at / all, from + (to - from) * next / all, w));
            at = next;
        }
    }
    out
}
