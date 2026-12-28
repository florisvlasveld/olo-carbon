//! Where things are on the disk.
//!
//! - `~/.local/share/carbon/recordings/ID/`: `recording.json`, the tracks
//!   while they are kept, what was found in them, and the transcript.
//! - `~/.local/share/carbon/models/`
//! - `~/.local/share/carbon/voice.json`: the person's own voice, if they
//!   had it learnt.
//! - `~/.local/share/carbon/spent.jsonl`: what cloud models were given.
//! - `~/.config/carbon/settings.json`

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use jiff::{Timestamp, ToSpan as _, Zoned};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    calendar::Meeting,
    fault::Fault,
    mic::Mic,
    service::Speed,
    transcript::{Transcript, file_name},
    voice::Voice,
};

/// The microphone, and what the computer plays.
pub const MIC: &str = "me.opus";
pub const THEM: &str = "them.opus";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Being recorded, or it was when the computer stopped.
    Recording,
    /// Recorded, and no transcript yet.
    #[default]
    Recorded,
    /// A transcript is there.
    Done,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recording {
    pub id: String,
    pub title: String,
    /// 2026-12-26T10:00:00+01:00
    pub started: String,
    pub ms: i64,
    pub state: State,
    /// More people share this microphone, so it isn't "Me".
    pub room: bool,
    pub guests: Vec<String>,
    /// The guest is the only other person in the meeting ([`Meeting::two`]).
    pub two: bool,
    /// The meeting in the calendar that it is of ([`Meeting::key`]).
    pub meeting: String,
    /// The model of the transcript.
    pub model: Option<String>,
    /// When the transcript was finished, in seconds since 1970.
    pub done: Option<i64>,
    /// The tracks were deleted.
    pub silent: bool,
    /// The names of its files in the folder, without what comes after the dot.
    pub file: Option<String>,
    /// Dollars.
    pub cost: f64,
    /// The model it still has to be transcribed with.
    pub wants: Option<String>,
    /// Why that failed the last time, or why it isn't in the folder.
    pub trouble: Option<Fault>,
    /// The model of a second transcript, until one of the two is chosen.
    pub second: Option<String>,
    /// When it was stopped, in seconds since 1970.
    pub ended: Option<i64>,
    /// It went on after it was transcribed: the next transcript takes the
    /// place of the one that is there.
    pub grown: bool,
}

impl Recording {
    /// It is of this meeting. Its title is for others to change.
    pub fn is(&mut self, meeting: Meeting) {
        (self.guests, self.two, self.meeting) = (meeting.guests, meeting.two, meeting.key);
    }

    /// The one other person in the meeting.
    pub fn other(&self) -> Option<&str> {
        self.guests.first().filter(|_| self.two).map(String::as_str)
    }
}

/// When a transcript goes to the folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    #[default]
    Transcribed,
    /// After the person said it is done, with the names filled in.
    Approved,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub languages: Vec<String>,
    /// A model's ID. None until one is chosen.
    pub model: Option<String>,
    /// How many days sound stays after it was transcribed. None: always.
    pub keep_days: Option<u32>,
    /// Where transcripts go. None: Documents/Carbon.
    pub folder: Option<PathBuf>,
    pub when: When,
    pub names: Vec<String>,
    /// A program that prints more names, and its arguments ([`crate::terms`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names_command: Vec<String>,
    pub google_project: Option<String>,
    /// The Speech resource on Azure: its name, or its address.
    pub azure_resource: Option<String>,
    /// Dollars a month.
    pub limit: Option<f64>,
    /// Ask whether to record when a call begins.
    pub ask: bool,
    /// The microphone to record. None: the one that Olo uses.
    pub mic: Option<Mic>,
    /// Look for new versions of Carbon by itself.
    pub updates: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { languages: Vec::new(), model: None, keep_days: Some(2), folder: None, when: When::default(), names: Vec::new(), names_command: Vec::new(), google_project: None, azure_resource: None, limit: None, ask: true, mic: None, updates: true }
    }
}

