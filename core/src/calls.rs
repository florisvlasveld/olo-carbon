//! Notices calls: a program that listens to the microphone, and that is
//! heard. What follows from that is for [`Calls`] to say, which knows no
//! clock and no sound server; [`watch`] looks at the one there is.
//!
//! What Chrome does, seen on 26 December 2026: muting in the page leaves its
//! listening stream open. A page can also let go of the microphone while the
//! call goes on; then the stream the others are heard through stays. When the
//! person hangs up, both go within a tenth of a second. So a call is over
//! when both are gone, and never because of the microphone alone.

use std::{
    collections::HashMap,
    ffi::CString,
    io::BufReader,
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

use pulseaudio::protocol::{self, Command, CommandReply, Prop, Props, ProtocolError, SubscriptionMask};

use crate::{calendar::Meeting, player};

/// It listens this long before it can be a call: a page that only looks
/// which microphones there are lets go at once.
pub const SHORT: Duration = Duration::from_secs(5);
/// What was heard so long before the program listened isn't the call: music
/// in another tab.
const BEFORE: Duration = Duration::from_secs(60);
/// A program that takes another microphone lets go of the first for a
/// moment.
const SETTLED: Duration = Duration::from_secs(2);
/// Seconds the person has to say that the recording must go on.
const COUNTDOWN: u8 = 10;
/// The microphone was let go of, and the program is still heard: muted in
/// some page, or the call is over and a video plays. Nobody can tell, so
/// after this the person is asked.
const UNSURE: Duration = Duration::from_secs(90);

/// A stream of a program at the sound server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Use {
    pub stream: u32,
    pub pid: Option<u32>,
    /// "Google Chrome"
    pub app: String,
}

/// Who listens to a microphone and who is heard at a moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    pub listening: Vec<Use>,
    pub playing: Vec<Use>,
}

/// The recording that is going on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recorded<'a> {
    pub id: &'a str,
    /// People in a room: no call can end it.
    pub room: bool,
    /// The call it was started from.
    pub call: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A call began, and nothing is recorded: the person is asked.
    Began { call: u64, app: String, meeting: Option<Meeting> },
    /// There is nothing to ask about this call any more.
    Left { call: u64 },
    /// The recorded call is over. The recording stops in so many seconds.
    Ending { left: u8 },
    /// The recorded call may be over, or not. The recording goes on.
    Unsure,
    /// It was over, and the program listens again: the same call, or the
    /// next one. The recording goes on.
    Again,
    /// Nothing is unclear about the recorded call any more.
    Clear,
    /// The recording is to be stopped now.
    Over,
}

#[derive(Debug)]
struct Call {
    key: u64,
    pid: Option<u32>,
    app: String,
    since: Instant,
    /// Since when it doesn't listen.
    gone: Option<Instant>,
    /// What it is heard through.
    heard: Vec<u32>,
    asked: bool,
    /// The person said no, or recorded it: it isn't asked about again.
    answered: bool,
    /// What the calendar says, once somebody looked.
    meeting: Option<Option<Meeting>>,
    /// The sound server was away: that a stream is gone says nothing.
    shaken: bool,
}

impl Call {
    fn has(&self, u: &Use) -> bool {
        match (self.pid, u.pid) {
            (Some(a), Some(b)) => a == b,
            _ => self.app == u.app,
        }
    }
}

/// What stands about the end of the recorded call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    None,
    Ending { at: Instant, left: u8 },
    Unsure,
    Again,
}

#[derive(Debug)]
pub struct Calls {
    calls: Vec<Call>,
    keys: u64,
    /// Since when each playing stream is there.
    playing: HashMap<u32, Instant>,
    /// The recording, and the call that ends it.
    recording: Option<String>,
    follows: Option<u64>,
    end: End,
}

impl Default for Calls {
    fn default() -> Calls {
        Calls { calls: Vec::new(), keys: 0, playing: HashMap::new(), recording: None, follows: None, end: End::None }
    }
}

