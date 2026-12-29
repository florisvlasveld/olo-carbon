//! A new version of Carbon itself: what the foot, the menu and an alert say
//! about it. The crate `olo-app-update` looks for it and puts it in, for this
//! app and four others. Carbon waits with that until nothing is recorded or
//! written down.

use std::{sync::LazyLock, time::Duration};

use carbon_core::{
    line::{self, Line},
    service::{Answer as Said, Ask, Learning, Now},
};
use olo_app_update::{Answer, App, Fault, Offer, Prepared, Release, Step, Stop, Updates};
use olo_kit::{Cx, Element, IntoElement as _, ParentElement as _, SharedString, Styled as _, canvas, div, metrics as m, px, style, theme, widgets::{Button, StringView, open_alert, sidebar}};

use crate::{
    APP_ID, forms, say,
    win::{Main, Msg},
    words::w,
};

/// Names a stand-in for GitHub: this is a test, and nothing asks the real one.
const STANDIN: &str = "CARBON_UPDATES_FROM";
/// How high the line at the foot is.
pub const HIGH: f32 = 30.0;
/// The least width of a window in which an offer has room for its buttons.
const OFFER: f32 = 500.0;

fn tested() -> bool {
    std::env::var_os(STANDIN).is_some_and(|v| !v.is_empty())
}

/// In a test, a file beside the program says which release it is.
fn trial() -> Option<String> {
    let exe = tested().then(std::env::current_exe)?.ok()?;
    let said = std::fs::read_to_string(exe.parent()?.parent()?.join("share/carbon/TRIAL-RELEASE")).ok()?;
    Some(said.trim().to_owned())
}

/// The tag this was built as. None when it was built from its source.
pub fn release() -> Option<String> {
    trial().or_else(|| option_env!("CARBON_RELEASE").filter(|r| !r.is_empty()).map(str::to_owned))
}

pub fn app() -> App {
    App {
        name: "Carbon",
        repo: "florisvlasveld/olo-carbon",
        program: "carbon",
        id: APP_ID,
        release: if tested() { trial() } else { release() },
        state: olo_xdg::state_dir().with_file_name("carbon"),
        // (An archive is some 19 MB, and what is in it some 85.)
        largest: 128 << 20,
        unpacked: 512 << 20,
        standin: STANDIN,
        clock: olo_app_update::now,
    }
}

/// None for a build that never looks, and whose menu has none of this.
pub fn updates() -> Option<&'static Updates> {
    static MINE: LazyLock<Option<Updates>> = LazyLock::new(|| Updates::of(app()));
    MINE.as_ref()
}

/// What a new version waits for. Its engine and its service are another
/// program than those that are at work now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Recording,
    Writing,
    Fetching,
    Learning,
    Form,
}

fn held(now: &Now, form: bool) -> Option<Held> {
    Some(match () {
        () if now.live.is_some() => Held::Recording,
        () if !now.tasks.is_empty() || now.busy => Held::Writing,
        () if now.learning.as_ref().is_some_and(|l| !matches!(l, Learning::Failed(_))) => Held::Learning,
        () if now.fetches.iter().any(|f| f.fault.is_none()) => Held::Fetching,
        () if form => Held::Form,
        () => return None,
    })
}

/// The same for `carbon --update`, which has no window: what the service is
/// at, if there is one.
pub fn busy_service() -> Option<String> {
    let mut to = Line::to(&line::place()?).ok()?;
    let Ok(Said::Now(now)) = to.ask(&Ask::Now) else { return Some("Carbon’s service doesn’t say whether it is recording".into()) };
    Some(match held(&now, false)? {
        Held::Recording => "Carbon is recording",
        Held::Writing => "Carbon is transcribing",
        Held::Learning => "Carbon is learning a voice",
        Held::Fetching | Held::Form => "Carbon is downloading a model",
    }
    .into())
}

/// What the foot has to say.
#[derive(Default)]
enum State {
    #[default]
    Quiet,
    /// With true it can be installed from here.
    Offer(Offer, bool),
    Asking,
    /// So many percent of it.
    Getting(Release, u8),
    Installing(Release),
    /// It lies ready, and goes in when nothing holds it any more.
    Ready(Prepared, Held),
    /// It is there, and this window couldn't become it.
    Done(Release),
    Failed(Release, Fault),
}

impl State {
    /// Nothing else is begun meanwhile.
    fn works(&self) -> bool {
        matches!(self, State::Asking | State::Getting(..) | State::Installing(_) | State::Ready(..) | State::Done(_))
    }
}

