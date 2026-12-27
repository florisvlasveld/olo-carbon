//! The models Carbon offers, and how they compare: quality for the
//! languages someone speaks, and then what a cloud model costs, or what a
//! local one takes in time, disk and memory.
//!
//! `models.json` is written by `research/bench/catalogue.py`.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use serde::Deserialize;

use crate::cloud::Provider;

/// A file to download, pinned: this version and no other.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Download {
    pub url: String,
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Local {
    #[serde(flatten)]
    pub download: Download,
    /// At most: with less to spare it writes fewer parts at once.
    pub memory_mb: u64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Cloud {
    pub provider: Provider,
    /// Dollars for an hour of sound.
    pub per_hour: f64,
    /// So much more when it is told names.
    #[serde(default)]
    pub names_per_hour: f64,
    /// Where the sound goes.
    #[serde(rename = "where")]
    pub place: String,
    pub longest_min: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub about: String,
    pub licence: Option<String>,
    /// Wrong words in a hundred (characters where a language has no
    /// spaces), by language.
    pub languages: BTreeMap<String, f64>,
    pub source: String,
    /// How many names it can be told. 0: none.
    pub names: usize,
    pub cloud: Option<Cloud>,
    pub local: Option<Local>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Helpers {
    pub detector: Download,
    pub diarizer: Download,
    /// Tells whether two stretches of speech are by the same person.
    pub voice: Download,
}

#[derive(Debug, Deserialize)]
pub struct Catalogue {
    /// The day the prices were looked up.
    pub prices_of: String,
    pub models: Vec<Model>,
    pub helpers: Helpers,
}

/// All of them, best known first.
pub fn catalogue() -> &'static Catalogue {
    static ALL: OnceLock<Catalogue> = OnceLock::new();
    ALL.get_or_init(|| serde_json::from_str(include_str!("models.json")).expect("models.json"))
}

pub fn model(id: &str) -> Option<&'static Model> {
    catalogue().models.iter().find(|m| m.id == id)
}

/// How good a model is for some languages.
#[derive(Debug, Clone, PartialEq)]
pub struct Quality {
    /// 1 to 5.
    pub dots: u8,
    /// Wrong words in a hundred, averaged over the languages measured.
    pub wrong: f64,
    /// Languages nobody measured. The dots say nothing about these.
    pub unknown: Vec<String>,
}

impl Model {
    /// None when none of the languages was measured.
    pub fn quality(&self, languages: &[String]) -> Option<Quality> {
        let (known, unknown): (Vec<_>, Vec<_>) = languages.iter().partition(|l| self.languages.contains_key(*l));
        if known.is_empty() {
            return None;
        }
        let wrong = known.iter().map(|l| self.languages[*l]).sum::<f64>() / known.len() as f64;
        let dots = [2.5, 4.0, 6.0, 10.0].iter().filter(|worst| wrong <= **worst).count() as u8 + 1;
        Some(Quality { dots, wrong, unknown: unknown.into_iter().cloned().collect() })
    }

    /// Dollars for so much sound, with a list of names or without. Local
    /// models cost nothing.
    pub fn cost(&self, ms: i64, names: bool) -> f64 {
        self.cloud.as_ref().map_or(0.0, |c| (c.per_hour + if names { c.names_per_hour } else { 0.0 }) * ms as f64 / 3_600_000.0)
    }
}

/// The languages Carbon knows a figure for, by their codes.
pub fn languages() -> Vec<&'static str> {
    let mut all: Vec<&str> = catalogue().models.iter().flat_map(|m| m.languages.keys().map(String::as_str)).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// The languages someone probably speaks, by the locales of their computer
/// ("nl_NL.UTF-8"), and English. To show how good a model is before they
/// chose any: nothing is told to a model by this.
pub fn likely<'a>(locales: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let known = languages();
    let mut all: Vec<String> = Vec::new();
    for l in locales.into_iter().map(|l| l.split(['_', '.', '@', '-']).next().unwrap_or("")).chain(["en"]) {
        if known.contains(&l) && !all.iter().any(|a| a == l) {
            all.push(l.to_owned());
        }
    }
    all
}

impl Download {
    pub fn at(&self, folder: &Path) -> PathBuf {
        folder.join(&self.file)
    }

    /// Whether it is there. (It gets its name only after its checksum was
    /// right, so the size is enough.)
    pub fn there(&self, folder: &Path) -> bool {
        std::fs::metadata(self.at(folder)).is_ok_and(|m| m.len() == self.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quality(id: &str, languages: &[&str]) -> Option<Quality> {
        model(id).unwrap().quality(&languages.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn every_model_is_whole() {
        let all = catalogue();
        assert_eq!(all.models.len(), 8);
        for m in &all.models {
            assert!(m.cloud.is_some() != m.local.is_some(), "{}", m.id);
            assert!(m.languages.contains_key("nl") && m.languages.contains_key("en"));
        }
        let files = all.models.iter().filter_map(|m| m.local.as_ref()).map(|l| &l.download).chain([&all.helpers.detector, &all.helpers.diarizer, &all.helpers.voice]);
        for d in files {
            assert!(d.url.starts_with("https://huggingface.co/") && d.url.ends_with(&d.file) && d.sha256.len() == 64 && d.bytes > 1_000_000, "{}", d.file);
        }
        assert_eq!(all.models[0].cloud.as_ref().unwrap().place, "EU");
        // Every provider has a model.
        for p in Provider::ALL {
            assert_eq!(all.models.iter().filter(|m| m.cloud.as_ref().is_some_and(|c| c.provider == p)).count(), 1, "{p:?}");
        }
    }

    #[test]
    fn a_computer_says_which_languages_are_likely() {
        assert_eq!(likely(["en_US.UTF-8", "nl_NL.UTF-8"]), ["en", "nl"]);
        assert_eq!(likely(["de_DE@euro", "de"]), ["de", "en"]);
        assert_eq!(likely(["C.UTF-8", "POSIX", "", "xx_YY"]), ["en"]);
    }

    #[test]
    fn quality_is_for_the_languages_asked() {
        let q = quality("google-transcribe-1", &["nl", "en"]).unwrap();
        assert_eq!((q.dots, (q.wrong * 100.0).round()), (4, 345.0));
        assert_eq!(quality("cohere-transcribe-2.0", &["nl", "en"]).unwrap().dots, 4);
        assert_eq!(quality("cohere-transcribe-2.0-nano", &["nl", "en"]).unwrap().dots, 3);
        assert_eq!(quality("parakeet-ultra", &["el"]).unwrap().dots, 1);
        assert_eq!(quality("parakeet-ultra", &["nl", "ja"]).unwrap().unknown, ["ja"]);
        assert_eq!(quality("parakeet-ultra", &["ja"]), None);
    }

    #[test]
    fn cost_counts_the_sound_that_is_sent() {
        let cost = |id, names| (model(id).unwrap().cost(7_200_000, names) * 1000.0).round();
        assert_eq!((cost("google-transcribe-1", false), cost("google-transcribe-1", true)), (380.0, 380.0));
        // Some want more for a list of names.
        assert_eq!((cost("assemblyai-stt-3-7", false), cost("assemblyai-stt-3-7", true)), (420.0, 520.0));
        assert_eq!(cost("parakeet-ultra", true), 0.0);
    }
}
