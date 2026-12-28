//! What the windows of this program share: what the service says is going
//! on, and what is on the disk. A window asks for something here and hears
//! of what came of it. Nothing here runs on a window's own thread.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use carbon_core::{
    calendar::{self, Planned},
    cloud::Provider,
    costs::{self, Month},
    keys,
    models::catalogue,
    service::{Answer, Ask, No, Now, Speed},
    store::{Recording, Settings, Store},
    voice::Voice,
};
use jiff::{Timestamp, Zoned};
use olo_kit::clock::Alarm;
use olo_sync::Mutex;
use olo_system::audio::Device;

/// What is on the disk.
#[derive(Debug, Clone, Default)]
pub struct Files {
    /// The newest first.
    pub recordings: Vec<Recording>,
    pub settings: Settings,
    pub speeds: BTreeMap<String, Speed>,
    /// The local models that are here.
    pub there: Vec<String>,
    /// What cloud models cost: this month first, then every month before it
    /// with costs.
    pub months: Vec<Month>,
    /// The person's own voice, when Carbon knows it.
    pub voice: Option<Voice>,
}

/// Between two questions to Datebook is so many times what the last one took,
/// and at least so many seconds: a big calendar is work for it each time.
const REST: u32 = 20;
const LEAST: Duration = Duration::from_secs(2);

/// Today's meetings, when Datebook is on this computer.
#[derive(Debug, Clone, Default)]
pub struct Today {
    all: Vec<Planned>,
    /// What goes on and what is over is as of this moment, in seconds since
    /// 1970. It moves when either changes.
    pub at: i64,
}

impl Today {
    /// Those that can still be recorded, the first one first.
    pub fn next(&self) -> impl Iterator<Item = &Planned> {
        self.all.iter().filter(|p| p.over() > self.at)
    }
}

/// All there is, at one moment.
#[derive(Debug, Clone, Default)]
pub struct Book {
    pub now: Now,
    pub files: Arc<Files>,
    /// The microphones that are connected.
    pub mics: Arc<Vec<Device>>,
    pub today: Arc<Today>,
    /// The providers whose key is in the login keyring. ([`Hub::look_for_keys`])
    pub keys: Vec<Provider>,
    /// The disk was read, and the service answers.
    pub loaded: bool,
}

impl Book {
    /// Today's meetings that can still be recorded. One that has a recording
    /// is there already, among those. (The rest of it can be recorded too:
    /// "Record a Call" takes the meeting that is going on.)
    pub fn meetings(&self) -> impl Iterator<Item = &Planned> {
        self.today.next().filter(|p| !self.files.recordings.iter().any(|r| r.meeting == p.meeting.key))
    }

    /// Whether a provider can be asked to transcribe, as far as is known.
    pub fn ready(&self, who: Provider) -> bool {
        who.set(&self.files.settings) && (who.page().is_none() || self.keys.contains(&who))
    }
}

type Hears = Box<dyn Fn(&Book) + Send + Sync>;
type Then = Box<dyn FnOnce(Answer) + Send>;

pub struct Hub {
    book: Mutex<Book>,
    ears: Mutex<Vec<(u64, Arc<Hears>)>>,
    next: AtomicU64,
    asks: Mutex<Option<mpsc::Sender<(Ask, Then)>>>,
}

/// Hears of every change until it is dropped.
pub struct Ear(u64);

impl Drop for Ear {
    fn drop(&mut self) {
        hub().ears.lock().unwrap().retain(|e| e.0 != self.0);
    }
}

pub fn hub() -> &'static Hub {
    static HUB: OnceLock<Hub> = OnceLock::new();
    HUB.get_or_init(|| Hub { book: Mutex::default(), ears: Mutex::default(), next: AtomicU64::new(1), asks: Mutex::default() })
}

fn read(store: &Store) -> Files {
    let models = store.models();
    let recordings = store.recordings();
    Files {
        months: costs::months(&store.payments(), &recordings, &Zoned::now()),
        recordings,
        voice: store.voice(),
        settings: store.settings(),
        speeds: store.speeds(),
        there: catalogue().models.iter().filter(|m| m.local.as_ref().is_some_and(|l| l.download.there(&models))).map(|m| m.id.clone()).collect(),
    }
}

