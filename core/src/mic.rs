//! Which microphone is recorded: the one that Olo uses, or one the person
//! chose for Carbon.
//!
//! Olo's own default is the better of the two for the same microphone: it
//! comes through the voice processing, which takes out what the speakers
//! play. Chosen by its name it would come raw, and the others in a call
//! would be written down as the person. So a chosen microphone that Olo
//! uses already is recorded as the default.

use olo_system::audio::Device;
use serde::{Deserialize, Serialize};

/// A microphone somebody chose.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mic {
    /// The sound server's name for it.
    pub name: String,
    /// What people call it, for when it isn't connected.
    pub label: String,
}

/// What to ask the sound server for, None being its default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Default,
    Named(String),
    /// It isn't connected: the default stands in.
    Missing,
}

impl Source {
    pub fn name(&self) -> Option<&str> {
        if let Source::Named(n) = self { Some(n) } else { None }
    }
}

pub fn source(chosen: Option<&str>, inputs: &[Device]) -> Source {
    let Some(chosen) = chosen else { return Source::Default };
    match inputs.iter().find(|d| d.name == chosen) {
        None => Source::Missing,
        Some(d) if d.is_default => Source::Default,
        Some(d) => Source::Named(d.name.clone()),
    }
}

/// The same with the microphones that are there now. (When the sound server
/// doesn't answer, nothing can be recorded from either.)
pub fn now(chosen: Option<&str>) -> Source {
    if chosen.is_none() {
        return Source::Default;
    }
    source(chosen, &olo_system::audio::devices().map(|d| d.inputs).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, is_default: bool) -> Device {
        Device {
            name: name.into(),
            description: name.to_uppercase(),
            volume: olo_system::audio::Volume { level: 1.0, muted: false },
            channels: 1,
            is_default,
            bluetooth: None,
            private: false,
            input_unavailable: false,
        }
    }

    #[test]
    fn a_chosen_microphone_that_olo_uses_keeps_its_voice_processing() {
        let there = [device("laptop", true), device("headset", false)];
        assert_eq!(source(None, &there), Source::Default);
        assert_eq!(source(Some("laptop"), &there), Source::Default);
        assert_eq!(source(Some("headset"), &there), Source::Named("headset".into()));
    }

    #[test]
    fn one_that_isnt_connected_is_stood_in_for() {
        assert_eq!(source(Some("headset"), &[device("laptop", true)]), Source::Missing);
        assert_eq!(source(Some("headset"), &[]), Source::Missing);
    }
}
