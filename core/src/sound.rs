//! A track on disk: one voice's worth of sound as Ogg Opus, written a page
//! a second, so that a crash or an empty battery costs the last second and
//! what is there still plays anywhere.
//!
//! The Ogg writing follows Olo's own (`crates/video/src/opus.rs`, MIT),
//! with its findings about rusty-opus: SILK and wideband only. Reading is
//! for the files written here, including ones that stop halfway.

use std::{
    fs::File,
    io::{self, Seek as _, Write},
    ops::Range,
    os::unix::fs::FileExt as _,
    path::Path,
};

use crate::{RATE, millis, samples};

/// A frame: 20 ms.
const FRAME: usize = RATE / 50;
/// The same in Ogg's positions, which count at 48 kHz whatever is inside.
const TICKS: u64 = 960;
/// How late rusty-opus's sound comes, in positions (the test
/// `comes_back_in_place` measures it).
const PRE_SKIP: u16 = 267;
/// Frames in a page: a second's.
const PAGE: usize = 50;
/// More buys SILK nothing (Olo's measurement).
const BITRATE: i32 = 24_000;
/// What a decoder needs before a place to sound right there.
const RUN_UP: usize = 10;

/// Ogg's CRC-32 (polynomial 0x04C11DB7, not reflected, from 0).
fn crc(parts: &[&[u8]]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let mut r = (i as u32) << 24;
            for _ in 0..8 {
                r = if r & 0x8000_0000 != 0 { (r << 1) ^ 0x04C1_1DB7 } else { r << 1 };
            }
            r
        })
    });
    parts.iter().flat_map(|p| p.iter()).fold(0, |c, &b| (c << 8) ^ table[((c >> 24) as u8 ^ b) as usize])
}

/// How long a packet is, as Ogg writes it: 255s and the rest.
fn lacing(n: usize) -> Vec<u8> {
    let mut l = vec![255; n / 255];
    l.push((n % 255) as u8);
    l
}

fn trouble(e: impl std::fmt::Debug) -> io::Error {
    io::Error::other(format!("Opus: {e:?}"))
}

/// A track being written.
pub struct Writer {
    out: File,
    encoder: rusty_opus::OpusEncoder,
    serial: u32,
    pages: u32,
    pending: Vec<f32>,
    data: Vec<u8>,
    lacing: Vec<u8>,
    in_page: usize,
    frames: u64,
    given: usize,
    packet: Vec<u8>,
}

impl Writer {
    /// A new file. One that is there already is left alone, with an error.
    pub fn create(path: &Path) -> io::Result<Writer> {
        let mut w = Writer::on(File::create_new(path)?)?;
        let mut head = b"OpusHead\x01\x01".to_vec();
        head.extend(PRE_SKIP.to_le_bytes());
        head.extend((RATE as u32).to_le_bytes());
        head.extend([0, 0, 0]);
        w.page(2, 0, &head, &lacing(head.len()))?;
        let mut tags = b"OpusTags".to_vec();
        let maker = b"Carbon";
        tags.extend((maker.len() as u32).to_le_bytes());
        tags.extend(maker);
        tags.extend([0; 4]);
        w.page(0, 0, &tags, &lacing(tags.len()))?;
        Ok(w)
    }

    fn on(out: File) -> io::Result<Writer> {
        let mut encoder = rusty_opus::OpusEncoder::new(RATE as i32, 1, rusty_opus::Application::Voip).map_err(trouble)?;
        encoder.bitrate_bps = BITRATE;
        encoder.max_bandwidth = rusty_opus::Bandwidth::Wideband;
        // (Any number does: there is one stream in the file.)
        let serial = std::process::id() ^ 0x4341_5242;
        Ok(Writer { out, encoder, serial, pages: 0, pending: Vec::with_capacity(FRAME), data: Vec::new(), lacing: Vec::new(), in_page: 0, frames: 0, given: 0, packet: vec![0; 1500] })
    }

