//! The window with the person's own voice: whether Carbon knows it, and how
//! it gets to know it.

use std::cell::RefCell;

use carbon_core::{
    fault::Fault,
    service::{Ask, Learning, Lesson, Unlearned},
    store::{Recording, State},
    transcript::ME,
};
use olo_kit::{
    ClickEvent, Cx, Element, InteractiveElement as _, IntoElement as _, KeyDownEvent, ParentElement as _, SharedString, Styled as _, View, WindowHandle, WindowOptions, div, metrics as m, px, style, theme,
    widgets::{Button, StatusBar, StringView, alert_card_plain, banner::Tone},
};

use crate::{
    hub::{Book, Ear, hub},
    page, say,
    words::w,
};

const WIDE: f32 = 460.0;

/// What there is to say when somebody doesn't know what: about half a
/// minute, in the languages they speak in meetings.
pub const DUTCH: &str = "Goedemorgen allemaal. Ik loop de agenda kort met jullie door. Eerst kijken we naar de planning, daarna naar de vragen van vorige week. Als er iets onduidelijk is, zeg het dan gerust meteen.";
pub const ENGLISH: [&str; 2] = [
    "Good morning, everybody. I’ll go through the agenda with you first. We begin with the planning, and then we look at the questions from last week. If anything isn’t clear, please say so right away.",
    "Then we’ll talk about the new release. It should be ready on Thursday, unless somebody finds another problem. Does anyone want to add something before we start? If not, I’ll share my screen and show you where we are.",
];

struct YourVoice {
    book: Book,
    _ear: Ear,
}

thread_local! {
    static KEPT: RefCell<Option<WindowHandle<YourVoice>>> = const { RefCell::new(None) };
}

pub fn open() {
    KEPT.with_borrow_mut(|kept| olo_kit::open_or_raise(kept, WindowOptions { fixed: true, ..WindowOptions::new(w("Your Voice"), WIDE, 60.0).dialog() }.child(), YourVoice::new));
}

/// Asks the service, and hears of it through the hub.
pub fn ask(ask: Ask) {
    hub().ask(ask, |a| {
        if let carbon_core::service::Answer::No(n) = a {
            tracing::warn!("the voice: {n:?}");
        }
    });
}

/// The newest call with a side of the person's own to learn from.
fn call(book: &Book) -> Option<&Recording> {
    book.files.recordings.iter().find(|r| !r.room && !r.silent && r.state != State::Recording && r.ms >= 60_000)
}

fn failed(why: &Unlearned) -> (SharedString, String) {
    match why {
        Unlearned::TooLittle => (w("Carbon heard too little of you"), w("It needs at least 12 seconds of you talking. Sit closer to the microphone, or use a call in which you say more.").into()),
        Unlearned::Several => (w("Carbon heard more than one voice"), w("It can’t be certain which one is yours. Try it where nobody else talks, or use another call.").into()),
        Unlearned::Fault(Fault::Offline(_) | Fault::Later(_)) => (w("The model couldn’t be downloaded"), w("It is 27 MB, and is needed once. Try again when you’re online.").into()),
        Unlearned::Fault(f) => (w("Your voice wasn’t learnt"), say::fault(f)),
    }
}

impl YourVoice {
    fn new(cx: &mut Cx<YourVoice>) -> YourVoice {
        let to = cx.messenger();
        YourVoice { book: hub().book(), _ear: hub().listen(move |b| _ = to.send(Box::new(b.clone()))) }
    }

    fn does(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command {
            "talk" => ask(Ask::Learn(Lesson::Talk)),
            "call" => {
                if let Some(r) = call(&self.book) {
                    ask(Ask::Learn(Lesson::Speaker { id: r.id.clone(), speaker: ME.into() }));
                }
            }
            "cancel" => ask(Ask::StopLearning),
            "forget" => ask(Ask::Forget),
            "close" => cx.close_window(),
            _ => return false,
        }
        true
    }
}

/// However the window closes: nobody would see that the microphone is open,
/// and why it failed has been read. What it learns from a recording goes on.
impl Drop for YourVoice {
    fn drop(&mut self) {
        if matches!(hub().book().now.learning, Some(Learning::Listening { .. } | Learning::Failed(_))) {
            ask(Ask::StopLearning);
        }
    }
}

fn button(cx: &mut Cx<YourVoice>, label: SharedString, command: &'static str) -> Button {
    Button::new(label).id(command).on_click(cx.listener(move |v: &mut YourVoice, _: &ClickEvent, cx| _ = v.does(command, cx)))
}

