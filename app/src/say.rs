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
use olo_kit::{FontWeight, SharedString, clock, style, when};

use crate::{say, words::w};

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

pub fn language(code: &str) -> SharedString {
    LANGUAGES.iter().find(|l| l.0 == code).map_or_else(|| SharedString::from(code.to_owned()), |l| w(l.1))
}

/// What a recording without a title is called, in its file as well.
const UNNAMED: &str = "Meeting";
const ME: &str = "Me";
/// Before the number of somebody who has no name yet.
const SPEAKER: &str = "Speaker ";

/// A recording's title. The one that it got from Carbon is said in the
/// person's language, and stays English in its file.
pub fn title(kept: &str) -> SharedString {
    if kept == UNNAMED { w("Meeting") } else { SharedString::from(kept.to_owned()) }
}

/// Who speaks: a name, or what Carbon calls somebody.
pub fn person(kept: &str) -> SharedString {
    match kept.strip_prefix(SPEAKER) {
        _ if kept == ME => w("Me"),
        Some(n) if n.bytes().all(|b| b.is_ascii_digit()) => say!("Speaker {}", n).into(),
        _ => SharedString::from(kept.to_owned()),
    }
}

/// The same as it is kept, from what somebody typed or chose.
pub fn kept_title(said: String) -> String {
    if said == title(UNNAMED) { UNNAMED.into() } else { said }
}

pub fn kept_person(said: String) -> String {
    if said == person(ME) { ME.into() } else { said }
}

/// Whether that is a number and no name.
pub fn numbered(kept: &str) -> bool {
    kept.starts_with(SPEAKER)
}

/// How wide a word is drawn, with a little room.
pub fn wide(said: &SharedString, points: f32) -> f32 {
    f32::from(style::text_width(said.clone(), points, style::ui_font(FontWeight::NORMAL))).ceil() + 2.0
}

/// What Carbon's own core gives as the reason for a fault. Other reasons come
/// from Olo, a provider or a library, and are said as they are.
pub const REASONS: [&str; 9] = [
    "it was deleted",
    "nothing comes from the microphone",
    "Carbon can't run it",
    "it wrote nothing on this computer",
    "the disk is full",
    "the recorder crashed",
    "the download is damaged. Try it again",
    "its sound isn't there any more",
    "Carbon’s service doesn’t answer",
];

fn reason(e: &str) -> SharedString {
    REASONS.iter().find(|r| **r == e).map_or_else(|| SharedString::from(e.to_owned()), |r| w(r))
}

/// "Dutch, English and German".
pub fn all_of(words: &[impl AsRef<str>]) -> String {
    let words: Vec<String> = words.iter().map(|s| s.as_ref().to_owned()).collect();
    match words.split_last() {
        Some((last, rest)) => match rest.iter().cloned().reduce(|a, b| say!("{}, {}", a, b)) {
            Some(rest) => say!("{} and {}", rest, last),
            None => last.clone(),
        },
        None => String::new(),
    }
}

/// "45 min", "1 h 5 min", "40 s".
pub fn length(ms: i64) -> String {
    let s = (ms.max(0) + 500) / 1000;
    let min = (s + 30) / 60;
    match (s, min) {
        (0..60, _) => say!("{} s", s),
        (_, 0..60) => say!("{} min", min),
        _ if min % 60 == 0 => say!("{} h", min / 60),
        _ => say!("{} h {} min", min / 60, min % 60),
    }
}

pub fn dollars(d: f64) -> String {
    // (Rust's sum of nothing is a minus zero.)
    let d = if d == 0.0 { 0.0 } else { d };
    if d > 0.0 && d < 0.01 { say!("less than {}", money(0.01)) } else { money(d) }
}

/// An amount, also when it is almost nothing.
pub fn money(d: f64) -> String {
    say!("${}", style::fixed(d, 2))
}

pub fn bytes(n: u64) -> String {
    if n >= 1_000_000_000 { say!("{} GB", style::fixed(n as f64 / 1e9, 1)) } else { say!("{} MB", n.div_ceil(1_000_000)) }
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
        Step::Waiting => (w("Waiting for the one before it").into(), None),
        Step::Fetching { done, of } => (say!("Getting what the model needs: {} of {}", bytes(done), bytes(of)), Some(part(done as f64, of as f64))),
        Step::Hearing { track, of } if of > 1 => (say!("Listening for who speaks when: track {} of {}", track + 1, of), None),
        Step::Hearing { .. } => (w("Listening for who speaks when").into(), None),
        Step::Writing { done, of } => (say!("Writing down what was said: {} of {}", length(done), length(of)), Some(part(done as f64, of as f64))),
    }
}