impl Calls {
    /// What follows from what is seen now (none: there is no sound server).
    /// `ask`: whether the person wants to be asked. `meeting` looks in the
    /// calendar, which takes a moment, so only when it matters.
    pub fn step(&mut self, now: Instant, seen: Option<&Seen>, recorded: Option<Recorded>, ask: bool, meeting: &mut dyn FnMut() -> Option<Meeting>) -> Vec<Event> {
        let mut out = Vec::new();
        self.recorded(recorded, &mut out);
        let Some(seen) = seen else {
            for c in &mut self.calls {
                c.shaken = true;
            }
            self.playing.clear();
            return out;
        };
        self.playing.retain(|s, _| seen.playing.iter().any(|u| u.stream == *s));
        for u in &seen.playing {
            self.playing.entry(u.stream).or_insert(now);
        }
        self.uses(now, seen, &mut out);
        if recorded.is_some_and(|r| !r.room) {
            self.follow(now, &mut out);
        } else if recorded.is_none() {
            for c in &mut self.calls {
                if !ask {
                    if std::mem::take(&mut c.asked) {
                        out.push(Event::Left { call: c.key });
                    }
                } else if !c.asked && !c.answered && c.gone.is_none() && now - c.since >= SHORT {
                    let known = c.meeting.get_or_insert_with(&mut *meeting).clone();
                    if known.is_some() || !c.heard.is_empty() {
                        c.asked = true;
                        out.push(Event::Began { call: c.key, app: c.app.clone(), meeting: known });
                    }
                }
            }
        }
        out
    }

    /// Another recording than before, or none any more.
    fn recorded(&mut self, recorded: Option<Recorded>, out: &mut Vec<Event>) {
        if self.recording.as_deref() == recorded.map(|r| r.id) {
            return;
        }
        self.recording = recorded.map(|r| r.id.to_owned());
        self.follows = None;
        self.clear(out);
        if let Some(r) = recorded {
            for c in &mut self.calls {
                if std::mem::take(&mut c.asked) {
                    out.push(Event::Left { call: c.key });
                }
                if r.call == Some(c.key) {
                    c.answered = true;
                    self.follows = r.call;
                }
            }
        }
    }

    fn clear(&mut self, out: &mut Vec<Event>) {
        if std::mem::replace(&mut self.end, End::None) != End::None {
            out.push(Event::Clear);
        }
    }

    /// Who listens now, who came and who went.
    fn uses(&mut self, now: Instant, seen: &Seen, out: &mut Vec<Event>) {
        for u in &seen.listening {
            if !self.calls.iter().any(|c| c.has(u)) {
                self.keys += 1;
                self.calls.push(Call { key: self.keys, pid: u.pid, app: u.app.clone(), since: now, gone: None, heard: Vec::new(), asked: false, answered: false, meeting: None, shaken: false });
            }
        }
        for c in &mut self.calls {
            let mine: Vec<u32> = seen.playing.iter().filter(|u| c.has(u) && self.playing[&u.stream] + BEFORE >= c.since).map(|u| u.stream).collect();
            if seen.listening.iter().any(|u| c.has(u)) {
                (c.gone, c.shaken, c.heard) = (None, false, mine);
            } else {
                c.gone.get_or_insert(now);
                // (What it plays from now on isn't the call.)
                c.heard.retain(|s| mine.contains(s));
            }
        }
        let follows = self.follows;
        self.calls.retain(|c| {
            let over = c.heard.is_empty() && !c.shaken && c.gone.is_some_and(|g| now - g >= SETTLED);
            if over && c.asked {
                out.push(Event::Left { call: c.key });
            }
            !over || Some(c.key) == follows
        });
    }

