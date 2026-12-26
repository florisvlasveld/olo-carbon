//! What every request over the network shares.

use std::time::Duration;

use crate::fault::Fault;

/// TLS by rustls with the system's certificates, as Olo's own clients.
pub(crate) fn agent(patience: Duration, redirects: u32) -> ureq::Agent {
    olo_pqc::tls::install_default();
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder().tls_config(tls).timeout_global(Some(patience)).timeout_connect(Some(Duration::from_secs(20))).http_status_as_error(false).max_redirects(redirects).build().into()
}

/// An address given for tests instead of the real one. A program built for
/// trying things out has to have one, on this computer: a test never meets
/// a real provider.
pub(crate) fn instead(variable: &str) -> Result<Option<String>, Fault> {
    match std::env::var(variable).ok().filter(|v| !v.is_empty()) {
        Some(v) if v.starts_with("http://127.0.0.1:") => Ok(Some(v)),
        Some(_) => Err(Fault::Refused(0, format!("{variable} has to be a stand-in on this computer (http://127.0.0.1:…)"))),
        None if cfg!(debug_assertions) => Err(Fault::Refused(0, format!("this build is for tests and meets only a stand-in: set {variable}"))),
        None => Ok(None),
    }
}

/// Bytes as a WAV file: 16 bits, one channel, [`RATE`](crate::RATE).
pub(crate) fn wav(sound: &[f32]) -> Vec<u8> {
    let rate = crate::RATE as u32;
    let bytes = sound.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend(b"\x02\0\x10\0data");
    out.extend(bytes.to_le_bytes());
    out.extend(sound.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()));
    out
}
