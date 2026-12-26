//! More names and terms, from another program on this computer: the one that
//! `names_command` in settings.json names, with its arguments. It prints one
//! on each line, and is asked before each transcription. When it fails, its
//! last answer is used.

use std::{
    io::Read as _,
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

use crate::store::Store;

const PATIENCE: Duration = Duration::from_secs(10);
const LONGEST: u64 = 1 << 20;

/// What a program prints, when it ends well and in time.
pub(crate) fn output(mut command: Command, patience: Duration, longest: u64) -> Result<Vec<u8>, String> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("can't be started: {e}"))?;
    let out = child.stdout.take().ok_or("has no output")?;
    let (to, from) = mpsc::channel();
    let reads = move || {
        let mut text = Vec::new();
        let _ = to.send(out.take(longest).read_to_end(&mut text).map(|_| text));
    };
    let reading = std::thread::Builder::new().name("carbon-output".into()).spawn(reads);
    let text = if reading.is_ok() { from.recv_timeout(patience).map_err(|_| "takes too long") } else { Err("can't be read") };
    // (After its last word it may still not end, or have more to say.)
    if text.is_err() || !matches!(child.try_wait(), Ok(Some(_))) {
        std::thread::sleep(Duration::from_millis(200));
        let _ = child.kill();
    }
    let ended = child.wait().map_err(|e| e.to_string())?;
    let text = text?.map_err(|e| e.to_string())?;
    if ended.success() { Ok(text) } else { Err(format!("failed ({ended})")) }
}

fn read(text: &[u8]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in String::from_utf8_lossy(text).lines() {
        let term = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if (1..=100).contains(&term.chars().count()) && seen.insert(term.to_lowercase()) {
            found.push(term);
        }
    }
    found
}

/// Waits for the program: not on a window's own thread.
pub fn terms(store: &Store, command: &[String]) -> Vec<String> {
    let Some((program, args)) = command.split_first() else { return Vec::new() };
    let mut c = Command::new(program);
    c.args(args);
    // (What it says isn't for a log, and neither are its arguments.)
    match output(c, PATIENCE, LONGEST) {
        Ok(text) => {
            let terms = read(&text);
            if let Err(e) = store.save_terms(&terms) {
                tracing::warn!("the terms can't be kept: {e}");
            }
            terms
        }
        Err(why) => {
            tracing::warn!("the names command {why}, so its last answer is used");
            store.terms()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn sh(script: &str) -> Vec<String> {
        ["/bin/sh", "-c", script].map(str::to_owned).to_vec()
    }

    #[test]
    fn a_program_gives_terms_and_its_last_answer_stays() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir_in("/var/tmp").unwrap();
        let store = Store::at(dir.path().join("data"), dir.path().join("config"), dir.path().join("Documents")).unwrap();
        assert_eq!(terms(&store, &[]), [""; 0]);
        assert_eq!(terms(&store, &sh("exit 1")), [""; 0]);
        assert_eq!(terms(&store, &sh("printf 'Contoso\\n\\n  Mona   Visser \\ncontoso\\n'")), ["Contoso", "Mona Visser"]);
        let kept = dir.path().join("data/terms.json");
        assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o600);
        // One that fails says nothing, whatever it printed.
        for bad in [sh("echo half; exit 1"), vec!["/nowhere/names".into()]] {
            assert_eq!(terms(&store, &bad), ["Contoso", "Mona Visser"]);
        }
        // None is an answer too.
        assert_eq!(terms(&store, &sh("true")), [""; 0]);
        assert_eq!(terms(&store, &sh("exit 1")), [""; 0]);
    }

    #[test]
    fn a_program_that_hangs_is_ended() {
        let began = Instant::now();
        let mut c = Command::new("/bin/sleep");
        c.arg("60");
        assert_eq!(output(c, Duration::from_millis(300), 100), Err("takes too long".into()));
        let mut c = Command::new("/usr/bin/yes");
        c.arg("x");
        assert!(output(c, Duration::from_secs(5), 100).is_err());
        assert!(began.elapsed() < Duration::from_secs(5));
    }
}
