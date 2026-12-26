//! ElevenLabs' Scribe v3. Its servers are in the United States, and it
//! trains on the sound unless the person switched that off in their
//! account, which no request can do or see. (Zero retention is for its
//! enterprise customers.) Carbon deletes the transcript there as soon as
//! it has the words.

use serde_json::Value;

use crate::{
    cloud::{Cloud, Line, form, plain, seconds, short, word},
    engine::Stop,
    fault::Fault,
    talk::Word,
};

pub(crate) const API: &str = "https://api.elevenlabs.io";

pub(crate) struct Elevenlabs {
    pub line: Line,
}

fn fields<'a>(languages: &'a [String], names: &'a [String]) -> Vec<(&'static str, &'a str)> {
    let mut f = vec![("model_id", "scribe_v3"), ("timestamps_granularity", "word"), ("tag_audio_events", "false"), ("diarize", "false")];
    f.extend(languages.iter().take(1).map(|l| ("language_code", l.as_str())));
    f.extend(languages.iter().skip(1).map(|l| ("secondary_language_codes", l.as_str())));
    // (One name that is too long, or has one of these in it, and it
    // refuses everything.)
    let fits = |n: &&String| n.chars().count() <= 50 && !n.contains(['<', '>', '{', '}', '[', ']', '\\']);
    f.extend(short(names, 5).filter(fits).take(1000).map(|n| ("keyterms", n.as_str())));
    f
}

fn words(answer: &Value) -> Vec<Word> {
    let words = answer["words"].as_array().into_iter().flatten().filter(|w| w["type"] == "word");
    words.filter_map(|w| word(w["text"].as_str()?, seconds(&w["start"]), seconds(&w["end"]))).collect()
}

impl Cloud for Elevenlabs {
    fn check(&self) -> Result<(), Fault> {
        match self.line.get("/v1/user") {
            // (A key that may only transcribe is a good one.)
            Err(Fault::Declined(_, 401 | 403, _)) => Ok(()),
            other => other.map(drop),
        }
    }

    fn write(&self, sound: &[f32], languages: &[String], names: &[String], stop: &Stop) -> Result<Vec<Word>, Fault> {
        stop.check()?;
        let (kind, body) = form(&fields(languages, names), "file", sound);
        let answer = self.line.post("/v1/speech-to-text", &kind, &body)?;
        if let Some(id) = plain(&answer["transcription_id"]) {
            self.line.delete(&format!("/v1/speech-to-text/transcripts/{id}"));
        }
        Ok(words(&answer))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn it_gets_the_names_it_accepts() {
        let l = |l: &[&str]| l.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
        let (languages, names) = (l(&["nl", "en", "de"]), l(&["Carbon", "a [b]", &"x".repeat(51), "one two three four five six"]));
        let sent = fields(&languages, &names);
        assert_eq!(sent[4..], [("language_code", "nl"), ("secondary_language_codes", "en"), ("secondary_language_codes", "de"), ("keyterms", "Carbon")]);
        assert_eq!(fields(&[], &[]).len(), 4);
    }

    #[test]
    fn elevenlabs_answer_is_read() {
        let answer = json!({"words": [
            {"text": "Ja,", "type": "word", "start": 0, "end": 0.5},
            {"text": " ", "type": "spacing", "start": 0.5, "end": 0.6},
            {"text": "(laughter)", "type": "audio_event", "start": 0.6, "end": 1.0},
            {"text": "goed.", "type": "word", "start": 1.25, "end": 1.5},
        ]});
        let w = |from, to, text: &str| Word { from, to, text: text.into() };
        assert_eq!(words(&answer), [w(0, 500, "Ja,"), w(1250, 1500, "goed.")]);
    }
}
