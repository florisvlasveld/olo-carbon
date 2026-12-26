//! Microsoft's MAI-Transcribe on the person's own Azure Speech resource.
//! It keeps neither the sound nor the words after its answer.

use serde_json::{Value, json};

use crate::{
    cloud::{Cloud, Line, form, word},
    engine::Stop,
    fault::Fault,
    talk::Word,
};

const MODEL: &str = "MAI-Transcribe-2.5";
const VERSION: &str = "api-version=2025-10-15";

pub(crate) struct Azure {
    pub line: Line,
}

/// The address of a resource, from its name or from an address the portal
/// shows. The key goes there, so it is one of Azure's or none.
pub fn address(typed: &str) -> Option<String> {
    let typed = typed.trim().to_lowercase();
    let host = typed.strip_prefix("https://").unwrap_or(&typed).split('/').next().unwrap_or("");
    let label = |l: &str| (2..=64).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let (name, rest) = host.split_once('.').unwrap_or((host, ""));
    match rest {
        _ if !label(name) => None,
        "" | "cognitiveservices.azure.com" | "services.ai.azure.com" | "openai.azure.com" => Some(format!("https://{name}.cognitiveservices.azure.com")),
        // (That of a whole region: a key works there too.)
        "api.cognitive.microsoft.com" => Some(format!("https://{name}.api.cognitive.microsoft.com")),
        _ => None,
    }
}

/// (No languages: it knows them by itself, and one that it is told is the
/// only one it writes.)
fn definition(names: &[String]) -> Value {
    let mut d = json!({"enhancedMode": {"enabled": true, "model": MODEL, "modelOptions": {"timestamps": "word", "transcribeStyle": "verbatim"}}});
    if !names.is_empty() {
        d["phraseList"] = json!({"phrases": names});
    }
    d
}

fn words(answer: &Value) -> Vec<Word> {
    let ms = |v: &Value| v.as_f64().unwrap_or(0.0) as i64;
    let words = answer["phrases"].as_array().into_iter().flatten().flat_map(|p| p["words"].as_array().into_iter().flatten());
    let mut out: Vec<Word> = words
        .filter_map(|w| {
            let from = ms(&w["offsetMilliseconds"]);
            word(w["text"].as_str()?, from, from + ms(&w["durationMilliseconds"]))
        })
        .collect();
    out.sort_by_key(|w| w.from);
    out
}

impl Cloud for Azure {
    fn check(&self) -> Result<(), Fault> {
        self.line.get(&format!("/speechtotext/transcriptions?{VERSION}&top=1")).map(drop)
    }

    fn write(&self, sound: &[f32], _: &[String], names: &[String], stop: &Stop) -> Result<Vec<Word>, Fault> {
        stop.check()?;
        let (kind, body) = form(&[("definition", &definition(names).to_string())], "audio", sound);
        let answer = self.line.post(&format!("/speechtotext/transcriptions:transcribe?{VERSION}"), &kind, &body)?;
        Ok(words(&answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_goes_to_azure_only() {
        let own = Some("https://my-speech.cognitiveservices.azure.com".to_owned());
        for typed in ["my-speech", " My-Speech ", "https://my-speech.cognitiveservices.azure.com/", "my-speech.services.ai.azure.com/api/projects/x"] {
            assert_eq!(address(typed), own, "{typed}");
        }
        assert_eq!(address("https://westeurope.api.cognitive.microsoft.com/").as_deref(), Some("https://westeurope.api.cognitive.microsoft.com"));
        for no in ["", "x", "my speech", "my-speech.example.com", "https://example.com/my-speech.cognitiveservices.azure.com", "a@b.cognitiveservices.azure.com", "http://my-speech.cognitiveservices.azure.com"] {
            assert_eq!(address(no), None, "{no}");
        }
    }

    #[test]
    fn azures_answer_is_read() {
        let answer = json!({"durationMilliseconds": 9000, "phrases": [
            {"text": "Ja, goed.", "words": [{"text": "Ja,", "offsetMilliseconds": 80, "durationMilliseconds": 300}, {"text": "goed.", "offsetMilliseconds": 400, "durationMilliseconds": 200}]},
            {"text": "Fine.", "words": [{"text": "Fine.", "offsetMilliseconds": 5000, "durationMilliseconds": 400}]},
        ]});
        let w = |from, to, text: &str| Word { from, to, text: text.into() };
        assert_eq!(words(&answer), [w(80, 380, "Ja,"), w(400, 600, "goed."), w(5000, 5400, "Fine.")]);
        assert!(words(&json!({"phrases": []})).is_empty());
    }
}
