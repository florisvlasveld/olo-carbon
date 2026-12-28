//! The one process that records, transcribes and writes files. Windows, the
//! Deskbar's sign and the command line ask it over a line of their own
//! ([`crate::line`]) and read the recordings from the disk themselves.
//!
//! It keeps no thread for what isn't going on: at rest nothing here wakes.

use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

use jiff::{Timestamp, Zoned};
use olo_sync::{Condvar, Mutex, MutexGuard};
use serde::{Deserialize, Serialize};

use crate::{
    calendar::{self, Meeting},
    calls::{self, Calls, Event, Recorded, Seen},
    cloud::{self, Cloud, Provider},
    cut::{SHORT, parts},
    engine::{Engine, Program, Stop},
    fault::Fault,
    fetch,
    job::{self, Job, WAITS, Writer},
    models::{self, Download, Model, catalogue},
    recorder::{Meter, Recorder, Sources, Trouble},
    sound::Track,
    store::{MIC, Recording, Settings, Spent, State, Store, THEM, When},
    talk::Turn,
    terms,
    transcript::{ME, Transcript},
    voice::{self, Voice},
};

/// What can be asked of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// What is going on.
    Now,
    /// The same, and again whenever it changes, until the line is closed.
    Watch,
    /// Start recording: a call, or people in one room. Without a title it
    /// gets the one in the calendar, and its guests.
    Start {
        room: bool,
        #[serde(flatten)]
        meeting: Meeting,
    },
    Pause(bool),
    Stop,
    /// End the recording and keep nothing of it.
    Discard,
    /// With the model from the settings, or another one. `over`: also when
    /// it passes the limit for this month.
    Transcribe { id: String, model: Option<String>, over: bool },
    Cancel(String),
    /// There are two transcripts: keep the new one, or the first.
    Choose { id: String, new: bool },
    /// Another title, and which meeting it was when that is another one.
    Title {
        id: String,
        title: String,
        #[serde(default)]
        meeting: Option<Meeting>,
    },
    Name { id: String, speaker: String, name: String },
    /// The names are right: the transcript may go to the folder.
    Approve(String),
    Delete(String),
    Set(Settings),
    /// Bring a model to this computer, and measure how fast it is here.
    Download(String),
    CancelDownload(String),
    Remove(String),
    /// Learn the person's own voice.
    Learn(Lesson),
    /// Stop learning it, or forget why that failed.
    StopLearning,
    /// Forget their voice.
    Forget,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// Done. For [`Ask::Start`] and [`Ask::Stop`], the recording's ID.
    Done(Option<String>),
    Now(Now),
    No(No),
}

/// Why something wasn't done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum No {
    /// Something is being recorded already, or this is being recorded.
    Recording,
    NothingRecording,
    /// There is no such recording.
    Missing,
    /// Its sound was deleted.
    Silent,
    /// No model was chosen.
    NoModel,
    /// The project or the resource at this provider isn't filled in.
    NoProject(Provider),
    /// It would cost so much, and the limit would be passed.
    Limit { cost: f64, spent: f64, limit: f64 },
    InUse,
    Fault(Fault),
}

impl From<Fault> for No {
    fn from(f: Fault) -> No {
        No::Fault(f)
    }
}

