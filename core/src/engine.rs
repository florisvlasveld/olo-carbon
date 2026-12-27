//! The local models from Carbon's side: `carbon-engine` started, asked and
//! ended.

use std::{
    fs::File,
    io::{BufRead as _, BufReader, Lines, Write as _},
    os::{
        fd::AsRawFd as _,
        unix::process::{CommandExt as _, ExitStatusExt as _},
    },
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use olo_sync::Mutex;
use serde::{Deserialize, Serialize};

use crate::{
    cut::{Part, Span},
    fault::Fault,
    talk::{Ask, Say, Turn, Word},
};

/// Ends work from another thread, also a model in the middle of a part.
#[derive(Clone, Default)]
pub struct Stop(Arc<Stopping>);

#[derive(Default)]
struct Stopping {
    asked: AtomicBool,
    child: Mutex<Option<Child>>,
}

impl Stop {
    pub fn stop(&self) {
        self.0.asked.store(true, Ordering::SeqCst);
        if let Some(child) = &mut *self.0.child.lock().unwrap() {
            let _ = child.kill();
        }
    }

    pub fn asked(&self) -> bool {
        self.0.asked.load(Ordering::SeqCst)
    }

    pub fn check(&self) -> Result<(), Fault> {
        if self.asked() { Err(Fault::Stopped) } else { Ok(()) }
    }

    /// Waits, or stops waiting when asked to stop.
    pub fn rest(&self, seconds: u64) -> Result<(), Fault> {
        for _ in 0..seconds * 5 {
            self.check()?;
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        self.check()
    }
}

/// What was found in a track before any words.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heard {
    pub ms: i64,
    pub speech: Vec<Span>,
    pub turns: Vec<Turn>,
}

/// What runs local models. (A trait for the tests, which have a stand-in.)
pub trait Engine {
    fn hear(&mut self, track: &Path, detector: &Path, diarizer: &Path) -> Result<Heard, Fault>;
    /// The words of each part, told as they come: the part's number and
    /// its words.
    fn write(&mut self, track: &Path, model: &Path, parts: &[Part], names: &[String], got: &mut dyn FnMut(usize, Vec<Word>) -> Result<(), Fault>) -> Result<(), Fault>;
    /// What each voice sounds like ([`crate::voice`]), from where it is
    /// heard in a track. None for one that says too little.
    fn voices(&mut self, track: &Path, model: &Path, whose: &[Vec<Span>]) -> Result<Vec<Option<Vec<f32>>>, Fault>;
}

/// The engine that came with this program, and where it was.
static OWN: OnceLock<Option<(File, PathBuf)>> = OnceLock::new();

fn own() -> Option<&'static (File, PathBuf)> {
    OWN.get_or_init(|| {
        let path = std::env::current_exe().ok()?.with_file_name("carbon-engine");
        Some((File::open(&path).ok()?, path))
    })
    .as_ref()
}

/// Holds on to the engine that is next to this program now. An update can put
/// another one there while something is recorded, and that one only knows how
/// to talk to the new program.
pub fn hold() {
    own();
}

/// The real one.
pub struct Program {
    path: PathBuf,
    /// What it is called in a list of processes.
    name: PathBuf,
    stop: Stop,
    talk: Option<(ChildStdin, Lines<BufReader<ChildStdout>>)>,
}

impl Program {
    /// The engine next to this program, or `$CARBON_ENGINE`.
    pub fn new(stop: &Stop) -> Program {
        if let Some(path) = std::env::var_os("CARBON_ENGINE") {
            return Program::at(path.into(), stop);
        }
        match own() {
            Some((file, name)) => Program::held(file, name, stop),
            None => Program::at("carbon-engine".into(), stop),
        }
    }

    /// The program that this file is, whatever has its name by now.
    fn held(file: &File, name: &Path, stop: &Stop) -> Program {
        Program { path: format!("/proc/self/fd/{}", file.as_raw_fd()).into(), name: name.into(), stop: stop.clone(), talk: None }
    }

    pub fn at(path: PathBuf, stop: &Stop) -> Program {
        Program { name: path.clone(), path, stop: stop.clone(), talk: None }
    }

