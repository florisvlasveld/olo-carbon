//! The small windows: a title, a speaker's name, and the names and terms a
//! model should know.

use std::cell::RefCell;

use carbon_core::calendar::{self, Meeting, Planned};
use jiff::{Timestamp, tz::TimeZone};
use olo_kit::{
    Child, ClickEvent, Cx, Element, InteractiveElement as _, IntoElement as _, KeyDownEvent, ParentElement as _, SharedString, Styled as _, View, WindowOptions, div, metrics as m, open_window, px,
    widgets::{Button, LinkButton, StringView, TextControl, TextField, TextFieldEvent, button_width, text_field},
};

use crate::{
    filled::{Size, filled},
    hub::hub,
    say,
    words::w,
};

/// So many names are on offer at once, each so high.
const OFFERS: usize = 6;
const OFFER: f32 = 18.0;
/// As many have room while they are looked for.
const LOOKING: usize = 3;
/// The width of a meeting's time beside its title.
const TIME: f32 = 52.0;

/// Closes the small window that is open.
type Closer = Box<dyn Fn()>;

thread_local! {
    static KEPT: RefCell<Option<Closer>> = const { RefCell::new(None) };
}

/// So many forms are open: an update waits for them.
static OPEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn is_open() -> bool {
    OPEN.load(std::sync::atomic::Ordering::Relaxed) > 0
}

/// Counts a form for as long as it lives.
pub(crate) struct Counted;

impl Counted {
    pub(crate) fn new() -> Counted {
        OPEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Counted
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        // (A new version may wait for this.)
        hub().stir();
    }
}

/// Opens a small window as tall as what it shows. One that was open closes.
pub(crate) fn open<V: View>(title: impl Into<SharedString>, wide: f32, build: impl FnOnce(&mut Cx<V>) -> V + Send + 'static) {
    if let Some(close) = KEPT.take() {
        close();
    }
    let window = open_window(WindowOptions { fixed: true, ..WindowOptions::new(title, wide, 60.0).dialog() }.child(), build);
    KEPT.set(Some(Box::new(move || window.with(|cx| cx.close_window()))));
}

/// What the text probably is: one click is enough.
struct Offer {
    text: String,
    /// The meeting it is the title of, and when that began.
    meeting: Option<(i64, Meeting)>,
}

/// The text, and the meeting when it was one on offer.
type Done = Box<dyn Fn(String, Option<Meeting>) + Send>;

/// One text, and what is done with it.
struct Text {
    field: Child<TextField>,
    was: String,
    note: SharedString,
    /// Several lines, so Return doesn't end it.
    many: bool,
    /// It may be empty.
    bare: bool,
    /// The likeliest first.
    offers: Vec<Offer>,
    /// What stands over them.
    over: Option<SharedString>,
    looking: bool,
    done: Done,
    _counted: Counted,
}

impl Text {
    fn new(cx: &mut Cx<Text>, name: SharedString, note: SharedString, text: &str, (many, bare): (bool, bool), done: Done) -> Text {
        let field = text_field(cx, |f| if many { f.name(name).multiline(false).max_len(8000) } else { f.name(name).max_len(120) });
        field.update(cx, |f, cx| {
            f.set_text(text, cx);
            if !many {
                f.select_all_text(cx);
            }
        });
        cx.subscribe(&field, |v: &mut Text, e: &TextFieldEvent, cx| match e {
            TextFieldEvent::Entered if !v.many => v.done(cx),
            TextFieldEvent::Changed => cx.invalidate(),
            _ => {}
        });
        field.focus(cx);
        Text { field, was: text.to_owned(), note, many, bare, offers: Vec::new(), over: None, looking: false, done, _counted: Counted::new() }
    }

    fn ready(&self, cx: &Cx<Self>) -> bool {
        self.bare || !self.field.read(cx).text().trim().is_empty()
    }

    /// Those that fit what was typed so far: meetings in the order of the
    /// day.
    fn offered(&self, cx: &Cx<Self>) -> Vec<&Offer> {
        let field = self.field.read(cx);
        let typed = if field.text() == self.was { String::new() } else { field.text().trim().to_lowercase() };
        let mut fit: Vec<&Offer> = self.offers.iter().filter(|o| o.text.to_lowercase().contains(&typed)).take(OFFERS).collect();
        fit.sort_by_key(|o| o.meeting.as_ref().map(|m| m.0));
        fit
    }

    fn done(&mut self, cx: &mut Cx<Self>) {
        if self.ready(cx) {
            (self.done)(self.field.read(cx).text().trim().to_owned(), None);
            cx.close_window();
        }
    }
}

impl View for Text {
    /// The meetings that were looked for.
    type Message = Vec<Offer>;