    /// Goes on in a track that was finished, or that broke off. What is there
    /// stays as it is, but for the mark in its last page that says the track
    /// ends there.
    pub fn append(path: &Path) -> io::Result<Writer> {
        let file = std::fs::read(path)?;
        let track = Track::of(file.clone())?;
        let (mut at, mut last) = (0, 0..0);
        while at < file.len() {
            match page_at(&file, at) {
                Some(p) => (last, at) = (at..p.end, p.end),
                None => at += file[at + 1..].windows(4).position(|w| w == b"OggS").map_or(file.len() - at, |n| n + 1),
            }
        }
        let frames = track.frames.len() as u64;
        let mut w = Writer::on(File::options().write(true).open(path)?)?;
        let number = |from: usize| u32::from_le_bytes(file[last.start + from..last.start + from + 4].try_into().expect("four bytes"));
        (w.serial, w.pages, w.frames, w.given) = (number(14), number(18) + 1, frames, frames as usize * FRAME);
        let mut end = file[last.clone()].to_vec();
        if end[5] & 4 != 0 {
            end[5] &= !4;
            end[6..14].copy_from_slice(&(frames * TICKS).to_le_bytes());
            end[22..26].fill(0);
            let c = crc(&[&end]);
            end[22..26].copy_from_slice(&c.to_le_bytes());
            w.out.write_all_at(&end[..27], last.start as u64)?;
        }
        // (Half a page at the end, of a track that broke off, is no sound.)
        w.out.set_len(last.end as u64)?;
        w.out.seek(io::SeekFrom::End(0))?;
        Ok(w)
    }

    fn page(&mut self, flags: u8, position: u64, data: &[u8], lacing: &[u8]) -> io::Result<()> {
        let mut p = Vec::with_capacity(27 + lacing.len() + data.len());
        p.extend(b"OggS\0");
        p.push(flags);
        p.extend(position.to_le_bytes());
        p.extend(self.serial.to_le_bytes());
        p.extend(self.pages.to_le_bytes());
        p.extend([0; 4]);
        p.push(lacing.len() as u8);
        p.extend(lacing);
        p.extend(data);
        let c = crc(&[&p]);
        p[22..26].copy_from_slice(&c.to_le_bytes());
        self.pages += 1;
        self.out.write_all(&p)
    }

    fn turn(&mut self, last: bool) -> io::Result<()> {
        let position = if last { self.given as u64 * TICKS / FRAME as u64 + u64::from(PRE_SKIP) } else { self.frames * TICKS };
        let (data, lacing) = (std::mem::take(&mut self.data), std::mem::take(&mut self.lacing));
        self.in_page = 0;
        self.page(if last { 4 } else { 0 }, position, &data, &lacing)
    }

    fn frame(&mut self) -> io::Result<()> {
        let n = self.encoder.encode(&self.pending, FRAME, &mut self.packet).map_err(trouble)?;
        self.pending.clear();
        self.frames += 1;
        self.data.extend_from_slice(&self.packet[..n]);
        self.lacing.extend(lacing(n));
        self.in_page += 1;
        // (255 lengths fit in a page, and a frame takes a few at most.)
        if self.in_page >= PAGE || self.lacing.len() > 240 { self.turn(false) } else { Ok(()) }
    }

    /// Sound at [`RATE`], from -1 to 1, any amount.
    pub fn push(&mut self, mut sound: &[f32]) -> io::Result<()> {
        self.given += sound.len();
        while !sound.is_empty() {
            let (now, later) = sound.split_at((FRAME - self.pending.len()).min(sound.len()));
            self.pending.extend_from_slice(now);
            sound = later;
            if self.pending.len() == FRAME {
                self.frame()?;
            }
        }
        Ok(())
    }

