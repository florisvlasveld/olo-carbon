//! The service as a window meets it: over its line, with stand-ins for the
//! models and for the providers. (Recording itself is in `recorder.rs`.)

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use carbon_core::{
    calendar::Meeting,
    cloud::{self, Provider},
    fault::Fault,
    google::Google,
    keys::Key,
    line::{self, Line},
    models::{Download, catalogue},
    service::{Answer, Ask, Learning, Lesson, No, Now, Service, Speed, Step, Told, Unlearned, With},
    sound,
    standin::{Ear, Fault as Goes, KEY, Standin, say},
    store::{MIC, Recording, Settings, State, Store, THEM, When},
};
use jiff::Zoned;

const GOOGLE: &str = "google-transcribe-1";
const LOCAL: &str = "parakeet-ultra";

/// Everything a service needs, in a folder of its own.
struct Bench {
    dir: tempfile::TempDir,
    server: Arc<Standin>,
    /// What the engine misses, for each job in turn.
    ears: Arc<Mutex<Vec<Ear>>>,
    /// Why the next downloads fail.
    fetch: Arc<Mutex<Vec<Fault>>>,
}

struct Going {
    service: Service,
    line: Line,
    told: mpsc::Receiver<Told>,
}

impl Bench {
    fn new() -> Bench {
        Bench { dir: tempfile::tempdir().unwrap(), server: Arc::new(Standin::start()), ears: Arc::default(), fetch: Arc::default() }
    }

    fn store(&self) -> Store {
        let at = |s: &str| self.dir.path().join(s);
        Store::at(at("data"), at("config"), at("Documents")).unwrap()
    }

    fn settings(&self, model: Option<&str>) -> Settings {
        let s = Settings { model: model.map(Into::into), languages: vec!["nl".into(), "en".into()], google_project: Some("a-project".into()), ..Settings::default() };
        self.store().save_settings(&s).unwrap();
        s
    }

    /// The models "there": files of the right size that take no room.
    fn put(&self, d: &Download) {
        std::fs::create_dir_all(self.store().models()).unwrap();
        std::fs::File::create(d.at(&self.store().models())).unwrap().set_len(d.bytes).unwrap();
    }

    fn helpers(&self) {
        let h = &catalogue().helpers;
        self.put(&h.detector);
        self.put(&h.diarizer);
    }

    /// What a microphone heard. (The first six words are one voice, the
    /// others another.)
    fn heard(&self, title: &str, room: bool, words: &[(i64, &str)]) -> Recording {
        let store = self.store();
        let mut r = store.begin(&Zoned::now(), room, title.into()).unwrap();
        let mut w = sound::Writer::create(&store.folder(&r.id).join(MIC)).unwrap();
        w.push(&say(20_000, words)).unwrap();
        w.finish().unwrap();
        (r.state, r.ms) = (State::Recorded, 20_000);
        store.save(&r).unwrap();
        r
    }

    /// A call of 40 seconds.
    fn recording(&self, title: &str, state: State) -> Recording {
        let store = self.store();
        let mut r = store.begin(&Zoned::now(), false, title.into()).unwrap();
        let track = |name: &str, words: &[(i64, &str)]| {
            let mut w = sound::Writer::create(&store.folder(&r.id).join(name)).unwrap();
            w.push(&say(40_000, words)).unwrap();
            w.finish().unwrap();
        };
        track(MIC, &[(1000, "goedemorgen"), (1500, "we"), (2000, "beginnen"), (31_000, "plan.")]);
        track(THEM, &[(5000, "yes,"), (5500, "that"), (6000, "works"), (33_000, "okay.")]);
        (r.state, r.ms) = (state, 40_000);
        store.save(&r).unwrap();
        r
    }