impl Settings {
    /// Whether a model is told names for a recording with these guests: some
    /// cost more then.
    pub fn tells(&self, guests: &[String]) -> bool {
        !self.names.is_empty() || !self.names_command.is_empty() || !guests.is_empty()
    }
}

/// Sound given to a cloud model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spent {
    /// Seconds since 1970.
    pub at: i64,
    /// The recording's.
    #[serde(default)]
    pub id: String,
    pub model: String,
    pub ms: i64,
    pub dollars: f64,
}

/// A file with these contents, whole or not at all, also when the power
/// goes.
pub fn replace(path: &Path, contents: &[u8]) -> io::Result<()> {
    replace_as(path, contents, 0o666)
}

/// The same, for whom it says (less what the person's umask takes away).
pub(crate) fn replace_as(path: &Path, contents: &[u8], mode: u32) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let new = path.with_file_name(format!(".{}.new", path.file_name().unwrap_or_default().to_string_lossy()));
    // (One that was left keeps its mode otherwise.)
    let _ = fs::remove_file(&new);
    let mut file = File::options().write(true).create_new(true).mode(mode).open(&new)?;
    file.write_all(contents)?;
    file.sync_all()?;
    fs::rename(&new, path)
}

fn json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let read = fs::read(path).ok()?;
    serde_json::from_slice(&read).inspect_err(|e| tracing::warn!("{} can't be read: {e}", path.display())).ok()
}