    /// Whether the recording ends with a call, and that one is over.
    fn follow(&mut self, now: Instant, out: &mut Vec<Event>) {
        if self.follows.is_none() {
            // It was started by hand: the call that is heard, or else any,
            // and rather one that the person didn't say no to.
            let mut found: Vec<&mut Call> = self.calls.iter_mut().filter(|c| c.gone.is_none() && now - c.since >= SHORT).collect();
            found.sort_by_key(|c| (c.heard.is_empty(), c.answered));
            let Some(c) = found.into_iter().next() else { return };
            c.answered = true;
            self.follows = Some(c.key);
        }
        let Some(c) = self.calls.iter().find(|c| Some(c.key) == self.follows) else { return };
        let Some(gone) = c.gone else {
            match self.end {
                End::Ending { .. } => {
                    self.end = End::Again;
                    out.push(Event::Again);
                }
                End::Unsure => self.clear(out),
                End::None | End::Again => {}
            }
            return;
        };
        if !c.heard.is_empty() || c.shaken {
            if now - gone >= UNSURE && !matches!(self.end, End::Unsure) {
                self.end = End::Unsure;
                out.push(Event::Unsure);
            }
            return;
        }
        match self.end {
            End::Ending { at, .. } if now >= at => {
                self.end = End::None;
                self.calls.retain(|c| Some(c.key) != self.follows);
                self.follows = None;
                out.push(Event::Over);
            }
            End::Ending { at, left } => {
                let new = (at - now).as_millis().div_ceil(1000) as u8;
                if new != left {
                    self.end = End::Ending { at, left: new };
                    out.push(Event::Ending { left: new });
                }
            }
            _ if now - gone >= SETTLED => {
                self.end = End::Ending { at: now + Duration::from_secs(COUNTDOWN.into()), left: COUNTDOWN };
                out.push(Event::Ending { left: COUNTDOWN });
            }
            _ => {}
        }
    }

    /// The person doesn't want this call recorded.
    pub fn no(&mut self, call: u64) {
        if let Some(c) = self.calls.iter_mut().find(|c| c.key == call) {
            (c.asked, c.answered) = (false, true);
        }
    }

    /// The person wants the recording to go on, or says that it is still the
    /// same call.
    pub fn keep(&mut self) {
        if let End::Ending { .. } = self.end {
            // Nothing ends it now but another call that ends.
            self.calls.retain(|c| Some(c.key) != self.follows);
            self.follows = None;
        }
        // (An Unsure stays: it isn't asked twice.)
        if self.end != End::Unsure {
            self.end = End::None;
        }
    }

    /// What the calendar said about a call that is going on. The outer none:
    /// there is no such call any more.
    pub fn meeting(&self, call: u64) -> Option<Option<Meeting>> {
        self.calls.iter().find(|c| c.key == call).map(|c| c.meeting.clone().flatten())
    }

    /// The recorded call turned out to be another one: which it is, and
    /// nothing is known about it yet.
    pub fn another(&mut self) -> Option<u64> {
        let c = self.calls.iter_mut().find(|c| Some(c.key) == self.follows)?;
        c.meeting = None;
        Some(c.key)
    }

    pub fn know(&mut self, call: u64, meeting: Option<Meeting>) {
        if let Some(c) = self.calls.iter_mut().find(|c| c.key == call) {
            c.meeting = Some(meeting);
        }
    }

    /// When to look again if nothing happens before.
    pub fn next(&self, now: Instant) -> Option<Instant> {
        let calls = self.calls.iter().filter_map(|c| match c.gone {
            None => Some(c.since + SHORT),
            Some(g) if !c.heard.is_empty() || c.shaken => (Some(c.key) == self.follows).then_some(g + UNSURE),
            Some(g) => Some(g + SETTLED),
        });
        let end = match self.end {
            End::Ending { at, left } => Some(at - Duration::from_secs(u64::from(left) - 1)),
            _ => None,
        };
        calls.chain(end).filter(|t| *t > now).min()
    }
}

// The sound server.

type Result<T> = std::result::Result<T, ProtocolError>;

struct Conn {
    line: BufReader<UnixStream>,
    version: u16,
    turn: u32,
}

impl Conn {
    fn new() -> Result<Conn> {
        let place = player::socket().ok_or_else(|| ProtocolError::Invalid("no sound server".into()))?;
        let line = UnixStream::connect(place)?;
        line.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut c = Conn { line: BufReader::new(line), version: protocol::MAX_VERSION, turn: 0 };
        let auth = protocol::AuthParams { version: protocol::MAX_VERSION, supports_shm: false, supports_memfd: false, cookie: player::cookie() };
        let reply: protocol::AuthReply = c.ask(&Command::Auth(auth))?;
        c.version = protocol::MAX_VERSION.min(reply.version);
        let mut props = Props::new();
        props.set(Prop::ApplicationName, CString::new("Carbon").unwrap_or_default());
        let _: protocol::SetClientNameReply = c.ask(&Command::SetClientName(props))?;
        Ok(c)
    }

    fn send(&mut self, what: &Command) -> Result<()> {
        self.turn += 1;
        protocol::write_command_message(self.line.get_mut(), self.turn, what, self.version)
    }