fn row() -> Element {
    div().w_full().mt(px(m::TIGHT)).flex().flex_row().items_center().justify_end().gap(px(m::SPACING))
}

impl View for YourVoice {
    type Message = Box<Book>;

    fn message(&mut self, book: Box<Book>, cx: &mut Cx<Self>) {
        self.book = *book;
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        self.does(command, cx)
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let p = theme::palette();
        let text = |s: &str| StringView::new(s.to_owned()).wrap(true);
        let title = |s: &str| StringView::new(s.to_owned()).bold(true).wrap(true);
        let small = |s: &str| StringView::new(s.to_owned()).small(true).dim(true).wrap(true);
        let mut all = div().w_full().p(px(m::WINDOW_INSET)).flex().flex_col().gap(px(m::STACK)).on_window_key_down(cx.listener(|v: &mut YourVoice, e: &KeyDownEvent, cx| {
            if e.keystroke.key == "escape" {
                cx.stop_propagation();
                v.does("close", cx);
            }
        }));
        match self.book.now.learning.clone() {
            Some(Learning::Fetching { done, of }) => {
                let part = if of == 0 { 0.0 } else { done as f32 / of as f32 };
                all = all
                    .child(title(&w("The model that knows voices comes first")))
                    .child(StatusBar::new(part).label(say!("{} of {}", say::bytes(done), say::bytes(of))))
                    .child(small(&w("Once. After that, this works without a network.")))
                    .child(row().child(button(cx, w("Cancel"), "cancel")));
            }
            Some(Learning::Listening { ms, of, level }) => {
                let dutch = self.book.files.spoken().iter().any(|l| l == "nl");
                let first = if dutch { DUTCH } else { ENGLISH[0] };
                let read = div().w_full().p(px(m::SPACING)).flex().flex_col().gap(px(m::SPACING)).bg(style::c(p.document_background)).child(text(first)).child(text(ENGLISH[1]));
                let (now, whole) = (ms.min(of) / 1000, of / 1000);
                all = all
                    .child(title(&w("Carbon is listening")))
                    .child(text(&w("Read this aloud, as you would say it in a meeting. Or talk about something else.")))
                    .child(read)
                    .child(StatusBar::new(ms as f32 / of.max(1) as f32).label(say!("{} of {} seconds", now, whole)))
                    .child(row().justify_between().child(page::level(0, level, Some("You [level]"), "Your microphone")).child(button(cx, w("Cancel"), "cancel")));
            }
            Some(Learning::Comparing) => {
                all = all.child(title(&w("Carbon learns your voice"))).child(text(&w(if self.book.now.tasks.is_empty() { "This takes a moment." } else { "It begins when the transcript that is being made is ready." }))).child(row().child(button(cx, w("Cancel"), "cancel")));
            }
            now => {
                if let Some(Learning::Failed(why)) = &now {
                    let (said, more) = failed(why);
                    all = all.child(alert_card_plain(Tone::Warning, said, more));
                }
                let known = self.book.files.voice.clone();
                all = match &known {
                    Some(v) => {
                        let when = say::moment(v.made);
                        let from = v.from.as_ref().map_or_else(|| say!("You talked for it, {}.", when), |t| say!("From your side of “{}”, {}.", say::title(t), when));
                        all.child(title(&w("Carbon knows your voice"))).child(text(&from))
                    }
                    None => all.child(title(&w("Carbon doesn’t know your voice"))),
                };
                all = all.child(text(&w("In a room, everybody shares one microphone. When Carbon knows your voice, what you say there is written down as “Me”.")));
                let mut buttons = row();
                if known.is_some() {
                    buttons = buttons.child(button(cx, w("Forget It"), "forget").tip(w("Carbon deletes what it knows of your voice"))).child(div().flex_1());
                }
                // (Its own voice in a recording that goes on: not now.)
                let live = self.book.now.live.is_some();
                if let Some(r) = call(&self.book) {
                    buttons = buttons.child(button(cx, w("Learn from a Call"), "call").tip(say!("Your side of “{}”, {}", say::title(&r.title), say::moment(say::unix(&r.started)))));
                }
                let talk = button(cx, w("Talk for 30 Seconds"), "talk").default(known.is_none()).enabled(!live);
                buttons = buttons.child(if live { talk.tip(w("Not while you record")) } else { talk });
                all = all.child(buttons).child(small(&w("Carbon keeps 256 numbers that describe your voice, on this computer. It doesn’t keep the sound, and it remembers nobody else’s voice.")));
            }
        }
        all.into_element()
    }
}
