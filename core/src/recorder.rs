//! Recording: the microphone and what the computer plays, each on a track
//! of its own, on the disk before anything else happens to it.
//!
//! The sound server's threads only pass sound on. One thread of ours codes
//! and writes both tracks, keeps them on the same clock, and notices what
//! is wrong: a track that stops coming, one that is silent, a full disk.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU32, AtomicU64, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use olo_system::recording::{COMPUTER, Capture};
use serde::{Deserialize, Serialize};

use crate::{
    RATE,
    fault::Fault,
    mic::{self, Source},
    millis, samples,
    sound::Writer,
    store::{MIC, THEM},
};

/// Something the person should know while it can still be mended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trouble {
    /// Nothing but silence comes: a microphone that is switched off or
    /// muted, or a computer that hasn't played anything yet.
    Silent(Which),
    /// It isn't silent any more.
    Heard(Which),
    /// A track can't be recorded for a while. It goes on when it can.
    Lost(Which),
    Back(Which),
    /// The microphone that was chosen isn't connected. Olo's stands in.
    Instead,
    /// The chosen one is recorded again, or another was chosen.
    Chosen,
    /// So many megabytes are free.
    DiskLow(u64),
    /// The disk is full, or writing failed. The recording has ended, with
    /// everything up to here.
    Ended(String),
}

/// One of the two tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    Mic,
    Computer,
}

const BOTH: [Which; 2] = [Which::Mic, Which::Computer];

/// What to record.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    /// A source of the sound server by name, recorded while it is there.
    /// None: the default one.
    pub mic: Option<String>,
    /// What the computer plays, too: a call.
    pub computer: bool,
}

/// How loud a track is and how long the recording, for a window to show.
#[derive(Default)]
pub struct Meter {
    ms: AtomicU64,
    loud: [AtomicU32; 2],
}

impl Meter {
    pub fn ms(&self) -> i64 {
        self.ms.load(Ordering::Relaxed) as i64
    }

    /// From 0 (silence) to 1, as the ear has it: the microphone, and the
    /// computer.
    pub fn levels(&self) -> [f32; 2] {
        self.loud.each_ref().map(|l| f32::from_bits(l.load(Ordering::Relaxed)))
    }
}

enum Told {
    Sound(usize, Instant, Vec<f32>),
    Pause(bool),
    /// This one was chosen, or what is connected changed.
    Mic(Option<String>),
    End,
}

/// A recording that is going on. It ends well when it is dropped, too.
pub struct Recorder {
    to: Sender<Told>,
    thread: Option<JoinHandle<Result<i64, Fault>>>,
    pub meter: Arc<Meter>,
}

/// How long a track may bring nothing before it is opened again.
const GONE: Duration = Duration::from_secs(3);
/// Sound comes in pieces of this many milliseconds.
const PIECE: u32 = 100;
/// A track may be this far behind the clock before silence fills it up:
/// more than pieces come late by.
const BEHIND: i64 = 400;
/// Written sound is forced to the disk this often.
const SYNC: Duration = Duration::from_secs(5);
/// A microphone that brings nothing but zeros, and a computer that plays
/// nothing from the beginning, are told of after so long.
const SILENT: [Duration; 2] = [Duration::from_secs(15), Duration::from_secs(60)];
/// Free megabytes at which the person is told, and at which it ends.
const LOW: u64 = 1000;
const FULL: u64 = 60;

/// The time that counts: the wall's, less what was paused.
struct Clock {
    before: Duration,
    since: Option<Instant>,
}

impl Clock {
    fn at(&self, now: Instant) -> Duration {
        self.before + self.since.map_or(Duration::ZERO, |s| now.saturating_duration_since(s))
    }
}

struct Lane {
    name: &'static str,
    source: Option<String>,
    /// The microphone that was chosen, also while another stands in.
    chosen: Option<String>,
    capture: Option<Capture>,
    file: Writer,
    last: Instant,
    /// It was told that nothing comes.
    gone: bool,
    /// Since when there have been only zeros, and whether that was told.
    zeros: Option<Instant>,
    told: bool,
    heard: bool,
}

