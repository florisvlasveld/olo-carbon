//! The providers that write down words over the network: who they are,
//! what they do with the sound, and one way to ask each of them.
//!
//! Carbon switches off training on the sound wherever a request or the
//! provider's API can do that. Where it can't be seen from here, the
//! windows warn ([`Training::Unseen`]).

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    assemblyai::Assemblyai,
    azure::{self, Azure},
    deepgram::Deepgram,
    elevenlabs::Elevenlabs,
    engine::Stop,
    fault::Fault,
    google::Google,
    keys::{self, Key},
    net,
    store::Settings,
    talk::Word,
};

/// Set it to meet a stand-in ([`crate::standin`]) instead of them all.
pub const INSTEAD: &str = "CARBON_CLOUD";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Google,
    Assemblyai,
    Azure,
    Deepgram,
    Elevenlabs,
}

/// Whether a provider trains its models on the sound it gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Training {
    /// Its terms rule it out.
    Never,
    /// Carbon rules it out: with each request, or by the address it uses.
    Off,
    /// It does, unless the person switched that off in their account.
    /// Carbon can't do that, and can't see it either.
    Unseen,
}

impl Provider {
    pub const ALL: [Provider; 5] = [Provider::Google, Provider::Assemblyai, Provider::Azure, Provider::Deepgram, Provider::Elevenlabs];

    pub fn name(self) -> &'static str {
        match self {
            Provider::Google => "Google Cloud",
            Provider::Assemblyai => "AssemblyAI",
            Provider::Azure => "Azure",
            Provider::Deepgram => "Deepgram",
            Provider::Elevenlabs => "ElevenLabs",
        }
    }

    /// As it is written where secrets are named.
    pub fn id(self) -> &'static str {
        match self {
            Provider::Google => "google",
            Provider::Assemblyai => "assemblyai",
            Provider::Azure => "azure",
            Provider::Deepgram => "deepgram",
            Provider::Elevenlabs => "elevenlabs",
        }
    }

    /// (docs/MEASURED.md has where each of them says so.)
    pub fn training(self) -> Training {
        match self {
            Provider::Google | Provider::Azure => Training::Never,
            Provider::Assemblyai | Provider::Deepgram => Training::Off,
            Provider::Elevenlabs => Training::Unseen,
        }
    }

    /// Where a key for it is made. None: it has no keys.
    pub fn page(self) -> Option<&'static str> {
        match self {
            Provider::Google => None,
            Provider::Assemblyai => Some("https://www.assemblyai.com/dashboard/api-keys"),
            Provider::Azure => Some("https://portal.azure.com/"),
            Provider::Deepgram => Some("https://console.deepgram.com/"),
            Provider::Elevenlabs => Some("https://elevenlabs.io/app/developers/api-keys"),
        }
    }

    /// Whether the settings say enough to ask it something: a project, or
    /// a resource. (Not the key: that is in the keyring.)
    pub fn set(self, s: &Settings) -> bool {
        match self {
            Provider::Google => s.google_project.is_some(),
            Provider::Azure => s.azure_resource.as_deref().and_then(azure::address).is_some(),
            _ => true,
        }
    }
}

/// Someone who writes down words over the network.
pub trait Cloud {
    /// Whether it lets the person in. No sound is sent.
    fn check(&self) -> Result<(), Fault>;

    /// The words in some sound, with times from its beginning.
    fn write(&self, sound: &[f32], languages: &[String], names: &[String], stop: &Stop) -> Result<Vec<Word>, Fault>;
}

/// The one that belongs to a model, with the person's own key or sign-in.
/// It may ask the keyring: never on a window's own thread.
pub fn open(who: Provider, s: &Settings) -> Result<Box<dyn Cloud>, Fault> {
    match who {
        Provider::Google => Ok(Box::new(Google::new(s.google_project.as_deref().unwrap_or(""))?)),
        _ => with(who, s, keys::kept(who)?.ok_or(Fault::NoKey(who))?),
    }
}

/// The same with a key that isn't kept yet.
pub fn with(who: Provider, s: &Settings, key: Key) -> Result<Box<dyn Cloud>, Fault> {
    at(net::instead(INSTEAD)?, who, s, key)
}

