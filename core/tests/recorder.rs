//! The recorder on a private PipeWire: `tools/sound-test` runs these. They
//! refuse to run on the person's own sound.

use std::{
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use carbon_core::{
    RATE,
    calendar::Meeting,
    calls::{Event, Seen, Use},
    models::catalogue,
    player::Player,
    recorder::{Recorder, Sources, Trouble, Which},
    sound::Track,
    standin::{Ear, listen, say},
    service::{Answer, Ask, Learning, Lesson, No, Service, Told, With, Word},
    store::{MIC, Settings, State, Store, THEM},
};

fn room() {
    let room = std::env::var("CARBON_ROOM").expect("run it with tools/sound-test");
    assert!(room.starts_with("/var/tmp/carbon-room.") && std::env::var_os("PULSE_SERVER").is_none());
    for (var, folder) in [("PULSE_RUNTIME_PATH", "/run/pulse"), ("XDG_RUNTIME_DIR", "/run"), ("PIPEWIRE_RUNTIME_DIR", "/run")] {
        assert_eq!(std::env::var(var).as_deref(), Ok(format!("{room}{folder}").as_str()));
    }
}

fn wav(path: &Path, sound: &[f32]) {
    let mut out = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    out.extend((RATE as u32).to_le_bytes());
    out.extend((RATE as u32 * 2).to_le_bytes());
    out.extend(b"\x02\0\x10\0data");
    out.extend((sound.len() as u32 * 2).to_le_bytes());
    out.extend(sound.iter().flat_map(|s| ((s * 32767.0) as i16).to_le_bytes()));
    let n = out.len() as u32 - 8;
    out[4..8].copy_from_slice(&n.to_le_bytes());
    std::fs::write(path, out).unwrap();
}

/// Plays words into one of the room's outputs, without waiting.
fn play(dir: &Path, to: &str, ms: i64, words: &[(i64, &str)]) -> std::process::Child {
    let file = dir.join(format!("{to}-{ms}-{}.wav", words.len()));
    wav(&file, &say(ms, words));
    Command::new("pw-cat").args(["--playback", "--target", to]).arg(&file).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
}

/// As a program such as Chrome plays: wherever the default output is.
fn play_default(dir: &Path, ms: i64, words: &[(i64, &str)]) -> std::process::Child {
    let file = dir.join(format!("default-{ms}-{}.wav", words.len()));
    wav(&file, &say(ms, words));
    Command::new("pw-cat").arg("--playback").arg(&file).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
}

fn pactl(args: &[&str]) -> String {
    let out = Command::new("pactl").args(args).output().unwrap();
    assert!(out.status.success(), "pactl {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

type Troubles = Arc<Mutex<Vec<Trouble>>>;

fn start(dir: &Path, computer: bool) -> (Recorder, Troubles) {
    let told = Troubles::default();
    let t = told.clone();
    (Recorder::start(dir, &Sources { mic: None, computer }, move |x| t.lock().unwrap().push(x)).unwrap(), told)
}

fn until(what: &str, seconds: u64, mut is: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(seconds);
    while !is() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn heard(dir: &Path, track: &str) -> Vec<(usize, i64)> {
    let track = Track::open(&dir.join(track)).unwrap();
    listen(&track.all().unwrap()).into_iter().map(|(w, s)| (w, s.from)).collect()
}

fn words(h: &[(usize, i64)]) -> Vec<usize> {
    h.iter().map(|h| h.0).collect()
}

#[test]
#[ignore = "live: tools/sound-test"]
fn both_sides_of_a_call_on_one_clock() {
    room();
    let dir = tempfile::tempdir_in("/var/tmp").unwrap();
    let (rec, told) = start(dir.path(), true);
    std::thread::sleep(Duration::from_millis(500));
    let mut a = play(dir.path(), "talk", 3000, &[(200, "goedemorgen"), (1200, "we"), (2200, "plan.")]);
    let mut b = play(dir.path(), "speakers", 3000, &[(700, "yes,"), (1700, "that"), (2600, "okay.")]);
    // (They take turns, so the levels do too.)
    let mut seen = [false; 2];
    until("a level on both", 3, || {
        seen = [0, 1].map(|i| seen[i] || rec.meter.levels()[i] > 0.3);
        seen == [true; 2]
    });
    a.wait().unwrap();
    b.wait().unwrap();
    let ms = rec.finish().unwrap();
    let (me, them) = (heard(dir.path(), MIC), heard(dir.path(), THEM));
    assert_eq!((words(&me), words(&them)), (vec![0, 1, 5], vec![6, 7, 11]));
    // Each track has its own distances right, and the two agree: both were
    // started at the same moment, give or take a program's start.
    let near = |a: i64, b: i64, by: i64| assert!((a - b).abs() <= by, "{a} is not {b}: {me:?} {them:?}");
    near(me[1].1 - me[0].1, 1000, 30);
    near(them[2].1 - them[0].1, 1900, 30);
    near(them[0].1 - me[0].1, 500, 150);
    for t in [MIC, THEM] {
        near(Track::open(&dir.path().join(t)).unwrap().ms(), ms, 50);
    }
    assert!(told.lock().unwrap().is_empty(), "{told:?}");
}

#[test]
#[ignore = "live: tools/sound-test"]
fn a_headset_that_connects_goes_on_the_same_track() {
    room();
    let dir = tempfile::tempdir_in("/var/tmp").unwrap();
    let (rec, _) = start(dir.path(), true);
    let mut p = play_default(dir.path(), 9000, &[(500, "yes,"), (1500, "that"), (7000, "works"), (8000, "me.")]);
    std::thread::sleep(Duration::from_millis(3000));
    // A new output appears and becomes the default, as when a headset
    // connects. The program's sound moves to it.
    let module = pactl(&["load-module", "module-null-sink", "sink_name=headset"]);
    pactl(&["set-default-sink", "headset"]);
    p.wait().unwrap();
    let ms = rec.finish().unwrap();
    pactl(&["set-default-sink", "speakers"]);
    pactl(&["unload-module", &module]);
    let them = heard(dir.path(), THEM);
    assert_eq!(words(&them), [6, 7, 8, 10], "{them:?} in {ms}");
    assert!((them[2].1 - them[0].1 - 6500).abs() < 200, "{them:?}");
}

#[test]
#[ignore = "live: tools/sound-test"]
fn a_pause_takes_no_time_and_records_nothing() {
    room();
    let dir = tempfile::tempdir_in("/var/tmp").unwrap();
    let (rec, _) = start(dir.path(), false);
    let mut p = play(dir.path(), "talk", 5000, &[(300, "goedemorgen"), (2300, "met"), (4300, "plan.")]);
    std::thread::sleep(Duration::from_millis(1500));
    rec.pause(true);
    std::thread::sleep(Duration::from_millis(2000));
    assert_eq!(rec.meter.levels(), [0.0, 0.0]);
    rec.pause(false);
    p.wait().unwrap();
    let ms = rec.finish().unwrap();
    let me = heard(dir.path(), MIC);
    assert_eq!(words(&me), [0, 5]);
    assert!((me[1].1 - me[0].1 - 2000).abs() < 300, "{me:?}");
    assert!((2800..4200).contains(&ms), "{ms}");
    assert!(!dir.path().join(THEM).exists());
}

#[test]
#[ignore = "live: tools/sound-test"]
fn a_sound_server_that_restarts_costs_only_that_time() {
    room();
    let dir = tempfile::tempdir_in("/var/tmp").unwrap();
    let (rec, told) = start(dir.path(), false);
    play(dir.path(), "talk", 1000, &[(300, "goedemorgen")]).wait().unwrap();
    // (Only its PulseAudio side: that is what is recorded from.)
    let pid = std::fs::read_to_string(std::env::var("CARBON_ROOM").unwrap() + "/pulse.pid").unwrap();
    assert!(Command::new("kill").arg(pid.trim()).status().unwrap().success());
    until("it is missed", 8, || told.lock().unwrap().contains(&Trouble::Lost(Which::Mic)));
    let mut server = Command::new("pipewire-pulse").stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    until("it is back", 10, || told.lock().unwrap().contains(&Trouble::Back(Which::Mic)));
    play(dir.path(), "talk", 1000, &[(300, "plan.")]).wait().unwrap();
    let ms = rec.finish().unwrap();
    let me = heard(dir.path(), MIC);
    let _ = server.kill();
    let _ = server.wait();
    assert_eq!(words(&me), [0, 5]);
    assert!((Track::open(&dir.path().join(MIC)).unwrap().ms() - ms).abs() < 50);
}

/// A microphone that brings nothing is told of, but not one that the person
/// muted after it was heard.
/// Another microphone in the room: what is played into it, it hears.
fn plug(name: &str) -> [String; 2] {
    let sink = pactl(&["load-module", "module-null-sink", &format!("sink_name={name}-in")]);
    let source = pactl(&["load-module", "module-remap-source", &format!("source_name={name}"), &format!("master={name}-in.monitor")]);
    [source, sink]
}

#[test]
#[ignore = "live: tools/sound-test"]
fn the_chosen_microphone_is_recorded_while_it_is_there() {
    room();
    let dir = tempfile::tempdir_in("/var/tmp").unwrap();
    let plugged = plug("desk-mic");
    let told = Troubles::default();
    let t = told.clone();
    let rec = Recorder::start(dir.path(), &Sources { mic: Some("desk-mic".into()), computer: false }, move |x| t.lock().unwrap().push(x)).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    // Both microphones hear something at once: one of them is recorded.
    let both = |at: i64, a: &str, b: &str| {
        let mut one = play(dir.path(), "desk-mic-in", at, &[(300, a)]);
        let mut two = play(dir.path(), "talk", at + 1, &[(300, b)]);
        one.wait().unwrap();
        two.wait().unwrap();
    };
    both(1500, "goedemorgen", "yes,");
    // Olo's own from here on, while it records.
    rec.microphone(None);
    std::thread::sleep(Duration::from_millis(600));
    both(1600, "we", "that");
    rec.microphone(Some("desk-mic".into()));
    std::thread::sleep(Duration::from_millis(600));
    both(1700, "plan.", "okay.");
    // It is unplugged: the other one stands in, and that is told.
    plugged.iter().for_each(|m| drop(pactl(&["unload-module", m])));
    rec.microphone(Some("desk-mic".into()));
    until("told that it isn't there", 5, || told.lock().unwrap().contains(&Trouble::Instead));
    std::thread::sleep(Duration::from_millis(600));
    play(dir.path(), "talk", 1500, &[(300, "works")]).wait().unwrap();
    let again = plug("desk-mic");
    rec.microphone(Some("desk-mic".into()));
    until("told that it is back", 5, || told.lock().unwrap().contains(&Trouble::Chosen));
    std::thread::sleep(Duration::from_millis(600));
    both(1800, "me.", "yes,");
    let ms = rec.finish().unwrap();
    again.iter().for_each(|m| drop(pactl(&["unload-module", m])));
    let me = heard(dir.path(), MIC);
    assert_eq!(words(&me), [0, 7, 5, 8, 10], "{me:?} {told:?}");
    assert_eq!(*told.lock().unwrap(), [Trouble::Instead, Trouble::Chosen]);
    assert!((Track::open(&dir.path().join(MIC)).unwrap().ms() - ms).abs() < 50);
}

#[test]
#[ignore = "live: tools/sound-test"]
fn a_silent_microphone_is_told_of() {
    room();
    let dir = tempfile::tempdir_in("/var/tmp").unwrap();
    let (_rec, told) = start(dir.path(), false);
    until("it is told", 25, || told.lock().unwrap().contains(&Trouble::Silent(Which::Mic)));
}

#[test]
#[ignore = "live: tools/sound-test"]
fn a_muted_microphone_isnt_told_of() {
    room();
    let dir = tempfile::tempdir_in("/var/tmp").unwrap();
    let (rec, told) = start(dir.path(), false);
    play(dir.path(), "talk", 1500, &[(200, "goedemorgen")]).wait().unwrap();
    pactl(&["set-source-mute", "@DEFAULT_SOURCE@", "1"]);
    std::thread::sleep(Duration::from_secs(19));
    assert_eq!(*told.lock().unwrap(), []);
    // It is heard again when it is on again.
    pactl(&["set-source-mute", "@DEFAULT_SOURCE@", "0"]);
    play(dir.path(), "talk", 1600, &[(200, "plan.")]).wait().unwrap();
    rec.finish().unwrap();
    assert_eq!(heard(dir.path(), MIC).len(), 2);
}

/// From the button to the file, with the sound of a call.
#[test]
#[ignore = "live: tools/sound-test"]
fn a_call_from_start_to_the_folder() {
    room();
    let dir = tempfile::tempdir_in("/var/tmp").unwrap();
    let store = Store::at(dir.path().join("data"), dir.path().join("config"), dir.path().join("Documents")).unwrap();
    store.save_settings(&Settings { model: Some("parakeet-ultra".into()), ..Settings::default() }).unwrap();
    let with = With {
        engine: Box::new(|_| Box::new(Ear::default())),
        fetch: Box::new(|d, folder, _, _| {
            std::fs::File::create(d.at(folder)).unwrap().set_len(d.bytes).unwrap();
            Ok(())
        }),
        ..With::default()
    };
    assert!(catalogue().models.iter().any(|m| m.id == "parakeet-ultra"));
    let (to, told) = std::sync::mpsc::channel();
    let to = Mutex::new(to);
    let service = Service::new(store.clone(), with, move |t| if t != Told::Idle { drop(to.lock().unwrap().send(t)) });
    let Answer::Done(Some(id)) = service.ask(Ask::Start { title: "Weekly Standup".into(), room: false, guests: vec!["Mona Visser".into()] }) else { panic!() };
    assert_eq!(store.recording(&id).unwrap().guests, ["Mona Visser"]);
    assert_eq!(service.ask(Ask::Start { title: String::new(), room: true, guests: Vec::new() }), Answer::No(No::Recording));
    assert_eq!(store.recording(&id).unwrap().state, State::Recording);
    let mut a = play(dir.path(), "talk", 2500, &[(200, "plan."), (1700, "goedemorgen")]);
    play(dir.path(), "speakers", 2500, &[(1000, "okay.")]).wait().unwrap();
    a.wait().unwrap();
    let live = service.now().live.unwrap();
    assert!(live.ms > 2000 && live.id == id && live.title == "Weekly Standup", "{live:?}");
    assert_eq!(service.ask(Ask::Stop), Answer::Done(Some(id.clone())));
    let end = Duration::from_secs(20);
    assert_eq!(told.recv_timeout(end).unwrap(), Told::Transcribed { id: id.clone(), lost: 0 });
    let file = store.recording(&id).unwrap().file.unwrap();
    let text = std::fs::read_to_string(dir.path().join(format!("Documents/Carbon/{file}.md"))).unwrap();
    assert!(text.ends_with("\nMe: plan.\n\nSpeaker 1: okay.\n\nMe: goedemorgen\n"), "{text}");
    // And one that isn't kept.
    let Answer::Done(Some(id)) = service.ask(Ask::Start { title: String::new(), room: true, guests: Vec::new() }) else { panic!() };
    assert_eq!(service.ask(Ask::Discard), Answer::Done(None));
    assert!(!store.folder(&id).exists() && service.idle());
}

/// A new version takes over as soon as the service is idle. Then the
/// recording is whole, and its transcript was asked for.
#[test]
#[ignore = "live: tools/sound-test"]
fn a_recording_that_ends_is_work_until_it_is_kept() {
    room();
    let dir = tempfile::tempdir_in("/var/tmp").unwrap();
    let store = Store::at(dir.path().join("data"), dir.path().join("config"), dir.path().join("Documents")).unwrap();
    let service = Service::new(store.clone(), With { meeting: Box::new(|_| None), ..With::default() }, |_| {});
    for _ in 0..5 {
        let (watched, seen) = (service.clone(), store.clone());
        let Answer::Done(Some(id)) = service.ask(Ask::Start { title: "Weekly Standup".into(), room: false, guests: Vec::new() }) else { panic!() };
        assert!(!service.idle());
        let of = id.clone();
        let watch = std::thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(20);
            while !watched.idle() {
                assert!(Instant::now() < end, "never idle");
                std::hint::spin_loop();
            }
            seen.recording(&of).unwrap().state
        });
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(service.ask(Ask::Stop), Answer::Done(Some(id)));
        assert_eq!(watch.join().unwrap(), State::Recorded);
    }
}

/// A call that comes back goes on in the same recording and the same
/// transcript. (That nobody pays twice for its beginning is in `job.rs`.)
#[test]
#[ignore = "live: tools/sound-test"]
fn a_call_that_comes_back_goes_on_in_its_recording() {
    room();
    let dir = tempfile::tempdir_in("/var/tmp").unwrap();
    let store = Store::at(dir.path().join("data"), dir.path().join("config"), dir.path().join("Documents")).unwrap();
    store.save_settings(&Settings { model: Some("parakeet-ultra".into()), ..Settings::default() }).unwrap();
    let with = With {
        engine: Box::new(|_| Box::new(Ear::default())),
        fetch: Box::new(|d, folder, _, _| {
            std::fs::File::create(d.at(folder)).unwrap().set_len(d.bytes).unwrap();
            Ok(())
        }),
        meeting: Box::new(|_| None),
        ..With::default()
    };
    let (to, told) = std::sync::mpsc::channel();
    let to = Mutex::new(to);
    let service = Service::new(store.clone(), with, move |t| if t != Told::Idle { drop(to.lock().unwrap().send(t)) });
    let end = Duration::from_secs(20);
    let Answer::Done(Some(id)) = service.ask(Ask::Start { title: "Weekly Standup".into(), room: false, guests: Vec::new() }) else { panic!() };
    play(dir.path(), "talk", 1800, &[(700, "goedemorgen")]).wait().unwrap();
    assert_eq!(service.ask(Ask::Stop), Answer::Done(Some(id.clone())));
    assert_eq!(told.recv_timeout(end).unwrap(), Told::Transcribed { id: id.clone(), lost: 0 });
    let first = store.recording(&id).unwrap();
    let name = first.file.clone().unwrap();
    service.ask(Ask::Name { id: id.clone(), speaker: "me".into(), name: "Floor".into() });

    // A program listens and is heard: a call.
    let words = service.notice().unwrap();
    let used = |stream| Use { stream, pid: Some(9), app: "Google Chrome".into() };
    words.send(Word::Seen(Some(Seen { listening: vec![used(1)], playing: vec![used(2)] }))).unwrap();
    let Told::Call(Event::Began { call, meeting: None, .. }) = told.recv_timeout(end).unwrap() else { panic!() };
    assert_eq!(service.earlier(None).unwrap().id, id);
    let other = Meeting { title: "Another".into(), guests: vec![] };
    assert_eq!(service.earlier(Some(&other)), None);
    words.send(Word::GoOn(call, id.clone())).unwrap();
    until("it records again", 5, || service.now().live.is_some_and(|l| l.id == id));
    assert_eq!(store.recording(&id).unwrap().state, State::Recording);
    assert!(store.transcript(&id).is_some(), "what was there stays until there is more");
    play(dir.path(), "speakers", 1500, &[(500, "okay.")]).wait().unwrap();
    assert!(service.now().live.unwrap().ms > first.ms + 1000);
    assert_eq!(service.ask(Ask::Stop), Answer::Done(Some(id.clone())));
    let told = loop {
        match told.recv_timeout(end).unwrap() {
            Told::Call(_) => {}
            t => break t,
        }
    };
    assert_eq!(told, Told::Transcribed { id: id.clone(), lost: 0 });
    let r = store.recording(&id).unwrap();
    assert!(r.state == State::Done && r.second.is_none() && !r.grown && r.ms > first.ms + 1400, "{r:?}");
    assert_eq!(store.recordings().len(), 1);
    // In the same file, and the name that was given is still there.
    assert_eq!(r.file.as_deref(), Some(name.as_str()));
    let text = std::fs::read_to_string(dir.path().join(format!("Documents/Carbon/{name}.md"))).unwrap();
    assert!(text.ends_with("\nFloor: goedemorgen\n\nSpeaker 1: okay.\n"), "{text}");
}

/// Both tracks are heard, from the moment asked for to the end.
#[test]
#[ignore = "live: tools/sound-test"]
fn somebody_speaks_to_have_their_voice_learnt() {
    room();
    let dir = tempfile::tempdir_in("/var/tmp").unwrap();
    let at = |s: &str| dir.path().join(s);
    let store = || Store::at(at("data"), at("config"), at("Documents")).unwrap();
    std::fs::create_dir_all(store().models()).unwrap();
    let h = &catalogue().helpers;
    for d in [&h.detector, &h.diarizer, &h.voice] {
        std::fs::File::create(d.at(&store().models())).unwrap().set_len(d.bytes).unwrap();
    }
    let with = With { engine: Box::new(|_| Box::new(Ear::default())), talk: 4_000, meeting: Box::new(|_| None), ..With::default() };
    let service = Service::new(store(), with, |_| {});
    let learn = || service.ask(Ask::Learn(Lesson::Talk));
    // They change their mind: nothing of what was said stays.
    assert!(matches!(learn(), Answer::Done(_)));
    until("somebody listens", 5, || matches!(service.now().learning, Some(Learning::Listening { .. })));
    assert!(!service.idle(), "an update would end it");
    service.ask(Ask::StopLearning);
    until("it stopped", 5, || service.now().learning.is_none());
    assert!(service.idle());
    assert!(!store().spoken().exists() && store().voice().is_none());
    assert!(matches!(learn(), Answer::Done(_)));
    until("somebody listens", 5, || matches!(service.now().learning, Some(Learning::Listening { ms, .. }) if ms > 0));
    let mut p = play(dir.path(), "talk", 3000, &[(100, "goedemorgen"), (600, "we"), (1100, "beginnen"), (1600, "met"), (2100, "het"), (2600, "plan.")]);
    until("a level", 5, || matches!(service.now().learning, Some(Learning::Listening { level, .. }) if level > 0.3));
    p.wait().unwrap();
    until("it is learnt", 10, || service.now().learning.is_none());
    let voice = store().voice().unwrap();
    assert_eq!((voice.from, voice.print), (None, vec![1.0, 0.0]));
    assert!(!store().spoken().exists());
}

#[test]
#[ignore = "live: tools/sound-test"]
fn a_recording_is_played_from_any_moment() {
    room();
    let dir = tempfile::tempdir_in("/var/tmp").unwrap();
    let write = |name: &str, words: &[(i64, &str)]| {
        let mut w = carbon_core::sound::Writer::create(&dir.path().join(name)).unwrap();
        w.push(&say(6000, words)).unwrap();
        w.finish().unwrap();
    };
    write(MIC, &[(500, "goedemorgen"), (3000, "plan.")]);
    write(THEM, &[(4000, "yes,"), (5000, "okay.")]);
    let heard_in = tempfile::tempdir_in("/var/tmp").unwrap();
    let (rec, _) = start(heard_in.path(), true);
    let player = Player::start(dir.path(), 2500).unwrap();
    until("it plays", 5, || player.at() > 3000);
    until("it is over", 10, || player.over());
    assert!((5900..=6100).contains(&player.at()), "{}", player.at());
    std::thread::sleep(Duration::from_millis(400));
    drop(player);
    rec.finish().unwrap();
    let them = heard(heard_in.path(), THEM);
    assert_eq!(words(&them), [5, 6, 11]);
    assert!((them[1].1 - them[0].1 - 1000).abs() < 40 && (them[2].1 - them[0].1 - 2000).abs() < 40, "{them:?}");
}
