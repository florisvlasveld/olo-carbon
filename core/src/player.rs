//! Playing a recording back: both tracks as one, from any moment.

use std::{
    ffi::CString,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Receiver, sync_channel},
    },
};

use pulseaudio::{
    AsPlaybackSource as _, Client, PlaybackStream,
    protocol::{
        self, ChannelMap, PlaybackStreamParams, SampleFormat, SampleSpec,
        stream::{BufferAttr, StreamFlags},
    },
};

use crate::{
    RATE,
    fault::Fault,
    samples,
    sound::Track,
    store::{MIC, THEM},
};

/// It is read from the disk in pieces of so many milliseconds, a few ahead.
const PIECE: i64 = 500;

pub struct Player {
    from: i64,
    played: Arc<AtomicUsize>,
    over: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    stream: Option<PlaybackStream>,
    _client: Client,
}

/// The sound server's socket, where Olo's own programs look for it.
pub(crate) fn socket() -> Option<PathBuf> {
    if let Some(at) = std::env::var("PULSE_SERVER").ok().and_then(|s| s.strip_prefix("unix:").map(PathBuf::from)) {
        return Some(at);
    }
    let set = |v: &str| std::env::var_os(v).filter(|v| !v.is_empty()).map(PathBuf::from);
    let at = set("PULSE_RUNTIME_PATH").or_else(|| set("XDG_RUNTIME_DIR").map(|d| d.join("pulse")))?.join("native");
    at.exists().then_some(at)
}

/// What it knows the person by. PipeWire doesn't look at it, but wants the
/// right length.
pub(crate) fn cookie() -> Vec<u8> {
    pulseaudio::cookie_path_from_env().and_then(|p| std::fs::read(p).ok()).filter(|c| c.len() == 256).unwrap_or_else(|| vec![0; 256])
}

/// Both tracks together, from one moment to another.
fn mix(tracks: &[Track], from: i64, to: i64) -> Vec<f32> {
    let mut out = vec![0.0f32; samples(to - from)];
    for t in tracks {
        for (o, s) in out.iter_mut().zip(t.read(from, to).unwrap_or_default()) {
            *o = (*o + s).clamp(-1.0, 1.0);
        }
    }
    out
}

/// Reads ahead on a thread of its own, until nobody listens.
fn reads(folder: PathBuf, from: i64) -> Result<Receiver<Vec<f32>>, Fault> {
    let tracks: Vec<Track> = [MIC, THEM].iter().filter_map(|t| Track::open(&folder.join(t)).ok()).collect();
    let end = tracks.iter().map(Track::ms).max().ok_or_else(|| Fault::Sound("its sound isn't there any more".into()))?;
    let (to, pieces) = sync_channel(3);
    let work = move || {
        let mut at = from;
        while at < end {
            let next = (at + PIECE).min(end);
            if to.send(mix(&tracks, at, next)).is_err() {
                return;
            }
            at = next;
        }
    };
    std::thread::Builder::new().name("carbon-play".into()).spawn(work).map_err(|e| Fault::Sound(e.to_string()))?;
    Ok(pieces)
}

impl Player {
    /// Plays from here to the end, on the default output.
    pub fn start(folder: &Path, from: i64) -> Result<Player, Fault> {
        let wrong = |e: &dyn std::fmt::Display| Fault::Sound(format!("it can't be played: {e}"));
        let pieces = reads(folder.to_owned(), from)?;
        let path = socket().ok_or_else(|| wrong(&"no sound server"))?;
        let line = UnixStream::connect(path).map_err(|e| wrong(&e))?;
        let client = Client::new_unix(c"Carbon", line, Some(cookie())).map_err(|e| wrong(&e))?;
        let (played, over, stopped) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let source = {
            let (played, over, stopped) = (played.clone(), over.clone(), stopped.clone());
            let (mut piece, mut at) = (Vec::new(), 0);
            move |buf: &mut [u8]| {
                let mut n = 0;
                while n + 4 <= buf.len() && !stopped.load(Ordering::Relaxed) {
                    if at == piece.len() {
                        match pieces.try_recv() {
                            Ok(p) => (piece, at) = (p, 0),
                            // (The disk is slow: silence, and no end.)
                            Err(std::sync::mpsc::TryRecvError::Empty) if n == 0 => {
                                let quiet = buf.len().min(320) & !3;
                                buf[..quiet].fill(0);
                                return quiet;
                            }
                            Err(_) => break,
                        }
                        continue;
                    }
                    buf[n..n + 4].copy_from_slice(&piece[at].to_le_bytes());
                    (at, n) = (at + 1, n + 4);
                }
                played.fetch_add(n / 4, Ordering::Relaxed);
                if n == 0 {
                    over.store(true, Ordering::Relaxed);
                }
                n
            }
        };
        let mut props = protocol::Props::new();
        props.set(protocol::Prop::ApplicationName, CString::new("Carbon").unwrap_or_default());
        props.set(protocol::Prop::MediaName, CString::new("Recording").unwrap_or_default());
        let bytes = |ms: u32| RATE as u32 / 1000 * ms * 4;
        let params = PlaybackStreamParams {
            sample_spec: SampleSpec { format: SampleFormat::Float32Le, channels: 1, sample_rate: RATE as u32 },
            channel_map: ChannelMap::mono(),
            sink_name: Some(protocol::DEFAULT_SINK.to_owned()),
            buffer_attr: BufferAttr { target_length: bytes(200), minimum_request_length: bytes(40), pre_buffering: bytes(60), ..Default::default() },
            flags: StreamFlags { adjust_latency: true, ..Default::default() },
            props,
            ..Default::default()
        };
        let stream = futures_lite::future::block_on(client.create_playback_stream(params, source.as_playback_source())).map_err(|e| wrong(&e))?;
        Ok(Player { from, played, over, stopped, stream: Some(stream), _client: client })
    }

    /// The moment that is being played.
    pub fn at(&self) -> i64 {
        self.from + crate::millis(self.played.load(Ordering::Relaxed))
    }

    pub fn over(&self) -> bool {
        self.over.load(Ordering::Relaxed)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        if let Some(s) = self.stream.take() {
            let _ = futures_lite::future::block_on(s.delete());
        }
    }
}