    fn start(&self) -> Going {
        let (to, told) = mpsc::channel();
        let (server, login, ears, fetch, bench) = (self.server.clone(), self.dir.path().to_owned(), self.ears.clone(), self.fetch.clone(), self.store().models());
        let with = With {
            engine: Box::new(move |_| {
                let mut ears = ears.lock().unwrap();
                Box::new(if ears.is_empty() { Ear::default() } else { ears.remove(0) })
            }),
            cloud: Box::new(move |who, s| match who {
                Provider::Google => Ok(Box::new(Google::at(&server, Standin::login(&login), s.google_project.as_deref().unwrap_or(""))?)),
                _ => cloud::at(Some(server.url()), who, s, Key::new(KEY).unwrap()),
            }),
            fetch: Box::new(move |d, folder, _, on| {
                assert_eq!(folder, bench);
                if !fetch.lock().unwrap().is_empty() {
                    return Err(fetch.lock().unwrap().remove(0));
                }
                on(d.bytes);
                std::fs::File::create(d.at(folder)).unwrap().set_len(d.bytes).unwrap();
                Ok(())
            }),
            meeting: Box::new(|_| None),
            waits: [0; 3],
            talk: 3_000,
        };
        let to = Mutex::new(to);
        let service = Service::new(self.store(), with, move |t| drop(to.lock().unwrap().send(t)));
        let place = self.dir.path().join("line");
        line::serve(&service, &place).unwrap();
        Going { service, line: Line::to(&place).unwrap(), told }
    }

    fn folder(&self) -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(self.dir.path().join("Documents/Carbon")).into_iter().flatten().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    }

    fn text(&self, r: &Recording) -> String {
        let name = self.store().recording(&r.id).unwrap().file.expect("it is in the folder");
        std::fs::read_to_string(self.dir.path().join(format!("Documents/Carbon/{name}.md"))).unwrap()
    }
}

impl Going {
    fn ask(&mut self, ask: Ask) -> Answer {
        self.line.ask(&ask).unwrap()
    }

    fn does(&mut self, ask: Ask) {
        let shown = format!("{ask:?}");
        assert!(matches!(self.ask(ask), Answer::Done(_)), "{shown}");
    }

    fn transcribe(&mut self, r: &Recording, model: Option<&str>) {
        self.does(Ask::Transcribe { id: r.id.clone(), model: model.map(Into::into), over: false });
    }