struct Work {
    folder: PathBuf,
    lanes: Vec<Lane>,
    clock: Clock,
    from: Receiver<Told>,
    to: Sender<Told>,
    meter: Arc<Meter>,
    tell: Box<dyn FnMut(Trouble) + Send>,
    low: bool,
    /// It was told that the chosen microphone isn't there.
    instead: bool,
}

fn open(source: Option<&str>, lane: usize, to: &Sender<Told>) -> Result<Capture, String> {
    let to = to.clone();
    let name = if lane == 0 { "Carbon: your microphone" } else { "Carbon: the call" };
    Capture::start_as(source, 1, RATE as u32, PIECE, name, move |sound| drop(to.send(Told::Sound(lane, Instant::now(), sound.to_vec()))))
}

/// Whether a microphone is muted in Olo, or by its key.
fn muted(source: Option<&str>) -> bool {
    let all = olo_system::audio::devices().map(|d| d.inputs).unwrap_or_default();
    all.iter().find(|d| source.map_or(d.is_default, |s| d.name == s)).is_some_and(|d| d.volume.muted)
}

/// Megabytes free where a file is.
pub(crate) fn free(folder: &Path) -> u64 {
    rustix::fs::statvfs(folder).map_or(u64::MAX, |s| s.f_bavail * s.f_frsize / 1_000_000)
}

impl Recorder {
    /// Starts recording into a folder that has no tracks yet. `tell` hears
    /// of trouble, on the recording's thread.
    pub fn start(folder: &Path, sources: &Sources, tell: impl FnMut(Trouble) + Send + 'static) -> Result<Recorder, Fault> {
        Recorder::with(folder, sources, Box::new(tell), Writer::create)
    }

    /// Goes on in the tracks of a recording that ended.
    pub fn go_on(folder: &Path, sources: &Sources, tell: impl FnMut(Trouble) + Send + 'static) -> Result<Recorder, Fault> {
        Recorder::with(folder, sources, Box::new(tell), Writer::append)
    }

    fn with(folder: &Path, sources: &Sources, tell: Box<dyn FnMut(Trouble) + Send>, file: fn(&Path) -> std::io::Result<Writer>) -> Result<Recorder, Fault> {
        let disk = |e: std::io::Error| Fault::Disk(e.to_string());
        if free(folder) < FULL * 2 {
            return Err(Fault::Disk("the disk is full".into()));
        }
        let (to, from) = channel();
        let mut lanes = Vec::new();
        let wanted = [(MIC, sources.mic.clone()), (THEM, Some(COMPUTER.to_owned()))];
        let mut instead = false;
        for (i, (name, chosen)) in wanted.into_iter().take(1 + usize::from(sources.computer)).enumerate() {
            let source = if i == 0 {
                let found = mic::now(chosen.as_deref());
                instead = found == Source::Missing;
                found.name().map(str::to_owned)
            } else {
                chosen.clone()
            };
            let capture = open(source.as_deref(), i, &to).map_err(Fault::Sound)?;
            lanes.push(Lane { name, source, chosen, capture: Some(capture), file: file(&folder.join(name)).map_err(disk)?, last: Instant::now(), gone: false, zeros: None, told: false, heard: false });
        }
        // (What there was of both tracks counts as time that went by.)
        let before = Duration::from_millis(lanes.iter().map(|l| millis(l.file.len())).max().unwrap_or(0) as u64);
        let now = lanes.first().map_or_else(Instant::now, |l| l.last);
        let meter = Arc::new(Meter::default());
        let work = Work { folder: folder.into(), lanes, clock: Clock { before, since: Some(now) }, from, to: to.clone(), meter: meter.clone(), tell, low: false, instead: false };
        let thread = std::thread::Builder::new().name("carbon-recorder".into()).spawn(move || work.run(instead)).map_err(disk)?;
        Ok(Recorder { to, thread: Some(thread), meter })
    }