    fn ask<T: CommandReply>(&mut self, what: &Command) -> Result<T> {
        self.send(what)?;
        Ok(protocol::read_reply_message::<T>(&mut self.line, self.version)?.1)
    }

    fn seen(&mut self) -> Result<Seen> {
        let sources: protocol::SourceInfoList = self.ask(&Command::GetSourceInfoList)?;
        let monitors: Vec<u32> = sources.iter().filter(|s| s.monitor_of_sink_index.is_some()).map(|s| s.index).collect();
        let listening: protocol::SourceOutputInfoList = self.ask(&Command::GetSourceOutputInfoList)?;
        let playing: protocol::SinkInputInfoList = self.ask(&Command::GetSinkInputInfoList)?;
        Ok(Seen {
            listening: listening.iter().filter(|o| !o.corked && !monitors.contains(&o.source_index) && !ours(&o.props)).map(|o| used(o.index, &o.props)).collect(),
            playing: playing.iter().filter(|i| !i.corked && !ours(&i.props)).map(|i| used(i.index, &i.props)).collect(),
        })
    }
}

fn prop(props: &Props, key: &str) -> Option<String> {
    let v = props.get_bytes(&CString::new(key).ok()?)?;
    Some(String::from_utf8_lossy(v.strip_suffix(&[0]).unwrap_or(v)).into_owned()).filter(|v| !v.is_empty())
}

/// Olo's and Carbon's own: dictation, a recording of the screen, the
/// microphone without its noise, this recording. Mike, which listens for
/// commands and answers. A filter between the programs and the hardware:
/// on some laptops the speakers and the microphone each have one, without a
/// name, and the microphone's runs whenever anything listens. Or what the
/// computer plays, recorded by whoever.
fn ours(p: &Props) -> bool {
    prop(p, "stream.capture.sink").as_deref() == Some("true")
        || prop(p, "node.link-group").is_some()
        || prop(p, "node.name").is_some_and(|n| n.starts_with("olo_voice") || n == "mike" || n == "mike-voice")
        || prop(p, "application.name").is_some_and(|n| n == "Olo" || n == "Carbon")
        || prop(p, "application.process.binary").is_some_and(|b| b.starts_with("olo-") || b.starts_with("olo_"))
        || prop(p, "application.process.id") == Some(std::process::id().to_string())
}

fn used(stream: u32, p: &Props) -> Use {
    let app = prop(p, "application.name").or_else(|| prop(p, "application.process.binary")).unwrap_or_else(|| "a program".into());
    // (Chrome's listening stream is "Google Chrome input".)
    let app = app.strip_suffix(" input").map(str::to_owned).unwrap_or(app);
    Use { stream, pid: prop(p, "application.process.id").and_then(|p| p.parse().ok()), app }
}

