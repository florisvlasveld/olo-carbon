//! Carbon's words in the person's language, the one Olo is set to. The words
//! it shares with Olo's own programs (Cancel, Quit, Copy) are in Olo's
//! catalogs. Its own are in `words/CODE.txt` in this crate, in the format of
//! Olo's, because a program beside Olo can't add to Olo's catalogs.
//!
//! A word a person reads is handed over as [`w`], [`say!`] or [`count`] with
//! the English as a literal. The tests below find them so in the code, and
//! check that each is in every language.
//!
//! What `carbon` prints in Terminal stays English, and so do the words that
//! Carbon writes in a transcript's file: other programs read both. Olo
//! translates nothing before a window opens or [`olo_kit::words::choose`] is
//! called.

use std::{collections::HashMap, fmt::Display, sync::OnceLock};

use olo_kit::{SharedString, words as kit};

const CATALOGS: [(&str, &str); 12] = [
    ("de", include_str!("../words/de.txt")),
    ("es", include_str!("../words/es.txt")),
    ("fr", include_str!("../words/fr.txt")),
    ("hi", include_str!("../words/hi.txt")),
    ("it", include_str!("../words/it.txt")),
    ("ja", include_str!("../words/ja.txt")),
    ("ko", include_str!("../words/ko.txt")),
    ("nl", include_str!("../words/nl.txt")),
    ("pt-BR", include_str!("../words/pt-BR.txt")),
    ("ru", include_str!("../words/ru.txt")),
    ("zh-Hans", include_str!("../words/zh-Hans.txt")),
    ("zh-Hant", include_str!("../words/zh-Hant.txt")),
];

/// `english` in the language Olo is set to: from Carbon's catalog, else from
/// Olo's, else as it is. Where one English word is two in another language,
/// what it is about stands behind it: `Call [level]`. Nobody sees that.
pub fn w(english: &'static str) -> SharedString {
    if marks() {
        return SharedString::from(format!("⟦{}⟧", bare(english)));
    }
    let language = kit::current();
    if language.code != "en"
        && let Some([first, ..]) = own(language.code).and_then(|words| words.get(english)).map(Vec::as_slice)
    {
        // (Not a literal: the kit shows it as it is, and doesn't look it up
        // again in Olo's catalog.)
        return SharedString::new(*first);
    }
    let said = bare(english);
    if said == english { kit::of(english) } else { SharedString::new(said) }
}

/// Without what it is about.
fn bare(english: &'static str) -> &'static str {
    english.strip_suffix(']').and_then(|e| e.split_once(" [")).map_or(english, |(said, _)| said)
}

/// `CARBON_WORDS=marks` puts marks around every word that comes from here, in
/// a debug build. What a window shows without them can't be translated.
fn marks() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    cfg!(debug_assertions) && *ON.get_or_init(|| std::env::var("CARBON_WORDS").is_ok_and(|v| v == "marks"))
}

/// A sentence with its parts put in: `say!("Recording {}", title)`.
#[macro_export]
macro_rules! say {
    ($pattern:literal $(, $part:expr)* $(,)?) => {
        $crate::words::fill($crate::words::w($pattern), &[$(&$part as &dyn std::fmt::Display),*])
    };
}

pub fn fill(pattern: SharedString, parts: &[&dyn Display]) -> String {
    kit::fill(&pattern, parts)
}

/// A sentence that counts something: `one` and `other` are the English, with
/// `{n}` where the figure goes. A catalog has it under `other`, with a line
/// for each of its language's forms. When `one` has no figure (“For a Week”),
/// it has words of its own in each language.
pub fn count(n: u64, one: &'static str, other: &'static str) -> String {
    let language = kit::current();
    let figure = |s: &str| s.replace("{n}", &n.to_string());
    if marks() {
        return format!("⟦{}⟧", figure(if n == 1 { one } else { other }));
    }
    if n == 1 && !one.contains('1') {
        return w(one).into();
    }
    let Some(forms) = own(language.code).and_then(|words| words.get(other)) else { return figure(if n == 1 { one } else { other }) };
    let name = match language.counting.form(n) {
        kit::Form::One => "one: ",
        kit::Form::Few => "few: ",
        kit::Form::Many => "many: ",
        kit::Form::Other => "other: ",
    };
    let form = forms.iter().find_map(|f| f.strip_prefix(name)).or_else(|| forms.last().map(|f| f.split_once(": ").map_or(*f, |f| f.1)));
    figure(form.unwrap_or(other))
}

