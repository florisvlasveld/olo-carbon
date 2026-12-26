//! Why something didn't work, in a form that says what can be done.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::cloud::Provider;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    /// No connection, or an answer that broke off.
    Offline(String),
    /// The provider is busy or broken for now; after so many seconds if it
    /// said so.
    Later(Option<u64>),
    /// There is no login on this computer.
    NoLogin,
    /// The login has ended: sign in again.
    LoginEnded,
    /// This kind of login isn't one Carbon can use.
    LoginKind(String),
    /// Google refuses: its status and its words.
    Refused(u16, String),
    /// There is no key for this provider.
    NoKey(Provider),
    /// The provider doesn't know the key, or not any more.
    BadKey(Provider),
    /// The person's credit there is used up.
    NoCredit(Provider),
    /// A provider with a key refuses: its status and its words. 0: it
    /// began, and failed.
    Declined(Provider, u16, String),
    /// The login keyring is locked, or can't be used.
    Keyring(String),
    /// The model isn't on this computer, or its file is damaged.
    NoModel(String),
    /// The program that runs local models failed.
    Engine(String),
    /// The recording can't be read.
    Sound(String),
    /// The disk is full, or a file can't be written.
    Disk(String),
    /// The person's own limit for this month would be passed.
    Limit,
    Stopped,
}

impl Fault {
    /// Whether the same thing may work in a moment.
    pub fn passes(&self) -> bool {
        matches!(self, Fault::Offline(_) | Fault::Later(_))
    }

    /// What it is, for a log. A provider's words can hold what is the
    /// person's own.
    pub fn kind(&self) -> &'static str {
        match self {
            Fault::Offline(_) => "no connection",
            Fault::Later(_) => "too busy",
            Fault::NoLogin | Fault::NoKey(_) => "no login",
            Fault::LoginEnded | Fault::LoginKind(_) | Fault::BadKey(_) => "a login that isn't accepted",
            Fault::NoCredit(_) => "no credit",
            Fault::Refused(..) | Fault::Declined(..) => "refused",
            Fault::Keyring(_) => "the keyring",
            Fault::NoModel(_) | Fault::Engine(_) => "the model",
            Fault::Sound(_) => "the sound",
            Fault::Disk(_) => "the disk",
            Fault::Limit => "the limit",
            Fault::Stopped => "stopped",
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Offline(e) => write!(f, "the provider can't be reached ({e})"),
            Fault::Later(_) => f.write_str("the provider is too busy at the moment"),
            Fault::NoLogin => f.write_str("there is no Google Cloud login on this computer"),
            Fault::LoginEnded => f.write_str("the Google Cloud login has ended"),
            Fault::LoginKind(k) => write!(f, "Carbon can't use this kind of Google Cloud login ({k})"),
            Fault::Refused(n, e) => write!(f, "the provider refused ({n}): {e}"),
            Fault::NoKey(p) => write!(f, "there is no key for {}", p.name()),
            Fault::BadKey(p) => write!(f, "{} doesn't accept the key", p.name()),
            Fault::NoCredit(p) => write!(f, "the credit at {} is used up", p.name()),
            Fault::Declined(p, n, e) => write!(f, "{} refused ({n}): {e}", p.name()),
            Fault::Keyring(e) => write!(f, "the login keyring can't be used: {e}"),
            Fault::NoModel(e) => write!(f, "the model can't be used: {e}"),
            Fault::Engine(e) => write!(f, "the local model failed: {e}"),
            Fault::Sound(e) => write!(f, "the recording can't be read: {e}"),
            Fault::Disk(e) => write!(f, "a file can't be written: {e}"),
            Fault::Limit => f.write_str("this would pass the limit for this month"),
            Fault::Stopped => f.write_str("stopped"),
        }
    }
}

impl std::error::Error for Fault {}
