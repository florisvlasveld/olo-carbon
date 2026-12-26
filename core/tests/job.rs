//! Whole jobs, with test speech and stand-ins ([`carbon_core::standin`]).

use std::path::{Path, PathBuf};

use carbon_core::{
    cloud::{self, Cloud, Provider},
    engine::{Program, Stop},
    fault::Fault,
    fetch::fetch_from,
    google::Google,
    job::{Done, Job, Step, Writer, go_on, tidy},
    keys::Key,
    models::Download,
    sound,
    standin::{Ear, Fault as Goes, KEY, Standin, say},
    store::{MIC, Settings, THEM},
};
use sha2::Digest as _;

struct Bench {
    dir: tempfile::TempDir,
    server: Standin,
}

const LANGUAGES: [&str; 2] = ["nl", "en"];

impl Bench {
    /// A call: the person begins, someone answers, and after a long
    /// silence both say something more.
    fn call() -> Bench {
        let b = Bench { dir: tempfile::tempdir().unwrap(), server: Standin::start() };
        b.track(MIC, 40_000, &[(1000, "goedemorgen"), (1500, "we"), (2000, "beginnen"), (2500, "met"), (3000, "het"), (3500, "plan."), (31_000, "goedemorgen")]);
        b.track(THEM, 40_000, &[(5000, "yes,"), (5500, "that"), (6000, "works"), (6500, "for"), (7000, "me."), (33_000, "okay.")]);
        b
    }

    fn track(&self, name: &str, ms: i64, words: &[(i64, &str)]) {
        let path = self.dir.path().join(name);
        let _ = std::fs::remove_file(&path);
        let mut w = sound::Writer::create(&path).unwrap();
        w.push(&say(ms, words)).unwrap();
        w.finish().unwrap();
    }

    fn google(&self) -> Google {
        Google::at(&self.server, Standin::login(self.dir.path()), "a-project").unwrap()
    }

    /// One of those that know the person by a key.
    fn keyed(&self, who: Provider, key: &str) -> Box<dyn Cloud> {
        let s = Settings { azure_resource: Some("a-resource".into()), ..Settings::default() };
        cloud::at(Some(self.server.url()), who, &s, Key::new(key).unwrap()).unwrap()
    }

    /// What was asked for: the method and the path.
    fn asked(&self) -> Vec<String> {
        self.server.asked().iter().map(|a| format!("{} {}", a.method, a.path.split('?').next().unwrap())).collect()
    }

    fn run(&self, writer: Writer, ear: &mut Ear, sent: &mut i64) -> Result<Done, Fault> {
        self.stopped(writer, ear, sent, &Stop::default(), &mut |_| {})
    }

    fn stopped(&self, writer: Writer, ear: &mut Ear, sent: &mut i64, stop: &Stop, step: &mut dyn FnMut(Step)) -> Result<Done, Fault> {
        let job = Job {
            folder: self.dir.path(),
            tracks: &[(MIC, true), (THEM, false)],
            model: if matches!(writer, Writer::Local(_)) { "local" } else { "google" },
            writer,
            languages: &LANGUAGES.map(str::to_owned),
            names: &["Carbon".to_owned()],
            detector: PathBuf::new(),
            diarizer: PathBuf::new(),
            voice: None,
            stop: stop.clone(),
            waits: [0; 3],
        };
        job.run(ear, step, &mut |ms| *sent += ms)
    }

    /// The transcriptions the server was asked for: how long each was.
    fn heard(&self) -> Vec<i64> {
        self.server.asked().iter().filter(|a| a.ms > 0).map(|a| a.ms).collect()
    }
}

fn told(d: &Done) -> Vec<String> {
    d.lines.iter().map(|l| format!("{} {}: {}", l.from / 1000, l.who, if l.lost { "(lost)".into() } else { l.text() })).collect()
}

const CALL: [&str; 4] = ["1 me: goedemorgen we beginnen met het plan.", "5 1: yes, that works for me.", "31 me: goedemorgen", "33 1: okay."];

