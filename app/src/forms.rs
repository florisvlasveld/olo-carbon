//! The small windows: a title, a speaker's name, and the names and terms a
//! model should know.

use std::cell::RefCell;

use olo_kit::{
    Child, ClickEvent, Cx, Element, InteractiveElement as _, IntoElement as _, KeyDownEvent, ParentElement as _, SharedString, Styled as _, View, WindowOptions, div, metrics as m, open_window, px,
    widgets::{Button, LinkButton, StringView, TextControl, TextField, TextFieldEvent, button_width, text_field},
};

use crate::hub::hub;

/// So many names are on offer at once, each so high.
const OFFERS: usize = 6;
const OFFER: f32 = 18.0;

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

/// One text, and what is done with it.
struct Text {
    field: Child<TextField>,
    note: SharedString,
    /// Several lines, so Return doesn't end it.
    many: bool,
    /// It may be empty.
    bare: bool,
    /// What it probably is: one click is enough.
    offers: Vec<String>,
    done: Box<dyn Fn(String) + Send>,
    _counted: Counted,
}

impl Text {
    fn new(cx: &mut Cx<Text>, name: &'static str, note: SharedString, text: &str, (many, bare): (bool, bool), offers: Vec<String>, done: Box<dyn Fn(String) + Send>) -> Text {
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
        Text { field, note, many, bare, offers, done, _counted: Counted::new() }
    }

    fn ready(&self, cx: &Cx<Self>) -> bool {
        self.bare || !self.field.read(cx).text().trim().is_empty()
    }

    /// Those that fit what was typed so far.
    fn offered(&self, cx: &Cx<Self>) -> Vec<&String> {
        let typed = self.field.read(cx).text().trim().to_lowercase();
        self.offers.iter().filter(|o| o.to_lowercase().contains(&typed) && o.to_lowercase() != typed).take(OFFERS).collect()
    }

    fn done(&mut self, cx: &mut Cx<Self>) {
        if self.ready(cx) {
            (self.done)(self.field.read(cx).text().trim().to_owned());
            cx.close_window();
        }
    }
}

impl View for Text {
    type Message = ();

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
        let buttons = div()
            .mt(px(m::TIGHT))
            .flex()
            .justify_end()
            .gap(px(m::SPACING))
            .child(Button::new("Cancel").id("cancel").min_width(least).on_click(cx.listener(|_: &mut Text, _: &ClickEvent, cx| cx.close_window())))
            .child(Button::new("Save").id("done").default(true).enabled(ready).min_width(least).on_click(cx.listener(|v: &mut Text, _: &ClickEvent, cx| v.done(cx))));
        let field = div().w_full().child(TextControl::new(cx, &self.field));
        let field = if self.many { field.h(px(160.0)) } else { field };
        // (As high as at first, whatever is typed: the window doesn't jump.)
        let rows = self.offers.len().min(OFFERS);
        let mut offers = div().w_full().flex().flex_col().items_start().gap(px(m::TIGHT));
        for i in 0..rows {
            let row = div().h(px(OFFER)).flex().items_center();
            offers = offers.child(match self.offered(cx).get(i).map(|o| (*o).clone()) {
                Some(name) => row.child(LinkButton::new(name.clone()).id(format!("offer-{i}")).on_click(cx.listener(move |v: &mut Text, _: &ClickEvent, cx| {
                    (v.done)(name.clone());
                    cx.close_window();
                }))),
                None => row,
            });
        }
        div()
            .w_full()
            .p(px(m::WINDOW_INSET))
            .flex()
            .flex_col()
            .gap(px(m::STACK))
            .on_window_key_down(cx.listener(|_: &mut Text, e: &KeyDownEvent, cx| {
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.close_window();
                }
            }))
            .child(field)
            .children((rows > 0).then_some(offers))
            .child(StringView::new(self.note.clone()).small(true).dim(true).wrap(true))
            .child(buttons)
            .into_element()
    }
}

/// A recording's title.
pub fn title(was: String, done: impl Fn(String) + Send + 'static) {
    open("Rename Recording", 320.0, move |cx| Text::new(cx, "Title", "The transcript’s file in your folder is renamed too.".into(), &was, (false, false), Vec::new(), Box::new(done)));
}

/// Who somebody in a transcript is. `offers`: who was invited and has no lines
/// yet.
pub fn speaker(was: String, offers: Vec<String>, done: impl Fn(String) + Send + 'static) {
    let note = format!("Every line of {was} in this transcript gets this name.");
    // (A number says nothing about who it is.)
    let text = if was.starts_with("Speaker ") { String::new() } else { was };
    open("Who Is This?", 320.0, move |cx| Text::new(cx, "Name", note.into(), &text, (false, false), offers, Box::new(done)));
}

/// The names and terms that models are told.
pub fn names() {
    let now = hub().book().files.settings.names.join("\n");
    let done = |text: String| {
        let names = text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect();
        hub().set(move |s| s.names = names);
    };
    open("Names and Terms", 380.0, move |cx| {
        let note = "One on each line: people, products, words that are often misheard. Models that can use them write these correctly more often. A cloud model gets this list with the sound.";
        Text::new(cx, "Names and terms", note.into(), &now, (true, true), Vec::new(), Box::new(done))
    });
}