    fn message(&mut self, found: Vec<Offer>, cx: &mut Cx<Self>) {
        self.looking = false;
        self.over = Some(w(if found.is_empty() { "Your calendar has no meeting around that time." } else { "Or the meeting it was:" }));
        self.offers = found;
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command {
            "close" => cx.close_window(),
            "done" => self.done(cx),
            _ => return false,
        }
        true
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let ready = self.ready(cx);
        let least = button_width("Cancel", false).max(button_width("Save", false));
        let save = cx.listener(|v: &mut Text, _: &ClickEvent, cx| v.done(cx));
        let buttons = div()
            .mt(px(m::TIGHT))
            .flex()
            .justify_end()
            .gap(px(m::SPACING))
            .child(Button::new("Cancel").id("cancel").min_width(least).on_click(cx.listener(|_: &mut Text, _: &ClickEvent, cx| cx.close_window())))
            .child(if self.many {
                filled("done", w("Save"), Size::Usual, least, save).enabled(ready).into_element()
            } else {
                Button::new("Save").id("done").default(true).enabled(ready).min_width(least).on_click(save).into_element()
            });
        let field = div().w_full().child(TextControl::new(cx, &self.field));
        let field = if self.many { field.h(px(160.0)) } else { field };
        // (As high as at first, whatever is typed: the window doesn't jump.)
        let rows = if self.looking { LOOKING } else { self.offers.len().min(OFFERS) };
        let mut offers = div().w_full().flex().flex_col().items_start().gap(px(m::TIGHT));
        if let Some(over) = self.over.clone() {
            offers = offers.child(StringView::new(over).small(true).dim(true));
        }
        for i in 0..rows {
            let row = div().w_full().h(px(OFFER)).flex().items_center();
            let Some(o) = self.offered(cx).get(i).map(|o| (o.text.clone(), o.meeting.clone())) else {
                offers = offers.child(row);
                continue;
            };
            let (text, meeting) = o;
            let time = meeting.as_ref().map(|m| div().w(px(TIME)).flex_shrink_0().child(StringView::new(say::time(m.0)).small(true).dim(true)));
            let link = LinkButton::new(text.clone()).cut().id(format!("offer-{i}")).on_click(cx.listener(move |v: &mut Text, _: &ClickEvent, cx| {
                (v.done)(text.clone(), meeting.as_ref().map(|m| m.1.clone()));
                cx.close_window();
            }));
            offers = offers.child(row.children(time).child(div().flex_1().min_w_0().child(link)));
        }
        div()
            .w_full()
            .p(px(m::WINDOW_INSET))
            .flex()
            .flex_col()
            .gap(px(m::STACK))
            .on_window_key_down(cx.listener(|v: &mut Text, e: &KeyDownEvent, cx| match e.keystroke.key.as_str() {
                "escape" => {
                    cx.stop_propagation();
                    cx.close_window();
                }
                // (Where Return is a new line.)
                "enter" if v.many && e.keystroke.modifiers.control => {
                    cx.stop_propagation();
                    v.done(cx);
                }
                _ => {}
            }))
            .child(field)
            .children((rows > 0 || self.over.is_some()).then_some(offers))
            .child(StringView::new(self.note.clone()).small(true).dim(true).wrap(true))
            .child(buttons)
            .into_element()
    }
}

/// The meetings in the calendar on the day of a recording, the nearest to its
/// beginning first. Not those that began long after its end. All of it in
/// seconds since 1970.
fn that_day((began, ended): (i64, i64)) -> Vec<Offer> {
    let day = Timestamp::from_second(began).unwrap_or_default().to_zoned(TimeZone::system()).date();
    let mut found = calendar::day(day).unwrap_or_default();
    found.retain(|p| p.soon() <= ended);
    found.sort_by_key(|p| (p.from - began).abs());
    let offer = |Planned { meeting, from, .. }| Offer { text: meeting.title.clone(), meeting: Some((from, meeting)) };
    found.into_iter().map(offer).collect()
}

/// A recording's title, or the meeting that it was. `while_on`: when it began and ended, in seconds since 1970.
pub fn title(was: String, while_on: (i64, i64), done: impl Fn(String, Option<Meeting>) + Send + 'static) {
    open(w("Rename Recording"), 320.0, move |cx| {
        let mut v = Text::new(cx, w("Title"), w("The transcript in your folder gets this title too. Its file keeps its name."), &was, (false, false), Box::new(done));
        if calendar::there() {
            (v.looking, v.over) = (true, Some(w("Looking in your calendar…")));
            cx.work(move || that_day(while_on), |found| found);
        }
        v
    });
}

/// Who somebody in a transcript is. `offers`: who was invited and has no lines
/// yet.
pub fn speaker(was: String, offers: Vec<String>, done: impl Fn(String) + Send + 'static) {
    let note = say!("Every line of {} in this transcript gets this name.", say::person(&was));
    // (A number says nothing about who it is.)
    let text = if say::numbered(&was) { String::new() } else { say::person(&was).to_string() };
    open(w("Who Is This?"), 320.0, move |cx| {
        let mut v = Text::new(cx, w("Name"), note.into(), &text, (false, false), Box::new(move |name, _| done(name)));
        v.offers = offers.into_iter().map(|text| Offer { text, meeting: None }).collect();
        v
    });
}

/// The names and terms that models are told.
pub fn names() {
    let now = hub().book().files.settings.names.join("\n");
    let done = |text: String, _| {
        let names = text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect();
        hub().set(move |s| s.names = names);
    };
    open(w("Names and Terms"), 380.0, move |cx| {
        let note = w("One on each line: people, products, words that are often misheard. Models that can use them write these correctly more often. A cloud model gets this list with the sound.");
        Text::new(cx, w("Names and terms"), note, &now, (true, true), Box::new(done))
    });
}