/// `instead`: a stand-in's address.
pub fn at(instead: Option<String>, who: Provider, s: &Settings, key: Key) -> Result<Box<dyn Cloud>, Fault> {
    let tried = instead.is_some();
    let line = |real: &str| Line::new(who, instead.clone().unwrap_or_else(|| real.into()), key.clone());
    Ok(match who {
        Provider::Google => return Err(Fault::NoLogin),
        Provider::Assemblyai => Box::new(Assemblyai::new(line(crate::assemblyai::API), if tried { 0 } else { 3 })),
        Provider::Azure => {
            let real = s.azure_resource.as_deref().and_then(azure::address).ok_or_else(|| Fault::Declined(who, 0, "the name of the Speech resource is missing or not one".into()))?;
            Box::new(Azure { line: line(&real) })
        }
        Provider::Deepgram => Box::new(Deepgram { line: line(crate::deepgram::API), accounts: line(crate::deepgram::ACCOUNTS) }),
        Provider::Elevenlabs => Box::new(Elevenlabs { line: line(crate::elevenlabs::API) }),
    })
}

/// Requests to a provider that knows the person by a key.
pub(crate) struct Line {
    who: Provider,
    agent: olo_net::PerNetwork<ureq::Agent>,
    address: String,
    key: Key,
}

impl Line {
    fn new(who: Provider, address: String, key: Key) -> Line {
        // (No redirects: the key goes to this address and to no other.)
        Line { who, agent: olo_net::PerNetwork::new(|| net::agent(Duration::from_secs(300), 0)), address, key }
    }

    pub(crate) fn get(&self, path: &str) -> Result<Value, Fault> {
        self.ask("GET", path, None, &[])
    }

    pub(crate) fn post(&self, path: &str, kind: &str, body: &[u8]) -> Result<Value, Fault> {
        self.ask("POST", path, Some(kind), body)
    }

    /// Deletes what the provider kept. That it stays there a little longer
    /// is no reason to lose the words.
    pub(crate) fn delete(&self, path: &str) {
        if self.ask("DELETE", path, None, &[]).is_err()
            && let Err(e) = self.ask("DELETE", path, None, &[])
        {
            tracing::warn!("{} keeps what it was sent until it deletes that itself: {}", self.who.name(), e.kind());
        }
    }

    fn ask(&self, method: &str, path: &str, kind: Option<&str>, body: &[u8]) -> Result<Value, Fault> {
        use std::io::Read as _;
        let lost = |e: &dyn std::fmt::Display| Fault::Offline(e.to_string());
        let (header, value) = match self.who {
            Provider::Azure => ("Ocp-Apim-Subscription-Key", self.key.reveal().to_owned()),
            Provider::Deepgram => ("Authorization", format!("Token {}", self.key.reveal())),
            Provider::Elevenlabs => ("xi-api-key", self.key.reveal().to_owned()),
            Provider::Assemblyai | Provider::Google => ("Authorization", self.key.reveal().to_owned()),
        };
        let mut request = ureq::http::Request::builder().method(method).uri(format!("{}{path}", self.address)).header(header, value);
        if let Some(kind) = kind {
            request = request.header("Content-Type", kind);
        }
        let agent = self.agent.get();
        let ran = match method {
            "GET" | "DELETE" => agent.run(request.body(()).map_err(|e| lost(&e))?),
            _ => agent.run(request.body(body).map_err(|e| lost(&e))?),
        };
        let mut answer = ran.map_err(|e| lost(&e))?;
        let wait = answer.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok());
        let mut read = Vec::new();
        answer.body_mut().as_reader().take(256 << 20).read_to_end(&mut read).map_err(|e| lost(&e))?;
        let status = answer.status().as_u16();
        let body: Result<Value, _> = serde_json::from_slice(&read);
        if (200..300).contains(&status) {
            return match body {
                Ok(v) => Ok(v),
                Err(_) if read.iter().all(u8::is_ascii_whitespace) => Ok(Value::Null),
                Err(e) => Err(lost(&format!("an answer that can't be read: {e}"))),
            };
        }
        Err(self.refusal(status, wait, &body.unwrap_or_default()))
    }

    fn refusal(&self, status: u16, wait: Option<u64>, body: &Value) -> Fault {
        let (code, words) = said(body);
        match status {
            // (ElevenLabs says this with a 401.)
            402 => Fault::NoCredit(self.who),
            _ if code.contains("quota") && status < 429 => Fault::NoCredit(self.who),
            401 if code.contains("permission") => Fault::Declined(self.who, 401, words),
            401 => Fault::BadKey(self.who),
            408 | 429 | 500.. => Fault::Later(wait),
            n => Fault::Declined(self.who, n, words),
        }
    }
}

