//! The line to the service: a socket in the person's runtime folder, which
//! nobody else can enter. Each line there is a question in JSON, and gets
//! one line back. [`Ask::Watch`] gets one for every change after that.

use std::{
    io::{self, BufRead as _, BufReader, Write as _},
    os::unix::{
        fs::PermissionsExt as _,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    time::Duration,
};

use crate::service::{Answer, Ask, Now, Service};

/// A question is a few hundred bytes, or the settings with a list of names.
const LONGEST: u64 = 1 << 20;

pub fn place() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("carbon.sock"))
}

/// Answers from now on, on threads of its own. Only for who knows that no
/// other service runs: a socket that lies there is taken for an old one.
pub fn serve(service: &Service, path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    let service = service.clone();
    let hears = move || {
        for line in listener.incoming().flatten() {
            let service = service.clone();
            let answers = move || {
                if let Err(e) = answer(&service, &line) {
                    tracing::debug!("a line ended: {e}");
                }
            };
            let _ = std::thread::Builder::new().name("carbon-line".into()).spawn(answers);
        }
    };
    std::thread::Builder::new().name("carbon-lines".into()).spawn(hears).map(drop)
}

fn say<T: serde::Serialize>(mut to: &UnixStream, what: &T) -> io::Result<()> {
    let mut line = serde_json::to_vec(what)?;
    line.push(b'\n');
    to.write_all(&line)
}

fn answer(service: &Service, line: &UnixStream) -> io::Result<()> {
    // (Someone who stopped reading holds nothing up for long.)
    line.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut from = BufReader::new(line);
    loop {
        let mut text = String::new();
        if io::Read::take(&mut from, LONGEST).read_line(&mut text)? == 0 {
            return Ok(());
        }
        match serde_json::from_str(&text)? {
            Ask::Watch => {
                let mut ended = Ok(());
                service.watch(|now| {
                    ended = say(line, &Answer::Now(now));
                    ended.is_ok()
                });
                return ended;
            }
            Ask::Now => say(line, &service.ask(Ask::Now))?,
            ask => {
                let _until = service.answers();
                say(line, &service.ask(ask))?;
            }
        }
    }
}

/// The other end: a window, the command line.
pub struct Line(BufReader<UnixStream>);

impl Line {
    pub fn to(path: &Path) -> io::Result<Line> {
        UnixStream::connect(path).map(|s| Line(BufReader::new(s)))
    }

    fn next(&mut self) -> io::Result<Answer> {
        let mut text = String::new();
        if self.0.read_line(&mut text)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(serde_json::from_str(&text)?)
    }

    pub fn ask(&mut self, ask: &Ask) -> io::Result<Answer> {
        say(self.0.get_ref(), ask)?;
        self.next()
    }

    /// Hears of every change until `on` says no, or the service ends.
    pub fn watch(mut self, mut on: impl FnMut(Now) -> bool) -> io::Result<()> {
        say(self.0.get_ref(), &Ask::Watch)?;
        loop {
            let Answer::Now(now) = self.next()? else { return Ok(()) };
            if !on(now) {
                return Ok(());
            }
        }
    }
}
