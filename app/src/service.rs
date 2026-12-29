//! `carbon --service`: records, transcribes, and says so with a sign in the
//! Deskbar and with notifications. There is one for each person. The
//! session starts it at login, and a window starts it when it isn't there.
//!
//! At rest it sleeps until sound is old enough to be deleted, on the wall's
//! clock. It is woken by a question, a notification's button, the network
//! coming back, and a program that begins or ends to listen or to play.

use std::{
    collections::HashMap,
    fs::{File, OpenOptions, TryLockError},
    io,
    os::unix::process::CommandExt as _,
    path::PathBuf,
    process::{Command, ExitCode, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use carbon_core::{
    calls::Event,
    line::{self, Line},
    recorder::{Trouble, Which},
    service::{Answer, Ask, Service, Told, With, Word},
    store::Store,
};
use olo_kit::{
    clock::Alarm,
    notify::{Note, NoteEvent, NoteId, NoteKind, Notifier},
};
use olo_sync::Mutex;

use crate::{
    say,
    tray::{Do, Tray},
    words::{count, fill, w},
};

/// The sign is drawn again at most this often.
const CALM: Duration = Duration::from_millis(500);

fn lock_file() -> Option<PathBuf> {
    let dir = olo_xdg::user_data_home()?.join("carbon");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("service.lock"))
}

/// Holds the lock that says a service runs. None while another has it.
fn hold() -> Option<File> {
    let f = OpenOptions::new().create(true).truncate(false).write(true).open(lock_file()?).ok()?;
    f.try_lock().ok().map(|()| f)
}

pub fn running() -> bool {
    let Some(f) = lock_file().and_then(|p| File::open(p).ok()) else { return false };
    matches!(f.try_lock_shared(), Err(TryLockError::WouldBlock))
}

fn program() -> Option<PathBuf> {
    // (An update replaced the file: the new one has its old name.)
    let exe = std::env::current_exe().ok()?;
    Some(PathBuf::from(exe.to_string_lossy().trim_end_matches(" (deleted)")))
}

/// An update put another file in this one's place, or it was removed.
fn replaced() -> bool {
    std::fs::read_link("/proc/self/exe").is_ok_and(|p| p.to_string_lossy().ends_with(" (deleted)"))
}

/// The service runs from login on: sound has to be deleted on time.
fn at_login(exe: &std::path::Path) {
    let Some(item) = olo_xdg::user_config_home().map(|c| c.join("autostart").join("io.github.florisvlasveld.Carbon.Service.desktop")) else { return };
    let text = format!("[Desktop Entry]\nType=Application\nName=Carbon’s recorder\nExec=\"{}\" --service\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n", exe.display());
    if std::fs::read_to_string(&item).ok().as_deref() == Some(&text) {
        return;
    }
    if let Some(dir) = item.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = olo_xdg::replace_file(&item, text.as_bytes()) {
        tracing::warn!("the login item: {e}");
    }
}

fn start() -> io::Result<()> {
    let exe = program().ok_or(io::ErrorKind::NotFound)?;
    at_login(&exe);
    let child = Command::new(exe).arg("--service").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn()?;
    olo_xdg::reap_child(child);
    Ok(())
}

/// A line to the service, which is started when it isn't there. Not for a
/// window's own thread.
pub fn line() -> io::Result<Line> {
    let place = line::place().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no runtime folder"))?;
    if let Ok(l) = Line::to(&place) {
        return Ok(l);
    }
    if !running() {
        start()?;
    }
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        std::thread::sleep(Duration::from_millis(30));
        match Line::to(&place) {
            Ok(l) => return Ok(l),
            Err(e) if Instant::now() > until => return Err(e),
            Err(_) => {}
        }
    }
}

/// Opens the window, on a recording if one is named.
fn show(what: Option<&str>, token: Option<String>) {
    let Some(exe) = program() else { return };
    let mut c = Command::new(exe);
    if let Some(id) = what {
        c.args(["--show", id]);
    }
    if let Some(t) = token {
        c.env("XDG_ACTIVATION_TOKEN", t);
    }
    if let Ok(child) = c.stdin(Stdio::null()).process_group(0).spawn() {
        olo_xdg::reap_child(child);
    }
}

/// The notifications that stand now: by what they are about, and what their
/// buttons are for.
#[derive(Default)]
struct Notes {
    by: HashMap<String, NoteId>,
    of: HashMap<NoteId, String>,
}

