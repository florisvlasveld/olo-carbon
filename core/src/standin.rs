//! Stand-ins for tests: a server that signs in and transcribes as each of
//! the providers does, a place to download models from, and an engine
//! without a model.
//!
//! Test speech is a row of tones, one for each word ([`say`]). Both the
//! stand-in providers and the stand-in engine hear the words back from the
//! sound they get, so a word that ends up in the wrong place shows.

use std::{
    io::{BufRead as _, BufReader, Read as _, Write as _},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use base64::Engine as _;
use olo_sync::Mutex;
use serde_json::{Value, json};

use crate::{
    RATE,
    cut::{Part, Span},
    engine::{Engine, Heard},
    fault::Fault as Trouble,
    millis, samples,
    sound::Track,
    talk::{Turn, Word},
};

/// The words there are. The first half is said by one voice, the other
/// half by another.
pub const WORDS: [&str; 12] = ["goedemorgen", "we", "beginnen", "met", "het", "plan.", "yes,", "that", "works", "for", "me.", "okay."];
/// How long a word lasts.
pub const WORD: i64 = 300;

fn pitch(word: usize) -> f32 {
    300.0 + 60.0 * word as f32
}

/// Sound of `ms` with these words at these times.
pub fn say(ms: i64, words: &[(i64, &str)]) -> Vec<f32> {
    let mut out = vec![0.0; samples(ms)];
    for (at, word) in words {
        let word = WORDS.iter().position(|w| w == word).expect("a word it knows");
        for (i, s) in out[samples(*at)..].iter_mut().take(samples(WORD)).enumerate() {
            *s = 0.3 * (std::f32::consts::TAU * pitch(word) * i as f32 / RATE as f32).sin();
        }
    }
    out
}

/// The words in some sound, with the number of each.
pub fn listen(sound: &[f32]) -> Vec<(usize, Span)> {
    const STEP: usize = RATE / 100;
    let loud = |i: usize| sound[i * STEP..].iter().take(STEP).map(|s| s * s).sum::<f32>() / STEP as f32 > 0.01;
    let (mut out, mut from) = (Vec::new(), None);
    for i in 0..=sound.len() / STEP {
        let on = (i + 1) * STEP <= sound.len() && loud(i);
        match (on, from) {
            (true, None) => from = Some(i),
            (false, Some(f)) if i - f >= 5 => {
                from = None;
                // The middle, where it is steady.
                let mid = &sound[(f + 3) * STEP..(i - 1) * STEP];
                let turns = mid.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
                let word = ((turns as f32 * RATE as f32 / mid.len() as f32 - 300.0) / 60.0).round().clamp(0.0, 11.0) as usize;
                out.push((word, Span { from: millis(f * STEP), to: millis(i * STEP) }));
            }
            (false, Some(_)) => from = None,
            _ => {}
        }
    }
    out
}

/// An engine that hears tones.
#[derive(Default)]
pub struct Ear {
    /// This word is never written, or only from this try on.
    pub deaf: Option<(&'static str, usize)>,
    /// It fails at the part after so many.
    pub breaks: Option<usize>,
    /// The parts it wrote.
    pub wrote: Vec<Part>,
}

impl Engine for Ear {
    fn hear(&mut self, track: &Path, _: &Path, _: &Path) -> Result<Heard, Trouble> {
        let sound = Track::open(track).and_then(|t| t.all()).map_err(|e| Trouble::Engine(e.to_string()))?;
        let words = listen(&sound);
        // (Words of one voice right after each other are one turn.)
        let mut turns: Vec<Turn> = Vec::new();
        for (w, s) in &words {
            let who = (*w / 6) as u32;
            match turns.last_mut() {
                Some(t) if t.who == who && s.from - t.to < 700 => t.to = s.to,
                _ => turns.push(Turn { from: s.from, to: s.to, who }),
            }
        }
        Ok(Heard { ms: millis(sound.len()), speech: words.iter().map(|w| w.1).collect(), turns })
    }

    fn write(&mut self, track: &Path, _: &Path, parts: &[Part], _: &[String], got: &mut dyn FnMut(usize, Vec<Word>) -> Result<(), Trouble>) -> Result<(), Trouble> {
        let track = Track::open(track).map_err(|e| Trouble::Engine(e.to_string()))?;
        for (i, part) in parts.iter().enumerate() {
            if self.breaks.is_some_and(|b| self.wrote.len() >= b) {
                self.breaks = None;
                return Err(Trouble::Engine("it was told to".into()));
            }
            let sound: Vec<f32> = part.0.iter().flat_map(|s| track.read(s.from, s.to).unwrap()).collect();
            let mut words = Vec::new();
            for (w, s) in listen(&sound) {
                if let Some((deaf, left)) = &mut self.deaf
                    && WORDS[w] == *deaf
                    && *left > 0
                {
                    *left -= 1;
                    continue;
                }
                words.push(Word { from: part.place(s.from), to: part.place(s.to), text: WORDS[w].into() });
            }
            self.wrote.push(part.clone());
            got(i, words)?;
        }
        Ok(())
    }

    /// Two voices: the first six words are said by the one, the others by
    /// the other.
    fn voices(&mut self, track: &Path, _: &Path, whose: &[Vec<Span>]) -> Result<Vec<Option<Vec<f32>>>, Trouble> {
        let track = Track::open(track).map_err(|e| Trouble::Engine(e.to_string()))?;
        let voice = |spans: &Vec<Span>| {
            let words: Vec<usize> = spans.iter().flat_map(|s| listen(&track.read(s.from, s.to).unwrap())).map(|w| w.0 / 6).collect();
            let first = words.iter().filter(|w| **w == 0).count() as f32 / words.len().max(1) as f32;
            let long = first.hypot(1.0 - first);
            (!words.is_empty()).then(|| vec![first / long, (1.0 - first) / long])
        };
        Ok(whose.iter().map(voice).collect())
    }
}

/// What goes wrong next at the server. Each is used up by the request it
/// spoils.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// This status, with these words.
    Status(u16, &'static str),
    /// The connection closes without an answer.
    Drop,
    /// The answer stops halfway.
    Cut,
    /// The answer takes so many milliseconds more.
    Slow(u64),
    /// The next sign-in is refused: the login has ended.
    LoginEnded,
    /// The next transcription leaves this word out.
    LeaveOut(&'static str),
    /// This, at the next request that has these words in its method and
    /// path.
    At(&'static str, Box<Fault>),
}

/// A request it got, without what must not be kept.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub method: String,
    pub path: String,
    /// The transcription's settings.
    pub config: Value,
    /// How much sound came with it.
    pub ms: i64,
    pub range: Option<String>,
}

#[derive(Default)]
struct State {
    faults: Vec<Fault>,
    asked: Vec<Asked>,
    files: Vec<(String, Vec<u8>)>,
    /// What was uploaded to be transcribed, and how often its transcript
    /// was asked for.
    uploads: Vec<(Vec<f32>, usize)>,
}

/// The token its account gets. It is no one's.
pub const TOKEN: &str = "stand-in-token";
/// The key that all the others accept.
pub const KEY: &str = "stand-in-key";

/// The server: gone when dropped.
pub struct Standin {
    port: u16,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
}

impl Standin {
    pub fn start() -> Standin {
        Standin::at(0)
    }

    pub fn at(port: u16) -> Standin {
        let listener = TcpListener::bind(("127.0.0.1", port)).expect("a port of this computer");
        let port = listener.local_addr().unwrap().port();
        let (state, stop) = (Arc::new(Mutex::new(State::default())), Arc::new(AtomicBool::new(false)));
        let (s, st) = (state.clone(), stop.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if st.load(Ordering::Relaxed) {
                    break;
                }
                let s = s.clone();
                std::thread::spawn(move || drop(serve(stream, &s)));
            }
        });
        Standin { port, state, stop }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn fault(&self, f: Fault) {
        self.state.lock().unwrap().faults.push(f);
    }

    /// A file to be downloaded.
    pub fn file(&self, name: &str, contents: Vec<u8>) {
        self.state.lock().unwrap().files.push((name.into(), contents));
    }

    pub fn asked(&self) -> Vec<Asked> {
        self.state.lock().unwrap().asked.clone()
    }

    /// A login for it, as gcloud writes one.
    pub fn login(folder: &Path) -> PathBuf {
        let file = folder.join("login.json");
        let login = json!({"type": "authorized_user", "client_id": "stand-in", "client_secret": "stand-in", "refresh_token": "stand-in", "quota_project_id": "stand-in-project"});
        std::fs::write(&file, login.to_string()).unwrap();
        file
    }
}

impl Drop for Standin {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // (Its loop waits for a connection: here is one.)
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

/// The samples in a WAV file, wherever it is in some bytes.
fn wav(bytes: &[u8]) -> Vec<f32> {
    let Some(at) = bytes.windows(4).position(|w| w == b"RIFF") else { return Vec::new() };
    let long = bytes.get(at + 40..at + 44).map_or(0, |l| u32::from_le_bytes([l[0], l[1], l[2], l[3]]) as usize);
    let data = &bytes[(at + 44).min(bytes.len())..];
    data[..long.min(data.len())].as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect()
}

/// The fields of a form, those with the same name as a list.
fn fields(body: &[u8]) -> Value {
    let text = String::from_utf8_lossy(body);
    let mut out = json!({});
    for part in text.split("Content-Disposition: form-data; name=\"").skip(1) {
        let (Some((name, _)), Some((head, value))) = (part.split_once('"'), part.split_once("\r\n\r\n")) else { continue };
        if !head.contains("filename=") {
            put(&mut out, name, value.split("\r\n--").next().unwrap_or(""));
        }
    }
    out
}

fn put(to: &mut Value, name: &str, value: &str) {
    match &mut to[name] {
        Value::Null => to[name] = value.into(),
        Value::Array(a) => a.push(value.into()),
        one => *one = json!([one.take(), value]),
    }
}

/// What comes after the question mark.
fn query(path: &str) -> Value {
    let mut out = json!({});
    for (k, v) in path.split_once('?').map_or("", |p| p.1).split('&').filter_map(|p| p.split_once('=')) {
        put(&mut out, k, v);
    }
    out
}

/// The words of an answer: how each provider writes them.
fn told(path: &str, words: &[(&str, Span)]) -> Value {
    let list = |one: &dyn Fn(&str, &Span) -> Value| words.iter().map(|(w, s)| one(w, s)).collect::<Vec<_>>();
    let seconds = |ms: i64| ms as f64 / 1000.0;
    if path.ends_with("gemini-transcribe-1:generateContent") {
        // (Google's times have a unit, and zeros are left out.)
        let time = |ms: i64| (ms > 0).then(|| format!("{:.3}s", seconds(ms)));
        let words = list(&|w, s| {
            let mut v = json!({"word": w, "endOffset": time(s.to)});
            if let Some(t) = time(s.from) {
                v["startOffset"] = t.into();
            }
            v
        });
        json!({"candidates": [{"content": {"parts": [{"audioTranscription": {"words": words}}]}, "finishReason": "STOP"}]})
    } else if path.starts_with("/v2/transcript") {
        json!({"id": "a-transcript", "status": "completed", "words": list(&|w, s| json!({"text": w, "start": s.from, "end": s.to}))})
    } else if path.starts_with("/speechtotext") {
        json!({"phrases": [{"words": list(&|w, s| json!({"text": w, "offsetMilliseconds": s.from, "durationMilliseconds": s.ms()}))}]})
    } else if path.starts_with("/v1/listen") {
        json!({"results": {"channels": [{"alternatives": [{"words": list(&|w, s| json!({"word": w, "punctuated_word": w, "start": seconds(s.from), "end": seconds(s.to)}))}]}]}})
    } else {
        json!({"transcription_id": "a-transcript", "words": list(&|w, s| json!({"text": w, "type": "word", "start": seconds(s.from), "end": seconds(s.to)}))})
    }
}

/// Why, as each provider says it.
fn why(path: &str, status: u16, words: &str) -> Value {
    match path {
        _ if path.starts_with("/v2/") => json!({"error": words}),
        _ if path.starts_with("/v1/listen") || path == "/v1/projects" => json!({"err_code": "NO", "err_msg": words}),
        _ if path.starts_with("/v1/speech-to-text") || path == "/v1/user" => json!({"detail": {"status": if status == 401 { "invalid_api_key" } else { "no" }, "message": words}}),
        _ => json!({"error": {"message": words}}),
    }
}

fn serve(mut stream: TcpStream, state: &Mutex<State>) -> std::io::Result<()> {
    let mut read = BufReader::new(stream.try_clone()?);
    loop {
        let mut line = String::new();
        if read.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let mut words = line.split_whitespace().map(str::to_owned);
        let (method, path) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
        let (mut length, mut signed, mut range) = (0, false, None);
        loop {
            let mut h = String::new();
            if read.read_line(&mut h)? == 0 || h.trim().is_empty() {
                break;
            }
            let (k, v) = h.split_once(':').unwrap_or_default();
            let v = v.trim();
            // (Each provider has its own header, and no other will do.)
            let key = |own: bool| own && v.trim_start_matches("Token ") == KEY;
            match k.to_ascii_lowercase().as_str() {
                "content-length" => length = v.parse().unwrap_or(0),
                "authorization" if path.starts_with("/v1/projects/") => signed = v == format!("Bearer {TOKEN}"),
                "authorization" => signed = key(path.starts_with("/v2/") && !v.starts_with("Token")) || key((path.starts_with("/v1/listen") || path == "/v1/projects") && v.starts_with("Token ")),
                "ocp-apim-subscription-key" => signed = key(path.starts_with("/speechtotext/")),
                "xi-api-key" => signed = key(path.starts_with("/v1/speech-to-text") || path == "/v1/user"),
                "range" => range = Some(v.to_owned()),
                _ => {}
            }
        }
        let mut body = vec![0; length];
        read.read_exact(&mut body)?;
        let sent: Value = serde_json::from_slice(&body).unwrap_or_default();
        let base64 = sent["contents"][0]["parts"][0]["inlineData"]["data"].as_str().and_then(|d| base64::engine::general_purpose::STANDARD.decode(d).ok());
        let sound = wav(base64.as_deref().unwrap_or(&body));
        let config = match path.as_str() {
            p if p.ends_with(":generateContent") => sent["generationConfig"]["audioTranscriptionConfig"].clone(),
            p if p.starts_with("/v1/listen") => query(p),
            p if p.starts_with("/speechtotext/") => fields(&body)["definition"].as_str().and_then(|d| serde_json::from_str(d).ok()).unwrap_or_default(),
            p if p.starts_with("/v1/speech-to-text") => fields(&body),
            _ => sent,
        };
        let (fault, file, asked, heard) = {
            let mut s = state.lock().unwrap();
            s.asked.push(Asked { method: method.clone(), path: path.clone(), config: config.clone(), ms: millis(sound.len()), range: range.clone() });
            let token = path == "/token";
            let here = |f: &Fault| if let Fault::At(at, _) = f { format!("{method} {path}").contains(at) } else { token == (*f == Fault::LoginEnded) };
            let fault = s.faults.iter().position(here).map(|i| s.faults.remove(i)).map(|f| if let Fault::At(_, f) = f { *f } else { f });
            let file = s.files.iter().find(|f| path == format!("/{}", f.0)).map(|f| f.1.clone());
            // (A transcript is made in steps: the sound, the order, and
            // then it is asked for until it is there.)
            let (mut asked, mut heard) = (0, sound.clone());
            if signed && fault.is_none() && path == "/v2/upload" {
                s.uploads.push((sound.clone(), 0));
                asked = s.uploads.len();
            } else if path.starts_with("/v2/transcript/")
                && method == "GET"
                && let Some(u) = s.uploads.last_mut()
            {
                u.1 += 1;
                (asked, heard) = (u.1, u.0.clone());
            }
            (fault, file, asked, heard)
        };
        let out = if let Some(Fault::LeaveOut(w)) = &fault { Some(*w) } else { None };
        let words: Vec<(&str, Span)> = listen(&heard).into_iter().map(|(w, s)| (WORDS[w], s)).filter(|(w, _)| Some(*w) != out).collect();
        let mut status = 200;
        let mut answer: Vec<u8>;
        if path == "/token" {
            answer = json!({"access_token": TOKEN, "expires_in": 3599}).to_string().into();
        } else if let Some(file) = file {
            let from = range.and_then(|r| r.strip_prefix("bytes=")?.strip_suffix('-')?.parse::<usize>().ok()).unwrap_or(0);
            status = 206;
            answer = file[from.min(file.len())..].to_vec();
        } else if !signed {
            (status, answer) = (401, why(&path, 401, "no token").to_string().into());
        } else {
            answer = match (method.as_str(), path.as_str()) {
                ("DELETE", _) => json!({}),
                ("GET", p) if p == "/v1/projects" || p == "/v1/user" || p.starts_with("/v2/transcript?") || p.starts_with("/speechtotext/transcriptions?") => json!({}),
                ("POST", "/v2/upload") => json!({"upload_url": format!("stand-in://{asked}")}),
                ("POST", "/v2/transcript") => json!({"id": "a-transcript", "status": "queued"}),
                ("GET", p) if p.starts_with("/v2/transcript/") && asked < 3 => json!({"id": "a-transcript", "status": "processing"}),
                ("GET", p) if p.starts_with("/v2/transcript/") => told(p, &words),
                ("POST", p) if p.ends_with(":generateContent") || p.contains("/transcriptions:transcribe?") || p.starts_with("/v1/listen?") || p == "/v1/speech-to-text" => told(p, &words),
                _ => {
                    status = 404;
                    Value::Null
                }
            }
            .to_string()
            .into();
        }
        match &fault {
            Some(Fault::Drop) => return Ok(()),
            Some(Fault::Slow(ms)) => std::thread::sleep(std::time::Duration::from_millis(*ms)),
            Some(Fault::LoginEnded) => (status, answer) = (400, json!({"error": "invalid_grant", "error_subtype": "invalid_rapt"}).to_string().into()),
            Some(Fault::Status(n, words)) => (status, answer) = (*n, why(&path, *n, words).to_string().into()),
            _ => {}
        }
        write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n", answer.len())?;
        if fault == Some(Fault::Cut) {
            stream.write_all(&answer[..answer.len() / 2])?;
            return Ok(());
        }
        stream.write_all(&answer)?;
    }
}
