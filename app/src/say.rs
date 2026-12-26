//! What Carbon says: times, money, sizes, and what is wrong and what can be
//! done about it.

use carbon_core::{
    cloud::Provider,
    fault::Fault,
    google::SIGN_IN,
    recorder::{Trouble, Which},
    service::{No, Step},
};
use jiff::{Timestamp, tz::TimeZone};
use olo_kit::{clock, when};

/// The name of a language, by its code.
pub const LANGUAGES: [(&str, &str); 38] = [
    ("ar", "Arabic"),
    ("bg", "Bulgarian"),
    ("bn", "Bengali"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("de", "German"),
    ("el", "Greek"),
    ("en", "English"),
    ("es", "Spanish"),
    ("et", "Estonian"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("hi", "Hindi"),
    ("hr", "Croatian"),
    ("hu", "Hungarian"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("lt", "Lithuanian"),
    ("lv", "Latvian"),
    ("mr", "Marathi"),
    ("mt", "Maltese"),
    ("nl", "Dutch"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("sv", "Swedish"),
    ("ta", "Tamil"),
    ("te", "Telugu"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("vi", "Vietnamese"),
    ("zh", "Chinese"),
];

pub fn language(code: &str) -> &str {
    LANGUAGES.iter().find(|l| l.0 == code).map_or(code, |l| l.1)
}

/// "Dutch, English and German".
pub fn all_of(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// "45 min", "1 h 5 min", "40 s".
pub fn length(ms: i64) -> String {
    let s = (ms.max(0) + 500) / 1000;
    let min = (s + 30) / 60;
    match (s, min) {
        (0..60, _) => format!("{s} s"),
        (_, 0..60) => format!("{min} min"),
        _ if min % 60 == 0 => format!("{} h", min / 60),
        _ => format!("{} h {} min", min / 60, min % 60),
    }
}

pub fn dollars(d: f64) -> String {
    // (Rust's sum of nothing is a minus zero.)
    let d = if d == 0.0 { 0.0 } else { d };
    if d > 0.0 && d < 0.01 { "less than $0.01".into() } else { format!("${d:.2}") }
}

pub fn bytes(n: u64) -> String {
    if n >= 1_000_000_000 { format!("{:.1} GB", n as f64 / 1e9) } else { format!("{} MB", n.div_ceil(1_000_000)) }
}

/// Seconds since 1970 of a recording's beginning.
pub fn unix(started: &str) -> i64 {
    started.parse::<Timestamp>().map_or(0, |t| t.as_second())
}

/// "Today 10:00", as the desktop writes it.
pub fn moment(unix: i64) -> String {
    when::date_and_time(unix, when::now(), clock::twenty_four_hour())
}

/// "10:00", as the desktop writes it.
pub fn time(unix: i64) -> String {
    when::time(unix, clock::twenty_four_hour())
}

/// "28 December".
pub fn day(unix: i64) -> String {
    let z = Timestamp::from_second(unix).unwrap_or_default().to_zoned(TimeZone::system());
    clock::written_date(i32::from(z.year()), z.month() as u8, z.day() as u8, false, false)
}

/// What a task is doing, and how far it is.
pub fn step(s: Step) -> (String, Option<f32>) {
    let part = |done: f64, of: f64| (done / of.max(1.0)).clamp(0.0, 1.0) as f32;
    match s {
        Step::Waiting => ("Waiting for the one before it".into(), None),
        Step::Fetching { done, of } => (format!("Getting what the model needs: {} of {}", bytes(done), bytes(of)), Some(part(done as f64, of as f64))),
        Step::Hearing { track, of } if of > 1 => (format!("Listening for who speaks when: track {} of {of}", track + 1), None),
        Step::Hearing { .. } => ("Listening for who speaks when".into(), None),
        Step::Writing { done, of } => (format!("Writing down what was said: {} of {}", length(done), length(of)), Some(part(done as f64, of as f64))),
    }
}

/// A fault as a sentence, with what to do when there is something.
pub fn fault(f: &Fault) -> String {
    match f {
        Fault::Offline(_) => "The provider can’t be reached. Carbon tries again by itself when you’re online.".into(),
        Fault::Later(_) => "The provider is too busy at the moment. Carbon tries again by itself.".into(),
        Fault::NoLogin => format!("There is no Google Cloud sign-in on this computer. Run “{SIGN_IN}” in Terminal, then try again."),
        Fault::LoginEnded => format!("Your Google Cloud sign-in has ended. Run “{SIGN_IN}” in Terminal, then try again."),
        Fault::LoginKind(k) => format!("Carbon can’t use this kind of Google Cloud sign-in ({k}). Run “{SIGN_IN}” in Terminal to sign in as yourself."),
        Fault::Refused(403, e) => format!("Google Cloud refused. Your account may not use this project, or the project has no Vertex AI. It said: {e}"),
        Fault::Refused(_, e) => format!("The provider refused: {e}"),
        Fault::NoKey(p) => format!("Carbon has no key for {}. Fill it in under Models, with Set Up.", p.name()),
        Fault::BadKey(p) => format!("{} doesn’t accept the key. Fill in another one under Models.", p.name()),
        Fault::NoCredit(p) => format!("Your credit at {} is used up. Add some in your account there, then try again.", p.name()),
        Fault::Declined(p, 0, e) => format!("{} couldn’t do it: {e}", p.name()),
        Fault::Declined(p, _, e) => format!("{} refused: {e}", p.name()),
        Fault::Keyring(e) => format!("Carbon can’t use the login keyring, where it keeps keys: {e}."),
        Fault::NoModel(e) => format!("The model can’t be used: {e}."),
        Fault::Engine(e) => format!("The model on this computer failed: {e}."),
        Fault::Sound(e) => format!("The sound can’t be used: {e}."),
        Fault::Disk(e) => format!("Carbon can’t write to the disk: {e}."),
        Fault::Limit => "This would pass your limit for this month.".into(),
        Fault::Stopped => "It was stopped.".into(),
    }
}

/// What a provider does with the sound beyond writing it down. (Where each
/// of them says so is in docs/MEASURED.md.)
pub fn training(who: Provider) -> &'static str {
    match who {
        Provider::Google => "Google doesn’t train on your sound. A copy may stay in its cache for up to 24 hours, unless you switch that off for your project.",
        Provider::Azure => "Microsoft doesn’t train on your sound, and keeps nothing after it has answered. It stays in the region of your resource.",
        Provider::Assemblyai => "Carbon uses AssemblyAI’s servers in the EU, where nothing is used for training. It deletes your sound there as soon as it has the words.",
        Provider::Deepgram => "Deepgram trains on sound unless it is told not to. Carbon tells it with every request, and then it keeps nothing after it has answered.",
        Provider::Elevenlabs => {
            "ElevenLabs trains on your sound unless you switch that off in your account. Carbon can’t do that for you, and can’t see whether you did. On their site, choose Terms and Privacy under your profile, then Data Use, and switch off “Improve the models for everyone”."
        }
    }
}

/// Why something wasn't done.
pub fn no(n: &No) -> String {
    match n {
        No::Recording => "Something is being recorded already.".into(),
        No::NothingRecording => "Nothing is being recorded.".into(),
        No::Missing => "That recording isn’t there any more.".into(),
        No::Silent => "The sound of this recording was deleted, so it can’t be transcribed again.".into(),
        No::NoModel => "No model is chosen yet.".into(),
        No::NoProject(Provider::Google) => "Google needs a project. Fill it in under Models, with Set Up.".into(),
        No::NoProject(p) => format!("{} needs the name of your Speech resource. Fill it in under Models, with Set Up.", p.name()),
        No::Limit { cost, spent, limit } => limit_passed(*cost, *spent, *limit),
        No::InUse => "That model is being used right now.".into(),
        No::Fault(f) => fault(f),
    }
}

pub fn limit_passed(cost: f64, spent: f64, limit: f64) -> String {
    format!("This costs at most {}. You have spent {} this month, and your limit is {}.", dollars(cost), dollars(spent), dollars(limit))
}

/// Trouble while recording: what it is, and what that means.
pub fn trouble(t: &Trouble) -> (String, String) {
    match t {
        Trouble::Silent(Which::Mic) => ("Your microphone is silent".into(), "Carbon hears nothing at all from it. It may be switched off, or another microphone is in use.".into()),
        Trouble::Silent(Which::Computer) => ("The call is silent".into(), "The computer hasn’t played anything since the recording began.".into()),
        Trouble::Lost(Which::Mic) => ("The microphone is gone".into(), "Carbon goes on with the call, and with the microphone as soon as it is back.".into()),
        Trouble::Lost(Which::Computer) => ("The sound of the call is gone".into(), "Carbon goes on with your microphone, and with the call as soon as it can.".into()),
        Trouble::Instead => ("The microphone you chose isn’t connected".into(), "Carbon records the one that Olo uses, until yours is back.".into()),
        Trouble::DiskLow(mb) => ("The disk is almost full".into(), format!("{mb} MB is free. The recording ends when nothing is left.")),
        Trouble::Heard(_) | Trouble::Back(_) | Trouble::Chosen => ("Recording again".into(), String::new()),
        Trouble::Ended(why) => ("The recording ended".into(), format!("{why}. Everything until then was kept.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_money_and_sizes_are_short() {
        for (ms, said) in [(0, "0 s"), (59_400, "59 s"), (60_000, "1 min"), (45 * 60_000, "45 min"), (59 * 60_000 + 45_000, "1 h"), (65 * 60_000, "1 h 5 min")] {
            assert_eq!(length(ms), said);
        }
        assert_eq!(dollars([0.0f64; 0].iter().sum()), "$0.00");
        assert_eq!((dollars(0.0), dollars(0.004), dollars(0.385)), ("$0.00".into(), "less than $0.01".into(), "$0.39".into()));
        assert_eq!((bytes(2_352_361_856), bytes(527_797_280)), ("2.4 GB".into(), "528 MB".into()));
        assert_eq!((all_of(&["Dutch"]), all_of(&["a", "b", "c"])), ("Dutch".into(), "a, b and c".into()));
    }

    #[test]
    fn every_language_has_a_name() {
        for l in carbon_core::models::languages() {
            assert_ne!(language(l), l, "{l}");
        }
    }
}