#[derive(Default)]
pub struct Update {
    state: State,
    /// A thread looks whether it is time to.
    looks: bool,
    /// Counts what the person chose. What began before that knows nothing of
    /// it, and isn't listened to.
    turn: u32,
    /// What was begun last.
    work: Option<Stop>,
    /// What the alert is about, for its What’s New.
    about: Option<Release>,
}

/// It ends with the window.
impl Drop for Update {
    fn drop(&mut self) {
        self.work.take().inspect(Stop::stop);
    }
}

/// From a thread, and at which turn it began.
pub struct Heard(u32, News);

enum News {
    /// What a look by itself left to say.
    Woke(Option<Told>),
    Asked(Result<Answer, Fault>, Option<Told>),
    Went(Step),
    Prepared(Box<Prepared>),
    Placed,
    /// It is still this program after a while.
    Stayed(Release),
    Failed(Release, Fault),
}

/// An offer, and whether it can be installed from here.
type Told = (Offer, bool);

fn with(offer: Option<Offer>) -> Option<Told> {
    Some((offer?, updates()?.prefix().is_some()))
}

/// The next turn. What was begun in the last one stops.
fn turn(v: &mut Main, work: Option<Stop>) -> u32 {
    std::mem::replace(&mut v.update.work, work).inspect(Stop::stop);
    v.update.looks = false;
    v.update.turn += 1;
    v.update.turn
}

fn show(v: &mut Main, offer: Option<Told>) {
    v.update.state = offer.map_or(State::Quiet, |(o, may)| State::Offer(o, may));
}

fn automatic(v: &Main) -> bool {
    v.book.files.settings.updates
}

/// When a window opens or comes to the front.
pub fn consider(v: &mut Main, cx: &mut Cx<Main>) {
    // (Before the settings are read, nobody knows whether it may.)
    if v.book.loaded {
        look(v, automatic(v), cx);
    }
}

fn look(v: &mut Main, automatic: bool, cx: &mut Cx<Main>) {
    let Some(updates) = updates() else { return };
    if v.update.state.works() || matches!(v.update.state, State::Failed(..)) || std::mem::replace(&mut v.update.looks, true) {
        return;
    }
    let (to, turn) = (cx.messenger(), v.update.turn);
    std::thread::spawn(move || to.send(Msg::Update(Heard(turn, News::Woke(with(updates.wake(automatic)))))));
}

/// The person said something about what stands there. It goes, and what is
/// left to say comes back.
fn keep(v: &mut Main, what: impl FnOnce(&Updates) + Send + 'static, cx: &mut Cx<Main>) {
    let Some(updates) = updates() else { return };
    let (to, turn) = (cx.messenger(), turn(v, None));
    (v.update.state, v.update.looks) = (State::Quiet, true);
    std::thread::spawn(move || {
        what(updates);
        to.send(Msg::Update(Heard(turn, News::Woke(with(updates.offer())))));
    });
}

/// Check for Updates….
fn ask(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(updates) = updates().filter(|_| !v.update.state.works()) else { return };
    let stop = Stop::default();
    v.update.state = State::Asking;
    let (to, turn, automatic) = (cx.messenger(), turn(v, Some(stop.clone())), automatic(v));
    std::thread::spawn(move || {
        let answer = updates.ask(&stop);
        let offer = match answer {
            // (Also when an older Carbon told of it once and for all.)
            Ok(Answer::Beyond(r)) => Some(Offer::NewerOlo(r)),
            // (With the daily look off, nothing older is brought up.)
            Err(_) if !automatic => None,
            _ => updates.offer(),
        };
        to.send(Msg::Update(Heard(turn, News::Asked(answer, with(offer)))));
    });
}

/// Install, at the foot and in the alert of Check for Updates….
fn install(v: &mut Main, cx: &mut Cx<Main>) {
    match v.update.state {
        State::Offer(Offer::NewerOlo(r), true) => sure(v, r, cx),
        State::Offer(Offer::New(r), true) | State::Failed(r, _) => begin(v, r, cx),
        _ => {}
    }
}

/// Nothing tells whether the Olo here is the one that `r` was made for: only
/// the person knows. With another one Carbon may not work, so whatever isn't
/// an answer is Cancel.
fn sure(v: &mut Main, r: Release, cx: &mut Cx<Main>) {
    v.update.about = Some(r);
    let said = format!(
        "{}\n\n{}",
        say!("Does your Olo include release {}?", r.olo),
        say!("Carbon {} is made for it. Carbon can’t tell, because your Olo was built from source. Without that release, Carbon may not work properly.", r)
    );
    alert(&said, &[("update-sure", "Install"), ("", "Cancel")], cx);
}