    fn told(&self) -> Told {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            match self.told.recv_timeout(end.saturating_duration_since(Instant::now())).expect("something to tell") {
                Told::Idle => {}
                other => return other,
            }
        }
    }

    fn until(&self, what: &str, is: impl Fn(&Now) -> bool) -> Now {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let now = self.service.now();
            if is(&now) {
                return now;
            }
            assert!(Instant::now() < end, "never: {what}: {now:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn a_recording_becomes_a_file_for_others() {
    let b = Bench::new();
    b.settings(Some(GOOGLE));
    let r = b.recording("Weekly Standup", State::Recorded);
    let mut g = b.start();
    // (The voice detector and the diarizer aren't there yet: they come by
    // themselves.)
    g.transcribe(&r, None);
    assert_eq!(g.told(), Told::Transcribed { id: r.id.clone(), lost: 0 });
    let text = b.text(&r);
    assert!(text.starts_with("# Weekly Standup\n\nDate: 20"), "{text}");
    assert!(text.ends_with("\nMe: goedemorgen we beginnen\n\nSpeaker 1: yes, that works\n\nMe: plan.\n\nSpeaker 1: okay.\n"), "{text}");
    let after = b.store().recording(&r.id).unwrap();
    assert_eq!((after.state, after.model.as_deref(), after.wants), (State::Done, Some(GOOGLE), None));
    // What it cost is written down: only the speech.
    let spent = b.store().spent(&Zoned::now());
    assert!(!spent.is_empty() && (after.cost - g.service.spent()).abs() < 1e-9 && after.cost > 0.0 && after.cost < 0.001, "{spent:?}");
    // Everything there is of it.
    assert_eq!(b.folder().len(), 2);
}

#[test]
fn a_name_changes_everywhere() {
    let b = Bench::new();
    b.settings(Some(GOOGLE));
    b.helpers();
    let r = b.recording("Standup", State::Recorded);
    let mut g = b.start();
    g.transcribe(&r, None);
    g.told();
    let before = b.folder();
    g.does(Ask::Name { id: r.id.clone(), speaker: "1".into(), name: " Ann  Smith ".into() });
    g.does(Ask::Title { id: r.id.clone(), title: "Planning".into(), meeting: None });
    let text = b.text(&r);
    assert!(text.starts_with("# Planning\n") && text.contains("\nAnn Smith: yes, that works\n") && !text.contains("Speaker 1"), "{text}");
    // The file keeps its name: others may have read it already.
    assert_eq!(b.folder(), before);
    // It was another meeting: its guests come with it, and stay when only
    // the title changes.
    g.does(Ask::Title { id: r.id.clone(), title: "Retrospective".into(), meeting: Some(Meeting { guests: vec!["Mona Visser".into()], ..Meeting::from("Retrospective") }) });
    g.does(Ask::Title { id: r.id.clone(), title: "Retro".into(), meeting: None });
    let (kept, written) = (b.store().recording(&r.id).unwrap(), b.store().transcript(&r.id).unwrap());
    assert_eq!((kept.title.as_str(), kept.guests, written.invited), ("Retro", vec!["Mona Visser".to_owned()], vec!["Mona Visser".to_owned()]));
    g.does(Ask::Name { id: r.id.clone(), speaker: "1".into(), name: String::new() });
    assert!(b.text(&r).contains("\nSpeaker 1: okay."));
}

/// Who else was in the calendar's meeting is who else speaks, as long as
/// there is one of both.
#[test]
fn in_a_meeting_of_two_the_other_voice_has_a_name() {
    let b = Bench::new();
    b.settings(Some(LOCAL));
    b.helpers();
    let with = |guest: &str| Meeting { guests: vec![guest.into()], two: true, ..Meeting::from("1:1") };
    let of = |r: Recording, m: Meeting| {
        let mut r = b.store().recording(&r.id).unwrap();
        r.is(m);
        b.store().save(&r).unwrap();
        r
    };
    let mut g = b.start();
    let mut text = |r: &Recording| {
        g.transcribe(r, None);
        g.told();
        b.text(r)
    };
    let call = of(b.recording("1:1", State::Recorded), with("Mona Visser"));
    assert!(text(&call).contains("\nMona Visser: yes, that works\n"), "{}", b.text(&call));
    // More were invited, and one of them came.
    let more = of(b.recording("Planning", State::Recorded), Meeting { two: false, ..with("Mona Visser") });
    assert!(text(&more).contains("\nSpeaker 1: yes, that works\n"));
    // Two voices in a room, and nobody knows which is the person's own.
    let room = of(b.heard("Coffee", true, &ROOM), with("Mona Visser"));
    let said = text(&room);
    assert!(said.contains("\nSpeaker 1: ") && said.contains("\nSpeaker 2: ") && !said.contains("\nMona Visser: "), "{said}");
    // It was another meeting, with another person.
    let title = |m: Meeting| Ask::Title { id: call.id.clone(), title: "1:1".into(), meeting: Some(m) };
    g.does(title(with("Piet Smit")));
    assert!(b.text(&call).contains("\nPiet Smit: yes, that works\n"));
    // Nobody in particular, and then again somebody.
    g.does(title(Meeting::from("Planning")));
    assert!(b.text(&call).contains("\nSpeaker 1: yes, that works\n"));
    g.does(title(with("Piet Smit")));
    // A name that the person gave stays, whatever the calendar says.
    g.does(Ask::Name { id: call.id.clone(), speaker: "1".into(), name: "Ann".into() });
    g.does(title(with("Mona Visser")));
    assert!(b.text(&call).contains("\nAnn: yes, that works\n"));
}

/// A room where the person answers someone.
const ROOM: [(i64, &str); 9] =
    [(1000, "yes,"), (1500, "that"), (2000, "works"), (2500, "for"), (3000, "me."), (6000, "goedemorgen"), (6500, "we"), (7000, "beginnen"), (7500, "plan.")];

#[test]
fn a_voice_learnt_in_a_call_is_me_in_a_room() {
    let b = Bench::new();
    b.settings(Some(LOCAL));
    let call = b.heard("A call", false, &[(1000, "goedemorgen"), (1500, "we"), (2000, "beginnen"), (2500, "met"), (3000, "plan.")]);
    let rooms = [0, 1].map(|n| b.heard(&format!("Room {n}"), true, &ROOM));
    let mut g = b.start();
    g.does(Ask::Learn(Lesson::Speaker { id: call.id, speaker: "me".into() }));
    g.until("the voice", |n| n.learning.is_none());
    let voice = b.store().voice().unwrap();
    assert_eq!((voice.from.as_deref(), voice.print), (Some("A call"), vec![1.0, 0.0]));
    // For their eyes alone.
    use std::os::unix::fs::PermissionsExt as _;
    let file = b.store().models().with_file_name("voice.json");
    assert_eq!(std::fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o600);
    g.transcribe(&rooms[0], None);
    g.told();
    let text = b.text(&rooms[0]);
    assert!(text.ends_with("\nSpeaker 1: yes, that works for me.\n\nMe: goedemorgen we beginnen plan.\n"), "{text}");
    // Nothing of the other voice is on the disk.
    let kept = std::fs::read_dir(b.store().folder(&rooms[0].id)).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>();
    assert!(kept.iter().all(|f| !f.contains("voice")), "{kept:?}");
    // Forgotten, everybody has a number again.
    g.does(Ask::Forget);
    assert_eq!(b.store().voice(), None);
    g.transcribe(&rooms[1], None);
    g.told();
    assert!(b.text(&rooms[1]).ends_with("\nSpeaker 2: goedemorgen we beginnen plan.\n"));
}

#[test]
fn a_voice_is_learnt_from_a_speaker_who_is_pointed_out() {
    let b = Bench::new();
    b.settings(Some(LOCAL));
    let r = b.heard("A room", true, &ROOM);
    let mut g = b.start();
    g.transcribe(&r, None);
    g.told();
    g.does(Ask::Learn(Lesson::Speaker { id: r.id.clone(), speaker: "1".into() }));
    g.until("the voice", |n| n.learning.is_none());
    assert_eq!(b.store().voice().unwrap().print, [0.0, 1.0]);
}

#[test]
fn a_voice_that_isnt_certain_isnt_learnt() {
    let b = Bench::new();
    b.settings(Some(LOCAL));
    let both = b.heard("Two at one microphone", false, &ROOM);
    let little = b.heard("Hardly a word", false, &[(1000, "plan.")]);
    let mut silent = b.heard("Without sound", false, &ROOM);
    silent.silent = true;
    b.store().save(&silent).unwrap();
    let mut g = b.start();
    let me = |r: &Recording| Ask::Learn(Lesson::Speaker { id: r.id.clone(), speaker: "me".into() });
    for (r, why) in [(&both, Unlearned::Several), (&little, Unlearned::TooLittle)] {
        g.does(me(r));
        let now = g.until("a reason", |n| matches!(n.learning, Some(Learning::Failed(_))));
        assert_eq!(now.learning, Some(Learning::Failed(why)));
    }
    g.does(Ask::StopLearning);
    assert_eq!(g.service.now().learning, None);
    assert_eq!(g.ask(me(&silent)), Answer::No(No::Silent));
    // The network is gone, and that is told too.
    std::fs::remove_file(catalogue().helpers.voice.at(&b.store().models())).unwrap();
    b.fetch.lock().unwrap().push(Fault::Offline("no network".into()));
    g.does(me(&both));
    let now = g.until("a reason", |n| matches!(n.learning, Some(Learning::Failed(_))));
    assert_eq!(now.learning, Some(Learning::Failed(Unlearned::Fault(Fault::Offline("no network".into())))));
    assert_eq!(b.store().voice(), None);
}

#[test]
fn a_file_waits_for_its_names_when_asked_to() {
    let b = Bench::new();
    let s = b.settings(Some(GOOGLE));
    b.helpers();
    let r = b.recording("Standup", State::Recorded);
    let mut g = b.start();
    g.does(Ask::Set(Settings { when: When::Approved, ..s }));
    g.transcribe(&r, None);
    g.told();
    g.does(Ask::Name { id: r.id.clone(), speaker: "1".into(), name: "Ann".into() });
    assert!(b.folder().is_empty());
    g.does(Ask::Approve(r.id.clone()));
    assert!(b.text(&r).contains("\nAnn: okay.\n"));
    // From then on it follows what is changed.
    g.does(Ask::Name { id: r.id.clone(), speaker: "1".into(), name: "Bob".into() });
    assert!(b.text(&r).contains("\nBob: okay.\n"));
}

#[test]
fn a_second_transcript_waits_for_a_choice_and_knows_the_names() {
    let b = Bench::new();
    b.settings(Some(GOOGLE));
    b.helpers();
    b.server.fault(Goes::LeaveOut("works"));
    b.server.fault(Goes::LeaveOut("works"));
    let r = b.recording("Standup", State::Recorded);
    let mut g = b.start();
    g.transcribe(&r, None);
    assert!(matches!(g.told(), Told::Transcribed { .. }));
    g.does(Ask::Name { id: r.id.clone(), speaker: "1".into(), name: "Ann".into() });
    let first = b.text(&r);
    g.transcribe(&r, Some(LOCAL));
    g.told();
    let now = b.store().recording(&r.id).unwrap();
    assert_eq!((now.model.as_deref(), now.second.as_deref()), (Some(GOOGLE), Some(LOCAL)));
    assert_eq!(b.text(&r), first);
    let second = b.store().second(&r.id).unwrap();
    assert_eq!(second.name("1"), "Ann");
    g.does(Ask::Choose { id: r.id.clone(), new: true });
    let now = b.store().recording(&r.id).unwrap();
    assert_eq!((now.model.as_deref(), now.second, b.store().second(&r.id)), (Some(LOCAL), None, None));
    assert!(b.text(&r).contains("\nAnn: yes, that works\n") && b.text(&r).contains("Parakeet Ultra"));
    assert_eq!(b.folder().len(), 2);
}

#[test]
fn another_program_gives_more_names() {
    let b = Bench::new();
    let command = ["/bin/sh", "-c", "printf 'Contoso\\nCarbon\\n'"].map(str::to_owned).to_vec();
    let s = b.settings(Some(GOOGLE));
    b.helpers();
    let r = b.recording("Standup", State::Recorded);
    let mut g = b.start();
    g.does(Ask::Set(Settings { names: vec!["Carbon".into()], names_command: command, ..s }));
    g.transcribe(&r, None);
    assert!(matches!(g.told(), Told::Transcribed { .. }));
    let told: Vec<_> = b.server.asked().into_iter().map(|a| a.config["customVocabulary"].clone()).filter(|v| !v.is_null()).collect();
    assert!(!told.is_empty() && told.iter().all(|v| *v == serde_json::json!(["Carbon", "Contoso"])), "{told:?}");
}

#[test]
fn the_limit_is_asked_about_and_can_be_passed_once() {
    let b = Bench::new();
    let s = b.settings(Some(GOOGLE));
    b.helpers();
    let r = b.recording("Standup", State::Recorded);
    let mut g = b.start();
    g.does(Ask::Set(Settings { limit: Some(0.001), ..s }));
    let Answer::No(No::Limit { cost, spent, limit }) = g.ask(Ask::Transcribe { id: r.id.clone(), model: None, over: false }) else { panic!() };
    assert!(cost > 0.004 && spent == 0.0 && limit == 0.001);
    assert!(b.server.asked().is_empty());
    // A local model costs nothing, so there is no limit for it.
    g.transcribe(&r, Some(LOCAL));
    g.told();
    g.does(Ask::Transcribe { id: r.id.clone(), model: Some(GOOGLE.into()), over: true });
    assert!(matches!(g.told(), Told::Transcribed { .. }));
    assert!(g.service.spent() > 0.0);
}

#[test]
fn without_a_network_it_waits_and_goes_on_later() {
    let b = Bench::new();
    b.settings(Some(GOOGLE));
    b.helpers();
    (0..4).for_each(|_| b.server.fault(Goes::Drop));
    let r = b.recording("Standup", State::Recorded);
    let mut g = b.start();
    g.transcribe(&r, None);
    assert!(matches!(g.told(), Told::Failed { fault: Fault::Offline(_), .. }));
    let after = b.store().recording(&r.id).unwrap();
    assert_eq!((after.state, after.wants.as_deref()), (State::Recorded, Some(GOOGLE)));
    assert!(matches!(after.trouble, Some(Fault::Offline(_))));
    g.service.again();
    assert!(matches!(g.told(), Told::Transcribed { .. }));
    assert_eq!(b.store().recording(&r.id).unwrap().trouble, None);
}

#[test]
fn a_login_that_ended_isnt_tried_again_by_itself() {
    let b = Bench::new();
    b.settings(Some(GOOGLE));
    b.helpers();
    b.server.fault(Goes::LoginEnded);
    let r = b.recording("Standup", State::Recorded);
    let mut g = b.start();
    g.transcribe(&r, None);
    assert_eq!(g.told(), Told::Failed { id: r.id.clone(), fault: Fault::LoginEnded });
    assert_eq!(b.store().recording(&r.id).unwrap().wants, None);
    // The sound is still there, and the next try works.
    g.transcribe(&r, None);
    assert!(matches!(g.told(), Told::Transcribed { .. }));
}

#[test]
fn what_the_computer_stopped_in_the_middle_of_is_taken_up() {
    let b = Bench::new();
    b.settings(Some(LOCAL));
    b.helpers();
    b.put(&catalogue().models.iter().find(|m| m.id == LOCAL).unwrap().local.as_ref().unwrap().download);
    let broke = b.recording("It broke off", State::Recording);
    // This one's last page is half written.
    let track = b.store().folder(&broke.id).join(THEM);
    let whole = std::fs::read(&track).unwrap();
    std::fs::write(&track, &whole[..whole.len() - 200]).unwrap();
    let mut waited = b.recording("It waited", State::Recorded);
    waited.wants = Some(LOCAL.into());
    b.store().save(&waited).unwrap();
    // Nothing was recorded of this one.
    let empty = b.store().begin(&Zoned::now(), false, "Empty".into()).unwrap();
    let g = b.start();
    let mut told = [g.told(), g.told(), g.told()].map(|t| format!("{t:?}"));
    told.sort();
    assert!(told[0].starts_with("Found") && told[0].contains(&broke.id), "{told:?}");
    assert!(told[1].starts_with("Transcribed") && told[2].starts_with("Transcribed"), "{told:?}");
    assert!(b.text(&broke).contains("Me: goedemorgen we beginnen") && b.text(&waited).contains("okay."));
    assert_eq!(b.store().recording(&empty.id), None);
}

#[test]
fn a_model_is_brought_in_and_measured() {
    let b = Bench::new();
    b.settings(None);
    let mut g = b.start();
    b.fetch.lock().unwrap().push(Fault::Offline("no network".into()));
    g.does(Ask::Download(LOCAL.into()));
    let now = g.until("it failed", |n| n.fetches.iter().any(|f| f.fault.is_some()));
    assert_eq!(now.fetches[0].fault, Some(Fault::Offline("no network".into())));
    assert!(g.service.idle());
    // One that doesn't work on this computer says so before it is needed.
    b.ears.lock().unwrap().push(Ear { breaks: Some(0), ..Ear::default() });
    g.does(Ask::Download(LOCAL.into()));
    let now = g.until("it was tried", |n| n.fetches.iter().any(|f| f.fault.is_some()));
    assert!(now.fetches[0].measuring && matches!(now.fetches[0].fault, Some(Fault::Engine(_))), "{now:?}");
    g.does(Ask::Download(LOCAL.into()));
    g.until("it was measured", |n| n.fetches.is_empty());
    assert!(b.store().speeds()[LOCAL].write > 0.0);
    let file: PathBuf = b.store().models().join("parakeet-ultra-Q8_0.gguf");
    assert!(file.exists());
    g.does(Ask::Remove(LOCAL.into()));
    assert!(!file.exists() && b.store().speeds().is_empty());
}

#[test]
fn a_task_can_be_stopped_and_a_recording_deleted() {
    let b = Bench::new();
    b.settings(Some(GOOGLE));
    let (r, other) = (b.recording("Standup", State::Recorded), b.recording("Other", State::Recorded));
    let mut g = b.start();
    g.transcribe(&r, None);
    g.transcribe(&other, None);
    g.does(Ask::Cancel(other.id.clone()));
    g.does(Ask::Delete(r.id.clone()));
    g.until("nothing is going on", |n| n.tasks.is_empty());
    assert!(!b.store().folder(&r.id).exists());
    assert_eq!(b.store().recordings().len(), 1);
    assert_eq!(g.ask(Ask::Delete("../models".into())), Answer::No(No::Missing));
}

/// A new version takes over as soon as it is idle.
#[test]
fn it_isnt_idle_before_everything_is_told() {
    let b = Bench::new();
    b.settings(Some(GOOGLE));
    let r = b.recording("Standup", State::Recorded);
    let mut g = b.start();
    assert!(g.service.idle());
    g.transcribe(&r, None);
    let end = Instant::now() + Duration::from_secs(20);
    while !g.service.idle() {
        assert!(Instant::now() < end, "never idle: {:?}", g.service.now());
        std::hint::spin_loop();
    }
    let told: Vec<Told> = g.told.try_iter().collect();
    assert!(told.iter().any(|t| matches!(t, Told::Transcribed { .. })), "{told:?}");
    // And who waits for it hears of it.
    let last = told.last().cloned().filter(|t| *t == Told::Idle).or_else(|| g.told.recv_timeout(Duration::from_secs(20)).ok());
    assert_eq!(last, Some(Told::Idle));
}

#[test]
fn it_says_why_not() {
    let b = Bench::new();
    b.settings(None);
    let r = b.recording("Standup", State::Recorded);
    let mut g = b.start();
    let ask = |model: Option<&str>| Ask::Transcribe { id: r.id.clone(), model: model.map(Into::into), over: false };
    assert_eq!(g.ask(ask(None)), Answer::No(No::NoModel));
    assert_eq!(g.ask(ask(Some("an old one"))), Answer::No(No::NoModel));
    b.store().save_settings(&Settings::default()).unwrap();
    assert_eq!(g.ask(ask(Some(GOOGLE))), Answer::No(No::NoProject(Provider::Google)));
    assert_eq!(g.ask(ask(Some("mai-transcribe-2.5"))), Answer::No(No::NoProject(Provider::Azure)));
    for a in [Ask::Stop, Ask::Pause(true), Ask::Discard] {
        assert_eq!(g.ask(a), Answer::No(No::NothingRecording));
    }
    let mut silent = r.clone();
    silent.silent = true;
    b.store().save(&silent).unwrap();
    assert_eq!(g.ask(ask(Some(LOCAL))), Answer::No(No::Silent));
}

#[test]
fn a_window_hears_of_every_step() {
    let b = Bench::new();
    b.settings(Some(GOOGLE));
    let r = b.recording("Standup", State::Recorded);
    let mut g = b.start();
    let watcher = Line::to(&b.dir.path().join("line")).unwrap();
    let id = r.id.clone();
    let seen = std::thread::spawn(move || {
        let (mut steps, mut begun) = (Vec::new(), false);
        watcher
            .watch(|now| {
                begun |= !now.tasks.is_empty();
                steps.extend(now.tasks.iter().filter(|t| t.id == id).map(|t| t.step));
                !begun || !now.tasks.is_empty()
            })
            .unwrap();
        steps
    });
    std::thread::sleep(Duration::from_millis(100));
    g.transcribe(&r, None);
    let steps = seen.join().unwrap();
    let Some(Step::Writing { done, of }) = steps.last() else { panic!("{steps:?}") };
    assert!(done == of && *of > 0);
}

#[test]
fn a_call_takes_its_two_tracks_and_the_speech() {
    let s = Speed { hear: 90.0, write: 9.0 };
    assert_eq!(s.takes(90 * 60_000) / 60_000, 11);
}

/// A window that is open while Carbon is updated still says it the old way.
#[test]
fn a_window_of_the_version_before_is_understood() {
    let old: Ask = serde_json::from_str(r#"{"start":{"title":"Standup","room":true}}"#).unwrap();
    assert_eq!(old, Ask::Start { room: true, meeting: "Standup".into() });
    let old: Ask = serde_json::from_str(r#"{"title":{"id":"1","title":"Standup"}}"#).unwrap();
    assert_eq!(old, Ask::Title { id: "1".into(), title: "Standup".into(), meeting: None });
}
