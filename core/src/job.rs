//! From a recording to who said what.
//!
//! 1. Hear each track: where there is speech, and whose.
//! 2. Let a model write down the words, in parts.
//! 3. Check: speech that has no words is sent once more. What still has
//!    none is marked in the transcript.
//! 4. Join words and voices.
//!
//! Everything that was found is kept beside the recording as it comes, so
//! that a job that breaks off goes on where it was, and no sound is paid
//! for twice.

use std::{
    fs::OpenOptions,
    io::Write as _,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    cloud::Cloud,
    cut::{LONG, Part, SHORT, parts},
    engine::{Engine, Heard, Stop},
    fault::Fault,
    join::{self, Voiced},
    sound::Track,
    store::MIC,
    talk::{Turn, Word},
    transcript::{Line, Speaker},
    voice,
};

/// How far it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Listening for speech and voices, track by track.
    Hearing { track: usize, of: usize },
    /// So much of the speech is written down, in milliseconds.
    Writing { done: i64, of: i64 },
}

/// Who writes the words.
pub enum Writer<'a> {
    Local(&'a Path),
    Cloud(&'a dyn Cloud),
}

pub struct Job<'a> {
    /// The recording's folder.
    pub folder: &'a Path,
    /// The tracks in it by name, and whether each is of the person alone.
    pub tracks: &'a [(&'a str, bool)],
    pub writer: Writer<'a>,
    /// The model's ID: words from another one aren't used.
    pub model: &'a str,
    pub languages: &'a [String],
    pub names: &'a [String],
    pub detector: PathBuf,
    pub diarizer: PathBuf,
    /// The person's own voice and the model that knows voices, to find it
    /// among others at the same microphone.
    pub voice: Option<(&'a [f32], PathBuf)>,
    pub stop: Stop,
    /// How many seconds to wait before each new try, usually [`WAITS`].
    pub waits: [u64; 3],
}

pub const WAITS: [u64; 3] = [2, 8, 30];

/// What came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub ms: i64,
    pub speakers: Vec<Speaker>,
    pub lines: Vec<Line>,
}

/// A line of `parts.jsonl`: something that doesn't have to be done again.
#[derive(Serialize, Deserialize)]
struct Kept {
    model: String,
    languages: Vec<String>,
    track: String,
    part: Part,
    words: Vec<Word>,
}

const KEPT: &str = "parts.jsonl";

/// The same after the transcript was written.
const DONE: &str = "parts.done.jsonl";

/// The words found so far aren't looked at again: the transcript is written.
pub fn tidy(folder: &Path) {
    let _ = std::fs::rename(folder.join(KEPT), folder.join(DONE));
}

/// More comes after what was transcribed. Its words are of use again, so
/// that nobody pays for them twice.
pub fn go_on(folder: &Path) {
    if !folder.join(KEPT).exists() {
        let _ = std::fs::rename(folder.join(DONE), folder.join(KEPT));
    }
}

fn disk(e: std::io::Error) -> Fault {
    Fault::Disk(e.to_string())
}

/// What was found in a track. It holds for every model, so it is kept with
/// the recording.
pub fn hear(engine: &mut dyn Engine, folder: &Path, track: &str, detector: &Path, diarizer: &Path) -> Result<Heard, Fault> {
    let kept = folder.join(format!("{track}.heard.json"));
    // (Of another length: the recording went on after that.)
    let long = Track::open(&folder.join(track)).map_or(0, |t| t.ms());
    if let Some(heard) = std::fs::read(&kept).ok().and_then(|b| serde_json::from_slice::<Heard>(&b).ok()).filter(|h| (h.ms - long).abs() < 100) {
        return Ok(heard);
    }
    let heard = engine.hear(&folder.join(track), detector, diarizer)?;
    crate::store::replace(&kept, &serde_json::to_vec(&heard).expect("plain data")).map_err(disk)?;
    Ok(heard)
}