    /// Nothing for so many samples: the track was not being recorded, and
    /// its times must stay those of the clock.
    pub fn silence(&mut self, mut n: usize) -> io::Result<()> {
        let none = [0.0; RATE];
        while n > 0 {
            let now = n.min(RATE);
            self.push(&none[..now])?;
            n -= now;
        }
        Ok(())
    }

    /// Samples given so far.
    pub fn len(&self) -> usize {
        self.given
    }

    pub fn is_empty(&self) -> bool {
        self.given == 0
    }

    /// What is written is on the disk, not only on its way.
    pub fn sync(&self) -> io::Result<()> {
        self.out.sync_data()
    }

    /// The end: everything given is in the file and on the disk.
    pub fn finish(mut self) -> io::Result<()> {
        let want = self.given as u64 * TICKS / FRAME as u64 + u64::from(PRE_SKIP);
        while self.frames * TICKS < want {
            self.pending.resize(FRAME, 0.0);
            self.frame()?;
        }
        self.turn(true)?;
        self.out.sync_all()
    }
}

/// A track read back. Held as it is on the disk, about 11 MB an hour, and
/// decoded where it is asked for.
pub struct Track {
    file: Vec<u8>,
    /// Each frame's place in the file, or none where a page is broken.
    frames: Vec<Option<Range<usize>>>,
    skip: usize,
    len: usize,
}

struct Page {
    flags: u8,
    position: u64,
    packets: Vec<Range<usize>>,
    end: usize,
}

/// The page at `at`, if a whole and undamaged one is there.
fn page_at(file: &[u8], at: usize) -> Option<Page> {
    let head = file.get(at..at + 27)?;
    if &head[..5] != b"OggS\0" {
        return None;
    }
    let lacing = file.get(at + 27..at + 27 + head[26] as usize)?;
    let start = at + 27 + lacing.len();
    let end = start + lacing.iter().map(|&n| n as usize).sum::<usize>();
    let body = file.get(at + 26..end)?;
    if crc(&[&head[..22], &[0; 4], body]).to_le_bytes() != head[22..26] {
        return None;
    }
    let (mut packets, mut from, mut to) = (Vec::new(), start, start);
    for &n in lacing {
        to += n as usize;
        if n < 255 {
            packets.push(from..to);
            from = to;
        }
    }
    Some(Page { flags: head[5], position: u64::from_le_bytes(head[6..14].try_into().unwrap()), packets, end })
}

impl Track {
    pub fn open(path: &Path) -> io::Result<Track> {
        Track::of(std::fs::read(path)?)
    }

    fn of(file: Vec<u8>) -> io::Result<Track> {
        let strange = || io::Error::new(io::ErrorKind::InvalidData, "not a track of Carbon's");
        let head = page_at(&file, 0).ok_or_else(strange)?;
        let first = head.packets.first().map(|r| &file[r.clone()]).ok_or_else(strange)?;
        if first.len() < 19 || &first[..10] != b"OpusHead\x01\x01" {
            return Err(strange());
        }
        let skip = u16::from_le_bytes([first[10], first[11]]) as usize * FRAME / TICKS as usize;
        let mut track = Track { frames: Vec::new(), skip, len: 0, file: Vec::new() };
        let (mut at, mut told) = (head.end, None);
        while at < file.len() {
            let Some(page) = page_at(&file, at) else {
                // A page cut off or damaged: on to the next whole one.
                at = match file[at + 1..].windows(4).position(|w| w == b"OggS") {
                    Some(n) => at + 1 + n,
                    None => break,
                };
                continue;
            };
            at = page.end;
            if page.position == 0 {
                // The tags.
                continue;
            }
            if page.flags & 4 != 0 {
                told = Some((page.position as usize * FRAME / TICKS as usize).saturating_sub(skip));
            } else {
                // The position says where the page belongs, so that what is
                // missing before it stays a gap.
                let begins = (page.position / TICKS) as usize - page.packets.len().min((page.position / TICKS) as usize);
                if begins > track.frames.len() {
                    track.frames.resize(begins, None);
                }
            }
            track.frames.extend(page.packets.into_iter().map(Some));
        }
        let there = (track.frames.len() * FRAME).saturating_sub(skip);
        track.len = told.map_or(there, |n| n.min(there));
        track.file = file;
        Ok(track)
    }