#[test]
fn a_local_model_writes_a_call() {
    let b = Bench::call();
    let mut steps = Vec::new();
    let mut sent = 0;
    let done = b.stopped(Writer::Local(Path::new("")), &mut Ear::default(), &mut sent, &Stop::default(), &mut |s| steps.push(s)).unwrap();
    assert_eq!(told(&done), CALL);
    assert_eq!((done.ms, sent), (40_000, 0));
    assert_eq!(done.speakers.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Me", "Speaker 1"]);
    assert_eq!(steps[..2], [Step::Hearing { track: 0, of: 2 }, Step::Hearing { track: 1, of: 2 }]);
    let Some(Step::Writing { done, of }) = steps.last() else { panic!("{steps:?}") };
    assert_eq!(done, of);
}

#[test]
fn google_writes_the_same_without_the_silence() {
    let b = Bench::call();
    let mut sent = 0;
    let done = b.run(Writer::Cloud(&b.google()), &mut Ear::default(), &mut sent).unwrap();
    assert_eq!(told(&done), CALL);
    // Of 80 seconds of sound, what is paid for.
    assert_eq!(b.heard().iter().sum::<i64>(), sent);
    assert!((9_000..11_000).contains(&sent), "{sent}");
    let asked = b.server.asked();
    assert_eq!(asked[1].config, serde_json::json!({"wordTimestamp": true, "mode": "VERBATIM", "languageCodes": ["nl-NL", "en-US"], "customVocabulary": ["Carbon"]}));
    assert!(asked[1].path.contains("/projects/a-project/locations/eu/"));
    // One sign-in for all of it.
    assert_eq!(asked.iter().filter(|a| a.path == "/token").count(), 1);
}

#[test]
fn words_have_the_time_they_were_said() {
    let b = Bench::call();
    for done in [b.run(Writer::Cloud(&b.google()), &mut Ear::default(), &mut 0).unwrap(), b.run(Writer::Local(Path::new("")), &mut Ear::default(), &mut 0).unwrap()] {
        let at = |line: usize, word: usize| done.lines[line].words[word].from;
        for (found, said) in [(at(0, 0), 1000), (at(0, 5), 3500), (at(1, 0), 5000), (at(2, 0), 31_000), (at(3, 0), 33_000)] {
            assert!((found - said).abs() <= 30, "{found}, and it was {said}");
        }
    }
}

#[test]
fn trouble_that_passes_is_waited_out() {
    for goes in [Goes::Drop, Goes::Cut, Goes::Status(503, "busy"), Goes::Status(429, "slow down")] {
        let b = Bench::call();
        b.server.fault(goes.clone());
        b.server.fault(goes.clone());
        assert_eq!(told(&b.run(Writer::Cloud(&b.google()), &mut Ear::default(), &mut 0).unwrap()), CALL, "{goes:?}");
    }
}

#[test]
fn trouble_that_stays_is_told() {
    let b = Bench::call();
    b.server.fault(Goes::Status(403, "the API is off"));
    assert_eq!(b.run(Writer::Cloud(&b.google()), &mut Ear::default(), &mut 0), Err(Fault::Refused(403, "the API is off".into())));
    b.server.fault(Goes::LoginEnded);
    assert_eq!(b.run(Writer::Cloud(&b.google()), &mut Ear::default(), &mut 0), Err(Fault::LoginEnded));
    for _ in 0..4 {
        b.server.fault(Goes::Status(500, "broken"));
    }
    assert_eq!(b.run(Writer::Cloud(&b.google()), &mut Ear::default(), &mut 0), Err(Fault::Later(None)));
}

#[test]
fn a_job_goes_on_where_it_broke_off_and_pays_once() {
    let b = Bench::call();
    let google = b.google();
    let mut sent = 0;
    // The microphone is written, and then the other track fails.
    let mut calls = 0;
    let stop = Stop::default();
    let broke = b.stopped(Writer::Cloud(&google), &mut Ear::default(), &mut sent, &stop, &mut |s| {
        if let Step::Writing { .. } = s {
            calls += 1;
            b.server.fault(Goes::Status(400, "no"));
        }
    });
    assert_eq!((broke, calls), (Err(Fault::Refused(400, "no".into())), 1));
    let before = b.heard().len();
    assert_eq!(told(&b.run(Writer::Cloud(&google), &mut Ear::default(), &mut sent).unwrap()), CALL);
    // The first track wasn't sent again. The refused part cost nothing.
    assert_eq!(b.heard().len() - before, 1);
    assert!((9_000..11_000).contains(&sent), "{sent}");
    // Another model starts over, and so does the same one once it is tidy.
    let mut ear = Ear::default();
    b.run(Writer::Local(Path::new("")), &mut ear, &mut 0).unwrap();
    assert_eq!(ear.wrote.len(), 4);
    tidy(b.dir.path());
    b.run(Writer::Local(Path::new("")), &mut ear, &mut 0).unwrap();
    assert_eq!(ear.wrote.len(), 8);
    // But not when the recording goes on: what was written is still good.
    tidy(b.dir.path());
    go_on(b.dir.path());
    b.run(Writer::Local(Path::new("")), &mut ear, &mut 0).unwrap();
    assert_eq!(ear.wrote.len(), 8);
}

#[test]
fn half_a_line_in_the_kept_words_is_passed_over() {
    let b = Bench::call();
    let mut ear = Ear { breaks: Some(2), ..Ear::default() };
    assert!(matches!(b.run(Writer::Local(Path::new("")), &mut ear, &mut 0), Err(Fault::Engine(_))));
    let kept = b.dir.path().join("parts.jsonl");
    let file = std::fs::read_to_string(&kept).unwrap();
    std::fs::write(&kept, &file[..file.len() - 20]).unwrap();
    assert_eq!(told(&b.run(Writer::Local(Path::new("")), &mut ear, &mut 0).unwrap()), CALL);
    // One was whole, so three were left.
    assert_eq!(ear.wrote.len(), 2 + 3);
}

/// A long word: 40 tones on end, so that leaving it out is a loss.
fn monologue(b: &Bench) {
    let long: Vec<(i64, &str)> = (0..8).map(|i| (10_000 + i * 300, "works")).collect();
    let mut words = vec![(5000, "yes,"), (5400, "that")];
    words.extend(long);
    words.push((13_000, "me."));
    b.track(THEM, 40_000, &words);
}

#[test]
fn speech_without_words_is_asked_for_again() {
    let b = Bench::call();
    monologue(&b);
    // Google leaves it out once: the second try brings it.
    b.server.fault(Goes::LeaveOut("goedemorgen"));
    b.server.fault(Goes::LeaveOut("works"));
    let done = b.run(Writer::Cloud(&b.google()), &mut Ear::default(), &mut 0).unwrap();
    assert!(told(&done).iter().any(|l| l.contains("works")), "{:?}", told(&done));
    assert!(done.lines.iter().all(|l| !l.lost));
}

#[test]
fn speech_that_stays_without_words_is_marked() {
    let b = Bench::call();
    monologue(&b);
    let mut ear = Ear { deaf: Some(("works", 99)), ..Ear::default() };
    let done = b.run(Writer::Local(Path::new("")), &mut ear, &mut 0).unwrap();
    assert_eq!(told(&done)[1..4], ["5 1: yes, that", "10 1: (lost)", "13 1: me."]);
}

#[test]
fn stopping_stops() {
    let b = Bench::call();
    let stop = Stop::default();
    let end = stop.clone();
    let done = b.stopped(Writer::Cloud(&b.google()), &mut Ear::default(), &mut 0, &stop, &mut |s| {
        if let Step::Writing { .. } = s {
            end.stop();
        }
    });
    assert_eq!(done, Err(Fault::Stopped));
    assert_eq!(b.heard().len(), 1);
}

/// A program that isn't there, one that ends, one that talks nonsense and
/// one that is stopped while it is busy.
#[test]
fn an_engine_that_fails_says_how() {
    use carbon_core::engine::Engine as _;
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let program = |n: &str, body: &str| {
        let p = dir.path().join(n);
        std::fs::write(&p, format!("#!/bin/sh\nread line\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    };
    let ask = |p: PathBuf, stop: &Stop| {
        // (A script just written can still be open in another test's child.)
        for _ in 0..50 {
            match Program::at(p.clone(), stop).hear(Path::new("a"), Path::new("b"), Path::new("c")) {
                Err(Fault::Engine(e)) if e.contains("busy") => std::thread::sleep(std::time::Duration::from_millis(20)),
                Err(f) => return f,
                Ok(h) => panic!("{h:?}"),
            }
        }
        panic!("busy")
    };
    let says = |p: PathBuf| ask(p, &Stop::default()).to_string();
    assert!(says(dir.path().join("none")).contains("can't be started"));
    assert!(says(program("ends", "exit 3")).contains("code 3"));
    assert!(says(program("killed", "kill -9 $$")).contains("memory"));
    assert!(says(program("nonsense", "echo hello")).contains("can't be read"));
    assert!(says(program("trouble", r#"echo '{"trouble":"no such model"}'"#)).contains("no such model"));
    let stop = Stop::default();
    let end = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        end.stop();
    });
    let t = std::time::Instant::now();
    assert_eq!(ask(program("busy", "exec sleep 20"), &stop), Fault::Stopped);
    assert!(t.elapsed().as_secs() < 5);
}

#[test]
fn a_model_is_fetched_whole_or_not_at_all() {
    let server = Standin::start();
    let dir = tempfile::tempdir().unwrap();
    let contents: Vec<u8> = (0..3_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    server.file("m.gguf", contents.clone());
    let sum = |b: &[u8]| sha2::Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>();
    let what = Download { url: String::new(), file: "m.gguf".into(), bytes: contents.len() as u64, sha256: sum(&contents) };
    let from = format!("{}/m.gguf", server.url());
    // It breaks off halfway, and goes on from there.
    server.fault(Goes::Cut);
    let mut told = Vec::new();
    fetch_from(&from, &what, dir.path(), &Stop::default(), &mut |n| told.push(n)).unwrap();
    assert_eq!(std::fs::read(what.at(dir.path())).unwrap(), contents);
    assert!(what.there(dir.path()) && told.is_sorted());
    assert_eq!(server.asked()[1].range.as_deref(), Some("bytes=1500000-"));
    // Something else under that name isn't taken.
    let other = Download { sha256: sum(b"other"), file: "m.gguf".into(), ..what };
    let empty = tempfile::tempdir().unwrap();
    assert!(matches!(fetch_from(&from, &other, empty.path(), &Stop::default(), &mut |_| {}), Err(Fault::NoModel(_))));
    assert_eq!(std::fs::read_dir(empty.path()).unwrap().count(), 0);
}

/// The providers with a key.
const KEYED: [Provider; 4] = [Provider::Assemblyai, Provider::Azure, Provider::Deepgram, Provider::Elevenlabs];

#[test]
fn every_provider_writes_the_same() {
    for who in KEYED {
        let b = Bench::call();
        let cloud = b.keyed(who, KEY);
        assert_eq!(cloud.check(), Ok(()), "{who:?}");
        assert!(b.heard().is_empty(), "no sound is sent to check a key");
        let mut sent = 0;
        let done = b.run(Writer::Cloud(&*cloud), &mut Ear::default(), &mut sent).unwrap();
        assert_eq!(told(&done), CALL, "{who:?}");
        assert_eq!(b.heard().iter().sum::<i64>(), sent, "{who:?}");
        assert!((done.lines[3].words[0].from - 33_000).abs() <= 30, "{who:?}");
    }
}

/// What each of them is told, and above all that it may not train.
#[test]
fn a_provider_is_told_what_it_may_do() {
    let config = |who: Provider| {
        let b = Bench::call();
        b.run(Writer::Cloud(&*b.keyed(who, KEY)), &mut Ear::default(), &mut 0).unwrap();
        (b.asked(), b.server.asked().into_iter().map(|a| a.config).find(|c| c.as_object().is_some_and(|c| !c.is_empty())).unwrap())
    };
    let (asked, deepgram) = config(Provider::Deepgram);
    assert_eq!(deepgram, serde_json::json!({"model": "nova-3", "language": "multi", "smart_format": "true", "mip_opt_out": "true", "language_hint": ["nl", "en"], "keyterm": "Carbon"}));
    assert_eq!(asked, ["POST /v1/listen"; 2]);
    let (asked, azure) = config(Provider::Azure);
    assert_eq!(azure["phraseList"]["phrases"], serde_json::json!(["Carbon"]));
    assert_eq!(azure["enhancedMode"]["modelOptions"], serde_json::json!({"timestamps": "word", "transcribeStyle": "verbatim"}));
    assert_eq!(asked, ["POST /speechtotext/transcriptions:transcribe"; 2]);
    // These two keep a transcript, so it is deleted.
    let (asked, elevenlabs) = config(Provider::Elevenlabs);
    assert_eq!((&elevenlabs["language_code"], &elevenlabs["secondary_language_codes"], &elevenlabs["keyterms"]), (&"nl".into(), &"en".into(), &"Carbon".into()));
    assert_eq!(asked[..2], ["POST /v1/speech-to-text", "DELETE /v1/speech-to-text/transcripts/a-transcript"]);
    let (asked, assemblyai) = config(Provider::Assemblyai);
    assert_eq!((&assemblyai["language_codes"], &assemblyai["keyterms_prompt"]), (&serde_json::json!(["nl", "en"]), &serde_json::json!(["Carbon"])));
    let get = "GET /v2/transcript/a-transcript";
    assert_eq!(asked[..6], ["POST /v2/upload", "POST /v2/transcript", get, get, get, "DELETE /v2/transcript/a-transcript"]);
    assert_eq!(asked.len(), 12);
}

#[test]
fn trouble_with_a_key_is_told() {
    // (Side by side: each has a server of its own.)
    let each = |who: Provider| {
        let b = Bench::call();
        let wrong = b.keyed(who, "another-key");
        assert_eq!(wrong.check(), Err(Fault::BadKey(who)));
        assert_eq!(b.run(Writer::Cloud(&*wrong), &mut Ear::default(), &mut 0), Err(Fault::BadKey(who)));
        let cloud = b.keyed(who, KEY);
        b.server.fault(Goes::Status(402, "pay first"));
        assert_eq!(b.run(Writer::Cloud(&*cloud), &mut Ear::default(), &mut 0), Err(Fault::NoCredit(who)));
        b.server.fault(Goes::Status(400, "not this"));
        assert_eq!(b.run(Writer::Cloud(&*cloud), &mut Ear::default(), &mut 0), Err(Fault::Declined(who, 400, "not this".into())));
        for goes in [Goes::Drop, Goes::Cut, Goes::Status(503, "busy")] {
            let b = Bench::call();
            b.server.fault(goes.clone());
            assert_eq!(told(&b.run(Writer::Cloud(&*b.keyed(who, KEY)), &mut Ear::default(), &mut 0).unwrap()), CALL, "{who:?} {goes:?}");
        }
    };
    std::thread::scope(|s| KEYED.map(|who| s.spawn(move || each(who))).into_iter().for_each(|t| t.join().unwrap()));
}

/// The sound is with the provider and paid for. Trouble while Carbon waits
/// for the words, or deletes them there, doesn't send it again.
#[test]
fn waiting_for_a_transcript_never_sends_the_sound_twice() {
    let b = Bench::call();
    for goes in [Goes::Drop, Goes::Cut, Goes::Status(500, "broken"), Goes::Status(429, "slow down")] {
        b.server.fault(Goes::At("GET /v2/transcript/", Box::new(goes)));
    }
    b.server.fault(Goes::At("DELETE /v2/", Box::new(Goes::Drop)));
    let cloud = b.keyed(Provider::Assemblyai, KEY);
    assert_eq!(told(&b.run(Writer::Cloud(&*cloud), &mut Ear::default(), &mut 0).unwrap()), CALL);
    assert_eq!(b.heard().len(), 2);
    // (Once in vain.)
    assert_eq!(b.asked().iter().filter(|a| a.starts_with("DELETE")).count(), 3);
    // However long the trouble lasts: the next try asks for the same one.
    let b = Bench::call();
    for _ in 0..25 {
        b.server.fault(Goes::At("GET /v2/transcript/", Box::new(Goes::Status(503, "busy"))));
    }
    let cloud = b.keyed(Provider::Assemblyai, KEY);
    assert_eq!(told(&b.run(Writer::Cloud(&*cloud), &mut Ear::default(), &mut 0).unwrap()), CALL);
    assert_eq!(b.heard().len(), 2);
    // When it never ends, what is there is deleted when Carbon gives up.
    let b = Bench::call();
    for _ in 0..44 {
        b.server.fault(Goes::At("GET /v2/transcript/", Box::new(Goes::Status(503, "busy"))));
    }
    let cloud = b.keyed(Provider::Assemblyai, KEY);
    assert_eq!(b.run(Writer::Cloud(&*cloud), &mut Ear::default(), &mut 0), Err(Fault::Later(None)));
    drop(cloud);
    assert_eq!((b.heard().len(), b.asked().last().unwrap().as_str()), (1, "DELETE /v2/transcript/a-transcript"));
    // The other way round, a transcript that can't be deleted is still one.
    let b = Bench::call();
    b.server.fault(Goes::At("DELETE", Box::new(Goes::Status(403, "not with this key"))));
    b.server.fault(Goes::At("DELETE", Box::new(Goes::Status(403, "not with this key"))));
    assert_eq!(told(&b.run(Writer::Cloud(&*b.keyed(Provider::Elevenlabs, KEY)), &mut Ear::default(), &mut 0).unwrap()), CALL);
}

#[test]
fn what_was_sent_is_deleted_when_carbon_stops() {
    let b = Bench::call();
    let cloud = b.keyed(Provider::Assemblyai, KEY);
    let stop = Stop::default();
    std::thread::scope(|s| {
        b.server.fault(Goes::At("GET /v2/transcript/", Box::new(Goes::Slow(500))));
        s.spawn(|| {
            while !b.asked().iter().any(|a| a.starts_with("GET")) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            stop.stop();
        });
        assert_eq!(b.stopped(Writer::Cloud(&*cloud), &mut Ear::default(), &mut 0, &stop, &mut |_| {}), Err(Fault::Stopped));
    });
    assert_eq!(b.asked().last().unwrap(), "DELETE /v2/transcript/a-transcript");
    assert_eq!(b.heard().len(), 1);
}
