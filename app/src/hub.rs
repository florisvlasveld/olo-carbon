//! What the windows of this program share: what the service says is going
//! on, and what is on the disk. A window asks for something here and hears
//! of what came of it. Nothing here runs on a window's own thread.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

use carbon_core::{
    cloud::Provider,
    costs::{self, Month},
    keys,
    models::catalogue,
    service::{Answer, Ask, No, Now, Speed},
    store::{Recording, Settings, Store},
    voice::Voice,
};
use jiff::Zoned;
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

/// All there is, at one moment.
#[derive(Debug, Clone, Default)]
pub struct Book {
    pub now: Now,
    pub files: Arc<Files>,
    /// The microphones that are connected.
    pub mics: Arc<Vec<Device>>,
    /// The providers whose key is in the login keyring. ([`Hub::look_for_keys`])
    pub keys: Vec<Provider>,
    /// The disk was read, and the service answers.
    pub loaded: bool,
}

impl Book {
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
        for (name, work) in [("carbon-asks", Box::new(asking) as Box<dyn FnOnce() + Send>), ("carbon-hub", Box::new(follows)), ("carbon-mics", Box::new(microphones))] {
            if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(work) {
                tracing::error!("no thread: {e}");
            }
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