    /// How long it is, in milliseconds.
    pub fn ms(&self) -> i64 {
        millis(self.len)
    }

    /// The sound between two times. What lies outside the track is left out.
    pub fn read(&self, from: i64, to: i64) -> io::Result<Vec<f32>> {
        let (from, to) = (samples(from).min(self.len), samples(to).min(self.len));
        if to <= from {
            return Ok(Vec::new());
        }
        let (a, b) = (from + self.skip, to + self.skip);
        let first = (a / FRAME).saturating_sub(RUN_UP);
        let mut decoder = opus_decoder::OpusDecoder::new(RATE as u32, 1).map_err(trouble)?;
        let mut out = Vec::with_capacity(b - first * FRAME + FRAME);
        let mut frame = vec![0.0; RATE / 1000 * 120];
        for at in &self.frames[first..b.div_ceil(FRAME).min(self.frames.len())] {
            let n = match at {
                Some(r) => decoder.decode_float(&self.file[r.clone()], &mut frame, false).unwrap_or(0),
                None => 0,
            };
            out.extend_from_slice(&frame[..n.min(FRAME)]);
            out.resize(out.len() + FRAME - n.min(FRAME), 0.0);
        }
        out.resize(b - first * FRAME, 0.0);
        out.drain(..a - first * FRAME);
        Ok(out)
    }

    /// All of it.
    pub fn all(&self) -> io::Result<Vec<f32>> {
        self.read(0, i64::MAX / RATE as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Something like a voice: a hum with overtones that comes and goes,
    /// and never twice the same.
    fn voice(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let pitch = 140.0 * t + 6.0 * (t * 3.1).sin() + 4.0 * (t * 1.3).cos();
                let loud = 0.25 * (0.55 + 0.45 * (t * 9.0).sin() * (t * 2.3).cos());
                loud * (1..8).map(|k| (std::f32::consts::TAU * pitch * k as f32).sin() / k as f32).sum::<f32>()
            })
            .collect()
    }