/// The day and time as they are written in a recording.
pub fn stamp(at: &Zoned) -> String {
    at.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

#[derive(Debug, Clone)]
pub struct Store {
    data: PathBuf,
    config: PathBuf,
    documents: PathBuf,
}

impl Store {
    pub fn open() -> io::Result<Store> {
        let missing = || io::Error::new(io::ErrorKind::NotFound, "no home folder");
        let home = std::env::var_os("HOME").map(PathBuf::from).ok_or_else(missing)?;
        let data = olo_xdg::user_data_home().ok_or_else(missing)?.join("carbon");
        let config = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map_or_else(|| home.join(".config"), PathBuf::from).join("carbon");
        Store::at(data, config, home.join("Documents"))
    }

    pub fn at(data: PathBuf, config: PathBuf, documents: PathBuf) -> io::Result<Store> {
        fs::create_dir_all(data.join("recordings"))?;
        fs::create_dir_all(&config)?;
        // What people said is nobody else's.
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&data, fs::Permissions::from_mode(0o700))?;
        Ok(Store { data, config, documents })
    }

    pub fn models(&self) -> PathBuf {
        self.data.join("models")
    }

    /// The folder of recordings, to be watched.
    pub fn recordings_folder(&self) -> PathBuf {
        self.data.join("recordings")
    }

    pub fn folder(&self, id: &str) -> PathBuf {
        self.recordings_folder().join(id)
    }

    pub fn settings(&self) -> Settings {
        json(&self.config.join("settings.json")).unwrap_or_default()
    }

    pub fn save_settings(&self, s: &Settings) -> io::Result<()> {
        replace(&self.config.join("settings.json"), &serde_json::to_vec_pretty(s).expect("plain data"))
    }

    fn voice_file(&self) -> PathBuf {
        self.data.join("voice.json")
    }

    /// The person's own voice, when they had it learnt.
    pub fn voice(&self) -> Option<Voice> {
        self.voice_file().exists().then(|| json(&self.voice_file())).flatten()
    }

    /// Remembers it, or forgets it.
    pub fn save_voice(&self, voice: Option<&Voice>) -> io::Result<()> {
        match voice {
            Some(v) => replace_as(&self.voice_file(), &serde_json::to_vec(v).expect("plain data"), 0o600),
            None => fs::remove_file(self.voice_file()).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
        }
    }

    fn terms_file(&self) -> PathBuf {
        self.data.join("terms.json")
    }

    /// The last answer of the program that gives names.
    pub(crate) fn terms(&self) -> Vec<String> {
        self.terms_file().exists().then(|| json(&self.terms_file())).flatten().unwrap_or_default()
    }

    pub(crate) fn save_terms(&self, terms: &[String]) -> io::Result<()> {
        replace_as(&self.terms_file(), &serde_json::to_vec(terms).expect("plain data"), 0o600)
    }

    /// Where somebody speaks to have their voice learnt. It is there for
    /// that long only.
    pub fn spoken(&self) -> PathBuf {
        self.data.join("voice")
    }

    /// A new recording with a folder of its own.
    pub fn begin(&self, now: &Zoned, room: bool, meeting: Meeting) -> io::Result<Recording> {
        let first = now.strftime("%Y%m%d-%H%M%S").to_string();
        for n in 1.. {
            let id = if n == 1 { first.clone() } else { format!("{first}-{n}") };
            match fs::create_dir(self.folder(&id)) {
                Ok(()) => {
                    let mut r = Recording { id, started: stamp(now), state: State::Recording, room, ..Recording::default() };
                    r.title.clone_from(&meeting.title);
                    r.is(meeting);
                    self.save(&r)?;
                    return Ok(r);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        unreachable!("some number is free")
    }

    pub fn save(&self, r: &Recording) -> io::Result<()> {
        replace(&self.folder(&r.id).join("recording.json"), &serde_json::to_vec_pretty(r).expect("plain data"))
    }

    pub fn recording(&self, id: &str) -> Option<Recording> {
        json(&self.folder(id).join("recording.json"))
    }

    /// All of them, the newest first.
    pub fn recordings(&self) -> Vec<Recording> {
        let mut ids: Vec<String> = fs::read_dir(self.recordings_folder()).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        ids.iter().filter_map(|id| self.recording(id)).collect()
    }

    /// Takes a recording away: its sound and its transcript here. What is
    /// in the folder stays.
    pub fn delete(&self, id: &str) -> io::Result<()> {
        // (An ID that is empty or has a slash would be another folder.)
        if id.is_empty() || id.contains(['/', '.']) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        fs::remove_dir_all(self.folder(id))
    }

    pub fn transcript(&self, id: &str) -> Option<Transcript> {
        json(&self.folder(id).join("transcript.json"))
    }

    pub fn save_transcript(&self, id: &str, t: &Transcript) -> io::Result<()> {
        replace(&self.folder(id).join("transcript.json"), &serde_json::to_vec(t).expect("plain data"))
    }

    /// The transcript by another model, beside the first.
    pub fn second(&self, id: &str) -> Option<Transcript> {
        json(&self.folder(id).join("second.json"))
    }

    pub fn save_second(&self, id: &str, t: &Transcript) -> io::Result<()> {
        replace(&self.folder(id).join("second.json"), &serde_json::to_vec(t).expect("plain data"))
    }

    pub fn drop_second(&self, id: &str) {
        let _ = fs::remove_file(self.folder(id).join("second.json"));
    }

    /// How fast the local models are here, by their IDs.
    pub fn speeds(&self) -> BTreeMap<String, Speed> {
        json(&self.data.join("speeds.json")).unwrap_or_default()
    }

    pub fn save_speed(&self, model: &str, speed: Option<Speed>) -> io::Result<()> {
        let mut all = self.speeds();
        match speed {
            Some(s) => _ = all.insert(model.into(), s),
            None => _ = all.remove(model),
        }
        replace(&self.data.join("speeds.json"), &serde_json::to_vec_pretty(&all).expect("plain data"))
    }

    /// Where transcripts go for others to read.
    pub fn out(&self) -> PathBuf {
        self.settings().folder.unwrap_or_else(|| self.documents.join("Carbon"))
    }

    /// Writes the transcript to the folder, under the name it had there, or
    /// a new one that nothing else has. The JSON goes first: whoever waits
    /// for the text finds both.
    pub fn export(&self, r: &mut Recording, t: &Transcript) -> io::Result<PathBuf> {
        let out = self.out();
        fs::create_dir_all(&out)?;
        let name = match &r.file {
            Some(n) => n.clone(),
            None => {
                let first = file_name(&t.started, &t.title);
                (1..).map(|n| if n == 1 { first.clone() } else { format!("{first} {n}") }).find(|n| !out.join(format!("{n}.md")).exists() && !out.join(format!("{n}.json")).exists()).expect("some number is free")
            }
        };
        replace(&out.join(format!("{name}.json")), &serde_json::to_vec_pretty(t).expect("plain data"))?;
        let text = out.join(format!("{name}.md"));
        replace(&text, t.markdown().as_bytes())?;
        r.file = Some(name);
        self.save(r)?;
        Ok(text)
    }

    /// Deletes the sound of what was transcribed longer ago than it is
    /// kept, except of those that are being worked on. Sound without a
    /// transcript always stays, and so does sound with two to choose from.
    /// Gives which, and when the next one is due.
    pub fn sweep(&self, now: Timestamp, busy: &[String]) -> (Vec<String>, Option<i64>) {
        let Some(days) = self.settings().keep_days else { return (Vec::new(), None) };
        let (mut swept, mut next) = (Vec::new(), None);
        for mut r in self.recordings() {
            let Some(done) = r.done.filter(|_| r.state == State::Done && !r.silent && r.second.is_none()) else { continue };
            if self.transcript(&r.id).is_none() || r.wants.is_some() || busy.contains(&r.id) {
                continue;
            }
            let due = done + i64::from(days) * 86_400;
            if now.as_second() < due {
                next = Some(next.map_or(due, |n: i64| n.min(due)));
                continue;
            }
            for t in [MIC, THEM] {
                let _ = fs::remove_file(self.folder(&r.id).join(t));
            }
            r.silent = true;
            if self.save(&r).is_ok() {
                swept.push(r.id);
            }
        }
        (swept, next)
    }

    pub fn spend(&self, s: &Spent) -> io::Result<()> {
        let mut line = serde_json::to_string(s).expect("plain data");
        line.push('\n');
        OpenOptions::new().create(true).append(true).open(self.data.join("spent.jsonl"))?.write_all(line.as_bytes())
    }

    /// What was sent to cloud models in the month of `now`.
    pub fn spent(&self, now: &Zoned) -> Vec<Spent> {
        let first = now.first_of_month().and_then(|z| z.start_of_day());
        let next = first.as_ref().ok().and_then(|z| z.checked_add(1.month()).ok());
        let from = first.map_or(i64::MIN, |z| z.timestamp().as_second());
        let to = next.map_or(i64::MAX, |z| z.timestamp().as_second());
        self.payments().into_iter().filter(|s| s.at >= from && s.at < to).collect()
    }

    /// Everything that was ever sent to cloud models, the oldest first.
    pub fn payments(&self) -> Vec<Spent> {
        let read = fs::read_to_string(self.data.join("spent.jsonl")).unwrap_or_default();
        read.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        talk::Word,
        transcript::{Line, Speaker},
    };

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("data"), dir.path().join("config"), dir.path().join("Documents")).unwrap();
        (dir, store)
    }

    fn at(s: &str) -> Zoned {
        format!("{s}[Europe/Amsterdam]").parse().unwrap()
    }

    fn transcript(r: &Recording) -> Transcript {
        let words = vec![Word { from: 0, to: 300, text: "Goedemorgen.".into() }];
        Transcript::new(&r.title, &r.started, 60_000, "A model", &r.guests, vec![Speaker { id: "me".into(), name: "Me".into() }], vec![Line { who: "me".into(), from: 0, to: 300, words, lost: false }])
    }

    #[test]
    fn recordings_come_back_newest_first() {
        let (_dir, store) = store();
        let now = at("2026-12-26T10:00:00");
        let a = store.begin(&now, false, "First".into()).unwrap();
        let b = store.begin(&now, true, Meeting { guests: vec!["Ann".into()], ..Meeting::from("Same second") }).unwrap();
        let c = store.begin(&at("2026-12-27T09:00:00"), false, "Next day".into()).unwrap();
        assert_eq!(a.started, "2026-12-26T10:00:00+01:00");
        assert_eq!(store.recordings(), [c, b.clone(), a]);
        // One that can't be read doesn't hide the others.
        fs::write(store.folder(&b.id).join("recording.json"), "{").unwrap();
        assert_eq!(store.recordings().len(), 2);
    }

    #[test]
    fn a_transcript_keeps_its_name_in_the_folder() {
        let (dir, store) = store();
        let mut r = store.begin(&at("2026-12-26T10:00:00"), false, "Weekly Standup".into()).unwrap();
        let mut t = transcript(&r);
        let first = store.export(&mut r, &t).unwrap();
        assert_eq!(first, dir.path().join("Documents/Carbon/2026-12-26 1000 Weekly Standup.md"));
        t.speakers[0].name = "Mona".into();
        assert_eq!(store.export(&mut r, &t).unwrap(), first);
        assert!(fs::read_to_string(&first).unwrap().contains("\nMona: Goedemorgen.\n"));
        // Another recording of that name gets its own.
        let mut other = store.begin(&at("2026-12-26T10:00:00"), false, "Weekly Standup".into()).unwrap();
        assert!(store.export(&mut other, &t).unwrap().ends_with("2026-12-26 1000 Weekly Standup 2.md"));
        assert_eq!(fs::read_dir(dir.path().join("Documents/Carbon")).unwrap().count(), 4);
        assert_eq!(store.recording(&r.id).unwrap().file.as_deref(), Some("2026-12-26 1000 Weekly Standup"));
    }

    #[test]
    fn only_old_sound_with_a_transcript_goes() {
        let (_dir, store) = store();
        let now = at("2026-12-26T10:00:00");
        let day = 86_400;
        let make = |title: &str, state: State, done: Option<i64>, written: bool| {
            let mut r = store.begin(&now, false, title.into()).unwrap();
            (r.state, r.done) = (state, done);
            store.save(&r).unwrap();
            fs::write(store.folder(&r.id).join(MIC), "sound").unwrap();
            if written {
                store.save_transcript(&r.id, &transcript(&r)).unwrap();
            }
            r.id
        };
        let s = now.timestamp().as_second();
        let old = make("old", State::Done, Some(s - 2 * day), true);
        let stays = [
            make("new", State::Done, Some(s - 2 * day + 60), true),
            make("waiting", State::Recorded, None, false),
            make("its transcript is gone", State::Done, Some(s - 9 * day), false),
        ];
        assert_eq!(store.sweep(now.timestamp(), std::slice::from_ref(&old)).0, [""; 0]);
        assert_eq!(store.sweep(now.timestamp(), &[]), (vec![old.clone()], Some(s + 60)));
        assert!(!store.folder(&old).join(MIC).exists() && store.transcript(&old).is_some());
        assert!(stays.iter().all(|id| store.folder(id).join(MIC).exists()));
        assert!(store.sweep(now.timestamp(), &[]).0.is_empty());
        // Kept for ever.
        store.save_settings(&Settings { keep_days: None, ..Settings::default() }).unwrap();
        assert_eq!(store.sweep(now.timestamp() + 900.hours(), &[]), (vec![], None));
    }

    #[test]
    fn deleting_stays_in_its_folder() {
        let (_dir, store) = store();
        let r = store.begin(&at("2026-12-26T10:00:00"), false, "".into()).unwrap();
        for id in ["", ".", "..", "../models", "/etc"] {
            assert!(store.delete(id).is_err(), "{id}");
        }
        store.delete(&r.id).unwrap();
        assert!(store.recordings().is_empty());
    }

    #[test]
    fn a_month_is_the_persons_own() {
        let (_dir, store) = store();
        for (when, ms) in [("2026-11-30T23:59:59", 1), ("2026-12-01T00:00:01", 2), ("2026-12-31T23:59:59", 4), ("2027-01-01T00:00:00", 8)] {
            store.spend(&Spent { at: at(when).timestamp().as_second(), id: "a".into(), model: "m".into(), ms, dollars: 0.1 }).unwrap();
        }
        assert_eq!(store.spent(&at("2026-12-26T10:00:00")).iter().map(|s| s.ms).sum::<i64>(), 6);
    }

    #[test]
    fn settings_from_nothing_keep_sound_two_days() {
        let (_dir, store) = store();
        assert_eq!(store.settings().keep_days, Some(2));
        let s = Settings { languages: vec!["nl".into(), "en".into()], keep_days: None, ..Settings::default() };
        store.save_settings(&s).unwrap();
        assert_eq!(store.settings(), s);
    }
}
