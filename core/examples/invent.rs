//! Fills a test desktop's own folders with invented meetings, for pictures
//! and window tests. It only does so where there is nothing yet.
//!
//!   invent [--local] [--google] [--second] [--trouble] [--room] [--voice]
//!
//! `--room`: the first meeting was in a room. `--voice`: the person's own
//! voice is known.

use carbon_core::{
    fault::Fault,
    models::catalogue,
    service::Speed,
    sound::Writer,
    store::{MIC, Recording, Settings, Spent, State, Store, THEM, stamp},
    talk::Word,
    transcript::{Line, Speaker, Transcript},
    voice::Voice,
};
use jiff::{Span, Zoned};

const TALK: [(&str, &str); 14] = [
    ("me", "Goedemorgen allemaal. Zullen we beginnen met the release, en daarna the hiring update?"),
    ("s1", "Yes. The release is on track. We hebben gisteren de laatste drie bugs gefixt, dus we can ship on Thursday."),
    ("s2", "Eén ding nog: de vertalingen voor het onboarding-scherm zijn nog niet binnen. I asked the agency twice."),
    ("me", "Wie kan daar achteraan? Anders gaan we live met the English copy en doen we de rest next week."),
    ("s1", "Ik bel ze vanmiddag."),
    ("s3", "And if they don't answer, I can do the Dutch strings myself. It's about forty lines."),
    ("me", "Perfect. Dan spreken we af: uiterlijk woensdag om twaalf uur beslissen we. Put it in the channel, please, so everybody can see it."),
    ("s2", "Doe ik."),
    ("s3", "On hiring: we have two candidates for the final round. The first one is on Monday, the other on Tuesday. Ik stuur jullie de cv's zo."),
    ("s1", "Leuk. Wie doet het technische gesprek?"),
    ("s3", "I was hoping you would, samen met iemand van het data-team."),
    ("s1", "Prima, maar niet op maandagochtend."),
    ("me", "Then that's settled. Nog iets anders? Nee? Dank jullie wel, tot morgen."),
    ("s2", "Tot morgen!"),
];

fn said(ms: i64, seed: usize) -> Vec<Line> {
    let mut at = 1_800;
    let mut out = Vec::new();
    for n in 0.. {
        let (who, text) = TALK[(n + seed) % TALK.len()];
        let mut from = at;
        let words: Vec<Word> = text
            .split(' ')
            .map(|w| {
                let to = from + 180 + 40 * w.len() as i64;
                let word = Word { text: w.into(), from, to };
                from = to + 60;
                word
            })
            .collect();
        if from >= ms {
            return out;
        }
        // (One place that no model could make words of.)
        let lost = n == 8;
        out.push(Line { who: who.into(), from: at, to: from, words: if lost { Vec::new() } else { words }, lost });
        at = from + 700;
    }
    out
}

fn names(three: [&str; 3]) -> Vec<Speaker> {
    let speaker = |(id, name): (&str, &str)| Speaker { id: id.into(), name: name.into() };
    [("me", "Me"), ("s1", three[0]), ("s2", three[1]), ("s3", three[2])].map(speaker).into()
}

/// A tone for every line, so that playing it can be heard and measured.
fn sound(store: &Store, r: &Recording, lines: &[Line]) {
    for (file, mine) in [(MIC, true), (THEM, false)] {
        let mut out = vec![0.0f32; carbon_core::samples(r.ms.min(120_000))];
        for l in lines.iter().filter(|l| (l.who == "me") == mine) {
            for i in carbon_core::samples(l.from)..carbon_core::samples(l.to).min(out.len()) {
                out[i] = (i as f32 * if mine { 0.08 } else { 0.12 }).sin() * 0.2;
            }
        }
        let mut w = Writer::create(&store.folder(&r.id).join(file)).expect("a track");
        w.push(&out).expect("a track");
        w.finish().expect("a track");
    }
}

/// What Google is paid for so much sound.
fn paid(at: i64, id: &str, ms: i64) -> Spent {
    let model = carbon_core::models::model("google-transcribe-1").expect("a model");
    Spent { at, id: id.into(), model: model.id.clone(), ms, dollars: model.cost(ms, false) }
}