    /// Stops the clock, or goes on. What is said meanwhile isn't recorded.
    pub fn pause(&self, paused: bool) {
        let _ = self.to.send(Told::Pause(paused));
    }

    /// Records this microphone from now on, None being Olo's own. To be
    /// said again when a device comes or goes: the chosen one is recorded
    /// while it is there.
    pub fn microphone(&self, chosen: Option<String>) {
        let _ = self.to.send(Told::Mic(chosen));
    }

    /// It ended by itself: the disk is full.
    pub fn ended(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Ends it. When this returns, everything is on the disk: its length.
    pub fn finish(mut self) -> Result<i64, Fault> {
        self.end()
    }

    fn end(&mut self) -> Result<i64, Fault> {
        let _ = self.to.send(Told::End);
        let Some(thread) = self.thread.take() else { return Ok(self.meter.ms()) };
        thread.join().unwrap_or_else(|_| Err(Fault::Sound("the recorder crashed".into())))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if self.thread.is_some() {
            let _ = self.end();
        }
    }
}

impl Work {
    fn run(mut self, instead: bool) -> Result<i64, Fault> {
        self.stands_in(instead);
        let done = self.record();
        if let Err(e) = &done {
            (self.tell)(Trouble::Ended(e.to_string()));
        }
        // Closed first: no more sound comes while the files are finished.
        for lane in &mut self.lanes {
            lane.capture = None;
        }
        while let Ok(told) = self.from.try_recv() {
            if let (Told::Sound(lane, at, sound), true) = (told, done.is_ok()) {
                let _ = self.sound(lane, at, &sound);
            }
        }
        let end = self.clock.at(Instant::now()).as_millis() as i64;
        let mut failed = None;
        for mut lane in self.lanes.drain(..) {
            // Both tracks end where the clock does.
            let missing = samples(end).saturating_sub(lane.file.len());
            let ended = if done.is_ok() { lane.file.silence(missing) } else { Ok(()) };
            if let Err(e) = ended.and_then(|()| lane.file.finish()) {
                failed = Some(Fault::Disk(e.to_string()));
            }
        }
        match (done, failed) {
            (Ok(()), Some(f)) => Err(f),
            _ => Ok(end),
        }
    }