/// What an error says: its code and its words. Every provider has another
/// shape for them.
fn said(body: &Value) -> (String, String) {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let (error, detail) = (&body["error"], &body["detail"]);
    let words = [&error["message"], error, &body["message"], &body["err_msg"], &detail["message"], &detail[0]["msg"], detail].into_iter().find_map(text);
    let code = [&error["code"], &body["code"], &body["err_code"], &detail["code"], &detail["status"]].into_iter().find_map(text);
    (code.unwrap_or_default(), words.unwrap_or_else(|| "no reason given".into()))
}

/// Seconds, as a number, in milliseconds.
pub(crate) fn seconds(v: &Value) -> i64 {
    (v.as_f64().unwrap_or(0.0) * 1000.0).round() as i64
}

/// A word, unless it is empty.
pub(crate) fn word(text: &str, from: i64, to: i64) -> Option<Word> {
    let text = text.trim();
    (!text.is_empty()).then(|| Word { from, to: to.max(from), text: text.to_owned() })
}

/// The names of at most so many words each, for a provider that refuses
/// everything when one is longer.
pub(crate) fn short(names: &[String], words: usize) -> impl Iterator<Item = &String> {
    names.iter().filter(move |n| (1..=words).contains(&n.split_whitespace().count()))
}

/// What an ID from an answer may be, before it becomes part of an address.
pub(crate) fn plain(id: &Value) -> Option<&str> {
    id.as_str().filter(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
}

/// A form with a sound file in it: its kind, and its bytes.
pub(crate) fn form(fields: &[(&str, &str)], file: &str, sound: &[f32]) -> (String, Vec<u8>) {
    let wav = net::wav(sound);
    let holds = |b: &str| fields.iter().any(|f| f.1.contains(b)) || wav.windows(b.len()).any(|w| w == b.as_bytes());
    // (It has to be something that isn't in the form.)
    let line = (0..).map(|i| format!("carbon-form-{i}")).find(|b| !holds(b)).expect("there is always another number");
    let mut out = Vec::with_capacity(wav.len() + 4096);
    for (name, value) in fields {
        out.extend(format!("--{line}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
    }
    out.extend(format!("--{line}\r\nContent-Disposition: form-data; name=\"{file}\"; filename=\"sound.wav\"\r\nContent-Type: audio/wav\r\n\r\n").bytes());
    out.extend(wav);
    out.extend(format!("\r\n--{line}--\r\n").bytes());
    (format!("multipart/form-data; boundary={line}"), out)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn every_provider_says_why_in_its_own_way() {
        for (body, code, words) in [
            (json!({"error": "Authentication error, API token missing/invalid"}), "", "Authentication error, API token missing/invalid"),
            (json!({"error": {"code": "InvalidRequest", "message": "No such model"}}), "InvalidRequest", "No such model"),
            (json!({"code": "InvalidModel", "message": "Not in this region"}), "InvalidModel", "Not in this region"),
            (json!({"err_code": "INVALID_AUTH", "err_msg": "Invalid credentials."}), "INVALID_AUTH", "Invalid credentials."),
            (json!({"detail": {"status": "quota_exceeded", "message": "No credits left"}}), "quota_exceeded", "No credits left"),
            (json!({"detail": [{"loc": ["body"], "msg": "field required"}]}), "", "field required"),
            (Value::Null, "", "no reason given"),
        ] {
            assert_eq!(said(&body), (code.into(), words.into()));
        }
    }

    #[test]
    fn a_form_holds_its_fields_and_the_sound() {
        let (kind, body) = form(&[("model", "a"), ("keyterms", "carbon-form-0")], "audio", &[0.0; 160]);
        // (That one is in a field, so it can't be the line between them.)
        assert_eq!(kind, "multipart/form-data; boundary=carbon-form-1");
        let head = String::from_utf8_lossy(&body);
        assert!(head.starts_with("--carbon-form-1\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\na\r\n--carbon-form-1\r\n"));
        assert!(head.contains("name=\"audio\"; filename=\"sound.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFF"));
        assert!(body.ends_with(b"\r\n--carbon-form-1--\r\n"));
    }

    #[test]
    fn names_that_are_too_long_stay_behind() {
        let names = ["Carbon", "Vlasveld en Zoon", "  ", "a b c d e f g"].map(str::to_owned);
        assert_eq!(short(&names, 5).collect::<Vec<_>>(), ["Carbon", "Vlasveld en Zoon"]);
    }
}