impl Job<'_> {
    /// Does it. `step` hears how far it is, `sent` how much sound a cloud
    /// model was given, each time after it was.
    pub fn run(&self, engine: &mut dyn Engine, step: &mut dyn FnMut(Step), sent: &mut dyn FnMut(i64)) -> Result<Done, Fault> {
        let mut heard = Vec::new();
        for (i, (track, _)) in self.tracks.iter().enumerate() {
            step(Step::Hearing { track: i, of: self.tracks.len() });
            self.stop.check()?;
            heard.push(hear(engine, self.folder, track, &self.detector, &self.diarizer)?);
        }
        let cut = if matches!(self.writer, Writer::Local(_)) { SHORT } else { LONG };
        let mut kept = self.kept();
        let plan: Vec<Vec<Part>> = heard.iter().map(|h| parts(&h.speech, h.ms, cut)).collect();
        let of: i64 = plan.iter().flatten().map(Part::ms).sum();
        let mut done = 0;
        let mut voiced = Vec::new();
        for ((track, me), (heard, plan)) in self.tracks.iter().zip(heard.iter().zip(&plan)) {
            let mut tell = |ms| {
                done += ms;
                step(Step::Writing { done: done.min(of), of });
            };
            let mut words = self.write(engine, track, plan, &mut kept, &mut tell, sent)?;
            words.sort_by_key(|w| w.from);
            let missing = join::without_words(&heard.speech, &words);
            if !missing.is_empty() {
                let again = parts(&missing, heard.ms, cut);
                let more = self.write(engine, track, &again, &mut kept, &mut |_| {}, sent)?;
                // (The margins hold words that are known already.)
                words.extend(more.into_iter().filter(|w| missing.iter().any(|m| (m.from..m.to).contains(&((w.from + w.to) / 2)))));
                words.sort_by_key(|w| w.from);
            }
            let lost = join::without_words(&missing, &words);
            let own = if *me || *track != MIC { Vec::new() } else { self.own(engine, track, &heard.turns)? };
            voiced.push(Voiced { me: *me, own, words, turns: heard.turns.clone(), lost });
        }
        let (speakers, lines) = join::lines(&voiced);
        Ok(Done { ms: heard.iter().map(|h| h.ms).max().unwrap_or(0), speakers, lines })
    }

    /// Which of the voices in a room are the person's. The voices of the
    /// others are compared here and forgotten. When it can't be told, the
    /// transcript is as good as without: everybody has a number.
    fn own(&self, engine: &mut dyn Engine, track: &str, turns: &[Turn]) -> Result<Vec<u32>, Fault> {
        let Some((print, model)) = &self.voice else { return Ok(Vec::new()) };
        let mut who: Vec<u32> = turns.iter().map(|t| t.who).collect();
        who.sort_unstable();
        who.dedup();
        let whose: Vec<_> = who.iter().map(|w| voice::alone(turns, *w)).collect();
        match engine.voices(&self.folder.join(track), model, &whose) {
            Ok(found) => {
                let scores: Vec<(u32, f32)> = who.into_iter().zip(found).filter_map(|(w, v)| Some((w, voice::alike(print, &v?)))).collect();
                Ok(voice::mine(&scores))
            }
            Err(Fault::Stopped) => Err(Fault::Stopped),
            Err(e) => {
                tracing::warn!("the voices weren't compared: {e}");
                Ok(Vec::new())
            }
        }
    }

    fn kept(&self) -> Vec<Kept> {
        let read = std::fs::read_to_string(self.folder.join(KEPT)).unwrap_or_default();
        // (The last line may be half of one.)
        read.lines().filter_map(|l| serde_json::from_str::<Kept>(l).ok()).filter(|k| k.model == self.model && k.languages == self.languages).collect()
    }

    fn keep(&self, track: &str, part: &Part, words: &[Word]) -> Result<(), Fault> {
        let kept = Kept { model: self.model.into(), languages: self.languages.to_vec(), track: track.into(), part: part.clone(), words: words.to_vec() };
        let mut line = serde_json::to_string(&kept).expect("plain data");
        // A line of its own, also after one that broke off.
        line.insert(0, '\n');
        OpenOptions::new().create(true).append(true).open(self.folder.join(KEPT)).and_then(|mut f| f.write_all(line.as_bytes())).map_err(disk)
    }

    fn write(&self, engine: &mut dyn Engine, track: &str, plan: &[Part], kept: &mut Vec<Kept>, done: &mut dyn FnMut(i64), sent: &mut dyn FnMut(i64)) -> Result<Vec<Word>, Fault> {
        let mut words = Vec::new();
        let mut todo = Vec::new();
        for part in plan {
            match kept.iter().position(|k| k.track == track && k.part == *part) {
                Some(i) => {
                    words.extend(kept.swap_remove(i).words);
                    done(part.ms());
                }
                None => todo.push(part.clone()),
            }
        }
        let path = self.folder.join(track);
        match &self.writer {
            _ if todo.is_empty() => {}
            Writer::Local(model) => engine.write(&path, model, &todo, self.names, &mut |i, found| {
                self.keep(track, &todo[i], &found)?;
                words.extend(found);
                done(todo[i].ms());
                Ok(())
            })?,
            Writer::Cloud(cloud) => {
                let sound = Track::open(&path).map_err(|e| Fault::Sound(e.to_string()))?;
                for part in &todo {
                    let mut heard = Vec::new();
                    for s in &part.0 {
                        heard.extend(sound.read(s.from, s.to).map_err(|e| Fault::Sound(e.to_string()))?);
                    }
                    let found = self.patiently(|| cloud.write(&heard, self.languages, self.names, &self.stop))?;
                    sent(part.ms());
                    let found: Vec<Word> = found.into_iter().map(|w| Word { from: part.place(w.from), to: part.place(w.to), ..w }).collect();
                    self.keep(track, part, &found)?;
                    words.extend(found);
                    done(part.ms());
                }
            }
        }
        Ok(words)
    }

    /// Again after a while, when that may help.
    fn patiently<T>(&self, mut attempt: impl FnMut() -> Result<T, Fault>) -> Result<T, Fault> {
        for wait in self.waits {
            self.stop.check()?;
            match attempt() {
                Err(f) if f.passes() => {
                    let asked = if let Fault::Later(Some(s)) = f { s.min(120) } else { 0 };
                    tracing::info!("a part has to be sent again");
                    self.stop.rest(asked.max(wait))?;
                }
                other => return other,
            }
        }
        attempt()
    }
}