fn main() {
    let has = |flag: &str| std::env::args().any(|a| a == flag);
    let store = Store::open().expect("a folder");
    assert!(store.recordings().is_empty() && store.settings() == Settings::default(), "there is something here already");
    let now = Zoned::now();
    let model = if has("--google") { "google-transcribe-1" } else { "cohere-transcribe-2.0-nano" };
    let settings = Settings {
        languages: vec!["nl".into(), "en".into()],
        model: (has("--google") || has("--local")).then(|| model.into()),
        google_project: has("--google").then(|| "example-project".into()),
        limit: has("--google").then_some(20.0),
        ..Settings::default()
    };
    store.save_settings(&settings).expect("settings");
    for (id, hear, write) in [("cohere-transcribe-2.0-nano", 45.0, 23.0), ("cohere-transcribe-2.0", 45.0, 6.1)] {
        store.save_speed(id, Some(Speed { hear, write })).expect("a speed");
    }
    if has("--voice") {
        let print = (0..256).map(|n| (n as f32).sin() / 11.3).collect();
        let known = Voice { model: catalogue().helpers.voice.file.clone(), made: now.timestamp().as_second() - 86_400, from: Some("Weekly Standup".into()), print };
        store.save_voice(Some(&known)).expect("a voice");
    }
    let meetings = [
        // Hours ago, minutes long, the title, in a room, the others.
        (2, 24, "Weekly Standup", false, ["Speaker 1", "Speaker 2", "Speaker 3"]),
        (5, 52, "Roadmap for the second quarter with the platform team", false, ["Sanne", "Tom", "Priya"]),
        (26, 31, "Koffie met Sanne", true, ["Sanne", "Speaker 2", "Speaker 3"]),
        (29, 90, "Architecture Review", false, ["Tom", "Priya", "Joost"]),
        (75, 45, "Interview: data engineer", false, ["Joost", "Candidate", "Priya"]),
        (99, 18, "1:1 Tom", false, ["Tom", "Speaker 2", "Speaker 3"]),
    ];
    for (n, (ago, long, title, room, others)) in meetings.into_iter().enumerate() {
        let at = now.checked_sub(Span::new().hours(ago)).expect("a time");
        let mut r = store.begin(&at, title, room, if n == 0 { ["Sanne de Wit", "Tom Bakker", "Priya Nair", "Joost Kramer"].map(String::from).to_vec() } else { Vec::new() }).expect("a recording");
        r.ms = long * 60_000 + 12_000;
        r.state = State::Recorded;
        let lines = said(r.ms, n);
        let cloud = n == 3 || has("--google");
        // (In a room nobody is "Me" by themselves.)
        let (mut lines, mut names) = (lines, names(others));
        if n == 0 && has("--room") {
            r.room = true;
            lines.iter_mut().filter(|l| l.who == "me").for_each(|l| l.who = "s4".into());
            names[0] = Speaker { id: "s4".into(), name: "Speaker 4".into() };
        }
        let t = Transcript::new(title, &stamp(&at), r.ms, if cloud { "Google Transcribe 1" } else { "Cohere Transcribe 2 Nano" }, &[], names, lines);
        if n == 1 && has("--trouble") {
            r.trouble = Some(Fault::LoginEnded);
            r.wants = Some(model.into());
        } else if n != 2 {
            store.save_transcript(&r.id, &t).expect("a transcript");
            (r.state, r.model, r.done) = (State::Done, Some(if cloud { "google-transcribe-1" } else { model }.into()), Some(at.timestamp().as_second() + long * 60 + 300));
            r.cost = if cloud { paid(0, "", r.ms * 17 / 10).dollars } else { 0.0 };
            r.silent = n >= 4;
            store.export(&mut r, &t).expect("a file");
        }
        if n == 0 && has("--second") {
            let second = Transcript { model: "Google Transcribe 1".into(), ..t.clone() };
            store.save_second(&r.id, &second).expect("a transcript");
            r.second = Some("google-transcribe-1".into());
        }
        store.save(&r).expect("a recording");
        if !r.silent {
            sound(&store, &r, &t.lines);
        }
    }
    if has("--google") {
        // (Paid for in the months before too, for meetings that are gone.)
        let there = store.recordings();
        for r in there.iter().filter(|r| r.state == State::Done) {
            let began: jiff::Timestamp = r.started.parse().expect("a time");
            store.spend(&paid(began.as_second() + r.ms / 1000 + 300, &r.id, r.ms * 17 / 10)).expect("what was spent");
        }
        for (ago, hours) in [(1, 14.2), (2, 22.5), (3, 9.1), (5, 17.8), (6, 4.4)] {
            let at = now.checked_sub(Span::new().months(ago)).expect("a time").timestamp().as_second();
            for n in 0..4 {
                store.spend(&paid(at - n * 86_400, &format!("gone-{ago}-{n}"), (hours * 900_000.0) as i64)).expect("what was spent");
            }
        }
    }
}