    fn alike(a: &[f32], b: &[f32]) -> f32 {
        let dot = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(a, b)| a * b).sum::<f32>();
        dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
    }

    fn written(sound: &[f32], pieces: usize) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("me.opus");
        let mut w = Writer::create(&path).unwrap();
        for p in sound.chunks(pieces) {
            w.push(p).unwrap();
        }
        w.finish().unwrap();
        (dir, path)
    }

    #[test]
    fn comes_back_in_place() {
        let sound = voice(RATE * 7 + 1234);
        let (_dir, path) = written(&sound, 641);
        let track = Track::open(&path).unwrap();
        assert_eq!(track.len, sound.len());
        let back = track.all().unwrap();
        assert_eq!(back.len(), sound.len());
        // The place where it fits best is where it was.
        let mid = RATE..RATE * 6;
        let best = (-200i32..=200).max_by(|a, b| {
            let at = |d: i32| alike(&sound[mid.clone()], &back[(mid.start as i32 + d) as usize..(mid.end as i32 + d) as usize]);
            at(*a).total_cmp(&at(*b))
        });
        assert!(best.unwrap().abs() <= 4, "late by {best:?} samples");
        let same = alike(&sound[mid.clone()], &back[mid]);
        assert!(same > 0.65, "{same}");
    }

    #[test]
    fn a_track_goes_on_where_it_ended() {
        let sound = voice(RATE * 9);
        // Finished on a whole frame, in the middle of one, and broken off.
        for (first, broken) in [(RATE * 4, false), (RATE * 4 + 77, false), (RATE * 4, true)] {
            let (_dir, path) = written(&sound[..first], 1600);
            if broken {
                let file = std::fs::read(&path).unwrap();
                std::fs::write(&path, &file[..file.len() - 900]).unwrap();
            }
            let was = Track::open(&path).unwrap();
            let mut w = Writer::append(&path).unwrap();
            let from = w.len();
            assert!(from >= was.len && from - was.len <= 3 * FRAME, "{from} after {}", was.len);
            w.push(&sound[RATE * 4..RATE * 7]).unwrap();
            w.finish().unwrap();
            // And once more.
            let mut w = Writer::append(&path).unwrap();
            let again = w.len();
            w.push(&sound[RATE * 7..]).unwrap();
            w.finish().unwrap();
            let track = Track::open(&path).unwrap();
            assert_eq!(track.len, again + RATE * 2);
            let back = track.all().unwrap();
            assert!(alike(&back[RATE..RATE * 2], &sound[RATE..RATE * 2]) > 0.65);
            assert!(alike(&back[from + RATE..from + RATE * 3], &sound[RATE * 5..RATE * 7]) > 0.65);
            assert!(alike(&back[again + RATE..again + RATE * 2], &sound[RATE * 8..]) > 0.65);
            assert!(track.frames.iter().all(Option::is_some), "nothing is damaged");
        }
    }

    #[test]
    fn a_part_is_the_same_as_in_the_whole() {
        let sound = voice(RATE * 5);
        let (_dir, path) = written(&sound, RATE);
        let track = Track::open(&path).unwrap();
        let whole = track.all().unwrap();
        for (from, to) in [(0, 500), (1230, 2470), (4000, 9000)] {
            let part = track.read(from, to).unwrap();
            let same = &whole[samples(from)..samples(to).min(whole.len())];
            assert_eq!(part.len(), same.len());
            assert!(alike(&part, same) > 0.98, "{from} to {to}");
        }
        assert!(track.read(6000, 7000).unwrap().is_empty());
        assert!(track.read(3000, 3000).unwrap().is_empty());
    }

    #[test]
    fn a_file_that_stops_halfway_keeps_what_it_has() {
        let sound = voice(RATE * 10);
        let (_dir, path) = written(&sound, RATE);
        let file = std::fs::read(&path).unwrap();
        let cut = Track::of(file[..file.len() * 6 / 10].to_vec()).unwrap();
        assert!((4900..=6100).contains(&cut.ms()), "{} ms", cut.ms());
        let back = cut.all().unwrap();
        assert!(alike(&sound[..RATE * 4], &back[..RATE * 4]) > 0.65);
    }

    #[test]
    fn a_damaged_page_is_a_gap_and_the_rest_stays_in_place() {
        let sound = voice(RATE * 10);
        let (_dir, path) = written(&sound, RATE);
        let mut file = std::fs::read(&path).unwrap();
        let half = file.len() / 2;
        file[half] ^= 0xff;
        let back = Track::of(file).unwrap().all().unwrap();
        assert_eq!(back.len(), sound.len());
        assert!(alike(&sound[RATE * 7..RATE * 9], &back[RATE * 7..RATE * 9]) > 0.65);
        assert!(back.chunks(FRAME).filter(|f| f.iter().all(|s| *s == 0.0)).count() >= PAGE - 1);
    }

    #[test]
    fn what_is_not_ours_is_refused() {
        assert!(Track::of(Vec::new()).is_err());
        assert!(Track::of(b"OggS but not really".to_vec()).is_err());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("me.opus");
        std::fs::write(&path, "a recording").unwrap();
        assert!(Writer::create(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"a recording");
    }

    #[test]
    fn nothing_recorded_is_an_empty_track() {
        let (_dir, path) = written(&[], 1);
        let track = Track::open(&path).unwrap();
        assert_eq!((track.ms(), track.all().unwrap().len()), (0, 0));
    }
}
