//! Google Transcribe 1 on the person's own Google Cloud project, in the
//! EU. The login is the one `gcloud auth application-default login` made.
//!
//! Neither a token nor the project's name is ever written to a log: a
//! [`Fault`] can hold Google's words, which name the project, and is for
//! the window only.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use base64::Engine as _;
use olo_sync::Mutex;
use serde_json::{Value, json};

use crate::{cloud::Cloud, engine::Stop, fault::Fault, net, talk::Word};

const API: &str = "https://aiplatform.eu.rep.googleapis.com";
const TOKENS: &str = "https://oauth2.googleapis.com";
/// The login of a stand-in: it goes with [`crate::cloud::INSTEAD`].
pub const LOGIN_INSTEAD: &str = "CARBON_GOOGLE_LOGIN";

/// The command that makes the login, or makes it again.
pub const SIGN_IN: &str = "gcloud auth application-default login";

/// What signs in. It prints as nothing, so that no message can hold it.
struct Login {
    client: String,
    secret: String,
    refresh: String,
    project: Option<String>,
}

fn login_file() -> Option<PathBuf> {
    let set = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(file) = set(LOGIN_INSTEAD) {
        return Some(file);
    }
    // (A test must not find the person's own.)
    if cfg!(debug_assertions) {
        return None;
    }
    set("GOOGLE_APPLICATION_CREDENTIALS")
        .or_else(|| set("CLOUDSDK_CONFIG").map(|d| d.join("application_default_credentials.json")))
        .or_else(|| set("HOME").map(|d| d.join(".config/gcloud/application_default_credentials.json")))
}

fn login(file: Option<PathBuf>) -> Result<Login, Fault> {
    let read = file.and_then(|f| std::fs::read(f).ok()).ok_or(Fault::NoLogin)?;
    let v: Value = serde_json::from_slice(&read).map_err(|_| Fault::LoginKind("a file that can't be read".into()))?;
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
    match v["type"].as_str() {
        Some("authorized_user") => Ok(Login { client: text("client_id"), secret: text("client_secret"), refresh: text("refresh_token"), project: v["quota_project_id"].as_str().map(str::to_owned) }),
        kind => Err(Fault::LoginKind(kind.unwrap_or("unknown").to_owned())),
    }
}

/// The project the login was made for, to be offered in the settings.
pub fn suggested_project() -> Result<Option<String>, Fault> {
    login(login_file()).map(|l| l.project)
}

/// The language as Google wants it: with a country.
fn code(language: &str) -> String {
    const COUNTRY: [(&str, &str); 24] = [
        ("ar", "EG"),
        ("bn", "IN"),
        ("cs", "CZ"),
        ("da", "DK"),
        ("de", "DE"),
        ("el", "GR"),
        ("en", "US"),
        ("es", "ES"),
        ("et", "EE"),
        ("fr", "FR"),
        ("hi", "IN"),
        ("ja", "JP"),
        ("ko", "KR"),
        ("mr", "IN"),
        ("nl", "NL"),
        ("pl", "PL"),
        ("pt", "BR"),
        ("sl", "SI"),
        ("sv", "SE"),
        ("ta", "IN"),
        ("te", "IN"),
        ("uk", "UA"),
        ("vi", "VN"),
        ("zh", "CN"),
    ];
    match COUNTRY.iter().find(|c| c.0 == language) {
        Some((l, c)) => format!("{l}-{c}"),
        None if language.contains('-') => language.to_owned(),
        None => format!("{language}-{}", language.to_uppercase()),
    }
}

pub struct Google {
    agent: olo_net::PerNetwork<ureq::Agent>,
    api: String,
    tokens: String,
    project: String,
    login: Login,
    token: Mutex<Option<(String, Instant)>>,
}

struct Answer {
    status: u16,
    wait: Option<u64>,
    body: Value,
}

impl Google {
    pub fn new(project: &str) -> Result<Google, Fault> {
        let instead = net::instead(crate::cloud::INSTEAD)?;
        Google::with(instead, login_file(), project)
    }

    /// A stand-in's Google, for tests.
    pub fn at(standin: &crate::standin::Standin, login: PathBuf, project: &str) -> Result<Google, Fault> {
        Google::with(Some(standin.url()), Some(login), project)
    }