/// What is going on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Now {
    /// Another number: recordings, transcripts or settings changed on the
    /// disk.
    pub files: u64,
    pub live: Option<Live>,
    /// The first is being done, the others wait.
    pub tasks: Vec<Doing>,
    pub fetches: Vec<Fetching>,
    /// The person's voice is being learnt, or that failed.
    #[serde(default)]
    pub learning: Option<Learning>,
    /// A recording begins or ends, or a transcript was just written: for a
    /// moment nothing above says so.
    #[serde(default)]
    pub busy: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Live {
    pub id: String,
    pub title: String,
    pub room: bool,
    pub ms: i64,
    pub paused: bool,
    /// The microphone and the computer, from 0 to 1.
    pub levels: [f32; 2],
    pub trouble: Vec<Trouble>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Doing {
    pub id: String,
    pub model: String,
    pub step: Step,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Waiting,
    /// Something it needs is brought in first, in bytes.
    Fetching { done: u64, of: u64 },
    Hearing { track: usize, of: usize },
    Writing { done: i64, of: i64 },
}

/// What a voice is learnt from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lesson {
    /// The person speaks for half a minute.
    Talk,
    /// What this speaker says in a recording, by their ID in its transcript.
    Speaker { id: String, speaker: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Learning {
    /// The model is brought in first, in bytes.
    Fetching { done: u64, of: u64 },
    /// The person speaks, for so many milliseconds until now.
    Listening { ms: i64, of: i64, level: f32 },
    Comparing,
    Failed(Unlearned),
}

/// Why a voice wasn't learnt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unlearned {
    TooLittle,
    /// More people were heard, and whose voice it should be isn't certain.
    Several,
    Fault(Fault),
}

impl From<Fault> for Unlearned {
    fn from(f: Fault) -> Unlearned {
        Unlearned::Fault(f)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fetching {
    pub model: String,
    pub done: u64,
    pub of: u64,
    /// It is there, and is being measured.
    pub measuring: bool,
    /// It failed. It stays in the list until it is tried again.
    pub fault: Option<Fault>,
}

/// What the person should hear of without a window.
#[derive(Debug, Clone, PartialEq)]
pub enum Told {
    /// About the recording that is going on.
    Trouble(Trouble),
    /// The recording ended by itself.
    Ended { id: String, why: String },
    /// The computer stopped in the middle of this one. What was recorded
    /// until then is there.
    Found { id: String },
    /// Recorded, and nothing was chosen to transcribe it with.
    NoModel { id: String },
    Limit { id: String, cost: f64, spent: f64, limit: f64 },
    /// A call began, or the recorded one ended.
    Call(Event),
    /// The person said to record this call, and it can't be.
    NotStarted(No),
    Transcribed { id: String, lost: i64 },
    Failed { id: String, fault: Fault },
    /// The transcript is there, and couldn't be written to the folder.
    NotWritten { id: String, fault: Fault },
    /// Everything that was going on is over ([`Service::idle`]).
    Idle,
}

type EngineFn = dyn Fn(&Stop) -> Box<dyn Engine> + Send + Sync;
type CloudFn = dyn Fn(Provider, &Settings) -> Result<Box<dyn Cloud>, Fault> + Send + Sync;
type MeetingFn = dyn Fn(bool) -> Option<Meeting> + Send + Sync;
type FetchFn = dyn Fn(&Download, &Path, &Stop, &mut dyn FnMut(u64)) -> Result<(), Fault> + Send + Sync;

/// What it works with. (The tests put stand-ins here.)
pub struct With {
    pub engine: Box<EngineFn>,
    pub cloud: Box<CloudFn>,
    pub fetch: Box<FetchFn>,
    /// The meeting in the calendar now. True: people in a room.
    pub meeting: Box<MeetingFn>,
    pub waits: [u64; 3],
    /// How long somebody speaks to have their voice learnt.
    pub talk: i64,
}

/// What the thread that notices calls hears.
pub enum Word {
    /// Who listens and who is heard; none without a sound server.
    Seen(Option<Seen>),
    /// A recording began or ended, or the settings changed.
    Look,
    /// Record this call.
    Record(u64),
    /// Record it in this recording, which ended a while ago.
    GoOn(u64, String),
    /// Don't.
    No(u64),
    /// The recording goes on, whatever the call seems to do.
    Keep,
    /// The program listens again, to another meeting: a new recording.
    Another,
}

impl Default for With {
    fn default() -> With {
        With { engine: Box::new(|stop| Box::new(Program::new(stop))), cloud: Box::new(cloud::open), fetch: Box::new(|d, f, s, on| fetch::fetch(d, f, s, on)), meeting: Box::new(calendar::meeting), waits: WAITS, talk: 30_000 }
    }
}

struct On {
    recorder: Recorder,
    id: String,
    title: String,
    room: bool,
    call: Option<u64>,
    paused: bool,
    trouble: Vec<Trouble>,
}

struct Task {
    id: String,
    model: &'static Model,
    stop: Stop,
    step: Step,
}

struct Bringing {
    model: String,
    stop: Stop,
    done: u64,
    of: u64,
    measuring: bool,
    fault: Option<Fault>,
}

#[derive(Default)]
struct Going {
    /// Goes up with every change.
    turn: u64,
    files: u64,
    live: Option<On>,
    tasks: VecDeque<Task>,
    /// There is a thread that does the tasks.
    working: bool,
    fetches: Vec<Bringing>,
    learning: Option<(Learning, Stop)>,
    /// While the person speaks for that.
    ear: Option<Arc<Meter>>,
    /// So many recordings are beginning or ending.
    busy: usize,
    /// So many are being answered.
    asked: usize,
}

impl Going {
    /// Something goes on that is in none of the lists.
    fn between(&self) -> bool {
        self.busy > 0 || self.working && self.tasks.is_empty()
    }

    fn idle(&self) -> bool {
        self.live.is_none() && !self.between() && self.asked == 0 && self.tasks.is_empty() && self.fetches.iter().all(|f| f.fault.is_some()) && self.learning.as_ref().is_none_or(|l| matches!(l.0, Learning::Failed(_)))
    }
}

/// Counts something that goes on, until it is dropped.
pub(crate) struct AtWork(Service, fn(&mut Going) -> &mut usize);

impl Drop for AtWork {
    fn drop(&mut self) {
        let count = self.1;
        self.0.turn(|g| *count(g) -= 1);
    }
}

struct Inner {
    store: Store,
    with: With,
    tell: Box<dyn Fn(Told) + Send + Sync>,
    /// Held while a recording begins or ends. (Taken before `files`, and
    /// that before `going`.)
    starting: Mutex<()>,
    /// Held while something on the disk is read, changed and written.
    files: Mutex<()>,
    /// Held while a file is brought in: never the same one twice.
    fetching: Mutex<()>,
    /// Held while a local model runs: a measurement waits for a job.
    running: Mutex<()>,
    going: Mutex<Going>,
    changed: Condvar,
    /// To the thread that notices calls, once there is one.
    calls: Mutex<Option<Sender<Word>>>,
    /// Whether devices that come and go are followed.
    follows: AtomicBool,
}

#[derive(Clone)]
pub struct Service(Arc<Inner>);

/// How fast a local model is on this computer: seconds of sound a second.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Speed {
    /// Finding speech and voices, for all of a track.
    pub hear: f64,
    /// Writing the words, for the speech only.
    pub write: f64,
}

impl Speed {
    /// How long a call of so many milliseconds takes: two tracks to listen
    /// to, and someone who speaks most of the time.
    pub fn takes(&self, ms: i64) -> i64 {
        (ms as f64 * (2.0 / self.hear + 0.9 / self.write)) as i64
    }
}

/// Seconds in which a call that comes back can go on in the same recording.
const BACK: i64 = 600;

/// The title of a recording nobody gave one.
const UNNAMED: &str = "Meeting";

/// Some sentences of the FLEURS test set (CC BY 4.0), to measure with.
const SAMPLE: &[u8] = include_bytes!("sample.opus");

fn disk(e: std::io::Error) -> Fault {
    Fault::Disk(e.to_string())
}

/// The model that has this ID now: a newer Carbon may not know an old one.
fn known(id: Option<&str>) -> Result<&'static Model, No> {
    id.and_then(models::model).ok_or(No::NoModel)
}

impl Service {
    /// Starts it, and takes up what was going on when it last ended.
    pub fn new(store: Store, with: With, tell: impl Fn(Told) + Send + Sync + 'static) -> Service {
        let inner = Inner {
            store,
            with,
            tell: Box::new(tell),
            starting: Mutex::new(()),
            files: Mutex::new(()),
            fetching: Mutex::new(()),
            running: Mutex::new(()),
            going: Mutex::new(Going::default()),
            changed: Condvar::new(),
            calls: Mutex::new(None),
            follows: AtomicBool::new(false),
        };
        let service = Service(Arc::new(inner));
        service.recover();
        service.again();
        service
    }

    pub fn store(&self) -> &Store {
        &self.0.store
    }

    fn going(&self) -> MutexGuard<'_, Going> {
        self.0.going.lock().unwrap()
    }

    /// Something changed: whoever watches is told.
    fn turn(&self, change: impl FnOnce(&mut Going)) {
        let mut g = self.going();
        let was = g.idle();
        change(&mut g);
        g.turn += 1;
        let over = !was && g.idle();
        drop(g);
        self.0.changed.notify_all();
        if over {
            self.tell(Told::Idle);
        }
    }

    fn at_work(&self, count: fn(&mut Going) -> &mut usize) -> AtWork {
        self.turn(|g| *count(g) += 1);
        AtWork(self.clone(), count)
    }

    /// While somebody waits for an answer, until they have it.
    pub(crate) fn answers(&self) -> AtWork {
        self.at_work(|g| &mut g.asked)
    }

    /// While a recording begins or ends. (Its files are still written then,
    /// and its transcript isn't asked for yet.)
    fn turns(&self) -> AtWork {
        self.at_work(|g| &mut g.busy)
    }

    fn filed(&self) {
        self.turn(|g| g.files += 1);
    }

    fn tell(&self, what: Told) {
        (self.0.tell)(what);
    }

    /// Answers anything but [`Ask::Watch`], which [`crate::line`] does.
    pub fn ask(&self, ask: Ask) -> Answer {
        let done = match ask {
            Ask::Now | Ask::Watch => return Answer::Now(self.now()),
            Ask::Start { room, meeting } => self.start(meeting, room, None).map(Some),
            Ask::Pause(on) => self.pause(on).map(|()| None),
            Ask::Stop => self.stop(true).map(Some),
            Ask::Discard => self.stop(false).map(|_| None),
            Ask::Transcribe { id, model, over } => self.transcribe(&id, model.as_deref(), over).map(|()| None),
            Ask::Cancel(id) => self.cancel(&id).map(|()| None),
            Ask::Choose { id, new } => self.choose(&id, new).map(|()| None),
            Ask::Title { id, title, meeting } => self.title(&id, &title, meeting).map(|()| None),
            Ask::Name { id, speaker, name } => self.name(&id, &speaker, &name).map(|()| None),
            Ask::Approve(id) => self.approve(&id).map(|()| None),
            Ask::Delete(id) => self.delete(&id).map(|()| None),
            Ask::Set(s) => self.set(&s).map(|()| None),
            Ask::Download(m) => self.download(&m).map(|()| None),
            Ask::CancelDownload(m) => self.cancel_download(&m).map(|()| None),
            Ask::Remove(m) => self.remove(&m).map(|()| None),
            Ask::Learn(from) => self.learn(from).map(|()| None),
            Ask::StopLearning => self.stop_learning().map(|()| None),
            Ask::Forget => self.forget().map(|()| None),
        };
        done.map_or_else(Answer::No, Answer::Done)
    }

    pub fn now(&self) -> Now {
        self.seen(&self.going())
    }

    fn seen(&self, g: &Going) -> Now {
        let live = g.live.as_ref().map(|on| Live {
            id: on.id.clone(),
            title: on.title.clone(),
            room: on.room,
            ms: on.recorder.meter.ms(),
            paused: on.paused,
            levels: on.recorder.meter.levels(),
            trouble: on.trouble.clone(),
        });
        let tasks = g.tasks.iter().map(|t| Doing { id: t.id.clone(), model: t.model.id.clone(), step: t.step }).collect();
        let fetches = g.fetches.iter().map(|f| Fetching { model: f.model.clone(), done: f.done, of: f.of, measuring: f.measuring, fault: f.fault.clone() }).collect();
        let mut learning = g.learning.as_ref().map(|l| l.0.clone());
        if let (Some(Learning::Listening { ms, level, .. }), Some(ear)) = (&mut learning, &g.ear) {
            (*ms, *level) = (ear.ms(), ear.levels()[0]);
        }
        Now { files: g.files, live, tasks, fetches, learning, busy: g.between() }
    }

    /// Tells what is going on, now and at each change, until `on` says no.
    /// While something is recorded that is five times a second, for the
    /// levels.
    pub fn watch(&self, mut on: impl FnMut(Now) -> bool) {
        let mut g = self.going();
        loop {
            let (now, turn) = (self.seen(&g), g.turn);
            drop(g);
            if !on(now) {
                return;
            }
            g = self.going();
            if g.turn == turn {
                g = if g.live.as_ref().is_some_and(|l| !l.paused) || g.ear.is_some() { self.0.changed.wait_timeout(g, Duration::from_millis(200)).unwrap().0 } else { self.0.changed.wait(g).unwrap() };
            }
        }
    }

    /// Nothing is going on: it can be ended. [`Told::Idle`] says when.
    pub fn idle(&self) -> bool {
        self.going().idle()
    }

    // Recording.

    /// The microphone that was chosen. From the first time there is one,
    /// what connects and disconnects is followed, so that it is recorded
    /// while it is there.
    fn mic(&self) -> Option<String> {
        let chosen = self.0.store.settings().mic.map(|m| m.name)?;
        if !self.0.follows.swap(true, Ordering::SeqCst) {
            let me = Arc::downgrade(&self.0);
            let follow = move || {
                olo_system::audio::watch_devices(move |there| {
                    if let (Some(me), Some(_)) = (me.upgrade().map(Service), there) {
                        me.microphone();
                    }
                })
            };
            if let Err(e) = std::thread::Builder::new().name("carbon-devices".into()).spawn(follow) {
                tracing::warn!("no thread: {e}");
            }
        }
        Some(chosen)
    }

    /// Tells the recorder, when one runs, what to record.
    fn microphone(&self) {
        let chosen = self.mic();
        if let Some(on) = &self.going().live {
            on.recorder.microphone(chosen);
        }
    }

    fn start(&self, mut meeting: Meeting, room: bool, call: Option<u64>) -> Result<String, No> {
        let _turns = self.turns();
        let _one = self.0.starting.lock().unwrap();
        if self.going().live.is_some() {
            return Err(No::Recording);
        }
        let title = meeting.title.split_whitespace().collect::<Vec<_>>().join(" ");
        let named = !title.is_empty();
        let title = if named { title } else { UNNAMED.to_owned() };
        meeting.title.clone_from(&title);
        let r = self.0.store.begin(&Zoned::now(), room, meeting).map_err(disk)?;
        let me = Arc::downgrade(&self.0);
        let recorder = match Recorder::start(&self.0.store.folder(&r.id), &Sources { mic: self.mic(), computer: !room }, move |t| Service::troubled(&me, t)) {
            Ok(recorder) => recorder,
            Err(e) => {
                let _ = self.0.store.delete(&r.id);
                return Err(e.into());
            }
        };
        let id = r.id.clone();
        self.turn(|g| {
            g.files += 1;
            g.live = Some(On { recorder, id: r.id, title, room, call, paused: false, trouble: Vec::new() });
        });
        self.word(Word::Look);
        if !named && call.is_none() {
            // (Not before it records: the calendar takes a moment.)
            let (me, id) = (self.clone(), id.clone());
            let _ = std::thread::Builder::new().name("carbon-title".into()).spawn(move || me.titled(&id, room));
        }
        Ok(id)
    }

    /// A recording that was started without a title gets the meeting's.
    fn titled(&self, id: &str, room: bool) {
        let Some(m) = (self.0.with.meeting)(room) else { return };
        let mut title = None;
        let _ = self.edit(id, |r| {
            if r.title == UNNAMED {
                r.title.clone_from(&m.title);
                title = Some(m.title.clone());
            }
            if r.guests.is_empty() && r.meeting.is_empty() {
                r.is(m);
            }
        });
        self.turn(|g| {
            if let (Some(on), Some(t)) = (g.live.as_mut().filter(|on| on.id == id), title) {
                on.title = t;
            }
        });
    }

    // Calls.

    /// Notices calls from now on, and tells of them. Gives where to say what
    /// is seen: for [`calls::watch`], or a test.
    pub fn notice(&self) -> std::io::Result<Sender<Word>> {
        let (to, from) = channel();
        *self.0.calls.lock().unwrap() = Some(to.clone());
        let me = Arc::downgrade(&self.0);
        std::thread::Builder::new().name("carbon-calls".into()).spawn(move || Service::notices(&me, &from))?;
        Ok(to)
    }

    /// The same, of the programs on this computer.
    pub fn listen(&self) -> std::io::Result<()> {
        let to = self.notice()?;
        let looks = move || calls::watch(|seen| to.send(Word::Seen(seen)).is_ok());
        std::thread::Builder::new().name("carbon-listening".into()).spawn(looks).map(drop)
    }

    /// The person's answer, and what else that thread has to know.
    pub fn word(&self, word: Word) {
        if let Some(to) = &*self.0.calls.lock().unwrap() {
            let _ = to.send(word);
        }
    }

    fn notices(me: &Weak<Inner>, from: &Receiver<Word>) {
        let (mut calls, mut seen) = (Calls::default(), None);
        loop {
            let now = Instant::now();
            let word = match calls.next(now) {
                Some(at) => from.recv_timeout(at - now),
                None => from.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let Some(me) = me.upgrade().map(Service) else { return };
            match word {
                Ok(Word::Seen(s)) => seen = s,
                Ok(Word::Look) | Err(RecvTimeoutError::Timeout) => {}
                Ok(Word::Keep) => calls.keep(),
                Ok(Word::No(call)) => calls.no(call),
                Ok(Word::Record(call)) => {
                    // (None: it ended just before the person said so.)
                    if let Some(m) = calls.meeting(call) {
                        me.record(call, m);
                    }
                }
                Ok(Word::GoOn(call, id)) => {
                    if let Some(m) = calls.meeting(call)
                        && let Err(no) = me.go_on(&id, call)
                    {
                        // (Rather in two pieces than not at all.)
                        tracing::warn!("a recording can't go on: {no:?}");
                        me.record(call, m);
                    }
                }
                Ok(Word::Another) => {
                    if let Some(call) = calls.another() {
                        let m = (me.0.with.meeting)(false);
                        calls.know(call, m.clone());
                        // (Also between the two.)
                        let _turns = me.turns();
                        let _ = me.stop(true);
                        me.record(call, m);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let on = me.going().live.as_ref().map(|on| (on.id.clone(), on.room, on.call));
            let recorded = on.as_ref().map(|(id, room, call)| Recorded { id, room: *room, call: *call });
            let ask = me.0.store.settings().ask;
            for e in calls.step(Instant::now(), seen.as_ref(), recorded, ask, &mut || (me.0.with.meeting)(false)) {
                if e == Event::Over {
                    let _ = me.stop(true);
                }
                me.tell(Told::Call(e));
            }
        }
    }

    /// The recording that a call which begins now may be the rest of: the
    /// last one, of the same meeting as far as the calendar knows.
    pub fn earlier(&self, meeting: Option<&Meeting>) -> Option<Recording> {
        let now = Timestamp::now().as_second();
        let last = self.0.store.recordings().into_iter().find(|r| !r.room)?;
        let fits = last.state != State::Recording && !last.silent && last.second.is_none() && last.ended.is_some_and(|e| now - e <= BACK);
        (fits && meeting.is_none_or(|m| m.title == last.title)).then_some(last)
    }

    fn go_on(&self, id: &str, call: u64) -> Result<(), No> {
        let _turns = self.turns();
        let _one = self.0.starting.lock().unwrap();
        if self.going().live.is_some() {
            return Err(No::Recording);
        }
        let _ = self.cancel(id);
        let folder = self.0.store.folder(id);
        let was = {
            let _files = self.0.files.lock().unwrap();
            let was = self.0.store.recording(id).ok_or(No::Missing)?;
            if was.silent {
                return Err(No::Silent);
            }
            let grown = was.grown || self.0.store.transcript(id).is_some();
            self.0.store.save(&Recording { state: State::Recording, wants: None, trouble: None, done: None, grown, ..was.clone() }).map_err(disk)?;
            was
        };
        job::go_on(&folder);
        let me = Arc::downgrade(&self.0);
        let recorder = Recorder::go_on(&folder, &Sources { mic: self.mic(), computer: !was.room }, move |t| Service::troubled(&me, t)).inspect_err(|_| {
            let _ = self.0.store.save(&was);
        })?;
        self.turn(|g| {
            g.files += 1;
            g.live = Some(On { recorder, id: was.id, title: was.title, room: was.room, call: Some(call), paused: false, trouble: Vec::new() });
        });
        self.word(Word::Look);
        Ok(())
    }

    fn record(&self, call: u64, meeting: Option<Meeting>) {
        if let Err(no) = self.start(meeting.unwrap_or_default(), false, Some(call)) {
            self.tell(Told::NotStarted(no));
        }
    }

    /// The recorder tells of trouble, on its own thread.
    fn troubled(me: &Weak<Inner>, trouble: Trouble) {
        let Some(me) = me.upgrade().map(Service) else { return };
        if let Trouble::Ended(why) = trouble {
            // (Not here: ending it waits for this very thread.)
            let ends = move || {
                if let Ok(id) = me.stop(true) {
                    me.tell(Told::Ended { id, why });
                }
            };
            let _ = std::thread::Builder::new().name("carbon-ended".into()).spawn(ends);
            return;
        }
        me.turn(|g| {
            let Some(on) = &mut g.live else { return };
            match trouble {
                Trouble::Back(w) => on.trouble.retain(|t| *t != Trouble::Lost(w)),
                Trouble::Heard(w) => on.trouble.retain(|t| *t != Trouble::Silent(w)),
                Trouble::Chosen => on.trouble.retain(|t| *t != Trouble::Instead),
                _ => on.trouble.push(trouble.clone()),
            }
        });
        me.tell(Told::Trouble(trouble));
    }

    fn pause(&self, paused: bool) -> Result<(), No> {
        let mut there = false;
        self.turn(|g| {
            if let Some(on) = &mut g.live {
                on.recorder.pause(paused);
                (on.paused, there) = (paused, true);
            }
        });
        if there { Ok(()) } else { Err(No::NothingRecording) }
    }

    fn stop(&self, keep: bool) -> Result<String, No> {
        let _turns = self.turns();
        let one = self.0.starting.lock().unwrap();
        let mut on = None;
        self.turn(|g| on = g.live.take());
        let on = on.ok_or(No::NothingRecording)?;
        self.word(Word::Look);
        let ended = on.recorder.finish();
        if !keep {
            self.0.store.delete(&on.id).map_err(disk)?;
            self.filed();
            return Ok(on.id);
        }
        self.recorded(&on.id, ended.ok())?;
        drop(one);
        self.automatically(&on.id);
        Ok(on.id)
    }

    /// Writes down that it was recorded, and how long it is.
    fn recorded(&self, id: &str, ms: Option<i64>) -> Result<i64, No> {
        let folder = self.0.store.folder(id);
        let ms = ms.unwrap_or_else(|| [MIC, THEM].iter().filter_map(|t| Track::open(&folder.join(t)).ok()).map(|t| t.ms()).max().unwrap_or(0));
        self.edit(id, |r| (r.ms, r.state, r.ended) = (ms, State::Recorded, Some(Timestamp::now().as_second())))?;
        Ok(ms)
    }

    /// Recordings the computer stopped in the middle of.
    fn recover(&self) {
        // (Somebody's words for learning their voice, when it broke off.)
        let _ = std::fs::remove_dir_all(self.0.store.spoken());
        for r in self.0.store.recordings().into_iter().filter(|r| r.state == State::Recording) {
            match self.recorded(&r.id, None) {
                Ok(0) => {
                    // (It stopped before the first page: there is no sound.)
                    let _ = self.0.store.delete(&r.id);
                }
                Ok(_) => {
                    self.tell(Told::Found { id: r.id.clone() });
                    self.automatically(&r.id);
                }
                Err(e) => tracing::warn!("a recording that broke off can't be kept: {e:?}"),
            }
        }
    }

    // Transcribing.

    /// What was asked for and didn't happen: the computer stopped, or there
    /// was no network. Also to be called when the network is back.
    pub fn again(&self) {
        for r in self.0.store.recordings() {
            if let Some(model) = r.wants.as_deref().filter(|_| r.state != State::Recording && !r.silent) {
                let _ = self.transcribe(&r.id, Some(model), true);
            }
        }
    }

    /// After a recording, with the model from the settings.
    fn automatically(&self, id: &str) {
        let id = id.to_owned();
        match self.transcribe(&id, None, false) {
            Ok(()) => {}
            Err(No::Limit { cost, spent, limit }) => self.tell(Told::Limit { id, cost, spent, limit }),
            Err(No::NoModel | No::NoProject(_)) => self.tell(Told::NoModel { id }),
            Err(No::Fault(fault)) => self.tell(Told::Failed { id, fault }),
            Err(e) => tracing::warn!("not transcribed: {e:?}"),
        }
    }

    /// What was given to cloud models this month, in dollars.
    pub fn spent(&self) -> f64 {
        self.0.store.spent(&Zoned::now()).iter().map(|s| s.dollars).sum()
    }

    fn transcribe(&self, id: &str, model: Option<&str>, over: bool) -> Result<(), No> {
        let r = self.0.store.recording(id).ok_or(No::Missing)?;
        match r.state {
            State::Recording => return Err(No::Recording),
            _ if r.silent => return Err(No::Silent),
            _ => {}
        }
        let settings = self.0.store.settings();
        let model = known(model.or(settings.model.as_deref()))?;
        if let Some(c) = &model.cloud {
            if !c.provider.set(&settings) {
                return Err(No::NoProject(c.provider));
            }
            // (At most: silence is never sent.)
            let (cost, spent) = (model.cost(r.ms * if r.room { 1 } else { 2 }, settings.tells(&r.guests)), self.spent());
            if let Some(limit) = settings.limit.filter(|l| !over && spent + cost > *l) {
                return Err(No::Limit { cost, spent, limit });
            }
        }
        if self.going().tasks.iter().any(|t| t.id == id && !t.stop.asked()) {
            return Ok(());
        }
        self.edit(id, |r| (r.wants, r.trouble) = (Some(model.id.clone()), None))?;
        let mut idle = false;
        self.turn(|g| {
            g.tasks.push_back(Task { id: id.into(), model, stop: Stop::default(), step: Step::Waiting });
            idle = !std::mem::replace(&mut g.working, true);
        });
        if idle {
            let me = self.clone();
            std::thread::Builder::new().name("carbon-job".into()).spawn(move || me.work()).map_err(disk)?;
        }
        Ok(())
    }

    /// Does the tasks one after another, and ends.
    fn work(&self) {
        loop {
            let mut next = None;
            self.turn(|g| {
                next = g.tasks.front().map(|t| (t.id.clone(), t.model, t.stop.clone()));
                g.working = next.is_some();
            });
            let Some((id, model, stop)) = next else { return };
            let ended = self.write(&id, model, &stop);
            // (The first: the same one may wait behind it, after it was
            // stopped.)
            self.turn(|g| drop(g.tasks.pop_front()));
            self.ended(&id, ended);
        }
    }

    fn ended(&self, id: &str, ended: Result<i64, Fault>) {
        // (It was deleted meanwhile.)
        if self.0.store.recording(id).is_none() {
            return;
        }
        match ended {
            Ok(lost) => self.tell(Told::Transcribed { id: id.into(), lost }),
            Err(Fault::Stopped) if self.going().tasks.iter().any(|t| t.id == id) => {}
            Err(Fault::Stopped) => drop(self.edit(id, |r| r.wants = None)),
            Err(fault) => {
                // What may work later is asked for again then.
                let later = fault.passes();
                let _ = self.edit(id, |r| {
                    r.trouble = Some(fault.clone());
                    r.wants = r.wants.take().filter(|_| later);
                });
                self.tell(Told::Failed { id: id.into(), fault });
            }
        }
    }

    fn step(&self, id: &str, step: Step) {
        self.turn(|g| {
            if let Some(t) = g.tasks.iter_mut().find(|t| t.id == id) {
                t.step = step;
            }
        });
    }

    /// One task: from the tracks to a transcript, and to the folder. Gives
    /// how much of the speech has no words.
    fn write(&self, id: &str, model: &'static Model, stop: &Stop) -> Result<i64, Fault> {
        let store = &self.0.store;
        let (folder, files) = (store.folder(id), store.models());
        self.bring(&needed(model), stop, &mut |done, of| self.step(id, Step::Fetching { done, of }))?;
        let gone = || Fault::Sound("it was deleted".into());
        let r = store.recording(id).ok_or_else(gone)?;
        let settings = store.settings();
        let cloud = model.cloud.as_ref().map(|c| (self.0.with.cloud)(c.provider, &settings)).transpose()?;
        let local = model.local.as_ref().map(|l| l.download.at(&files));
        let writer = match (&cloud, &local) {
            (Some(c), _) => Writer::Cloud(&**c),
            (None, Some(path)) => Writer::Local(path),
            _ => return Err(Fault::NoModel("Carbon can't run it".into())),
        };
        let mut names = settings.names.clone();
        names.extend(r.guests.iter().filter(|g| !settings.names.contains(g)).cloned());
        if model.names > names.len() {
            let more = terms::terms(store, &settings.names_command);
            let more: Vec<String> = more.into_iter().filter(|t| !names.contains(t)).collect();
            names.extend(more);
        }
        names.truncate(model.names);
        let tracks: Vec<(&str, bool)> = [(MIC, !r.room), (THEM, false)].into_iter().filter(|(t, _)| folder.join(t).exists()).collect();
        let helpers = &catalogue().helpers;
        // (Only in a room: in a call the microphone is theirs alone.)
        let own = store.voice().filter(|v| r.room && v.model == helpers.voice.file && helpers.voice.there(&files));
        let job = Job {
            folder: &folder,
            tracks: &tracks,
            writer,
            model: &model.id,
            languages: &settings.languages,
            names: &names,
            detector: helpers.detector.at(&files),
            diarizer: helpers.diarizer.at(&files),
            voice: own.as_ref().map(|v| (v.print.as_slice(), helpers.voice.at(&files))),
            stop: stop.clone(),
            waits: self.0.with.waits,
        };
        let done = {
            let _one = self.0.running.lock().unwrap();
            let mut engine = (self.0.with.engine)(stop);
            let mut step = |s| {
                self.step(
                    id,
                    match s {
                        job::Step::Hearing { track, of } => Step::Hearing { track, of },
                        job::Step::Writing { done, of } => Step::Writing { done, of },
                    },
                );
            };
            job.run(&mut *engine, &mut step, &mut |ms| self.paid(id, model, ms, !names.is_empty()))?
        };
        let _files = self.0.files.lock().unwrap();
        // (Not before: it may go on being recorded from here.)
        stop.check()?;
        let mut r = store.recording(id).ok_or_else(gone)?;
        let mut t = Transcript::new(&r.title, &r.started, done.ms, &model.name, &r.guests, done.speakers, done.lines);
        r.wants = None;
        let first = store.transcript(id);
        if let Some(first) = &first {
            carry(first, &mut t);
        }
        // (In the first one, somebody may have changed that name.)
        if first.as_ref().is_none_or(|f| f.speakers.iter().all(|s| s.id == ME)) {
            the_other(&r, None, &mut t);
        }
        if first.is_some() && !r.grown {
            store.save_second(id, &t).map_err(disk)?;
            r.second = Some(model.id.clone());
            store.save(&r).map_err(disk)?;
        } else {
            store.save_transcript(id, &t).map_err(disk)?;
            (r.state, r.model, r.done, r.grown) = (State::Done, Some(model.id.clone()), Some(Timestamp::now().as_second()), false);
            store.save(&r).map_err(disk)?;
            if settings.when == When::Transcribed || r.file.is_some() {
                self.export(&mut r, &t);
            }
        }
        job::tidy(&folder);
        drop(_files);
        self.filed();
        Ok(t.lost())
    }

    /// Puts it in the folder. There is nothing to put there when nobody
    /// said a word.
    fn export(&self, r: &mut Recording, t: &Transcript) {
        if t.lines.is_empty() {
            return;
        }
        if let Err(e) = self.0.store.export(r, t) {
            let fault = disk(e);
            r.trouble = Some(fault.clone());
            let _ = self.0.store.save(r);
            self.tell(Told::NotWritten { id: r.id.clone(), fault });
        }
    }

    fn paid(&self, id: &str, model: &Model, ms: i64, names: bool) {
        let dollars = model.cost(ms, names);
        if let Err(e) = self.0.store.spend(&Spent { at: Timestamp::now().as_second(), id: id.into(), model: model.id.clone(), ms, dollars }) {
            tracing::warn!("what was spent can't be written down: {e}");
        }
        let _ = self.edit(id, |r| r.cost += dollars);
    }

    fn cancel(&self, id: &str) -> Result<(), No> {
        let mut first = false;
        self.turn(|g| {
            if let Some(t) = g.tasks.iter().find(|t| t.id == id) {
                t.stop.stop();
            }
            // (The one being done takes itself out, when it has stopped.)
            first = g.working;
            g.tasks.retain(|t| std::mem::take(&mut first) || t.id != id);
        });
        self.edit(id, |r| r.wants = None)
    }

    // The recordings on the disk.

    /// Changes a recording's own file.
    fn edit(&self, id: &str, change: impl FnOnce(&mut Recording)) -> Result<(), No> {
        {
            let _files = self.0.files.lock().unwrap();
            let mut r = self.0.store.recording(id).ok_or(No::Missing)?;
            change(&mut r);
            self.0.store.save(&r).map_err(disk)?;
        }
        self.filed();
        Ok(())
    }

    /// Changes a recording and its transcript, and what is in the folder.
    fn revise(&self, id: &str, change: impl FnOnce(&mut Recording, &mut Transcript)) -> Result<(), No> {
        {
            let _files = self.0.files.lock().unwrap();
            let mut r = self.0.store.recording(id).ok_or(No::Missing)?;
            let mut t = self.0.store.transcript(id).ok_or(No::Missing)?;
            change(&mut r, &mut t);
            self.0.store.save_transcript(id, &t).map_err(disk)?;
            self.0.store.save(&r).map_err(disk)?;
            if r.file.is_some() || self.0.store.settings().when == When::Transcribed {
                self.export(&mut r, &t);
            }
        }
        self.filed();
        Ok(())
    }

    fn title(&self, id: &str, title: &str, meeting: Option<Meeting>) -> Result<(), No> {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() {
            return Ok(());
        }
        self.turn(|g| {
            if let Some(on) = g.live.as_mut().filter(|on| on.id == id) {
                on.title.clone_from(&title);
            }
        });
        if self.0.store.transcript(id).is_none() {
            return self.edit(id, |r| {
                r.title = title;
                meeting.into_iter().for_each(|m| r.is(m));
            });
        }
        self.revise(id, |r, t| {
            (r.title, t.title) = (title.clone(), title);
            if let Some(m) = meeting {
                let was = r.other().map(str::to_owned);
                r.is(m);
                t.invited.clone_from(&r.guests);
                the_other(r, was.as_deref(), t);
            }
        })
    }

    fn name(&self, id: &str, speaker: &str, name: &str) -> Result<(), No> {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        self.revise(id, |_, t| {
            for s in t.speakers.iter_mut().filter(|s| s.id == speaker) {
                // (Without a name, it has its number again.)
                s.name = if name.is_empty() { numbered(&s.id) } else { name.clone() };
            }
        })
    }

    fn approve(&self, id: &str) -> Result<(), No> {
        {
            let _files = self.0.files.lock().unwrap();
            let mut r = self.0.store.recording(id).ok_or(No::Missing)?;
            let t = self.0.store.transcript(id).ok_or(No::Missing)?;
            r.trouble = None;
            self.export(&mut r, &t);
        }
        self.filed();
        Ok(())
    }

    fn choose(&self, id: &str, new: bool) -> Result<(), No> {
        let second = self.0.store.second(id).ok_or(No::Missing)?;
        self.revise(id, |r, t| {
            let model = r.second.take();
            if new {
                r.model = model;
                *t = second;
                t.title.clone_from(&r.title);
            }
        })?;
        self.0.store.drop_second(id);
        Ok(())
    }

    fn delete(&self, id: &str) -> Result<(), No> {
        if self.going().live.as_ref().is_some_and(|on| on.id == id) {
            return Err(No::Recording);
        }
        self.0.store.recording(id).ok_or(No::Missing)?;
        let _ = self.cancel(id);
        {
            let _files = self.0.files.lock().unwrap();
            self.0.store.delete(id).map_err(disk)?;
        }
        self.filed();
        Ok(())
    }

    fn set(&self, s: &Settings) -> Result<(), No> {
        {
            let _files = self.0.files.lock().unwrap();
            self.0.store.save_settings(s).map_err(disk)?;
        }
        self.filed();
        self.word(Word::Look);
        self.microphone();
        Ok(())
    }

    /// Deletes sound that was kept long enough, and says when to do this
    /// again, in seconds since 1970.
    pub fn sweep(&self) -> Option<i64> {
        let busy: Vec<String> = self.going().tasks.iter().map(|t| t.id.clone()).collect();
        let (swept, next) = {
            let _files = self.0.files.lock().unwrap();
            self.0.store.sweep(Timestamp::now(), &busy)
        };
        if !swept.is_empty() {
            self.filed();
        }
        next
    }

    // The person's own voice.

    fn learn(&self, from: Lesson) -> Result<(), No> {
        match &from {
            Lesson::Talk if self.going().live.is_some() => return Err(No::Recording),
            Lesson::Talk => {}
            Lesson::Speaker { id, .. } => match self.0.store.recording(id).ok_or(No::Missing)? {
                r if r.state == State::Recording => return Err(No::Recording),
                r if r.silent => return Err(No::Silent),
                _ => {}
            },
        }
        let stop = Stop::default();
        let mut new = false;
        self.turn(|g| {
            new = g.learning.as_ref().is_none_or(|l| matches!(l.0, Learning::Failed(_)));
            if new {
                g.learning = Some((Learning::Comparing, stop.clone()));
            }
        });
        if !new {
            return Err(No::InUse);
        }
        let me = self.clone();
        let work = move || {
            let done = me.lesson(&from, &stop);
            let _ = std::fs::remove_dir_all(me.0.store.spoken());
            me.turn(|g| {
                g.files += 1;
                g.ear = None;
                g.learning = match done {
                    Ok(()) | Err(Unlearned::Fault(Fault::Stopped)) => None,
                    Err(e) => Some((Learning::Failed(e), Stop::default())),
                };
            });
        };
        std::thread::Builder::new().name("carbon-voice".into()).spawn(work).map(drop).map_err(|e| {
            self.turn(|g| g.learning = None);
            disk(e).into()
        })
    }

    fn learns(&self, now: Learning) {
        self.turn(|g| {
            if let Some(l) = &mut g.learning {
                l.0 = now;
            }
        });
    }

    fn lesson(&self, from: &Lesson, stop: &Stop) -> Result<(), Unlearned> {
        let store = &self.0.store;
        let (files, helpers) = (store.models(), &catalogue().helpers);
        self.bring(&[&helpers.detector, &helpers.diarizer, &helpers.voice], stop, &mut |done, of| self.learns(Learning::Fetching { done, of }))?;
        let (folder, title) = match from {
            Lesson::Talk => (self.spoken(stop)?, None),
            Lesson::Speaker { id, .. } => (store.folder(id), store.recording(id).map(|r| r.title)),
        };
        self.learns(Learning::Comparing);
        let _one = loop {
            if let Ok(one) = self.0.running.try_lock() {
                break one;
            }
            stop.rest(1)?;
        };
        let mut engine = (self.0.with.engine)(stop);
        let heard = job::hear(&mut *engine, &folder, MIC, &helpers.detector.at(&files), &helpers.diarizer.at(&files))?;
        let who = match from {
            Lesson::Speaker { id, speaker } if store.recording(id).is_some_and(|r| r.room) => store.transcript(id).and_then(|t| who_is(&t, speaker, &heard.turns)).ok_or(Unlearned::TooLittle)?,
            // At a microphone of their own. (Someone may come in and ask
            // something, but not more than that.)
            _ => match voice::most(&heard.turns).ok_or(Unlearned::TooLittle)? {
                (who, share) if share >= 0.8 => who,
                _ => return Err(Unlearned::Several),
            },
        };
        let spans = voice::alone(&heard.turns, who);
        // (The tests speak for less than half a minute.)
        if spans.iter().map(|s| s.to - s.from).sum::<i64>() < voice::LEAST.min(self.0.with.talk / 2) {
            return Err(Unlearned::TooLittle);
        }
        let print = engine.voices(&folder.join(MIC), &helpers.voice.at(&files), &[spans])?.pop().flatten().ok_or(Unlearned::TooLittle)?;
        stop.check()?;
        let learnt = Voice { model: helpers.voice.file.clone(), made: Timestamp::now().as_second(), from: title, print };
        store.save_voice(Some(&learnt)).map_err(|e| disk(e).into())
    }

    /// Records the person for as long as it takes.
    fn spoken(&self, stop: &Stop) -> Result<PathBuf, Fault> {
        let folder = self.0.store.spoken();
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).map_err(disk)?;
        let recorder = Recorder::start(&folder, &Sources { mic: self.mic(), computer: false }, |_| {})?;
        let of = self.0.with.talk;
        self.turn(|g| {
            g.ear = Some(recorder.meter.clone());
            if let Some(l) = &mut g.learning {
                l.0 = Learning::Listening { ms: 0, of, level: 0.0 };
            }
        });
        let end = Instant::now() + Duration::from_millis(of as u64) + Duration::from_secs(10);
        while recorder.meter.ms() < of {
            stop.check()?;
            if Instant::now() > end || recorder.ended() {
                return Err(Fault::Sound("nothing comes from the microphone".into()));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        recorder.finish()?;
        self.turn(|g| g.ear = None);
        Ok(folder)
    }

    fn stop_learning(&self) -> Result<(), No> {
        self.turn(|g| {
            if let Some((now, stop)) = &g.learning {
                stop.stop();
                if matches!(now, Learning::Failed(_)) {
                    g.learning = None;
                }
            }
        });
        Ok(())
    }

    fn forget(&self) -> Result<(), No> {
        self.0.store.save_voice(None).map_err(disk)?;
        self.filed();
        Ok(())
    }

    // Models.

    /// Brings in the files that aren't there, telling of the bytes.
    fn bring(&self, files: &[&Download], stop: &Stop, on: &mut dyn FnMut(u64, u64)) -> Result<(), Fault> {
        let folder = self.0.store.models();
        let missing = || files.iter().filter(|d| !d.there(&folder)).copied().collect::<Vec<_>>();
        if missing().is_empty() {
            return Ok(());
        }
        // (Someone else may be bringing in the same: wait, and still stop.)
        let _one = loop {
            if let Ok(one) = self.0.fetching.try_lock() {
                break one;
            }
            stop.rest(1)?;
        };
        let missing = missing();
        let of = missing.iter().map(|d| d.bytes).sum();
        std::fs::create_dir_all(&folder).map_err(disk)?;
        let free = crate::recorder::free(&folder);
        if free < of / 1_000_000 + 1000 {
            return Err(Fault::Disk(format!("{} MB is needed and {free} MB is free", of / 1_000_000)));
        }
        let mut before = 0;
        let mut told = Instant::now();
        on(0, of);
        for d in missing {
            (self.0.with.fetch)(d, &folder, stop, &mut |done| {
                if told.elapsed() > Duration::from_millis(100) {
                    told = Instant::now();
                    on(before + done, of);
                }
            })?;
            before += d.bytes;
            on(before, of);
        }
        Ok(())
    }

    fn fetch_turn(&self, id: &str, change: impl FnOnce(&mut Bringing)) {
        self.turn(|g| {
            if let Some(f) = g.fetches.iter_mut().find(|f| f.model == id) {
                change(f);
            }
        });
    }

    fn download(&self, id: &str) -> Result<(), No> {
        let model = known(Some(id))?;
        let stop = Stop::default();
        let mut new = false;
        self.turn(|g| {
            g.fetches.retain(|f| f.model != id || f.fault.is_none());
            new = g.fetches.iter().all(|f| f.model != id);
            if new {
                g.fetches.push(Bringing { model: id.into(), stop: stop.clone(), done: 0, of: 0, measuring: false, fault: None });
            }
        });
        if !new {
            return Ok(());
        }
        let me = self.clone();
        let work = move || {
            let mut done = me.bring(&needed(model), &stop, &mut |done, of| me.fetch_turn(&model.id, |f| (f.done, f.of) = (done, of)));
            if done.is_ok() && model.local.is_some() {
                me.fetch_turn(&model.id, |f| f.measuring = true);
                done = me.measure(model, &stop);
            }
            me.turn(|g| {
                g.files += 1;
                match done {
                    Ok(()) | Err(Fault::Stopped) => g.fetches.retain(|f| f.model != model.id),
                    Err(e) => g.fetches.iter_mut().filter(|f| f.model == model.id).for_each(|f| f.fault = Some(e.clone())),
                }
            });
        };
        std::thread::Builder::new().name("carbon-fetch".into()).spawn(work).map_err(disk)?;
        Ok(())
    }

    fn cancel_download(&self, id: &str) -> Result<(), No> {
        self.turn(|g| {
            g.fetches.iter().filter(|f| f.model == id).for_each(|f| f.stop.stop());
            g.fetches.retain(|f| f.model != id || f.fault.is_none());
        });
        Ok(())
    }

    /// How fast a model is here, on a few sentences.
    fn measure(&self, model: &Model, stop: &Stop) -> Result<(), Fault> {
        let Some(local) = &model.local else { return Ok(()) };
        let folder = self.0.store.models();
        let sample = folder.join("sample.opus");
        std::fs::write(&sample, SAMPLE).map_err(disk)?;
        let helpers = &catalogue().helpers;
        let _one = self.0.running.lock().unwrap();
        stop.check()?;
        let mut engine = (self.0.with.engine)(stop);
        // (First once to load: a long recording loads only once, too.)
        engine.hear(&sample, &helpers.detector.at(&folder), &helpers.diarizer.at(&folder))?;
        let begun = Instant::now();
        let heard = engine.hear(&sample, &helpers.detector.at(&folder), &helpers.diarizer.at(&folder))?;
        let hear = heard.ms as f64 / 1000.0 / begun.elapsed().as_secs_f64().max(1e-6);
        // (Again and again, because a meeting has enough parts for every
        // core to have one.)
        let parts = vec![parts(&heard.speech, heard.ms, SHORT); 3].concat();
        let path = local.download.at(&folder);
        engine.write(&sample, &path, &parts[..parts.len() / 3], &[], &mut |_, _| Ok(()))?;
        let begun = Instant::now();
        let mut words = 0;
        engine.write(&sample, &path, &parts, &[], &mut |_, w| {
            words += w.len();
            Ok(())
        })?;
        let write = parts.iter().map(|p| p.ms()).sum::<i64>() as f64 / 1000.0 / begun.elapsed().as_secs_f64().max(1e-6);
        if words == 0 {
            return Err(Fault::NoModel("it wrote nothing on this computer".into()));
        }
        let _files = self.0.files.lock().unwrap();
        self.0.store.save_speed(&model.id, Some(Speed { hear, write })).map_err(disk)
    }

    fn remove(&self, id: &str) -> Result<(), No> {
        let model = known(Some(id))?;
        let Some(local) = &model.local else { return Ok(()) };
        {
            let g = self.going();
            if g.tasks.iter().any(|t| t.model.id == id) || g.fetches.iter().any(|f| f.model == id && f.fault.is_none()) {
                return Err(No::InUse);
            }
        }
        {
            let _files = self.0.files.lock().unwrap();
            for name in [local.download.file.clone(), format!("{}.part", local.download.file)] {
                match std::fs::remove_file(self.0.store.models().join(name)) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(disk(e).into()),
                    _ => {}
                }
            }
            self.0.store.save_speed(id, None).map_err(disk)?;
        }
        self.filed();
        Ok(())
    }
}

/// Everything a model needs on this computer. The detector and the diarizer
/// are for every model, also one in the cloud.
pub fn needed(model: &Model) -> Vec<&'static Download> {
    let all = catalogue();
    let own = all.models.iter().find(|m| m.id == model.id).and_then(|m| m.local.as_ref()).map(|l| &l.download);
    [&all.helpers.detector, &all.helpers.diarizer].into_iter().chain(own).collect()
}

/// The voice that a speaker in a transcript was made of.
fn who_is(t: &Transcript, speaker: &str, turns: &[Turn]) -> Option<u32> {
    let mut by: BTreeMap<u32, i64> = BTreeMap::new();
    for l in t.lines.iter().filter(|l| l.who == speaker) {
        for t in turns {
            *by.entry(t.who).or_default() += (l.to.min(t.to) - l.from.max(t.from)).max(0);
        }
    }
    by.into_iter().max_by_key(|b| b.1).filter(|b| b.1 > 0).map(|b| b.0)
}

fn numbered(id: &str) -> String {
    if id == ME { "Me".into() } else { format!("Speaker {id}") }
}

/// In a meeting of two, the one other voice is the one other person. With two
/// more voices nobody can tell, nor in a room where nobody is "Me". `was`: the
/// name that it got in this way before. One that somebody gave stays.
fn the_other(r: &Recording, was: Option<&str>, t: &mut Transcript) {
    let me = t.speakers.iter().any(|s| s.id == ME);
    let mut others = t.speakers.iter_mut().filter(|s| s.id != ME);
    if let (Some(s), None) = (others.next(), others.next())
        && (me || !r.room)
        && (s.name == numbered(&s.id) || Some(s.name.as_str()) == was)
    {
        s.name = r.other().map_or_else(|| numbered(&s.id), str::to_owned);
    }
}

/// Names someone gave in the first transcript, for the second one: whoever
/// speaks at the same moments.
fn carry(first: &Transcript, second: &mut Transcript) {
    for s in &mut second.speakers {
        let same = |id: &str| -> i64 {
            let mine = second.lines.iter().filter(|l| l.who == s.id);
            mine.flat_map(|a| first.lines.iter().filter(|b| b.who == id).map(move |b| (a.to.min(b.to) - a.from.max(b.from)).max(0))).sum()
        };
        let Some(was) = first.speakers.iter().max_by_key(|f| same(&f.id)).filter(|f| same(&f.id) > 0) else { continue };
        if was.name != numbered(&was.id) {
            s.name.clone_from(&was.name);
        }
    }
}
