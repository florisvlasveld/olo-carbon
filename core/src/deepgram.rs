//! Deepgram's Nova-3 on its servers in the EU. Every request opts out of
//! training: then the sound is kept for as long as it takes to answer.

use serde_json::Value;

use crate::{
    cloud::{Cloud, Line, seconds, word},
    engine::Stop,
    fault::Fault,
    google::escape,
    talk::Word,
};

pub(crate) const API: &str = "https://api.eu.deepgram.com";
/// The EU's address has no answer about a key.
pub(crate) const ACCOUNTS: &str = "https://api.deepgram.com";

/// What it can be told to expect, of the languages Carbon has a name for.
const SPEAKS: [&str; 37] = [
    "ar", "bg", "bn", "cs", "da", "de", "el", "en", "es", "et", "fi", "fr", "hi", "hr", "hu", "id", "it", "ja", "ko", "lt", "lv", "mr", "nl", "pl", "pt", "ro", "ru", "sk", "sl", "sv", "ta", "te", "th", "tr", "uk", "vi", "zh",
];

/// It refuses everything when its names make more than 500 tokens. A token
/// is at least one byte.
const NAMES: usize = 480;

pub(crate) struct Deepgram {
    pub line: Line,
    pub accounts: Line,
}

fn path(languages: &[String], names: &[String]) -> String {
    let mut p = "/v1/listen?model=nova-3&language=multi&smart_format=true&mip_opt_out=true".to_owned();
    for l in languages.iter().filter(|l| SPEAKS.contains(&l.as_str())) {
        p += &format!("&language_hint={l}");
    }
    let mut room = NAMES;
    for n in names {
        // (The first ones that fit.)
        let Some(left) = room.checked_sub(n.len() + 1) else { break };
        room = left;
        p += &format!("&keyterm={}", escape(n));
    }
    p
}

fn words(answer: &Value) -> Vec<Word> {
    let words = answer["results"]["channels"][0]["alternatives"][0]["words"].as_array();
    words.into_iter().flatten().filter_map(|w| word(w["punctuated_word"].as_str().or(w["word"].as_str())?, seconds(&w["start"]), seconds(&w["end"]))).collect()
}

impl Cloud for Deepgram {
    fn check(&self) -> Result<(), Fault> {
        self.accounts.get("/v1/projects").map(drop)
    }

    fn write(&self, sound: &[f32], languages: &[String], names: &[String], stop: &Stop) -> Result<Vec<Word>, Fault> {
        stop.check()?;
        Ok(words(&self.line.post(&path(languages, names), "audio/wav", &crate::net::wav(sound))?))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn it_never_trains_on_the_sound() {
        let l = |l: &[&str]| l.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
        assert_eq!(path(&l(&["nl", "en", "mt"]), &l(&["Vlasveld & Zoon"])), "/v1/listen?model=nova-3&language=multi&smart_format=true&mip_opt_out=true&language_hint=nl&language_hint=en&keyterm=Vlasveld%20%26%20Zoon");
        assert!(path(&[], &[]).contains("mip_opt_out=true"));
        // However many names there are, it doesn't refuse them.
        let many: Vec<String> = (0..200).map(|i| format!("Somebody {i}")).collect();
        let sent = path(&[], &many).matches("&keyterm=").count();
        assert!((30..50).contains(&sent), "{sent}");
    }

    #[test]
    fn deepgrams_answer_is_read() {
        let answer = json!({"results": {"channels": [{"alternatives": [{"words": [
            {"word": "ja", "punctuated_word": "Ja,", "start": 0.08, "end": 0.32},
            {"word": "goed", "start": 61.5, "end": 61.799_999},
        ]}]}]}});
        let w = |from, to, text: &str| Word { from, to, text: text.into() };
        assert_eq!(words(&answer), [w(80, 320, "Ja,"), w(61_500, 61_800, "goed")]);
        assert!(words(&json!({})).is_empty());
    }
}
