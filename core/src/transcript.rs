//! A finished transcript: what the window shows, and what goes in the
//! folder for others to read.

use serde::{Deserialize, Serialize};

use crate::talk::Word;

/// The speaker that is the person themselves.
pub const ME: &str = "me";

/// The version of the JSON.
const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Speaker {
    pub id: String,
    pub name: String,
}

/// Someone's words up to the next person's, or a place where the words are
/// missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub who: String,
    pub from: i64,
    pub to: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<Word>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lost: bool,
}

impl Line {
    pub fn text(&self) -> String {
        self.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transcript {
    pub carbon: u32,
    pub title: String,
    /// When it began, as the clock on the wall had it: 2026-12-26T10:00:00+01:00.
    pub started: String,
    pub ms: i64,
    /// The model's name, for people.
    pub model: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invited: Vec<String>,
    pub speakers: Vec<Speaker>,
    pub lines: Vec<Line>,
}

/// 1:02:03, or 2:03 in the first hour.
pub fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

impl Transcript {
    pub fn new(title: &str, started: &str, ms: i64, model: &str, invited: &[String], speakers: Vec<Speaker>, lines: Vec<Line>) -> Transcript {
        Transcript { carbon: FORMAT, title: title.into(), started: started.into(), ms, model: model.into(), invited: invited.to_vec(), speakers, lines }
    }

    pub fn name<'a>(&'a self, who: &'a str) -> &'a str {
        self.speakers.iter().find(|s| s.id == who).map_or(who, |s| &s.name)
    }

    /// How much speech has no words.
    pub fn lost(&self) -> i64 {
        self.lines.iter().filter(|l| l.lost).map(|l| l.to - l.from).sum()
    }

    /// The text for the folder. A line is `Name: words`, as most
    /// others read them. Two lines of the same person become one paragraph,
    /// also when two numbers were given the same name.
    pub fn markdown(&self) -> String {
        // (A heading and a label must stay on their line.)
        let plain = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut out = format!("# {}\n\nDate: {} {}\nLength: {}\n", plain(&self.title), self.started.get(..10).unwrap_or(""), self.started.get(11..16).unwrap_or(""), clock(self.ms));
        if !self.invited.is_empty() {
            out += &format!("Invited: {}\n", self.invited.iter().map(|n| plain(n)).collect::<Vec<_>>().join(", "));
        }
        out += &format!("Transcribed with: {} (Carbon)\n", plain(&self.model));
        let mut last = None;
        for l in &self.lines {
            if l.lost {
                out += &format!("\n[{}: {} said something here that could not be transcribed, {} seconds]\n", clock(l.from), plain(self.name(&l.who)), (l.to - l.from + 500) / 1000);
                last = None;
                continue;
            }
            let name = plain(self.name(&l.who));
            if last.as_ref() == Some(&name) {
                out.pop();
                out += &format!(" {}\n", l.text());
            } else {
                out += &format!("\n{name}: {}\n", l.text());
                last = Some(name);
            }
        }
        out
    }
}

/// A title as part of a file's name.
pub fn file_name(started: &str, title: &str) -> String {
    let safe: String = title.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c }).collect();
    let mut safe = safe.split_whitespace().collect::<Vec<_>>().join(" ");
    // (255 bytes is what a file's name may have.)
    while safe.len() > 150 {
        safe.pop();
    }
    format!("{} {}{} {}", started.get(..10).unwrap_or(""), started.get(11..13).unwrap_or(""), started.get(14..16).unwrap_or(""), if safe.is_empty() { "Meeting" } else { safe.trim() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(who: &str, from: i64, text: &str) -> Line {
        let words = text.split(' ').map(|w| Word { from, to: from + 100, text: w.into() }).collect::<Vec<_>>();
        Line { who: who.into(), from, to: from + 2600, lost: text.is_empty(), words: if text.is_empty() { Vec::new() } else { words } }
    }

    fn sample() -> Transcript {
        let speakers = [("me", "Me"), ("1", "Speaker 1"), ("2", "Speaker 2")].map(|(id, name)| Speaker { id: id.into(), name: name.into() }).to_vec();
        let lines = vec![line("me", 0, "Goedemorgen allemaal."), line("1", 3000, "Good morning."), line("2", 6000, "Shall we start?"), line("me", 754_000, ""), line("me", 760_000, "Prima.")];
        Transcript::new("Weekly\nStandup", "2026-12-26T10:00:00+01:00", 3_725_000, "Google Transcribe 1", &["Ann Example".into()], speakers, lines)
    }

    #[test]
    fn the_text_is_as_vea_reads_it() {
        assert_eq!(
            sample().markdown(),
            "# Weekly Standup\n\nDate: 2026-12-26 10:00\nLength: 1:02:05\nInvited: Ann Example\nTranscribed with: Google Transcribe 1 (Carbon)\n\nMe: Goedemorgen allemaal.\n\nSpeaker 1: Good morning.\n\nSpeaker 2: Shall we start?\n\n[12:34: Me said something here that could not be transcribed, 3 seconds]\n\nMe: Prima.\n"
        );
    }

    #[test]
    fn two_numbers_with_one_name_are_one_person() {
        let mut t = sample();
        t.speakers[1].name = "Ann".into();
        t.speakers[2].name = "Ann".into();
        assert!(t.markdown().contains("\nAnn: Good morning. Shall we start?\n"));
    }

    #[test]
    fn the_json_comes_back_the_same() {
        let t = sample();
        assert_eq!(serde_json::from_str::<Transcript>(&serde_json::to_string(&t).unwrap()).unwrap(), t);
    }

    #[test]
    fn a_file_name_is_one_on_any_system() {
        assert_eq!(file_name("2026-12-26T10:05:00+01:00", "Q1 / plan: \"now?\""), "2026-12-26 1005 Q1 plan now");
        assert_eq!(file_name("2026-12-26T10:05:00+01:00", " ../ "), "2026-12-26 1005 ..");
        assert_eq!(file_name("2026-12-26T10:05:00+01:00", ""), "2026-12-26 1005 Meeting");
        assert!(file_name("2026-12-26T10:05:00+01:00", &"é".repeat(300)).len() < 200);
    }
}