type Catalog = HashMap<&'static str, Vec<&'static str>>;

/// The words in the language with this tag, read the first time that a
/// language other than English is wanted.
fn own(code: &str) -> Option<&'static Catalog> {
    static READ: OnceLock<HashMap<&'static str, Catalog>> = OnceLock::new();
    READ.get_or_init(|| CATALOGS.iter().map(|(code, text)| (*code, read(text))).collect()).get(code)
}

/// A catalog: blocks apart by an empty line, the English and then the
/// translation (or a line for each form of a count). `#` begins a comment.
fn read(text: &'static str) -> Catalog {
    let mut words = HashMap::new();
    let mut block: Vec<&'static str> = Vec::new();
    for line in text.lines().chain([""]) {
        if line.trim().is_empty() {
            if block.len() > 1 {
                words.insert(block[0], block[1..].to_vec());
            }
            block.clear();
        } else if !line.starts_with('#') {
            block.push(line);
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_sees_what_a_word_is_about() {
        assert_eq!(["Call [level]", "Call", "[ ]"].map(bare), ["Call", "Call", "[ ]"]);
        assert_eq!(w("Call [level]"), "Call");
    }

    /// The string that begins at `at`, and where it ends.
    fn literal(text: &str, at: usize) -> Option<(String, usize)> {
        let rest = text.get(at..)?.strip_prefix('"')?;
        let mut out = String::new();
        let mut chars = rest.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => return Some((out, at + i + 2)),
                '\\' => match chars.next()?.1 {
                    'n' => out.push('\n'),
                    c => out.push(c),
                },
                c => out.push(c),
            }
        }
        None
    }

    /// The strings handed to `call`.
    fn handed(text: &str, call: &str) -> Vec<String> {
        let mut found = Vec::new();
        for (i, _) in text.match_indices(call) {
            if text[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let at = i + call.len();
            let at = at + text[at..].len() - text[at..].trim_start().len();
            found.extend(literal(text, at).map(|(s, _)| s));
        }
        found
    }

    /// Roles in a window's tree, names that are the same in every language,
    /// what only the log and Terminal say, and what is read aloud to learn a
    /// voice.
    const NO_WORDS: [&str; 20] = [
        "Carbon",
        "ListItem",
        "Button",
        "Status",
        "Meter",
        "Passive",
        "ApplicationStatus",
        "RegisterStatusNotifierItem",
        "Speaker ",
        "Carbon's folder can't be used: {e}",
        "Tracker: {e}",
        // (Olo has it with the name in it: “About {}”.)
        "About Carbon",
        "Carbon’s service doesn’t say whether it is recording",
        "Carbon is recording",
        "Carbon is transcribing",
        "Carbon is learning a voice",
        "Carbon is downloading a model",
        crate::voice::DUTCH,
        crate::voice::ENGLISH[0],
        crate::voice::ENGLISH[1],
    ];

    /// Words that Olo's catalogs have in another meaning. “Recording” and
    /// “Stop Recording” are about the screen there, “Transcript” is the
    /// minutes of a meeting in German, “Set Up {}” counts things in Japanese,
    /// and “Key” opens a door. A length keeps its English unit there.
    const OUR_MEANING: [&str; 10] = ["{} s", "{} min", "{} h", "Recording", "Recording {}", "Stop Recording", "Transcript", "Set Up {}", "Key:", "{}, {}"];

    /// Every word a person reads, plain and counted, as the code has it.
    fn said() -> (Vec<String>, Vec<String>) {
        let (mut plain, mut counted, mut ones, mut loose) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut left = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))];
        while let Some(path) = left.pop() {
            if path.is_dir() {
                left.extend(std::fs::read_dir(&path).unwrap().map(|f| f.unwrap().path()));
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            // (Only the tests at a file's end. A function for the tests alone
            // can stand anywhere, with a window's words below it.)
            let text = text.split("#[cfg(test)]\nmod ").next().unwrap();
            let code: String = text.lines().filter(|l| !l.trim_start().starts_with("//")).flat_map(|l| [l, "\n"]).collect();
            for call in ["w(", "say!("] {
                plain.extend(handed(&code, call));
            }
            // (The figure may be a sum with commas in it. What is wanted is
            // the second string after it. Olo's `style::count` draws one.)
            for (i, _) in code.match_indices("count(").filter(|(i, _)| code[..*i].ends_with([' ', '(', '\n', ':', '|', '!', '&']) && !["fn ", "style::"].iter().any(|s| code[..*i].ends_with(s))) {
                let next = |from: usize| code[from..].find('"').and_then(|n| literal(&code, from + n));
                let one = next(i);
                ones.extend(one.clone().map(|o| o.0));
                counted.extend(one.and_then(|(_, end)| next(end)).map(|(s, _)| s));
            }
            // (A word in a list is handed over by its name. Everything that
            // looks like one has to be known, or to be no word at all.)
            let quiet = ["cli.rs", "words.rs"].iter().any(|n| path.ends_with(n));
            for (i, _) in code.match_indices('"').filter(|_| !quiet) {
                let Some((s, _)) = literal(&code, i) else { continue };
                let mut c = s.chars();
                if s.starts_with("90 ")
                    || c.next().is_some_and(|c| c.is_ascii_uppercase())
                    && (c.next().is_some_and(|c| c.is_ascii_lowercase()))
                    && !s.contains("{}\n")
                    && !s.contains('"')
                {
                    loose.push(s);
                }
            }
        }
        // (What comes from the core: about its models, and reasons.)
        for m in &carbon_core::models::catalogue().models {
            plain.extend([m.about.clone(), m.source.clone()]);
            plain.extend(m.cloud.as_ref().map(|c| c.place.clone()));
        }
        plain.extend(crate::say::REASONS.map(str::to_owned));
        // (`count` says these as they are when it is about one.)
        plain.extend(ones.iter().filter(|o| !o.contains('1')).cloned());
        plain.extend(loose.into_iter().filter(|s| !NO_WORDS.contains(&s.as_str()) && !ones.contains(s) && !counted.contains(s)));
        plain.sort();
        plain.dedup();
        counted.sort();
        counted.dedup();
        (plain, counted)
    }

    /// A word that is English in another language's window.
    #[test]
    fn every_word_is_in_every_language() {
        let (plain, counted) = said();
        assert!(plain.len() > 400 && counted.len() >= 3, "{} and {}: the search found too few", plain.len(), counted.len());
        let mut missing = Vec::new();
        for (code, text) in CATALOGS {
            let own = read(text);
            let olo = std::fs::read_to_string(format!("{}/../../data/words/{code}.txt", env!("CARGO_MANIFEST_DIR"))).expect("Olo's catalog");
            let olo = read(olo.leak());
            missing.extend(plain.iter().filter(|p| !own.contains_key(p.as_str()) && (OUR_MEANING.contains(&p.as_str()) || !olo.contains_key(p.as_str()))).map(|p| format!("{code}: {p}")));
            // (`count` looks in our own only.)
            missing.extend(counted.iter().filter(|p| !own.contains_key(p.as_str())).map(|p| format!("{code}, counted: {p}")));
        }
        assert!(missing.is_empty(), "{}", missing.join("\n"));
    }

    /// Carbon is called Carbon in every language, and wherever the English
    /// names it.
    #[test]
    fn the_name_is_never_translated() {
        for (code, text) in CATALOGS {
            for (english, forms) in read(text) {
                for f in forms {
                    assert_eq!(english.contains("Carbon"), f.contains("Carbon"), "{code}: {english}: {f}");
                }
            }
        }
    }

    /// A sentence that loses the name in it, or has one form of a count
    /// too few.
    #[test]
    fn a_translation_keeps_its_parts() {
        let (_, all_counted) = said();
        for (code, text) in CATALOGS {
            for (english, forms) in read(text) {
                    let counted = all_counted.iter().any(|c| c == english);
                assert!(counted || !english.contains("{n}"), "{code}: nothing counts {english}");
                for f in &forms {
                    let named = ["one: ", "few: ", "many: ", "other: "].iter().any(|n| f.starts_with(n));
                    assert_eq!(counted, named, "{code}: {english}");
                    // (A language with another order names the parts: {1} before {0}.)
                    let parts = english.matches("{}").count();
                    let named = (0..parts).filter(|n| f.contains(&format!("{{{n}}}"))).count();
                    assert!(if named > 0 { named == parts && !f.contains("{}") } else { f.matches("{}").count() == parts }, "{code}: {f}");
                    assert!(!f.contains(['"', '\u{2014}', '\u{2013}']), "{code}: {f}");
                }
                let want = match code {
                    "ja" | "ko" | "zh-Hans" | "zh-Hant" => 1,
                    "ru" => 3,
                    _ => 2,
                };
                assert_eq!(forms.len(), if counted { want } else { 1 }, "{code}: {english}");
            }
        }
    }
}