impl Files {
    /// The languages that quality is shown for: the chosen ones, else what
    /// the computer's settings say.
    pub fn spoken(&self) -> Vec<String> {
        if !self.settings.languages.is_empty() {
            return self.settings.languages.clone();
        }
        let set: Vec<String> = ["LC_ALL", "LC_MESSAGES", "LANG", "LC_TIME"].iter().filter_map(|k| std::env::var(k).ok()).collect();
        carbon_core::models::likely(set.iter().map(String::as_str))
    }

    /// Whether a model is told names for this recording: some cost more then.
    pub fn names(&self, r: &Recording) -> bool {
        self.settings.tells(&r.guests)
    }

    /// Dollars, and milliseconds of sound, of this month.
    pub fn spent(&self) -> (f64, i64) {
        self.months.first().map_or((0.0, 0), |m| (m.dollars(), m.ms()))
    }
}

impl Hub {
    pub fn book(&self) -> Book {
        self.book.lock().unwrap().clone()
    }

    pub fn listen(&self, f: impl Fn(&Book) + Send + Sync + 'static) -> Ear {
        let n = self.next.fetch_add(1, Ordering::Relaxed);
        self.ears.lock().unwrap().push((n, Arc::new(Box::new(f))));
        Ear(n)
    }

    fn tell(&self, change: impl FnOnce(&mut Book)) {
        let book = {
            let mut b = self.book.lock().unwrap();
            change(&mut b);
            b.clone()
        };
        let ears: Vec<Arc<Hears>> = self.ears.lock().unwrap().iter().map(|e| e.1.clone()).collect();
        ears.iter().for_each(|e| e(&book));
    }

    /// Everybody looks again, though nothing in the book is another.
    pub fn stir(&self) {
        self.tell(|_| ());
    }

    /// Follows the service, and asks it things in the order they are asked.
    pub fn start(&'static self) {
        let (to, asks) = mpsc::channel::<(Ask, Then)>();
        *self.asks.lock().unwrap() = Some(to);
        let asking = move || {
            for (ask, then) in asks {
                let answer = crate::service::line().and_then(|mut l| l.ask(&ask));
                then(answer.unwrap_or_else(|e| {
                    tracing::warn!("the service doesn't answer: {e}");
                    Answer::No(No::Fault(carbon_core::fault::Fault::Engine("Carbon’s service doesn’t answer".into())))
                }));
            }
        };
        let follows = move || {
            let store = match Store::open() {
                Ok(s) => s,
                Err(e) => return tracing::error!("Carbon's folder can't be used: {e}"),
            };
            // What is on the disk is there at once, whatever the service does.
            let mut files = Arc::new(read(&store));
            let mut seen = None;
            let first = files.clone();
            self.tell(|b| (b.now, b.files, b.loaded) = (Now::default(), first, true));
            loop {
                let ended = crate::service::line().and_then(|line| {
                    line.watch(|now| {
                        if seen != Some(now.files) {
                            seen = Some(now.files);
                            files = Arc::new(read(&store));
                        }
                        let files = files.clone();
                        self.tell(|b| (b.now, b.files) = (now, files));
                        true
                    })
                });
                // (An update of Carbon starts it anew.)
                tracing::info!("the service went away: {ended:?}");
                seen = None;
                std::thread::sleep(Duration::from_secs(1));
            }
        };
        let microphones = move || {
            olo_system::audio::watch_devices(move |there| {
                let mics = there.map(|d| d.inputs).unwrap_or_default();
                self.tell(|b| b.mics = Arc::new(mics));
            })
        };
        let meetings = move || {
            if calendar::there()
                && let Err(e) = self.follow_meetings()
            {
                tracing::warn!("today's meetings can't be followed: {e}");
            }
        };
        for (name, work) in [("carbon-asks", Box::new(asking) as Box<dyn FnOnce() + Send>), ("carbon-hub", Box::new(follows)), ("carbon-mics", Box::new(microphones)), ("carbon-today", Box::new(meetings))] {
            if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(work) {
                tracing::error!("no thread: {e}");
            }
        }
    }