fn begin(v: &mut Main, r: Release, cx: &mut Cx<Main>) {
    let Some(updates) = updates().filter(|_| !v.update.state.works()) else { return };
    let stop = Stop::default();
    v.update.state = State::Getting(r, 0);
    let (to, turn) = (cx.messenger(), turn(v, Some(stop.clone())));
    std::thread::spawn(move || {
        let send = |news| to.send(Msg::Update(Heard(turn, news)));
        let ready = updates.prepare(r, &stop, &mut |s| _ = send(News::Went(s)));
        send(ready.map_or_else(|e| News::Failed(r, e), |p| News::Prepared(Box::new(p))));
    });
}

/// Puts in what lies ready, if nothing holds it. The window calls it when it
/// hears that something is over.
pub fn go_on(v: &mut Main, cx: &mut Cx<Main>) {
    let State::Ready(_, why) = &mut v.update.state else { return };
    if let Some(now) = held(&v.book.now, forms::is_open()) {
        *why = now;
        return;
    }
    let State::Ready(ready, _) = std::mem::take(&mut v.update.state) else { return };
    place(v, ready, cx);
}

fn place(v: &mut Main, ready: Prepared, cx: &mut Cx<Main>) {
    let r = ready.release();
    v.update.state = State::Installing(r);
    let (to, turn) = (cx.messenger(), v.update.turn);
    std::thread::spawn(move || {
        let send = |news| to.send(Msg::Update(Heard(turn, news)));
        match ready.place() {
            Ok(()) => {
                send(News::Placed);
                if olo_app_update::restarts() {
                    // (This program ends here, unless the kit couldn't.)
                    std::thread::sleep(Duration::from_secs(10));
                }
                send(News::Stayed(r));
            }
            Err(e) => _ = send(News::Failed(r, e)),
        }
    });
}

pub fn heard(v: &mut Main, Heard(turn, news): Heard, cx: &mut Cx<Main>) {
    if turn != v.update.turn {
        return;
    }
    match news {
        News::Woke(offer) => {
            v.update.looks = false;
            // (With the daily look off, what the person asked for stays.)
            if automatic(v) && !v.update.state.works() && !matches!(v.update.state, State::Failed(..)) {
                show(v, offer);
            }
        }
        News::Asked(answer, offer) => {
            show(v, offer);
            tell(v, answer, cx);
        }
        News::Went(step) => match (&mut v.update.state, step) {
            (State::Getting(_, percent), Step::Getting(n)) => *percent = n,
            (State::Getting(r, ..), Step::Installing) => v.update.state = State::Installing(*r),
            _ => {}
        },
        News::Prepared(ready) => match held(&v.book.now, forms::is_open()) {
            Some(why) => v.update.state = State::Ready(*ready, why),
            None => place(v, *ready, cx),
        },
        // As olo-session does after an upgrade: the kit sees that the file is
        // another, keeps what is open and becomes it.
        News::Placed => olo_app_update::restart(),
        News::Stayed(r) => v.update.state = State::Done(r),
        News::Failed(r, e) => v.update.state = State::Failed(r, e),
    }
    cx.invalidate();
}

/// An alert whose buttons are commands. The last one is Return's as well.
/// Escape and closing it are the one that does nothing, or else the first.
/// (Olo finds Escape's by the English word Cancel, and translates it.)
fn alert(said: &str, buttons: &[(&'static str, &'static str)], cx: &mut Cx<Main>) {
    let (to, does) = (cx.messenger(), buttons.iter().map(|b| b.0).collect::<Vec<_>>());
    let names: Vec<SharedString> = buttons.iter().map(|b| if b.1 == "Cancel" { b.1.into() } else { w(b.1) }).collect();
    let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
    open_alert(cx, &w("Check for Updates"), APP_ID, said, &names, move |n: &Option<usize>, _| {
        let n = n.or_else(|| does.iter().position(|c| c.is_empty())).unwrap_or(0);
        if let Some(c) = does.get(n).filter(|c| !c.is_empty()) {
            to.send(Msg::Command((*c).to_owned()));
        }
    });
}