/// A fault as a sentence, with what to do when there is something.
pub fn fault(f: &Fault) -> String {
    match f {
        Fault::Offline(_) => w("The provider can’t be reached. Carbon tries again by itself when you’re online.").into(),
        Fault::Later(_) => w("The provider is too busy at the moment. Carbon tries again by itself.").into(),
        Fault::NoLogin => say!("There is no Google Cloud sign-in on this computer. Run “{}” in Terminal, then try again.", SIGN_IN),
        Fault::LoginEnded => say!("Your Google Cloud sign-in has ended. Run “{}” in Terminal, then try again.", SIGN_IN),
        Fault::LoginKind(k) => say!("Carbon can’t use this kind of Google Cloud sign-in ({}). Run “{}” in Terminal to sign in as yourself.", k, SIGN_IN),
        Fault::Refused(403, e) => say!("Google Cloud refused. Your account may not use this project, or the project has no Vertex AI. It said: {}", e),
        Fault::Refused(_, e) => say!("The provider refused: {}", e),
        Fault::NoKey(p) => say!("Carbon has no key for {}. Fill it in under Models, with Set Up.", p.name()),
        Fault::BadKey(p) => say!("{} doesn’t accept the key. Fill in another one under Models.", p.name()),
        Fault::NoCredit(p) => say!("Your credit at {} is used up. Add some in your account there, then try again.", p.name()),
        Fault::Declined(p, 0, e) => say!("{} couldn’t do it: {}", p.name(), e),
        Fault::Declined(p, _, e) => say!("{} refused: {}", p.name(), e),
        Fault::Keyring(e) => say!("Carbon can’t use the login keyring, where it keeps keys: {}.", e),
        Fault::NoModel(e) => say!("The model can’t be used: {}.", reason(e)),
        Fault::Engine(e) => say!("The model on this computer failed: {}.", reason(e)),
        Fault::Sound(e) => say!("The sound can’t be used: {}.", reason(e)),
        Fault::Disk(e) => say!("Carbon can’t write to the disk: {}.", reason(e)),
        Fault::Limit => w("This would pass your limit for this month.").into(),
        Fault::Stopped => w("It was stopped.").into(),
    }
}

/// What a provider does with the sound beyond writing it down. (Where each
/// of them says so is in docs/MEASURED.md.)
pub fn training(who: Provider) -> SharedString {
    w(match who {
        Provider::Google => "Google doesn’t train on your sound. A copy may stay in its cache for up to 24 hours, unless you switch that off for your project.",
        Provider::Azure => "Microsoft doesn’t train on your sound, and keeps nothing after it has answered. It stays in the region of your resource.",
        Provider::Assemblyai => "Carbon uses AssemblyAI’s servers in the EU, where nothing is used for training. It deletes your sound there as soon as it has the words.",
        Provider::Deepgram => "Deepgram trains on sound unless it is told not to. Carbon tells it with every request, and then it keeps nothing after it has answered.",
        Provider::Elevenlabs => {
            "ElevenLabs trains on your sound unless you switch that off in your account. Carbon can’t do that for you, and can’t see whether you did. On their site, choose Terms and Privacy under your profile, then Data Use, and switch off “Improve the models for everyone”."
        }
    })
}

/// Why something wasn't done.
pub fn no(n: &No) -> String {
    match n {
        No::Recording => w("Something is being recorded already.").into(),
        No::NothingRecording => w("Nothing is being recorded.").into(),
        No::Missing => w("That recording isn’t there any more.").into(),
        No::Silent => w("The sound of this recording was deleted, so it can’t be transcribed again.").into(),
        No::NoModel => w("No model is chosen yet.").into(),
        No::NoProject(Provider::Google) => w("Google needs a project. Fill it in under Models, with Set Up.").into(),
        No::NoProject(p) => say!("{} needs the name of your Speech resource. Fill it in under Models, with Set Up.", p.name()),
        No::Limit { cost, spent, limit } => limit_passed(*cost, *spent, *limit),
        No::InUse => w("That model is being used right now.").into(),
        No::Fault(f) => fault(f),
    }
}

pub fn limit_passed(cost: f64, spent: f64, limit: f64) -> String {
    say!("This costs at most {}. You have spent {} this month, and your limit is {}.", dollars(cost), dollars(spent), dollars(limit))
}

/// Trouble while recording: what it is, and what that means.
pub fn trouble(t: &Trouble) -> (String, String) {
    match t {
        Trouble::Silent(Which::Mic) => (w("Your microphone is silent").into(), w("Carbon hears nothing at all from it. It may be switched off, or another microphone is in use.").into()),
        Trouble::Silent(Which::Computer) => (w("The call is silent").into(), w("The computer hasn’t played anything since the recording began.").into()),
        Trouble::Lost(Which::Mic) => (w("The microphone is gone").into(), w("Carbon goes on with the call, and with the microphone as soon as it is back.").into()),
        Trouble::Lost(Which::Computer) => (w("The sound of the call is gone").into(), w("Carbon goes on with your microphone, and with the call as soon as it can.").into()),
        Trouble::Instead => (w("The microphone you chose isn’t connected").into(), w("Carbon records the one that Olo uses, until yours is back.").into()),
        Trouble::DiskLow(mb) => (w("The disk is almost full").into(), say!("{} MB is free. The recording ends when nothing is left.", mb)),
        Trouble::Heard(_) | Trouble::Back(_) | Trouble::Chosen => (w("Recording again").into(), String::new()),
        Trouble::Ended(why) => (w("The recording ended").into(), say!("{} Everything until then was kept.", fault(why))),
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
    fn what_carbon_calls_somebody_is_kept_in_english() {
        assert_eq!([person("Me"), person("Speaker 12"), person("Speaker Cornelis"), title("Meeting")].map(|s| s.to_string()), ["Me", "Speaker 12", "Speaker Cornelis", "Meeting"]);
        assert_eq!((kept_person("Me".into()), kept_person("Mona".into()), kept_title("Meeting".into())), ("Me".into(), "Mona".into(), "Meeting".into()));
    }

    #[test]
    fn a_recording_that_ends_by_itself_says_why() {
        let (said, more) = trouble(&Trouble::Ended(Fault::Disk("the disk is full".into())));
        assert_eq!((said.as_ref(), more.as_ref()), ("The recording ended", "Carbon can’t write to the disk: the disk is full. Everything until then was kept."));
    }

    #[test]
    fn every_language_has_a_name() {
        for l in carbon_core::models::languages() {
            assert_ne!(language(l).as_ref(), l, "{l}");
        }
    }
}
