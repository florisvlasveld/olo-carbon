//! Which meeting it is now, from Datebook, the calendar for Olo, when that is
//! on this computer. It answers `datebook --print` from what it has on the
//! disk. What it says is about other people: it goes into the recording's own
//! file and nowhere else, not in a log either.

use std::{path::PathBuf, process::Command, time::Duration};

use jiff::{SignedDuration, Zoned};
use serde::Deserialize;

use crate::terms::output;

/// People come early.
const EARLY: SignedDuration = SignedDuration::from_mins(15);
const PATIENCE: Duration = Duration::from_secs(5);
const LONGEST: u64 = 8 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meeting {
    pub title: String,
    /// The others' names.
    pub guests: Vec<String>,
}

#[derive(Deserialize)]
struct Event {
    title: String,
    #[serde(default)]
    account: String,
    start: String,
    end: String,
    all_day: bool,
    #[serde(default)]
    place: String,
    #[serde(default)]
    reply: String,
    #[serde(default)]
    video: String,
    #[serde(default)]
    guests: Vec<Guest>,
}

#[derive(Deserialize)]
struct Guest {
    #[serde(default)]
    address: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    reply: String,
}

/// A name for someone the calendar only has an address of: "Mona Visser" for
/// mona.visser@example.com, and nothing for one that has no such form.
fn from_address(address: &str) -> Option<String> {
    let parts: Vec<&str> = address.split_once('@')?.0.split('.').collect();
    if parts.len() < 2 || !parts.iter().all(|p| p.chars().count() > 1 && p.chars().all(|c| c.is_alphabetic() || c == '-')) {
        return None;
    }
    let big = |p: &str| p.chars().take(1).flat_map(char::to_uppercase).chain(p.chars().skip(1)).collect::<String>();
    let name = |p: &&str| p.split('-').map(big).collect::<Vec<_>>().join("-");
    Some(parts.iter().map(name).collect::<Vec<_>>().join(" "))
}

impl Event {
    fn others(&self) -> impl Iterator<Item = &Guest> {
        // (A room is a guest too, there.)
        self.guests.iter().filter(|g| !g.address.eq_ignore_ascii_case(&self.account) && !g.address.ends_with("resource.calendar.google.com"))
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for g in self.others().filter(|g| g.reply != "no") {
            let name = g.name.split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some(n) = Some(name).filter(|n| !n.is_empty() && !n.contains('@')).or_else(|| from_address(&g.address)).filter(|n| !names.contains(n)) {
                names.push(n);
            }
        }
        names
    }
}

/// The meeting that a call, or people in a room, are most likely in: of those
/// that go on or begin soon, the one that began nearest to now.
fn choose(events: &[Event], now: &Zoned, room: bool) -> Option<Meeting> {
    let time = |t: &str| t.parse::<Zoned>().ok();
    let mut found: Vec<(bool, SignedDuration, &Event)> = Vec::new();
    for e in events.iter().filter(|e| !e.all_day && e.reply != "no") {
        let (Some(start), Some(end)) = (time(&e.start), time(&e.end)) else { continue };
        let with_others = e.others().next().is_some();
        // (Time blocked for oneself is no call.)
        let fits = if room { true } else { with_others || !e.video.is_empty() };
        if fits && start.duration_since(now) <= EARLY && *now < end {
            let likely = if room { with_others || !e.place.is_empty() } else { !e.video.is_empty() };
            found.push((!likely, start.duration_since(now).abs(), e));
        }
    }
    found.sort_by_key(|(unlikely, far, _)| (*unlikely, *far));
    let (_, _, e) = found.first()?;
    let title = e.title.split_whitespace().collect::<Vec<_>>().join(" ");
    (!title.is_empty()).then(|| Meeting { title, guests: e.names() })
}

/// Olo gives programs a PATH without the person's own folder, where Datebook
/// is.
fn program() -> Option<PathBuf> {
    let name = "datebook";
    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/bin").join(name));
    let path = std::env::var_os("PATH").unwrap_or_default();
    // (A test has a home of its own, and the person's PATH.)
    let rest = std::env::split_paths(&path).filter(|_| !cfg!(debug_assertions)).map(|d| d.join(name));
    home.into_iter().chain(rest).find(|p| p.is_file())
}