fn tell(v: &mut Main, answer: Result<Answer, Fault>, cx: &mut Cx<Main>) {
    let Some(own) = updates().map(Updates::own) else { return };
    let ok = ("", "OK");
    v.update.about = if let Ok(Answer::New(r) | Answer::Beyond(r)) = answer { Some(r) } else { None };
    match answer {
        Ok(Answer::New(r) | Answer::Beyond(r)) => {
            let mut all = vec![("update-later", "Later"), ("update-page", "What’s New")];
            all.extend(matches!(v.update.state, State::Offer(_, true)).then_some(("update-install", "Install")));
            alert(&say!("Carbon {} is available.", r), &all, cx);
        }
        Ok(Answer::Newest) => alert(&say!("You have the newest Carbon for your Olo ({}).", own), &[ok], cx),
        Ok(Answer::NotYet(olo)) => alert(&say!("There is no Carbon for Olo {} yet. The one you have was made for Olo {}.", olo, own.olo), &[ok], cx),
        Err(Fault::Stopped) => {}
        Err(e) => alert(&say!("Carbon couldn’t look for a new version: {}.", reason(&e)), &[ok], cx),
    }
}

/// Why not, in the words that all five apps have. (The detail is in the log.)
fn reason(e: &Fault) -> String {
    match e {
        Fault::Network(_) => w("GitHub couldn’t be reached"),
        Fault::Damaged(_) => w("the download was damaged"),
        Fault::Contents(_) => w("the archive doesn’t hold what it should"),
        Fault::WontStart(_) => w("the new version didn’t start on this computer"),
        Fault::DiskFull(_) => w("the disk is full"),
        Fault::CantWrite(folder, _) => return say!("it couldn’t write to {}", folder),
        Fault::Stopped => return String::new(),
    }
    .to_string()
}

/// Does what a button, the menu or an alert says. False for what isn't
/// about updates.
pub fn act(v: &mut Main, name: &str, cx: &mut Cx<Main>) -> bool {
    match name {
        "check-updates" => ask(v, cx),
        "update-install" => install(v, cx),
        "update-sure" => _ = v.update.about.map(|r| begin(v, r, cx)),
        // (At once. What was on its way ends when its connection says
        // something again.)
        "update-stop" if matches!(v.update.state, State::Asking | State::Getting(..)) => keep(v, |_| {}, cx),
        "update-page" => {
            let r = match &v.update.state {
                State::Offer(Offer::New(r) | Offer::NewerOlo(r), _) => Some(*r),
                _ => v.update.about,
            };
            if let (Some(r), Some(u)) = (r, updates()) {
                olo_kit::links::open_with_policy(&u.page(r), olo_kit::links::Policy::WebOnly);
            }
        }
        "update-later" if matches!(v.update.state, State::Offer(..) | State::Failed(..)) => keep(v, Updates::later, cx),
        "update-stop" | "update-later" => {}
        "updates" => {
            let on = !automatic(v);
            crate::hub::hub().set(move |s| s.updates = on);
            if on {
                look(v, true, cx);
            } else if matches!(v.update.state, State::Offer(..)) {
                v.update.state = State::Quiet;
            }
        }
        _ => return false,
    }
    cx.invalidate();
    true
}

/// What the foot says, and what its buttons say and do, with what goes on at
/// the right. Each has an id of its own, its command: the second half of a
/// double click on Install then doesn't press Stop, which comes in its place.
/// `offers`: they have room, also beside an offer.
fn says(state: &State, offers: bool) -> Option<(String, Vec<(&'static str, &'static str)>)> {
    let (page, stop) = (("What’s New", "update-page"), ("Stop", "update-stop"));
    Some(match state {
        State::Offer(Offer::New(r) | Offer::NewerOlo(r), may) if offers => {
            let mut all = vec![("Later", "update-later"), page];
            all.extend(may.then_some(("Install", "update-install")));
            (say!("Carbon {} is available.", r), all)
        }
        State::Quiet | State::Offer(..) => return None,
        State::Asking => (w("Asking GitHub…").into(), vec![stop]),
        State::Getting(r, n) => (say!("Getting Carbon {}… {}%", r, n), vec![stop]),
        State::Installing(r) => (say!("Installing Carbon {}…", r), Vec::new()),
        State::Ready(p, why) => (waits(p.release(), *why), Vec::new()),
        State::Done(r) => (say!("Carbon {} is installed. Close Carbon and open it again.", r), Vec::new()),
        State::Failed(r, e) => (say!("Carbon {} couldn’t be installed: {}. Nothing was changed.", r, reason(e)), vec![("Later", "update-later"), ("Try Again", "update-install")]),
    })
}