enum Heard {
    Told(Told),
    /// A notification's button: which, about which recording.
    Pressed(String, String, Option<String>),
    Sign(Do),
}

pub fn run() -> ExitCode {
    let Some(held) = hold() else { return ExitCode::SUCCESS };
    carbon_core::engine::hold();
    let (store, place) = match (Store::open(), line::place()) {
        (Ok(s), Some(p)) => (s, p),
        (Err(e), _) => {
            eprintln!("carbon: its folder can't be used: {e}");
            return ExitCode::FAILURE;
        }
        (_, None) => {
            eprintln!("carbon: there is no runtime folder (XDG_RUNTIME_DIR)");
            return ExitCode::FAILURE;
        }
    };
    let alarm = match Alarm::new() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("carbon: no timer: {e}");
            return ExitCode::FAILURE;
        }
    };
    let heard: Arc<Mutex<Vec<Heard>>> = Arc::default();
    let hears = |waker: olo_kit::clock::AlarmWaker, heard: Arc<Mutex<Vec<Heard>>>| {
        move |h| {
            heard.lock().unwrap().push(h);
            waker.wake();
        }
    };
    let standing: Arc<Mutex<Notes>> = Arc::default();
    let notes = {
        let (standing, hear) = (standing.clone(), hears(alarm.waker(), heard.clone()));
        Notifier::with_events("Carbon", crate::APP_ID, move |e| match e {
            NoteEvent::Action { id, key, token } => {
                let Some(about) = standing.lock().unwrap().of.get(&id).cloned() else { return };
                hear(Heard::Pressed(key, about, token));
            }
            NoteEvent::Closed { id } => {
                let mut s = standing.lock().unwrap();
                if let Some(about) = s.of.remove(&id) {
                    s.by.retain(|k, n| *k != about || *n != id);
                }
            }
            _ => {}
        })
    };
    let tells = hears(alarm.waker(), heard.clone());
    let service = Service::new(store, With::default(), move |t| tells(Heard::Told(t)));
    if let Err(e) = line::serve(&service, &place) {
        eprintln!("carbon: nobody can ask the service anything: {e}");
        return ExitCode::FAILURE;
    }
    if let Err(e) = service.listen() {
        tracing::warn!("no call is noticed: {e}");
    }
    let signs = hears(alarm.waker(), heard.clone());
    match Tray::new(move |d| signs(Heard::Sign(d))) {
        Ok(tray) => {
            let service = service.clone();
            let follows = move || {
                service.watch(|now| {
                    tray.show(&now);
                    if now.live.is_some() {
                        std::thread::sleep(CALM);
                    }
                    true
                });
            };
            let _ = std::thread::Builder::new().name("carbon-sign".into()).spawn(follows);
        }
        Err(e) => tracing::info!("no sign in the Deskbar: {e}"),
    }
    let online: Arc<AtomicBool> = Arc::default();
    olo_net::on_change({
        let (waker, online) = (alarm.waker(), online.clone());
        move || {
            online.store(true, Ordering::Relaxed);
            waker.wake();
        }
    });
    // (To hear of an update.)
    let waker = alarm.waker();
    let _watch = olo_kit::watch::watch(program().and_then(|p| p.parent().map(PathBuf::from)), move |_| waker.wake());
    loop {
        // (What it says from now on is in the language that Olo has now.)
        olo_kit::words::choose();
        for h in std::mem::take(&mut *heard.lock().unwrap()) {
            match h {
                Heard::Told(t) => tell(&notes, &standing, &service, &t),
                Heard::Pressed(key, about, token) => press(&notes, &standing, &service, &key, &about, token),
                Heard::Sign(Do::Show) => show(service.now().live.map(|l| l.id).as_deref(), None),
                Heard::Sign(d) => {
                    let ask = match d {
                        Do::Pause(on) => Ask::Pause(on),
                        Do::Discard => Ask::Discard,
                        _ => Ask::Stop,
                    };
                    // (Not here: a recording takes a moment to end.)
                    let service = service.clone();
                    let _ = std::thread::Builder::new().name("carbon-sign-ask".into()).spawn(move || service.ask(ask));
                }
            }
        }
        if online.swap(false, Ordering::Relaxed) && olo_net::online() {
            service.again();
        }
        // (Never in the middle of a recording.)
        if replaced() && service.idle() {
            let Some(exe) = program().filter(|p| p.is_file()) else { return ExitCode::SUCCESS };
            drop(held);
            let e = Command::new(exe).arg("--service").exec();
            eprintln!("carbon: starting the new version: {e}");
            return ExitCode::FAILURE;
        }
        alarm.wait(service.sweep());
    }
}