fn events() -> Option<Vec<Event>> {
    let mut c = Command::new(program()?);
    c.arg("--print");
    let text = output(c, PATIENCE, LONGEST).inspect_err(|why| tracing::info!("Datebook {why}")).ok()?;
    serde_json::from_slice(&text).map_err(|e| tracing::info!("Datebook's answer isn't understood, at column {}", e.column())).ok()
}

/// The meeting now, if there is a calendar and it has one. Takes a moment.
pub fn meeting(room: bool) -> Option<Meeting> {
    choose(&events()?, &Zoned::now(), room)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(title: &str, start: &str, end: &str, more: &str) -> String {
        format!(r#"{{"key":"k","title":"{title}","account":"me@example.com","calendar":"Work","start":"2026-12-28T{start}:00+01:00[Europe/Amsterdam]","end":"2026-12-28T{end}:00+01:00[Europe/Amsterdam]","all_day":false{more}}}"#)
    }

    fn at(time: &str, room: bool, events: &[String]) -> Option<Meeting> {
        let read: Vec<Event> = serde_json::from_str(&format!("[{}]", events.join(","))).unwrap();
        choose(&read, &format!("2026-12-28T{time}:00+01:00[Europe/Amsterdam]").parse().unwrap(), room)
    }

    const VIDEO: &str = r#","video":"https://meet.example/abc""#;

    #[test]
    fn the_meeting_that_began_nearest_to_now() {
        let day = [event("Standup", "10:00", "10:30", VIDEO), event("Review", "10:30", "11:30", VIDEO)];
        let title = |t| at(t, false, &day).map(|m| m.title);
        assert_eq!(title("09:40"), None);
        assert_eq!(title("09:50").as_deref(), Some("Standup"));
        assert_eq!(title("10:10").as_deref(), Some("Standup"));
        assert_eq!(title("10:28").as_deref(), Some("Review"));
        assert_eq!(title("11:29").as_deref(), Some("Review"));
        assert_eq!(title("11:30"), None);
    }

    #[test]
    fn blocked_time_and_what_was_declined_is_no_call() {
        let day = [event("Focus", "10:00", "12:00", ""), event("Party", "10:00", "11:00", &format!(r#"{VIDEO},"reply":"no""#))];
        assert_eq!(at("10:05", false, &day), None);
        assert_eq!(at("10:05", true, &day).unwrap().title, "Focus");
        let whole = event("Holiday", "10:00", "12:00", VIDEO).replace(r#""all_day":false"#, r#""all_day":true"#);
        assert_eq!(at("10:05", false, &[whole]), None);
    }

    #[test]
    fn the_others_have_names() {
        let guests = r#","guests":[{"address":"Me@example.com","name":"Myself","reply":"yes"},{"address":"mona@example.com","name":" Mona  Visser ","reply":"yes"},
            {"address":"piet.de.boer@example.com","name":"","reply":"waiting"},{"address":"anne-marie.smit@example.com","name":"","reply":"yes"},{"address":"j.2@example.com","name":"","reply":"yes"},{"address":"info@example.com","name":"","reply":"yes"},
            {"address":"late@example.com","name":"Late","reply":"no"},{"address":"c_1@resource.calendar.google.com","name":"Room 3","reply":"yes"}]"#;
        let m = at("10:05", false, &[event("Talk", "10:00", "11:00", guests)]).unwrap();
        assert_eq!(m.guests, ["Mona Visser", "Piet De Boer", "Anne-Marie Smit"]);
    }

    #[test]
    fn alone_with_a_room_is_no_call() {
        let guests = r#","guests":[{"address":"c_1@resource.calendar.google.com","name":"Room 3","reply":"yes"}]"#;
        assert_eq!(at("10:05", false, &[event("Think", "10:00", "11:00", guests)]), None);
    }
}
