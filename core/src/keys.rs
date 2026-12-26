//! The keys of providers. They are in the login keyring and nowhere else:
//! not in the settings, not in a log.

use std::path::PathBuf;

use crate::{cloud::Provider, fault::Fault, net};

/// A folder for the keys of a test. It goes with a stand-in's address: a
/// real key never goes to a stand-in, and a test never opens the real
/// keyring.
pub const INSTEAD: &str = "CARBON_KEYS";

const APP: &str = "io.github.florisvlasveld.Carbon";

/// A provider's key. It prints as nothing, so that no message can hold it.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    /// From what was typed or pasted. None when it can't be one: what goes
    /// in a header has no spaces, and no letters beyond ASCII.
    pub fn new(typed: &str) -> Option<Key> {
        let t = typed.trim();
        ((8..=512).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_graphic())).then(|| Key(t.into()))
    }

    /// For the keyring and the request's header.
    pub(crate) fn reveal(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("(key)")
    }
}

fn folder() -> Result<Option<PathBuf>, Fault> {
    let folder = std::env::var_os(INSTEAD).filter(|v| !v.is_empty()).map(PathBuf::from);
    match (net::instead(crate::cloud::INSTEAD)?, folder) {
        (None, None) => Ok(None),
        (Some(_), Some(f)) => Ok(Some(f)),
        _ => Err(Fault::Keyring(format!("{INSTEAD} and {} go together", crate::cloud::INSTEAD))),
    }
}

fn trouble(e: impl std::fmt::Display) -> Fault {
    Fault::Keyring(e.to_string())
}

fn attributes(who: Provider) -> [(&'static str, &'static str); 2] {
    [("application", APP), ("provider", who.id())]
}

/// The key that is kept for a provider. It waits for the keyring: never on
/// a window's own thread. A locked one is trouble, and nobody is asked to
/// open it: this may be the service, hours after anybody was here.
pub fn kept(who: Provider) -> Result<Option<Key>, Fault> {
    let found = match folder()? {
        Some(f) => std::fs::read(f.join(who.id())).ok(),
        None if olo_system::secrets::locked() => return Err(trouble("it is locked")),
        None => olo_system::secrets::lookup(&attributes(who)).map_err(trouble)?,
    };
    Ok(found.and_then(|bytes| String::from_utf8(bytes).ok()).and_then(|t| Key::new(&t)))
}

/// Whether there is one, as far as can be seen without asking anybody.
pub fn there(who: Provider) -> bool {
    matches!(kept(who), Ok(Some(_)))
}

pub fn keep(who: Provider, key: &Key) -> Result<(), Fault> {
    if let Some(f) = folder()? {
        return std::fs::create_dir_all(&f).and_then(|()| crate::store::replace_as(&f.join(who.id()), key.reveal().as_bytes(), 0o600)).map_err(trouble);
    }
    if olo_system::secrets::locked() && !olo_system::secrets::unlock().unwrap_or(false) {
        return Err(trouble("it is locked"));
    }
    olo_system::secrets::store(&format!("Carbon: {}", who.name()), &attributes(who), key.reveal().as_bytes()).map_err(trouble)
}

pub fn forget(who: Provider) -> Result<(), Fault> {
    if let Some(f) = folder()? {
        return match std::fs::remove_file(f.join(who.id())) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(trouble(e)),
            _ => Ok(()),
        };
    }
    olo_system::secrets::delete(&attributes(who)).map(drop).map_err(trouble)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_what_fits_in_a_header() {
        assert_eq!(Key::new("  0123456789abcdef\n").unwrap().reveal(), "0123456789abcdef");
        for no in ["", "short", "two words here", "clé-0123456789", &"a".repeat(513)] {
            assert!(Key::new(no).is_none(), "{no}");
        }
        assert_eq!(format!("{:?}", Key::new("0123456789abcdef")), "Some((key))");
    }
}
