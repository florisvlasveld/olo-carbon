//! Whether somebody's voice, learnt from one recording, is found in others,
//! with the real engine and models. For the measurements in
//! docs/MEASURED.md.
//!
//!     voices ENGINE MODELS LEARN.wav… -- TEST.wav…
//!
//! The sound is 16 kHz, 16 bits, one channel. It writes a line of JSON for
//! each voice that was learnt, for each of them in each test, and for the
//! turns in a test. `research/bench/voices.py` reads them.

use std::path::{Path, PathBuf};

use carbon_core::{
    engine::{Engine as _, Program, Stop},
    models::catalogue,
    sound::Writer,
    voice,
};

fn track(dir: &Path, wav: &Path) -> PathBuf {
    let bytes = std::fs::read(wav).unwrap();
    let data = bytes.windows(4).position(|w| w == b"data").expect("a WAV file") + 8;
    let sound: Vec<f32> = bytes[data..].as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect();
    let to = dir.join(wav.with_extension("opus").file_name().unwrap());
    let mut w = Writer::create(&to).unwrap();
    w.push(&sound).unwrap();
    w.finish().unwrap();
    to
}

fn main() {
    let a: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let mut parts = a.split(|p| p.as_os_str() == "--");
    let (Some([engine, models, learn @ ..]), Some(tests)) = (parts.next(), parts.next()) else { panic!("voices ENGINE MODELS LEARN.wav… -- TEST.wav…") };
    let dir = tempfile::tempdir_in("/var/tmp").unwrap();
    let h = &catalogue().helpers;
    let mut e = Program::at(engine.clone(), &Stop::default());
    let name = |p: &Path| p.file_stem().unwrap().to_string_lossy().into_owned();
    let mut known = Vec::new();
    for (i, wav) in learn.iter().chain(tests).enumerate() {
        let t = track(dir.path(), wav);
        let heard = e.hear(&t, &h.detector.at(models), &h.diarizer.at(models)).unwrap();
        let mut who: Vec<u32> = heard.turns.iter().map(|t| t.who).collect();
        who.sort_unstable();
        who.dedup();
        let whose: Vec<_> = who.iter().map(|w| voice::alone(&heard.turns, *w)).collect();
        let begun = std::time::Instant::now();
        let found = e.voices(&t, &h.voice.at(models), &whose).unwrap();
        let took = begun.elapsed().as_secs_f32();
        if i < learn.len() {
            let Some((me, share)) = voice::most(&heard.turns) else { continue };
            let i = who.iter().position(|w| *w == me).unwrap();
            println!("{}", serde_json::json!({ "learnt": name(wav), "share": share, "ms": whose[i].iter().map(|s| s.to - s.from).sum::<i64>() }));
            known.extend(found[i].clone().map(|v| (name(wav), v)));
            continue;
        }
        for (from, print) in &known {
            let scores: Vec<(u32, f32)> = who.iter().zip(&found).filter_map(|(w, v)| Some((*w, voice::alike(print, v.as_ref()?)))).collect();
            println!("{}", serde_json::json!({ "learnt": from, "in": name(wav), "took": took, "me": voice::mine(&scores), "scores": scores }));
        }
        println!("{}", serde_json::json!({ "in": name(wav), "turns": heard.turns }));
    }
}
