//! Models brought in from Hugging Face: gone on with after a break, and
//! under their own name only when the checksum is right.

use std::{
    fs::{File, OpenOptions},
    io::{Read as _, Seek as _, SeekFrom, Write as _},
    path::Path,
    time::Duration,
};

use sha2::{Digest as _, Sha256};

use crate::{engine::Stop, fault::Fault, models::Download, net};

/// Set to a stand-in's address, the models come from there.
pub const INSTEAD: &str = "CARBON_MODELS";

fn disk(e: std::io::Error) -> Fault {
    Fault::Disk(e.to_string())
}

/// Brings a model into `folder`, telling how many bytes are there. What was
/// fetched before a break stays, and the next time goes on from there.
pub fn fetch(what: &Download, folder: &Path, stop: &Stop, on: &mut dyn FnMut(u64)) -> Result<(), Fault> {
    if what.there(folder) {
        return Ok(());
    }
    let address = net::instead(INSTEAD)?.map_or_else(|| what.url.clone(), |at| format!("{at}/{}", what.file));
    fetch_from(&address, what, folder, stop, on)
}

/// The same from this address.
pub fn fetch_from(address: &str, what: &Download, folder: &Path, stop: &Stop, on: &mut dyn FnMut(u64)) -> Result<(), Fault> {
    std::fs::create_dir_all(folder).map_err(disk)?;
    let part = folder.join(format!("{}.part", what.file));
    let mut file = OpenOptions::new().create(true).read(true).write(true).truncate(false).open(&part).map_err(disk)?;
    let mut there = file.seek(SeekFrom::End(0)).map_err(disk)?;
    if there > what.bytes {
        file.set_len(0).map_err(disk)?;
        there = 0;
    }
    // (Hours on a slow line. A line that stands still ends sooner.)
    let agent: ureq::Agent = {
        let config = net::agent(Duration::from_secs(6 * 3600), 5).config().clone();
        let mut timeouts = ureq::Agent::config_builder().tls_config(config.tls_config().clone()).http_status_as_error(false).max_redirects(5);
        timeouts = timeouts.timeout_connect(Some(Duration::from_secs(20))).timeout_recv_response(Some(Duration::from_secs(60)));
        timeouts.build().into()
    };
    let (began, mut breaks) = (there, 0);
    while there < what.bytes {
        stop.check()?;
        match piece(&agent, address, &mut file, &mut there, what.bytes, stop, on) {
            Ok(()) => breaks = 0,
            // (Without any network nothing came at all. Somebody waits to hear that.)
            Err(f) if f.passes() && breaks < if there == began { 1 } else { 4 } => {
                breaks += 1;
                tracing::info!("a download broke off, try {breaks}");
                stop.rest(1 << breaks)?;
            }
            Err(f) => return Err(f),
        }
    }
    file.sync_all().map_err(disk)?;
    file.seek(SeekFrom::Start(0)).map_err(disk)?;
    let (mut sum, mut buffer) = (Sha256::new(), vec![0; 1 << 20]);
    loop {
        stop.check()?;
        match file.read(&mut buffer).map_err(disk)? {
            0 => break,
            n => sum.update(&buffer[..n]),
        }
    }
    let sum = sum.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>();
    if sum != what.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err(Fault::NoModel("the download is damaged. Try it again".into()));
    }
    std::fs::rename(&part, what.at(folder)).map_err(disk)
}

fn piece(agent: &ureq::Agent, address: &str, file: &mut File, there: &mut u64, whole: u64, stop: &Stop, on: &mut dyn FnMut(u64)) -> Result<(), Fault> {
    let lost = |e: &dyn std::fmt::Display| Fault::Offline(e.to_string());
    let mut answer = agent.get(address).header("Range", format!("bytes={there}-")).call().map_err(|e| lost(&e))?;
    match answer.status().as_u16() {
        206 => {}
        // It doesn't do parts: from the beginning.
        200 => {
            file.set_len(0).map_err(disk)?;
            file.seek(SeekFrom::Start(0)).map_err(disk)?;
            *there = 0;
        }
        429 | 500.. => return Err(Fault::Later(None)),
        n => return Err(Fault::Refused(n, "the model can't be downloaded".into())),
    }
    let mut from = answer.body_mut().as_reader();
    let mut buffer = vec![0; 1 << 18];
    while *there < whole {
        stop.check()?;
        let n = from.read(&mut buffer).map_err(|e| lost(&e))?;
        if n == 0 {
            return Err(Fault::Offline("the download broke off".into()));
        }
        let n = n.min((whole - *there) as usize);
        file.write_all(&buffer[..n]).map_err(disk)?;
        *there += n as u64;
        on(*there);
    }
    Ok(())
}