    /// Reads today's meetings, and again when Datebook has changed something
    /// and when the day turns. In between it sleeps until one begins or is
    /// over.
    fn follow_meetings(&self) -> std::io::Result<()> {
        let alarm = Alarm::new()?;
        let changed = Arc::new(AtomicBool::new(false));
        let (waker, touched) = (alarm.waker(), changed.clone());
        let _watch = olo_watch::watch(calendar::marker(), move |_| {
            touched.store(true, Ordering::SeqCst);
            waker.wake();
        });
        let (mut day, mut again, mut all) = (None, Instant::now(), Vec::new());
        loop {
            let today = Zoned::now().date();
            let another = day != Some(today);
            if another || changed.load(Ordering::SeqCst) && Instant::now() >= again {
                changed.store(false, Ordering::SeqCst);
                let asked = Instant::now();
                match calendar::day(today) {
                    Some(found) => all = found,
                    // (What it said before still holds, unless it was
                    // about another day.)
                    None if another => all.clear(),
                    None => {}
                }
                (day, again) = (Some(today), Instant::now() + LEAST.max(asked.elapsed() * REST));
            }
            let at = Timestamp::now().as_second();
            self.tell(|b| b.today = Arc::new(Today { all: all.clone(), at }));
            let turns = today.tomorrow().ok().and_then(|d| d.to_zoned(jiff::tz::TimeZone::system()).ok()).map(|z| z.timestamp().as_second());
            let next = all.iter().flat_map(|p| [p.from, p.to, p.over()]).chain(turns).filter(|t| *t > at).min();
            let rests = again.saturating_duration_since(Instant::now()).as_secs() as i64 + 1;
            let next = if changed.load(Ordering::SeqCst) { Some(next.map_or(at + rests, |n| n.min(at + rests))) } else { next };
            alarm.wait(next);
        }
    }

    /// Looks in the keyring which providers have a key there. It asks the
    /// person nothing: in a locked one there are none.
    pub fn look_for_keys(&'static self) {
        let looks = move || {
            let found = Provider::ALL.into_iter().filter(|p| p.page().is_some() && keys::there(*p)).collect();
            self.tell(|b| b.keys = found);
        };
        if let Err(e) = std::thread::Builder::new().name("carbon-keys".into()).spawn(looks) {
            tracing::error!("no thread: {e}");
        }
    }

    pub fn ask(&self, ask: Ask, then: impl FnOnce(Answer) + Send + 'static) {
        if let Some(to) = &*self.asks.lock().unwrap() {
            let _ = to.send((ask, Box::new(then)));
        }
    }

    /// Changes the settings.
    pub fn set(&self, change: impl FnOnce(&mut Settings)) {
        let mut s = self.book.lock().unwrap().files.settings.clone();
        change(&mut s);
        // (Shown at once. The service's answer comes a moment later.)
        let shown = s.clone();
        self.tell(|b| {
            let mut files = (*b.files).clone();
            files.settings = shown;
            b.files = Arc::new(files);
        });
        self.ask(Ask::Set(s), |a| {
            if let Answer::No(n) = a {
                tracing::warn!("the settings weren't kept: {n:?}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use carbon_core::calendar::Meeting;

    use super::*;

    #[test]
    fn a_meeting_stays_until_nobody_sits_there_any_more() {
        let one = |key: &str, from, to| Planned { meeting: Meeting { key: key.into(), ..Meeting::default() }, from, to, place: String::new(), video: true };
        let all = vec![one("a", 0, 1800), one("b", 1800, 3600)];
        let at = |at| Today { all: all.clone(), at }.next().map(|p| (p.meeting.key.clone(), p.on(at))).collect::<Vec<_>>();
        assert_eq!(at(1700), [("a".to_owned(), true), ("b".to_owned(), false)]);
        assert_eq!(at(1800), [("a".to_owned(), false), ("b".to_owned(), true)]);
        assert_eq!(at(2700), [("b".to_owned(), true)]);
        assert!(at(4500).is_empty());
        // One that has a recording isn't offered as well.
        let files = Files { recordings: vec![Recording { meeting: "a".into(), ..Recording::default() }, Recording::default()], ..Files::default() };
        let book = Book { today: Arc::new(Today { all, at: 0 }), files: Arc::new(files), ..Book::default() };
        assert_eq!(book.meetings().map(|p| p.meeting.key.as_str()).collect::<Vec<_>>(), ["b"]);
    }
}