/// Tells who listens and who is heard, now and at each change; none while
/// there is no sound server. It sleeps in between, and never returns while
/// `tell` says yes.
pub fn watch(mut tell: impl FnMut(Option<Seen>) -> bool) {
    let mut last = None;
    loop {
        let mut alive = true;
        let ended = (|| -> Result<()> {
            let (mut asks, mut hears) = (Conn::new()?, Conn::new()?);
            hears.send(&Command::Subscribe(SubscriptionMask::SINK_INPUT | SubscriptionMask::SOURCE_OUTPUT))?;
            protocol::read_ack_message(&mut hears.line)?;
            hears.line.get_ref().set_read_timeout(None)?;
            loop {
                let seen = Some(asks.seen()?);
                if last.as_ref() != Some(&seen) {
                    alive = tell(seen.clone());
                    last = Some(seen);
                    if !alive {
                        return Ok(());
                    }
                }
                protocol::read_command_message(&mut hears.line, hears.version)?;
                // (They come and go in bursts.)
                while hears.line.buffer().len() > 20 {
                    protocol::read_command_message(&mut hears.line, hears.version)?;
                }
            }
        })();
        if let Err(e) = ended {
            tracing::debug!("the sound server: {e}");
        }
        if alive && last != Some(None) {
            last = Some(None);
            alive = tell(None);
        }
        if !alive {
            return;
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A computer whose programs come and go at given seconds.
    struct Desk {
        zero: Instant,
        calls: Calls,
        seen: Option<Seen>,
        recorded: Option<(&'static str, bool, Option<u64>)>,
        ask: bool,
        meeting: Option<Meeting>,
        looked: usize,
        /// Seconds since it began, and what was told then.
        told: Vec<(f64, Event)>,
        at: f64,
    }

    fn uses(all: &[(u32, u32)]) -> Vec<Use> {
        all.iter().map(|&(stream, pid)| Use { stream, pid: Some(pid), app: format!("App {pid}") }).collect()
    }

    fn standup() -> Meeting {
        Meeting { guests: vec!["Mona".into()], ..Meeting::from("Weekly Standup") }
    }

    impl Desk {
        fn new() -> Desk {
            Desk { zero: Instant::now(), calls: Calls::default(), seen: Some(Seen::default()), recorded: None, ask: true, meeting: None, looked: 0, told: Vec::new(), at: 0.0 }
        }

        fn look(&mut self) {
            let now = self.zero + Duration::from_secs_f64(self.at);
            let recorded = self.recorded.map(|(id, room, call)| Recorded { id, room, call });
            let mut meeting = || {
                self.looked += 1;
                self.meeting.clone()
            };
            let new = self.calls.step(now, self.seen.as_ref(), recorded, self.ask, &mut meeting);
            self.told.extend(new.into_iter().map(|e| (self.at, e)));
        }

        /// Time goes by. It looks again only when it said it would.
        fn until(&mut self, at: f64) -> Vec<(f64, Event)> {
            for _ in 0..100 {
                let now = self.zero + Duration::from_secs_f64(self.at);
                let Some(next) = self.calls.next(now).map(|t| (t - self.zero).as_secs_f64()).filter(|t| *t <= at) else {
                    self.at = at;
                    return std::mem::take(&mut self.told);
                };
                self.at = next;
                self.look();
            }
            panic!("it never rests");
        }

        fn see(&mut self, listening: &[(u32, u32)], playing: &[(u32, u32)]) {
            self.seen = Some(Seen { listening: uses(listening), playing: uses(playing) });
            self.look();
        }

        fn record(&mut self, id: &'static str, room: bool, call: Option<u64>) {
            self.recorded = Some((id, room, call));
            self.look();
        }
    }

    fn began(call: u64, pid: u32, meeting: Option<Meeting>) -> Event {
        Event::Began { call, app: format!("App {pid}"), meeting }
    }

    fn countdown(from: f64) -> Vec<(f64, Event)> {
        (0..10).map(|i| (from + f64::from(i), Event::Ending { left: 10 - i as u8 })).collect()
    }

    /// A recorded call: Chrome listens from 0, is heard from 2.
    fn recorded() -> Desk {
        let mut d = Desk::new();
        d.see(&[(1, 9)], &[]);
        d.until(2.0);
        d.see(&[(1, 9)], &[(2, 9)]);
        assert_eq!(d.until(10.0), [(5.0, began(1, 9, None))]);
        d.record("a", false, Some(1));
        assert_eq!(d.until(100.0), [(10.0, Event::Left { call: 1 })]);
        d
    }

    /// As the sound server of a laptop gave them on 30 December 2026.
    #[test]
    fn mike_and_the_filters_of_a_laptop_are_no_call() {
        let is = |all: &[(&str, &str)]| {
            let mut p = Props::new();
            for (k, v) in all {
                p.set_bytes(CString::new(*k).unwrap(), CString::new(*v).unwrap().as_bytes_with_nul());
            }
            ours(&p)
        };
        assert!(is(&[("node.name", "mike"), ("media.name", "Mike"), ("media.role", "phone")]));
        assert!(is(&[("node.name", "mike-voice"), ("application.name", "Mike"), ("media.role", "event")]));
        assert!(is(&[("node.name", "audio_effect.laptop-mic"), ("node.link-group", "filter-chain-18")]));
        assert!(is(&[("node.name", "effect_output.laptop-convolver"), ("node.link-group", "filter-chain-19")]));
        assert!(!is(&[("node.name", "Google Chrome input"), ("application.name", "Google Chrome input"), ("media.role", "phone")]));
        assert!(!is(&[("node.name", "mikes-phone"), ("media.role", "phone")]));
    }

    #[test]
    fn a_call_is_asked_about_once() {
        let mut d = Desk::new();
        d.see(&[(1, 9)], &[(2, 9)]);
        assert_eq!(d.until(4.9), []);
        assert_eq!(d.until(3600.0), [(5.0, began(1, 9, None))]);
        d.see(&[], &[]);
        assert_eq!(d.until(3700.0), [(3602.0, Event::Left { call: 1 })]);
        assert_eq!(d.calls.next(d.zero), None, "at rest nothing wakes");
    }

    #[test]
    fn a_page_that_only_looks_is_no_call() {
        let mut d = Desk::new();
        d.see(&[(1, 9)], &[(2, 9)]);
        d.until(3.0);
        d.see(&[], &[(2, 9)]);
        d.until(4.0);
        d.see(&[], &[]);
        assert_eq!(d.until(100.0), []);
        assert_eq!(d.looked, 0);
    }

    #[test]
    fn dictation_isnt_a_call_but_a_meeting_is() {
        let mut d = Desk::new();
        d.see(&[(1, 9)], &[]);
        assert_eq!(d.until(100.0), []);
        assert_eq!(d.looked, 1);
        // Somebody comes in after a while.
        d.see(&[(1, 9)], &[(2, 9)]);
        assert_eq!(d.until(200.0), [(100.0, began(1, 9, None))]);

        let mut d = Desk::new();
        d.meeting = Some(standup());
        d.see(&[(1, 9)], &[]);
        assert_eq!(d.until(100.0), [(5.0, began(1, 9, Some(standup())))]);
    }

    #[test]
    fn music_from_before_isnt_the_call() {
        let mut d = Desk::new();
        d.see(&[], &[(5, 9)]);
        d.until(300.0);
        d.see(&[(1, 9)], &[(5, 9)]);
        assert_eq!(d.until(400.0), []);
        d.see(&[(1, 9)], &[(5, 9), (6, 9)]);
        d.record("a", false, None);
        assert_eq!(d.until(500.0), [(400.0, began(1, 9, None)), (400.0, Event::Left { call: 1 })]);
        // It plays on after the call, and that doesn't keep the call alive.
        d.see(&[], &[(5, 9)]);
        assert_eq!(d.until(511.0), countdown(502.0));
    }

    #[test]
    fn no_is_no_for_this_call_only() {
        let mut d = Desk::new();
        d.see(&[(1, 9)], &[(2, 9)]);
        d.until(6.0);
        d.calls.no(1);
        d.look();
        assert_eq!(d.until(100.0), []);
        d.see(&[], &[]);
        assert_eq!(d.until(103.0), []);
        d.see(&[(3, 9)], &[(4, 9)]);
        assert_eq!(d.until(200.0), [(108.0, began(2, 9, None))]);
    }

    #[test]
    fn it_isnt_asked_when_the_person_doesnt_want_it() {
        let mut d = Desk::new();
        d.ask = false;
        d.see(&[(1, 9)], &[(2, 9)]);
        assert_eq!(d.until(100.0), []);
        assert_eq!(d.looked, 0);
        // On while the call goes on, and off again.
        d.ask = true;
        d.look();
        d.ask = false;
        d.look();
        assert_eq!(d.until(200.0), [(100.0, began(1, 9, None)), (100.0, Event::Left { call: 1 })]);
    }

    #[test]
    fn a_program_that_always_listens_hides_no_call() {
        let mut d = Desk::new();
        d.see(&[(1, 7)], &[(2, 7)]);
        d.until(10.0);
        d.calls.no(1);
        d.see(&[(1, 7), (3, 9)], &[(2, 7), (4, 9)]);
        assert_eq!(d.until(100.0), [(15.0, began(2, 9, None))]);
        // Started by hand: it follows the call that wasn't refused.
        d.record("a", false, None);
        d.see(&[(1, 7)], &[(2, 7)]);
        let told = d.until(112.0);
        assert_eq!(told[0], (100.0, Event::Left { call: 2 }));
        assert_eq!(told.last(), Some(&(112.0, Event::Over)));
    }

    #[test]
    fn the_end_of_the_call_ends_the_recording() {
        let mut d = recorded();
        d.see(&[], &[]);
        assert_eq!(d.until(111.9), countdown(102.0));
        assert_eq!(d.until(112.0), [(112.0, Event::Over)]);
        d.recorded = None;
        d.look();
        assert_eq!(d.until(500.0), []);
        assert_eq!(d.calls.next(d.zero), None);
        // The next call is asked about.
        d.see(&[(3, 9)], &[(4, 9)]);
        assert_eq!(d.until(600.0), [(505.0, began(2, 9, None))]);
    }

    #[test]
    fn muting_ends_nothing() {
        let mut d = recorded();
        // The page let go of the microphone, and the others talk on.
        d.see(&[], &[(2, 9)]);
        assert_eq!(d.until(189.0), []);
        d.see(&[(3, 9)], &[(2, 9)]);
        assert_eq!(d.until(200.0), []);
        // Longer than anybody can tell: it asks, once, and records on.
        d.see(&[], &[(2, 9)]);
        assert_eq!(d.until(1000.0), [(290.0, Event::Unsure)]);
        d.calls.keep();
        d.look();
        assert_eq!(d.until(2000.0), []);
        // And now it is really over.
        d.see(&[], &[]);
        assert_eq!(d.until(2009.0), countdown(2000.0)[..].to_vec());
    }

    #[test]
    fn a_question_that_answers_itself_goes_away() {
        let mut d = recorded();
        d.see(&[], &[(2, 9)]);
        d.until(200.0);
        d.see(&[(3, 9)], &[(2, 9)]);
        assert_eq!(d.until(300.0), [(200.0, Event::Clear)]);
    }

    #[test]
    fn another_microphone_ends_nothing() {
        let mut d = recorded();
        d.see(&[], &[]);
        d.until(101.0);
        d.see(&[(3, 9)], &[(4, 9)]);
        assert_eq!(d.until(200.0), []);
    }

    #[test]
    fn a_call_that_comes_back_keeps_the_recording() {
        let mut d = recorded();
        d.see(&[], &[]);
        assert_eq!(d.until(105.5), countdown(102.0)[..4]);
        d.see(&[(3, 9)], &[(4, 9)]);
        assert_eq!(d.until(200.0), [(105.5, Event::Again)]);
        // It was the next meeting: that call gets a recording of its own.
        assert_eq!(d.calls.another(), Some(1));
        assert_eq!(d.calls.meeting(1), Some(None));
        d.record("b", false, Some(1));
        assert_eq!(d.until(300.0), [(200.0, Event::Clear)]);
        d.see(&[], &[]);
        assert_eq!(d.until(312.0).last(), Some(&(312.0, Event::Over)));
    }

    #[test]
    fn the_person_can_keep_recording() {
        let mut d = recorded();
        d.see(&[], &[]);
        d.until(105.0);
        d.calls.keep();
        d.look();
        assert_eq!(d.until(1000.0), []);
        // A call after it ends it again.
        d.see(&[(3, 9)], &[(4, 9)]);
        assert_eq!(d.until(1100.0), []);
        d.see(&[], &[]);
        assert_eq!(d.until(1112.0).last(), Some(&(1112.0, Event::Over)));
    }

    #[test]
    fn stopping_by_hand_takes_the_countdown_away() {
        let mut d = recorded();
        d.see(&[], &[]);
        d.until(105.0);
        d.recorded = None;
        d.look();
        assert_eq!(d.until(200.0), [(105.0, Event::Clear)]);
        // In the middle of a call: it isn't asked about again.
        let mut d = recorded();
        d.recorded = None;
        d.look();
        assert_eq!(d.until(200.0), []);
    }

    #[test]
    fn a_recording_in_a_room_minds_no_call() {
        let mut d = Desk::new();
        d.record("a", true, None);
        d.see(&[(1, 9)], &[(2, 9)]);
        d.until(100.0);
        d.see(&[], &[]);
        assert_eq!(d.until(1000.0), []);
    }

    #[test]
    fn a_sound_server_that_starts_again_ends_nothing() {
        let mut d = recorded();
        d.seen = None;
        d.look();
        assert_eq!(d.until(103.0), []);
        d.see(&[], &[]);
        assert_eq!(d.until(110.0), []);
        d.see(&[(1, 9)], &[(1, 9)]);
        assert_eq!(d.until(200.0), []);
        // If it doesn't come back, nobody can tell why.
        d.seen = None;
        d.look();
        d.see(&[], &[]);
        assert_eq!(d.until(1000.0), [(290.0, Event::Unsure)]);
    }
}
