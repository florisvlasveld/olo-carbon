//! AssemblyAI's model for recorded sound, on its servers in the EU.
//!
//! What is sent to those is never used for training, they say, whatever
//! the account's own switch says: so Carbon has no other address for it.
//! The sound and the transcript are deleted there as soon as Carbon has
//! the words.

use std::{
    hash::{DefaultHasher, Hash as _, Hasher as _},
    sync::Mutex,
};

use serde_json::{Value, json};

use crate::{
    cloud::{Cloud, Line, Provider, plain, short, word},
    engine::Stop,
    fault::Fault,
    talk::Word,
};

pub(crate) const API: &str = "https://api.eu.assemblyai.com";
const MODEL: &str = "assemblyai-stt-3-7";

/// What the model speaks, of the languages Carbon has a name for.
const SPEAKS: [&str; 21] = ["ar", "da", "de", "en", "es", "et", "fi", "fr", "hi", "it", "ja", "ko", "mr", "nl", "pt", "ro", "ru", "sv", "tr", "vi", "zh"];

/// So many questions in a row about the same transcript may fail, and so
/// many seconds may it take.
const FAILS: u64 = 10;
const LONGEST: u64 = 1800;

pub(crate) struct Assemblyai {
    line: Line,
    /// Seconds between two questions about a transcript.
    every: u64,
    /// A transcript that nobody could ask for any more: of which sound, and
    /// where it is. Who asks for the same sound again gets this one, which
    /// is paid for.
    begun: Mutex<Option<(u64, String)>>,
}

impl Drop for Assemblyai {
    fn drop(&mut self) {
        if let Ok(Some((_, path))) = self.begun.get_mut().map(Option::take) {
            self.line.delete(&path);
        }
    }
}

fn which(sound: &[f32]) -> u64 {
    let mut h = DefaultHasher::new();
    sound.iter().for_each(|s| s.to_bits().hash(&mut h));
    h.finish()
}

fn request(address: &str, languages: &[String], names: &[String]) -> Value {
    let mut r = json!({"audio_url": address, "speech_models": [MODEL]});
    // (One it doesn't speak would send the sound to its older model.)
    if !languages.is_empty() && languages.iter().all(|l| SPEAKS.contains(&l.as_str())) {
        r["language_codes"] = json!(languages);
    } else {
        r["language_detection"] = true.into();
    }
    let names: Vec<_> = short(names, 6).take(1000).collect();
    if !names.is_empty() {
        r["keyterms_prompt"] = json!(names);
    }
    r
}

fn words(answer: &Value) -> Vec<Word> {
    let ms = |v: &Value| v.as_f64().unwrap_or(0.0) as i64;
    answer["words"].as_array().into_iter().flatten().filter_map(|w| word(w["text"].as_str()?, ms(&w["start"]), ms(&w["end"]))).collect()
}

impl Assemblyai {
    pub fn new(line: Line, every: u64) -> Assemblyai {
        Assemblyai { line, every, begun: Mutex::default() }
    }

    /// Sends the sound and orders a transcript. Gives where it will be.
    fn order(&self, sound: &[f32], languages: &[String], names: &[String]) -> Result<String, Fault> {
        let strange = || Fault::Offline("an answer without what was asked for".into());
        let sent = self.line.post("/v2/upload", "application/octet-stream", &crate::net::wav(sound))?;
        let request = request(sent["upload_url"].as_str().ok_or_else(strange)?, languages, names);
        let begun = self.line.post("/v2/transcript", "application/json", request.to_string().as_bytes())?;
        Ok(format!("/v2/transcript/{}", plain(&begun["id"]).ok_or_else(strange)?))
    }

    /// Waits for a transcript. The sound is there and paid for, so a
    /// question that fails is asked again before anything else.
    fn wait(&self, path: &str, stop: &Stop) -> Result<Vec<Word>, Fault> {
        let (mut fails, mut waited) = (0, 0);
        loop {
            let rest = self.every * (fails + 1);
            stop.rest(rest)?;
            waited += rest;
            match self.line.get(path) {
                Ok(a) => match a["status"].as_str() {
                    Some("completed") => return Ok(words(&a)),
                    Some("error") => {
                        let why = a["error"].as_str().unwrap_or("no reason given");
                        // (There was nothing to write. The job marks it.)
                        let silent = ["no spoken audio", "no speech"].iter().any(|s| why.to_lowercase().contains(s));
                        return if silent { Ok(Vec::new()) } else { Err(Fault::Declined(Provider::Assemblyai, 0, why.into())) };
                    }
                    _ => fails = 0,
                },
                Err(f) if f.passes() && fails < FAILS => fails += 1,
                Err(f) => return Err(f),
            }
            if waited > LONGEST {
                return Err(Fault::Declined(Provider::Assemblyai, 0, "it took longer than half an hour".into()));
            }
        }
    }
}

impl Cloud for Assemblyai {
    fn check(&self) -> Result<(), Fault> {
        self.line.get("/v2/transcript?limit=1").map(drop)
    }

    fn write(&self, sound: &[f32], languages: &[String], names: &[String], stop: &Stop) -> Result<Vec<Word>, Fault> {
        let mut begun = self.begun.lock().unwrap();
        let path = match begun.take() {
            Some((of, path)) if of == which(sound) => path,
            other => {
                if let Some((_, path)) = other {
                    self.line.delete(&path);
                }
                self.order(sound, languages, names)?
            }
        };
        let found = self.wait(&path, stop);
        if found.as_ref().is_err_and(Fault::passes) {
            *begun = Some((which(sound), path));
        } else {
            // (Also when it failed or was stopped: the sound is there.)
            self.line.delete(&path);
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_told_the_languages_it_speaks() {
        let l = |l: &[&str]| l.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
        let r = request("a", &l(&["nl", "en"]), &l(&["Carbon", "one two three four five six seven"]));
        assert_eq!(r, json!({"audio_url": "a", "speech_models": [MODEL], "language_codes": ["nl", "en"], "keyterms_prompt": ["Carbon"]}));
        for languages in [l(&[]), l(&["nl", "pl"])] {
            assert_eq!(request("a", &languages, &[]), json!({"audio_url": "a", "speech_models": [MODEL], "language_detection": true}));
        }
    }
}