    /// Why it is gone.
    fn gone(&mut self) -> Fault {
        self.talk = None;
        let child = self.stop.0.child.lock().unwrap().take();
        if self.stop.asked() {
            child.map(|mut c| c.wait());
            return Fault::Stopped;
        }
        let status = child.and_then(|mut c| c.wait().ok());
        Fault::Engine(match status.map(|s| (s.signal(), s.code())) {
            Some((Some(9), _)) => "it was ended, probably because the computer ran out of memory".into(),
            Some((Some(n), _)) => format!("it crashed (signal {n})"),
            Some((None, Some(n))) => format!("it ended early (code {n})"),
            _ => "it ended early".into(),
        })
    }

    fn ask(&mut self, ask: &Ask, on: &mut dyn FnMut(Say) -> Result<(), Fault>) -> Result<(), Fault> {
        self.stop.check()?;
        if self.talk.is_none() {
            let mut child = Command::new(&self.path).arg0(&self.name).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| Fault::Engine(format!("carbon-engine can't be started: {e}")))?;
            self.talk = child.stdin.take().zip(child.stdout.take()).map(|(i, o)| (i, BufReader::new(o).lines()));
            *self.stop.0.child.lock().unwrap() = Some(child);
            if self.stop.asked() {
                // (Stopped between the check and here: nobody has ended it.)
                self.stop.stop();
            }
        }
        let line = serde_json::to_string(ask).expect("plain data");
        let Some((to, from)) = &mut self.talk else { return Err(self.gone()) };
        if writeln!(to, "{line}").is_err() {
            return Err(self.gone());
        }
        loop {
            let Some(Ok(line)) = from.next() else { return Err(self.gone()) };
            match serde_json::from_str(&line) {
                Ok(Say::Trouble(e)) => return Err(Fault::Engine(e)),
                Ok(Say::Written) => return Ok(()),
                Ok(say) => {
                    let last = !matches!(say, Say::Words { .. });
                    on(say)?;
                    if last {
                        return Ok(());
                    }
                }
                Err(e) => return Err(Fault::Engine(format!("an answer that can't be read: {e}"))),
            }
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.talk = None;
        if let Some(mut child) = self.stop.0.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Engine for Program {
    fn hear(&mut self, track: &Path, detector: &Path, diarizer: &Path) -> Result<Heard, Fault> {
        let mut found = Heard::default();
        self.ask(&Ask::Hear { track: track.into(), detector: detector.into(), diarizer: Some(diarizer.into()) }, &mut |say| {
            if let Say::Heard { ms, speech, turns } = say {
                found = Heard { ms, speech, turns };
            }
            Ok(())
        })?;
        Ok(found)
    }

    fn write(&mut self, track: &Path, model: &Path, parts: &[Part], names: &[String], got: &mut dyn FnMut(usize, Vec<Word>) -> Result<(), Fault>) -> Result<(), Fault> {
        self.ask(&Ask::Write { track: track.into(), model: model.into(), parts: parts.to_vec(), names: names.to_vec() }, &mut |say| if let Say::Words { part, words, .. } = say { got(part, words) } else { Ok(()) })
    }

    fn voices(&mut self, track: &Path, model: &Path, whose: &[Vec<Span>]) -> Result<Vec<Option<Vec<f32>>>, Fault> {
        let mut found = Vec::new();
        self.ask(&Ask::Voices { track: track.into(), model: model.into(), whose: whose.to_vec() }, &mut |say| {
            if let Say::Voices(v) = say {
                found = v;
            }
            Ok(())
        })?;
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An update puts another engine there in the middle of a recording. The
    /// service that made it can only talk to its own.
    #[test]
    fn an_engine_that_was_replaced_is_still_the_one_that_runs() {
        let dir = tempfile::tempdir().unwrap();
        let (path, new) = (dir.path().join("carbon-engine"), dir.path().join("new"));
        // (`cat` says back what it is told, `true` says nothing.)
        let of = |name: &str| ["/usr/bin", "/bin"].iter().map(|d| Path::new(d).join(name)).find(|p| p.exists()).unwrap();
        std::fs::copy(of("cat"), &path).unwrap();
        let file = File::open(&path).unwrap();
        std::fs::copy(of("true"), &new).unwrap();
        std::fs::rename(&new, &path).unwrap();
        let said = |mut p: Program| match p.ask(&Ask::Hear { track: "a".into(), detector: "b".into(), diarizer: None }, &mut |_| Ok(())) {
            Err(Fault::Engine(e)) => e,
            other => panic!("{other:?}"),
        };
        assert!(said(Program::held(&file, &path, &Stop::default())).contains("can't be read"));
        assert!(!said(Program::at(path, &Stop::default())).contains("can't be read"));
    }
}
