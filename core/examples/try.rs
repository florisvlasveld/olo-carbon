//! Runs a WAV (mono, 16 kHz, 16 bits) through Carbon's own path: written
//! as a track, heard and written down by the engine. For measuring models,
//! with the scripts in `research/bench`.
//!
//!   try ENGINE DETECTOR MODEL|- DIARIZER|- SOUND.wav OUT [NAMES]
//!
//! NAMES is a file with a name or term on each line, for a model that takes them.
//! Writes OUT.txt (the words) and OUT.json (everything the engine said).

use std::{
    io::{BufRead as _, BufReader, Write as _},
    process::{Command, Stdio},
    time::Instant,
};

use carbon_core::{
    cut::{self, parts},
    sound::{Track, Writer},
    talk::{Ask, Say},
};

fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let names: Vec<String> = if a.len() == 7 { std::fs::read_to_string(a.pop().unwrap()).unwrap().lines().map(str::to_owned).collect() } else { Vec::new() };
    let [engine, detector, model, diarizer, wav, out] = &a[..] else { panic!("try ENGINE DETECTOR MODEL|- DIARIZER|- SOUND.wav OUT [NAMES]") };
    let sound: Vec<f32> = std::fs::read(wav).unwrap()[44..].as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect();
    let track = std::path::absolute(format!("{out}.opus")).unwrap();
    let _ = std::fs::remove_file(&track);
    let t = Instant::now();
    let mut w = Writer::create(&track).unwrap();
    w.push(&sound).unwrap();
    w.finish().unwrap();
    println!("track written in {:.1} s, {} kB, {:.0} s long", t.elapsed().as_secs_f32(), std::fs::metadata(&track).unwrap().len() / 1000, Track::open(&track).unwrap().ms() as f32 / 1000.0);

    let mut child = Command::new(engine).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let (mut to, from) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
    let mut lines = from.lines();
    let mut said = Vec::new();
    let mut ask = |to: &mut std::process::ChildStdin, ask: &Ask| {
        let t = Instant::now();
        writeln!(to, "{}", serde_json::to_string(ask).unwrap()).unwrap();
        let mut got = Vec::new();
        loop {
            let line = lines.next().expect("an answer").unwrap();
            let say: Say = serde_json::from_str(&line).unwrap();
            said.push(line);
            let more = matches!(say, Say::Words { .. });
            got.push(say);
            if !more {
                break;
            }
        }
        (got, t.elapsed().as_secs_f32())
    };
    let path = |s: &String| (s != "-").then(|| s.into());
    let (heard, took) = ask(&mut to, &Ask::Hear { track: track.clone(), detector: detector.into(), diarizer: path(diarizer) });
    let Say::Heard { ms, speech, turns } = &heard[0] else { panic!("{heard:?}") };
    println!("heard in {took:.1} s: {} stretches of speech, {} turns", speech.len(), turns.len());
    if let Some(model) = path(model) {
        let parts = parts(speech, *ms, cut::SHORT);
        let count = parts.len();
        let (got, took) = ask(&mut to, &Ask::Write { track, model, parts, names });
        let mut text = Vec::new();
        for s in &got {
            match s {
                // (They come in any order.)
                Say::Words { part, words, .. } => text.push((*part, words.iter().map(|w| w.text.clone()).collect::<Vec<_>>())),
                Say::Trouble(e) => println!("trouble: {e}"),
                _ => {}
            }
        }
        text.sort();
        let text: Vec<String> = text.into_iter().flat_map(|(_, words)| words).collect();
        println!("{count} parts, {} words in {took:.1} s, {:.1}x", text.len(), *ms as f32 / 1000.0 / took);
        std::fs::write(format!("{out}.txt"), text.join(" ")).unwrap();
    }
    drop(to);
    child.wait().unwrap();
    std::fs::write(format!("{out}.json"), said.join("\n")).unwrap();
}