/// Shows a notification in the place of one about the same.
fn put(notes: &Notifier, standing: &Mutex<Notes>, about: &str, note: Note) {
    let mut s = standing.lock().unwrap();
    let id = *s.by.entry(about.to_owned()).or_insert_with(|| notes.new_id());
    s.of.insert(id, about.to_owned());
    drop(s);
    notes.show(Some(id), note.icon(crate::APP_ID));
}

fn away(notes: &Notifier, standing: &Mutex<Notes>, about: &str) {
    let mut s = standing.lock().unwrap();
    if let Some(id) = s.by.remove(about) {
        s.of.remove(&id);
        drop(s);
        notes.close(id);
    }
}

fn track(w: Which) -> &'static str {
    match w {
        Which::Mic => "recording:mic",
        Which::Computer => "recording:computer",
    }
}

/// That a recording ended by itself is told apart from what comes of its
/// transcript, which would take the place of it at once.
const CUT: &str = "cut:";

fn cut(id: &str) -> String {
    format!("{CUT}{id}")
}

/// A call that began, by its number, and the end of the recorded one.
const CALL: &str = "call:";
const END: &str = "end";

fn tell_call(notes: &Notifier, standing: &Mutex<Notes>, service: &Service, e: &Event) {
    let still = || say!("Carbon still records “{}”.", service.now().live.map(|l| say::title(&l.title)).unwrap_or_default());
    match e {
        Event::Began { call, app, meeting } => {
            let said = meeting.as_ref().map_or_else(|| say!("A call in {}", app), |m| say!("“{}” has started", m.title));
            // (Until the first call was recorded.)
            let new = service.store().recordings().iter().all(|r| r.room);
            let body = w(if new { "Record it? Carbon doesn’t tell the others. That’s up to you." } else { "Record it?" });
            let note = match service.earlier(meeting.as_ref()) {
                Some(r) => {
                    let ago = (jiff::Timestamp::now().as_second() - r.ended.unwrap_or(0)) / 60;
                    let (said, body) = match (meeting, ago) {
                        (Some(m), _) => (say!("“{}” goes on", m.title), w("Go on in the same recording?").into()),
                        (None, ..1) => (said, say!("Go on in “{}”, which ended just now?", say::title(&r.title))),
                        (None, n) => {
                            let body = count(n.unsigned_abs(), "Go on in “{}”, which ended a minute ago?", "Go on in “{}”, which ended {n} minutes ago?");
                            (said, fill(body.into(), &[&say::title(&r.title)]))
                        }
                    };
                    Note::new(said).body(body).action(format!("go-on:{}", r.id), w("Go On")).action("record", w("New Recording"))
                }
                None => Note::new(said).body(body).action("record", w("Record")),
            };
            put(notes, standing, &format!("{CALL}{call}"), note.action("no", w("Not Now")).answers().sticky(true));
        }
        Event::Left { call } => away(notes, standing, &format!("{CALL}{call}")),
        Event::Ending { left } => {
            let body = count(u64::from(*left), "The recording stops in 1 second.", "The recording stops in {n} seconds.");
            put(notes, standing, END, Note::new(w("The call is over")).body(body).action("keep", w("Keep Recording")).action("stop", w("Stop Now")).answers().sticky(true));
        }
        Event::Unsure => put(notes, standing, END, Note::new(w("Is the call over?")).body(still()).action("keep", w("Keep Recording")).action("stop", w("Stop Recording")).answers().sticky(true)),
        Event::Again => put(notes, standing, END, Note::new(w("Is this another meeting?")).body(still()).action("another", w("New Recording")).action("keep", w("Same Meeting")).answers().sticky(true)),
        Event::Clear | Event::Over => away(notes, standing, END),
    }
}