fn waits(r: Release, why: Held) -> String {
    match why {
        Held::Recording => say!("Carbon {} is ready. It is installed when the recording is over.", r),
        Held::Writing => say!("Carbon {} is ready. It is installed when the transcript is written.", r),
        Held::Fetching => say!("Carbon {} is ready. It is installed when the model is downloaded.", r),
        Held::Learning => say!("Carbon {} is ready. It is installed when your voice is learnt.", r),
        Held::Form => say!("Carbon {} is ready. It is installed when you close the form.", r),
    }
}

/// The line at the foot of the window. None while there is nothing to say.
pub fn foot(v: &Main, wide: f32, cx: &mut Cx<Main>) -> Option<Element> {
    let (said, buttons) = says(&v.update.state, wide >= OFFER)?;
    let p = theme::palette();
    let edge = canvas(|g, b| style::fill_rect(g, b, sidebar::edge(&theme::palette()))).paint_key(0).w_full().h(px(1.0)).flex_shrink_0();
    let mut row = div().w_full().flex_1().min_h_0().px(px(m::SPACING)).flex().flex_row().items_center().gap(px(m::SPACING));
    row = row.child(div().flex_1().min_w_0().child(StringView::new(said).color(style::secondary_text(&p)).cut(true)));
    for (word, command) in buttons {
        row = row.child(Button::new(w(word)).id(command).small().beside(style::PLAIN_SIZE).on_click(cx.listener(move |v: &mut Main, _: &olo_kit::ClickEvent, cx| _ = v.does(command, cx))));
    }
    Some(div().w_full().h(px(HIGH)).flex_shrink_0().flex().flex_col().child(edge).child(row).into_element())
}

#[cfg(test)]
mod tests {
    use carbon_core::service::{Doing, Fetching, Live, Step as Doings};

    use super::*;

    #[test]
    fn a_new_version_waits_for_what_is_going_on() {
        let task = Doing { id: "a".into(), model: "m".into(), step: Doings::Waiting };
        let fetch = |fault| Fetching { model: "m".into(), done: 1, of: 2, measuring: false, fault };
        let live = Live { id: "a".into(), title: "A".into(), room: false, ms: 1, paused: true, levels: [0.0; 2], trouble: Vec::new() };
        assert_eq!(held(&Now::default(), false), None);
        assert_eq!(held(&Now::default(), true), Some(Held::Form));
        assert_eq!(held(&Now { tasks: vec![task.clone()], ..Now::default() }, true), Some(Held::Writing));
        assert_eq!(held(&Now { live: Some(live), tasks: vec![task], ..Now::default() }, false), Some(Held::Recording));
        // (Between a recording and its transcript.)
        assert_eq!(held(&Now { busy: true, ..Now::default() }, false), Some(Held::Writing));
        assert_eq!(held(&Now { fetches: vec![fetch(None)], ..Now::default() }, false), Some(Held::Fetching));
        // One that failed stays in the list, and is no reason to wait.
        assert_eq!(held(&Now { fetches: vec![fetch(Some(carbon_core::fault::Fault::Stopped))], ..Now::default() }, false), None);
    }

    #[test]
    fn an_offer_needs_room_and_progress_does_not() {
        let r = Release::parse("v2026.12.25-6").unwrap();
        let all = |s: &State, room| says(s, room).map(|(said, b)| (said, b.iter().map(|b| b.0).collect::<Vec<_>>()));
        let offer = State::Offer(Offer::New(r), true);
        assert_eq!(all(&offer, true), Some(("Carbon 2026.12.25-6 is available.".into(), vec!["Later", "What’s New", "Install"])));
        assert_eq!(all(&offer, false), None);
        assert_eq!(all(&State::Offer(Offer::New(r), false), true).unwrap().1, ["Later", "What’s New"]);
        assert_eq!(all(&State::Getting(r, 40), false), Some(("Getting Carbon 2026.12.25-6… 40%".into(), vec!["Stop"])));
        // (Or the second click on Install would press Stop.)
        let does = |s: &State, word| says(s, true).unwrap().1.iter().find(|b| b.0 == word).unwrap().1;
        assert_ne!(does(&offer, "Install"), does(&State::Getting(r, 40), "Stop"));
        assert_eq!(waits(r, Held::Recording), "Carbon 2026.12.25-6 is ready. It is installed when the recording is over.");
    }
}