    fn with(instead: Option<String>, file: Option<PathBuf>, project: &str) -> Result<Google, Fault> {
        let project = project.trim();
        // It becomes part of an address.
        if project.is_empty() || !project.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:_".contains(&b)) {
            return Err(Fault::Refused(0, "the name of the Google Cloud project is missing or not one".into()));
        }
        let (api, tokens) = instead.map_or((API.to_owned(), TOKENS.to_owned()), |a| (a.clone(), a));
        // (Ten minutes of sound took Google 10 seconds. The upload is 26 MB.)
        Ok(Google { agent: olo_net::PerNetwork::new(|| net::agent(Duration::from_secs(300), 0)), api, tokens, project: project.into(), login: login(file)?, token: Mutex::new(None) })
    }

    fn post(&self, address: String, kind: &str, signed: Option<&str>, body: &[u8]) -> Result<Answer, Fault> {
        use std::io::Read as _;
        let lost = |e: &dyn std::fmt::Display| Fault::Offline(e.to_string());
        let mut request = ureq::http::Request::builder().method("POST").uri(address).header("Content-Type", kind);
        if let Some(token) = signed {
            request = request.header("Authorization", format!("Bearer {token}")).header("x-goog-user-project", &self.project);
        }
        let request = request.body(body).map_err(|e| lost(&e))?;
        let mut answer = self.agent.get().run(request).map_err(|e| lost(&e))?;
        let wait = answer.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok());
        let mut read = Vec::new();
        answer.body_mut().as_reader().take(256 << 20).read_to_end(&mut read).map_err(|e| lost(&e))?;
        let status = answer.status().as_u16();
        let body = match serde_json::from_slice(&read) {
            Ok(v) => v,
            Err(_) if status != 200 => Value::Null,
            Err(e) => return Err(lost(&format!("an answer that can't be read: {e}"))),
        };
        Ok(Answer { status, wait, body })
    }

    fn token(&self) -> Result<String, Fault> {
        if let Some((t, until)) = &*self.token.lock().unwrap()
            && Instant::now() < *until
        {
            return Ok(t.clone());
        }
        let form = [("grant_type", "refresh_token"), ("client_id", &self.login.client), ("client_secret", &self.login.secret), ("refresh_token", &self.login.refresh)];
        let form = form.iter().map(|(k, v)| format!("{k}={}", escape(v))).collect::<Vec<_>>().join("&");
        let a = self.post(format!("{}/token", self.tokens), "application/x-www-form-urlencoded", None, form.as_bytes())?;
        match (a.status, a.body["access_token"].as_str()) {
            (200, Some(t)) => {
                let seconds = a.body["expires_in"].as_u64().unwrap_or(3600).saturating_sub(120);
                *self.token.lock().unwrap() = Some((t.to_owned(), Instant::now() + Duration::from_secs(seconds)));
                Ok(t.to_owned())
            }
            (429 | 500.., _) => Err(Fault::Later(a.wait)),
            // "invalid_grant": withdrawn, too old, or the company wants a
            // new one every so many hours.
            (400 | 401, _) => Err(Fault::LoginEnded),
            (n, _) => Err(Fault::Refused(n, a.body["error_description"].as_str().unwrap_or("no reason given").to_owned())),
        }
    }

}

impl Cloud for Google {
    /// Whether the login works: a token, and nothing else asked.
    fn check(&self) -> Result<(), Fault> {
        self.token().map(drop)
    }

    fn write(&self, sound: &[f32], languages: &[String], names: &[String], stop: &Stop) -> Result<Vec<Word>, Fault> {
        stop.check()?;
        let mut config = json!({"wordTimestamp": true, "mode": "VERBATIM"});
        if !languages.is_empty() {
            config["languageCodes"] = languages.iter().map(|l| code(l)).collect();
        }
        if !names.is_empty() {
            config["customVocabulary"] = names.iter().take(1000).cloned().collect();
        }
        // (By hand: 26 MB that needs no escaping.)
        let mut body = String::with_capacity(sound.len() * 8 / 3 + 1000);
        body += r#"{"contents":[{"role":"user","parts":[{"inlineData":{"mimeType":"audio/wav","data":""#;
        base64::engine::general_purpose::STANDARD.encode_string(net::wav(sound), &mut body);
        body += &format!(r#""}}}}]}}],"generationConfig":{{"audioTranscriptionConfig":{config}}}}}"#);
        let address = format!("{}/v1/projects/{}/locations/eu/publishers/google/models/gemini-transcribe-1:generateContent", self.api, self.project);
        for again in [true, false] {
            let a = self.post(address.clone(), "application/json", Some(&self.token()?), body.as_bytes())?;
            match a.status {
                200 => return Ok(words(&a.body)),
                401 if again => *self.token.lock().unwrap() = None,
                401 => return Err(Fault::LoginEnded),
                429 | 500.. => return Err(Fault::Later(a.wait)),
                n => return Err(Fault::Refused(n, a.body["error"]["message"].as_str().unwrap_or("no reason given").to_owned())),
            }
        }
        unreachable!("the second answer returns")
    }
}

pub(crate) fn escape(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// "12.340s" in milliseconds. One that isn't there is the beginning: JSON
/// from Google leaves out zeros.
fn offset(v: &Value) -> i64 {
    v.as_str().and_then(|s| s.strip_suffix('s')).and_then(|s| s.parse::<f64>().ok()).map_or(0, |s| (s * 1000.0).round() as i64)
}

fn words(answer: &Value) -> Vec<Word> {
    let parts = answer["candidates"][0]["content"]["parts"].as_array();
    let words = parts.into_iter().flatten().flat_map(|p| p["audioTranscription"]["words"].as_array().into_iter().flatten());
    words
        .filter_map(|w| {
            let text = w["word"].as_str()?.trim();
            let from = offset(&w["startOffset"]);
            (!text.is_empty()).then(|| Word { from, to: offset(&w["endOffset"]).max(from), text: text.to_owned() })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn googles_answer_is_read() {
        let answer = json!({"candidates": [{"content": {"parts": [
            {"text": "Ja, goed.", "audioTranscription": {"text": "Ja, goed.", "words": [{"word": "Ja,", "endOffset": "0.840s"}, {"word": "goed.", "startOffset": "0.840s", "endOffset": "2s"}]}},
            {"text": "Fine.", "audioTranscription": {"text": "Fine.", "words": [{"word": "Fine.", "startOffset": "61.5s", "endOffset": "61.4s"}]}},
        ]}}]});
        let w = |from, to, text: &str| Word { from, to, text: text.into() };
        assert_eq!(words(&answer), [w(0, 840, "Ja,"), w(840, 2000, "goed."), w(61_500, 61_500, "Fine.")]);
        assert!(words(&json!({"candidates": [{"finishReason": "STOP"}]})).is_empty());
        assert!(words(&json!({})).is_empty());
    }

    #[test]
    fn languages_get_a_country() {
        assert_eq!(["nl", "en", "it", "sr-Latn"].map(code), ["nl-NL", "en-US", "it-IT", "sr-Latn"]);
    }
}
