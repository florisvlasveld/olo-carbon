//! The commands without a window. The service does what they ask.

use std::process::ExitCode;

use carbon_core::{
    costs::{self, Month},
    models::model,
    service::{Answer, Ask, Now},
    store::{State, Store},
    transcript::clock,
};

use jiff::{Zoned, tz::TimeZone};

use crate::{say, service};

pub const HELP: &str = "Carbon records meetings and writes down who said what

  carbon                         opens the window
  carbon --record [TITLE]        records a call: your microphone, and what the
                                 computer plays
  carbon --record --room [TITLE] records people in one room
  carbon --pause                 pauses, or goes on
  carbon --stop                  stops, and transcribes with your model
  carbon --status                says what is going on
  carbon --list                  lists the recordings, the newest first
  carbon --transcribe ID         transcribes a recording, again if it was before
  carbon --print ID              prints a transcript
  carbon --costs [YYYY-MM]       prints what cloud models cost, for a spreadsheet
  carbon --show ID               opens a recording in the window
  carbon --check-update          prints which new version there is, as JSON
  carbon --update                installs it, but not while Carbon is at work
  carbon --version
";

fn fail(why: impl std::fmt::Display) -> ExitCode {
    eprintln!("carbon: {why}");
    ExitCode::FAILURE
}

/// Asks, and says why not when it wasn't done.
fn ask(ask: &Ask) -> Result<Answer, ExitCode> {
    match service::line().and_then(|mut l| l.ask(ask)) {
        Ok(Answer::No(n)) => Err(fail(say::no(&n))),
        Ok(a) => Ok(a),
        Err(e) => Err(fail(format!("the service doesn't answer: {e}"))),
    }
}

fn now() -> Result<Now, ExitCode> {
    match ask(&Ask::Now)? {
        Answer::Now(n) => Ok(n),
        _ => Err(fail("the service is another version")),
    }
}

/// Does what was asked and prints the recording's ID if there is one.
fn does(what: &Ask) -> Result<ExitCode, ExitCode> {
    if let Answer::Done(Some(id)) = ask(what)? {
        println!("{id}");
    }
    Ok(ExitCode::SUCCESS)
}

fn status() -> Result<ExitCode, ExitCode> {
    let n = now()?;
    match &n.live {
        Some(l) => println!("{} {} {} {}", if l.paused { "paused" } else { "recording" }, l.id, clock(l.ms), l.title),
        None => println!("not recording"),
    }
    for t in &n.tasks {
        println!("transcribing {} with {}: {}", t.id, t.model, say::step(t.step).0);
    }
    for f in &n.fetches {
        let said = f.fault.as_ref().map_or_else(|| format!("{} of {}", say::bytes(f.done), say::bytes(f.of)), say::fault);
        println!("downloading {}: {said}", f.model);
    }
    Ok(ExitCode::SUCCESS)
}

fn store() -> Result<Store, ExitCode> {
    Store::open().map_err(|e| fail(format!("its folder can't be used: {e}")))
}

fn list() -> Result<ExitCode, ExitCode> {
    for r in store()?.recordings() {
        let state = match r.state {
            State::Recording => "recording",
            State::Recorded => "no transcript",
            State::Done => "transcribed",
        };
        println!("{}\t{}\t{state}\t{}", r.id, clock(r.ms), r.title);
    }
    Ok(ExitCode::SUCCESS)
}

fn print(id: &str) -> Result<ExitCode, ExitCode> {
    let s = store()?;
    if s.recording(id).is_none() {
        return Err(fail("there is no such recording"));
    }
    print!("{}", s.transcript(id).ok_or_else(|| fail("it has no transcript yet"))?.markdown());
    Ok(ExitCode::SUCCESS)
}

/// What cloud models cost, ever or in one month.
fn costs(month: Option<&str>) -> Result<ExitCode, ExitCode> {
    let s = store()?;
    let all = costs::months(&s.payments(), &s.recordings(), &Zoned::now());
    let of = |m: &&Month| month.is_none_or(|on| on == format!("{}-{:02}", m.year, m.month));
    print!("{}", costs::csv(all.iter().filter(of).flat_map(|m| &m.costs), |id| model(id).map_or_else(|| id.to_owned(), |m| m.name.clone()), &TimeZone::system()));
    Ok(ExitCode::SUCCESS)
}

/// None when a window is what was asked for.
pub fn run(args: &[String]) -> Option<ExitCode> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let did = match args[..] {
        ["--help" | "-h"] => {
            print!("{HELP}");
            Ok(ExitCode::SUCCESS)
        }
        ["--version"] => {
            println!("carbon {}", crate::version());
            Ok(ExitCode::SUCCESS)
        }
        ["--record", ref rest @ ..] => {
            let room = rest.first() == Some(&"--room");
            does(&Ask::Start { title: rest[usize::from(room)..].join(" "), room, guests: Vec::new() })
        }
        ["--pause"] => now().and_then(|n| does(&Ask::Pause(!n.live.is_some_and(|l| l.paused)))),
        ["--stop"] => does(&Ask::Stop),
        ["--status"] => status(),
        ["--list"] => list(),
        ["--costs"] => costs(None),
        ["--costs", month] => costs(Some(month)),
        ["--print", id] => print(id),
        ["--transcribe", id] => does(&Ask::Transcribe { id: id.into(), model: None, over: false }),
        [] | ["--show", _] => return None,
        _ => {
            eprint!("{HELP}");
            Err(ExitCode::FAILURE)
        }
    };
    Some(did.unwrap_or_else(|code| code))
}