    fn record(&mut self) -> Result<(), Fault> {
        let mut round = Instant::now();
        let mut synced = Instant::now();
        loop {
            match self.from.recv_timeout(Duration::from_secs(1)) {
                Ok(Told::Sound(lane, at, sound)) => self.sound(lane, at, &sound).map_err(|e| Fault::Disk(e.to_string()))?,
                Ok(Told::Pause(paused)) => self.pause(paused),
                Ok(Told::Mic(chosen)) => self.microphone(chosen),
                Ok(Told::End) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = Instant::now();
            if self.clock.since.is_some() && now - round >= Duration::from_secs(1) {
                round = now;
                self.look(now);
            }
            if now - synced >= SYNC {
                synced = now;
                for lane in &self.lanes {
                    lane.file.sync().map_err(|e| Fault::Disk(e.to_string()))?;
                }
                let free = free(&self.folder);
                if free < FULL {
                    return Err(Fault::Disk("the disk is full".into()));
                }
                if free < LOW && !self.low {
                    self.low = true;
                    (self.tell)(Trouble::DiskLow(free));
                }
            }
        }
    }

    fn sound(&mut self, lane: usize, at: Instant, sound: &[f32]) -> std::io::Result<()> {
        if self.clock.since.is_none() {
            return Ok(());
        }
        let now = self.clock.at(at).as_millis() as i64;
        let l = &mut self.lanes[lane];
        l.last = at;
        if l.gone {
            l.gone = false;
            (self.tell)(Trouble::Back(BOTH[lane]));
        }
        // What came before this piece and never arrived is silence, so that
        // both tracks have the same clock.
        let behind = now - millis(sound.len()) - millis(l.file.len());
        if behind > BEHIND {
            l.file.silence(samples(behind))?;
        }
        l.file.push(sound)?;
        let loud = (sound.iter().map(|s| s * s).sum::<f32>() / sound.len().max(1) as f32).sqrt();
        if loud > 0.0 {
            if std::mem::take(&mut l.told) {
                (self.tell)(Trouble::Heard(BOTH[lane]));
            }
            (l.zeros, l.heard) = (None, true);
        } else if l.zeros.is_none() {
            l.zeros = Some(at);
        }
        // 60 dB is what a meter shows.
        let level = if loud > 0.0 { (1.0 + 20.0 * loud.log10() / 60.0).clamp(0.0, 1.0) } else { 0.0 };
        self.meter.loud[lane].store(level.to_bits(), Ordering::Relaxed);
        self.meter.ms.store(now.max(0) as u64, Ordering::Relaxed);
        Ok(())
    }

    fn stands_in(&mut self, instead: bool) {
        if instead != self.instead {
            self.instead = instead;
            (self.tell)(if instead { Trouble::Instead } else { Trouble::Chosen });
        }
    }

    fn microphone(&mut self, chosen: Option<String>) {
        let found = mic::now(chosen.as_deref());
        let lane = &mut self.lanes[0];
        lane.chosen = chosen;
        let source = found.name().map(str::to_owned);
        if source != lane.source {
            tracing::info!("another microphone is recorded");
            lane.source = source;
            if self.clock.since.is_some() {
                // (Closed first: a headset may do one thing at a time. The
                // clock fills what is missed with silence.)
                lane.capture = None;
                lane.capture = open(lane.source.as_deref(), 0, &self.to).inspect_err(|e| tracing::info!("not yet: {e}")).ok();
            }
            (lane.last, lane.zeros, lane.heard) = (Instant::now(), None, false);
        }
        self.stands_in(found == Source::Missing);
    }

    fn pause(&mut self, paused: bool) {
        let now = Instant::now();
        if paused == self.clock.since.is_none() {
            return;
        }
        self.clock.before = self.clock.at(now);
        self.clock.since = (!paused).then_some(now);
        for (i, lane) in self.lanes.iter_mut().enumerate() {
            // (Closed, not only unread: nothing is listening in a pause.)
            lane.capture = None;
            if !paused {
                lane.capture = open(lane.source.as_deref(), i, &self.to).ok();
            }
            (lane.last, lane.zeros) = (now, None);
        }
        for l in &self.meter.loud {
            l.store(0, Ordering::Relaxed);
        }
    }

    /// Once a second: is everything still coming?
    fn look(&mut self, now: Instant) {
        for (i, lane) in self.lanes.iter_mut().enumerate() {
            if now - lane.last >= GONE {
                if !lane.gone {
                    lane.gone = true;
                    tracing::warn!("nothing comes from {}", lane.name);
                    (self.tell)(Trouble::Lost(BOTH[i]));
                }
                // The sound server went away, or its device did: again.
                lane.capture = None;
                if i == 0 && lane.chosen.is_some() {
                    lane.source = mic::now(lane.chosen.as_deref()).name().map(str::to_owned);
                }
                lane.capture = open(lane.source.as_deref(), i, &self.to).inspect_err(|e| tracing::info!("not yet: {e}")).ok();
                lane.last = now;
                self.meter.loud[i].store(0, Ordering::Relaxed);
            }
            // (A call can be quiet for long, once something was heard.)
            let silent = lane.zeros.is_some_and(|z| now - z >= SILENT[i]) && !(i == 1 && lane.heard);
            if silent && !lane.told {
                lane.told = true;
                // (Muted after it was heard: the person knows.)
                if i == 0 && lane.heard && muted(lane.source.as_deref()) {
                    continue;
                }
                (self.tell)(Trouble::Silent(BOTH[i]));
            }
        }
    }
}