fn tell(notes: &Notifier, standing: &Mutex<Notes>, service: &Service, told: &Told) {
    let title = |id: &str| service.store().recording(id).map(|r| say::title(&r.title)).unwrap_or_default();
    let note = |about: &str, n: Note| put(notes, standing, about, n);
    match told {
        Told::Trouble(t) => {
            let (said, more) = say::trouble(t);
            let about = match t {
                Trouble::Heard(w) | Trouble::Back(w) => return away(notes, standing, track(*w)),
                Trouble::Silent(w) | Trouble::Lost(w) => track(*w),
                Trouble::Chosen => return away(notes, standing, "other-mic"),
                Trouble::Instead => "other-mic",
                _ => "recording",
            };
            note(about, Note::new(said).body(more).kind(NoteKind::Important).sticky(true));
        }
        Told::Ended { id, why } => {
            let (said, more) = say::trouble(&Trouble::Ended(why.clone()));
            note(&cut(id), Note::new(said).body(more).kind(NoteKind::Important).action("show", w("Show")).sticky(true));
        }
        Told::Found { id } => note(&cut(id), Note::new(w("A recording was cut off")).body(say!("The computer, or Carbon itself, stopped during “{}”. What was recorded until then is kept.", title(id))).kind(NoteKind::Important).action("show", w("Show"))),
        Told::NoModel { id } => {
            let n = Note::new(say!("“{}” is recorded", title(id))).body(w("Choose what writes the transcript: a model on this computer, or one in the cloud."));
            note(id, n.action("models", w("Choose a Model")).sticky(true));
        }
        Told::Limit { id, cost, spent, limit } => {
            let n = Note::new(say!("“{}” would pass your limit", title(id))).body(say::limit_passed(*cost, *spent, *limit)).kind(NoteKind::Important);
            note(id, n.action("over", w("Transcribe Anyway")).action("show", w("Show")).sticky(true));
        }
        Told::Call(e) => tell_call(notes, standing, service, e),
        Told::NotStarted(no) => note("recording", Note::new(w("The call isn’t recorded")).body(say::no(no)).kind(NoteKind::Important).sticky(true)),
        Told::Transcribed { id, lost } => {
            for t in ["recording", track(Which::Mic), track(Which::Computer)] {
                if service.now().live.is_none() {
                    away(notes, standing, t);
                }
            }
            let body = if *lost > 0 { say!("{} of it could not be transcribed. The places are marked.", say::length(*lost)) } else { w("The transcript is ready.").into() };
            note(id, Note::new(title(id)).body(body).action("show", w("Show")));
        }
        Told::Failed { id, fault } => {
            let n = Note::new(say!("“{}” isn’t transcribed yet", title(id))).body(say::fault(fault)).kind(NoteKind::Important);
            note(id, n.action("again", w("Try Again")).action("show", w("Show")).sticky(!fault.passes()));
        }
        // (It woke the loop: a new version may wait for this.)
        Told::Idle => {}
        Told::NotWritten { id, fault } => {
            let n = Note::new(say!("“{}” isn’t in the folder", title(id))).body(format!("{} {}", w("The transcript is ready."), say::fault(fault))).kind(NoteKind::Important);
            note(id, n.action("write", w("Try Again")).action("show", w("Show")).sticky(true));
        }
    }
}

fn press(notes: &Notifier, standing: &Mutex<Notes>, service: &Service, key: &str, about: &str, token: Option<String>) {
    if about == END || about.starts_with(CALL) {
        let call = about.strip_prefix(CALL).and_then(|n| n.parse().ok()).unwrap_or(0);
        let word = match key {
            "record" => Word::Record(call),
            "no" => Word::No(call),
            _ if key.starts_with("go-on:") => {
                // (What stands about it is about a recording that ended.)
                let id = &key["go-on:".len()..];
                away(notes, standing, id);
                Word::GoOn(call, id.to_owned())
            }
            "another" => Word::Another,
            "keep" => Word::Keep,
            "stop" => {
                // (Not here: a recording takes a moment to end.)
                let service = service.clone();
                let _ = std::thread::Builder::new().name("carbon-stop".into()).spawn(move || service.ask(Ask::Stop));
                return;
            }
            _ => return show(service.now().live.map(|l| l.id).as_deref(), token),
        };
        away(notes, standing, about);
        return service.word(word);
    }
    let id = about.to_owned();
    let ask = match key {
        "over" => Ask::Transcribe { id: id.clone(), model: None, over: true },
        "again" => Ask::Transcribe { id: id.clone(), model: None, over: false },
        "write" => Ask::Approve(id.clone()),
        "models" => return show(Some("models"), token),
        _ if about.starts_with("recording") => return show(service.now().live.map(|l| l.id).as_deref(), token),
        _ => return show(Some(about.strip_prefix(CUT).unwrap_or(about)), token),
    };
    away(notes, standing, about);
    if let Answer::No(n) = service.ask(ask) {
        put(notes, standing, about, Note::new(service.store().recording(&id).map(|r| say::title(&r.title)).unwrap_or_default()).body(say::no(&n)).action("show", w("Show")));
    }
}
