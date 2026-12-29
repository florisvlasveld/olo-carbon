//! The small window where a provider is set up: what it does with the
//! sound, and the key, project or resource it knows the person by. A key is
//! kept only after the provider accepted it, and is never shown.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use carbon_core::{
    azure,
    cloud::{self, Provider, Training},
    fault::Fault,
    google::{SIGN_IN, suggested_project},
    keys::{self, Key},
    store::Settings,
};
use olo_kit::{
    Child, ClickEvent, Cx, Element, InteractiveElement as _, IntoElement as _, KeyDownEvent, ParentElement as _, SharedString, Styled as _, View, div, links, metrics as m, px, style,
    widgets::{Banner, Button, LinkButton, StringView, TextControl, TextField, TextFieldEvent, Tone, button_width, text_field},
};

use crate::{
    forms::{self, Counted},
    hub::hub,
    say,
    words::w,
};

const WIDTH: f32 = 420.0;

pub enum Msg {
    Suggested(Option<String>),
    Accepted(Result<(), Fault>),
    Removed(Result<(), Fault>),
}

struct SetUp {
    who: Provider,
    /// Google's project, or the resource on Azure.
    place: Option<Child<TextField>>,
    key: Option<Child<TextField>>,
    /// It was set up before.
    was: bool,
    /// The provider is being asked. Setting it says that nobody waits for
    /// the answer any more.
    asking: Option<Arc<AtomicBool>>,
    trouble: Option<SharedString>,
    _counted: Counted,
}

pub fn open(who: Provider) {
    forms::open(say!("Set Up {}", who.name()), WIDTH, move |cx| SetUp::new(who, cx));
}

impl SetUp {
    fn new(who: Provider, cx: &mut Cx<SetUp>) -> SetUp {
        let book = hub().book();
        let s = &book.files.settings;
        let field = |cx: &mut Cx<SetUp>, name: &'static str, hint: SharedString, text: Option<String>| {
            let f = text_field(cx, |f| f.name(w(name)).hint(hint).max_len(200).with_text(text.unwrap_or_default()));
            cx.subscribe(&f, Self::typed);
            f
        };
        let place = match who {
            Provider::Google => {
                cx.work(|| suggested_project().ok().flatten(), Msg::Suggested);
                Some(field(cx, "Project", "project-id".into(), s.google_project.clone()))
            }
            Provider::Azure => Some(field(cx, "Speech resource", w("name or endpoint"), s.azure_resource.clone())),
            _ => None,
        };
        let has = book.keys.contains(&who);
        let key = who.page().is_some().then(|| {
            let hint = if has { w("Kept. Type another to replace it") } else { SharedString::default() };
            let f = text_field(cx, |f| f.name(w("Key [of a provider]")).hint(hint).max_len(600).password(true));
            cx.subscribe(&f, Self::typed);
            f
        });
        if let Some(f) = place.as_ref().filter(|_| !has).or(key.as_ref()).or(place.as_ref()) {
            f.focus(cx);
        }
        SetUp { who, place, key, was: book.ready(who), asking: None, trouble: None, _counted: Counted::new() }
    }

    fn typed(&mut self, e: &TextFieldEvent, cx: &mut Cx<Self>) {
        match e {
            TextFieldEvent::Entered => self.save(cx),
            TextFieldEvent::Changed => {
                self.trouble = None;
                cx.invalidate();
            }
            _ => {}
        }
    }

    fn text(field: Option<&Child<TextField>>, cx: &Cx<Self>) -> String {
        field.map(|f| f.read(cx).text().trim().to_owned()).unwrap_or_default()
    }

    fn ready(&self, cx: &Cx<Self>) -> bool {
        let place = self.place.is_none() || !Self::text(self.place.as_ref(), cx).is_empty();
        let key = self.key.is_none() || hub().book().keys.contains(&self.who) || !Self::text(self.key.as_ref(), cx).is_empty();
        self.asking.is_none() && place && key
    }

    /// What the settings will have.
    fn settings(&self, cx: &Cx<Self>) -> Settings {
        let place = Some(Self::text(self.place.as_ref(), cx)).filter(|p| !p.is_empty());
        match self.who {
            Provider::Google => Settings { google_project: place, ..Settings::default() },
            Provider::Azure => Settings { azure_resource: place, ..Settings::default() },
            _ => Settings::default(),
        }
    }

    /// Asks the provider whether it knows the person this way. Only then is
    /// anything kept.
    fn save(&mut self, cx: &mut Cx<Self>) {
        if !self.ready(cx) {
            return;
        }
        let (who, s, typed) = (self.who, self.settings(cx), Self::text(self.key.as_ref(), cx));
        let key = Key::new(&typed);
        self.trouble = if who == Provider::Azure && s.azure_resource.as_deref().and_then(azure::address).is_none() {
            Some(w("That isn’t the name of a resource on Azure, or its endpoint."))
        } else if key.is_none() && !typed.is_empty() {
            Some(w("That can’t be a key. A key is one word of at least 8 letters and digits."))
        } else {
            None
        };
        if self.trouble.is_none() {
            let left = Arc::new(AtomicBool::new(false));
            self.asking = Some(left.clone());
            let work = move || {
                let cloud = match &key {
                    Some(k) => cloud::with(who, &s, k.clone())?,
                    None => cloud::open(who, &s)?,
                };
                cloud.check()?;
                match &key {
                    Some(k) if !left.load(Ordering::Relaxed) => keys::keep(who, k),
                    _ => Ok(()),
                }
            };
            cx.work(work, Msg::Accepted);
        }
        cx.invalidate();
    }

    /// (Nothing tries again by itself here.)
    fn why(&self, f: &Fault) -> String {
        let name = self.who.name();
        match f {
            Fault::Offline(_) if self.who == Provider::Azure => w("No resource answers to that name. Is it spelled as in the Azure portal, and are you online?").into(),
            Fault::Offline(_) => say!("{} can’t be reached. Are you online?", name),
            Fault::Later(_) => say!("{} is too busy at the moment. Try again in a minute.", name),
            Fault::BadKey(_) => say!("{} doesn’t accept the key.", name),
            _ => say::fault(f),
        }
    }

    fn remove(&mut self, cx: &mut Cx<Self>) {
        let who = self.who;
        cx.work(move || if who.page().is_some() { keys::forget(who) } else { Ok(()) }, Msg::Removed);
    }

    /// The place goes into the settings, and the windows look again.
    fn done(&self, place: Option<String>, cx: &mut Cx<Self>) {
        match self.who {
            Provider::Google => hub().set(|s| s.google_project = place),
            Provider::Azure => hub().set(|s| s.azure_resource = place),
            _ => {}
        }
        hub().look_for_keys();
        cx.close_window();
    }

    fn line(&self, label: &'static str, field: &Child<TextField>, cx: &mut Cx<Self>) -> Element {
        // (As wide as the widest of the labels under each other.)
        let labels: &[&'static str] = if self.who == Provider::Azure { &["Speech resource:", "Key:"] } else { &[label] };
        let across = labels.iter().map(|l| say::wide(&w(l), style::PLAIN_SIZE)).fold(0.0, f32::max);
        let row = div().w_full().flex().flex_row().items_center().gap(px(m::SPACING));
        row.child(div().w(px(across)).flex_shrink_0().child(StringView::new(w(label)))).child(div().flex_1().min_w_0().child(TextControl::new(cx, field))).into_element()
    }
}

impl View for SetUp {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Suggested(Some(p)) => {
                if let Some(f) = &self.place {
                    f.update(cx, |f, cx| f.set_hint(p, cx));
                }
            }
            Msg::Suggested(None) => {}
            Msg::Accepted(Ok(())) => {
                let s = self.settings(cx);
                return self.done(s.google_project.or(s.azure_resource), cx);
            }
            Msg::Removed(Ok(())) => return self.done(None, cx),
            Msg::Accepted(Err(f)) | Msg::Removed(Err(f)) => {
                self.asking = None;
                self.trouble = Some(self.why(&f).into());
            }
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command {
            "close" => cx.close_window(),
            "done" => self.save(cx),
            _ => return false,
        }
        true
    }

    fn window_closing(&mut self, cx: &mut Cx<Self>) {
        if let Some(left) = &self.asking {
            left.store(true, Ordering::Relaxed);
        }
        if let Some(f) = &self.key {
            f.update(cx, |f, cx| f.clear_secret(cx));
        }
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let (ready, asking) = (self.ready(cx), self.asking.is_some());
        for f in self.place.iter().chain(&self.key) {
            f.update(cx, |f, cx| f.set_enabled(!asking, cx));
        }
        let small = |t: String| StringView::new(t).small(true).dim(true).wrap(true);
        let sound = match self.who.training() {
            Training::Unseen => Banner::inline(Tone::Warning, "", say::training(self.who)).into_element(),
            _ => StringView::new(say::training(self.who)).wrap(true).into_element(),
        };
        let mut all = div()
            .w_full()
            .p(px(m::WINDOW_INSET))
            .flex()
            .flex_col()
            .gap(px(m::STACK))
            .on_window_key_down(cx.listener(|_: &mut SetUp, e: &KeyDownEvent, cx| {
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.close_window();
                }
            }))
            .child(sound);
        if let Some(f) = &self.place {
            let (label, note) = match self.who {
                Provider::Google => ("Project:", say!("The project that pays, and that your sound is sent to. You sign in with “{}” in Terminal. Carbon keeps no password.", SIGN_IN)),
                _ => ("Speech resource:", w("Its name or its endpoint, as the Azure portal shows them.").into()),
            };
            all = all.child(div().w_full().flex().flex_col().gap(px(m::TIGHT)).child(self.line(label, f, cx)).child(small(note)));
        }
        if let (Some(f), Some(page)) = (&self.key, self.who.page()) {
            let note = w("Carbon asks whether the key works before it keeps it, in your login keyring. No sound is sent for that.");
            let link = LinkButton::new(say!("Get a key from {}", self.who.name())).id("page").on_click(move |_: &ClickEvent, _| links::open_with_policy(page, links::Policy::WebOnly));
            all = all.child(div().w_full().flex().flex_col().items_start().gap(px(m::TIGHT)).child(self.line("Key:", f, cx)).child(small(note.into())).child(link));
        }
        if let Some(t) = &self.trouble {
            all = all.child(StringView::new(t.clone()).wrap(true));
        }
        let least = button_width("Remove", false).max(button_width("Cancel", false)).max(button_width("Save", false));
        let remove = self.was.then(|| Button::new(w("Remove")).id("remove").enabled(!asking).min_width(least).on_click(cx.listener(|v: &mut SetUp, _: &ClickEvent, cx| v.remove(cx))));
        let said = asking.then(|| StringView::new(say!("Asking {}…", self.who.name())).small(true).dim(true));
        let buttons = div()
            .mt(px(m::TIGHT))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(m::SPACING))
            .children(remove)
            .child(div().flex_1().min_w_0().children(said))
            .child(Button::new(w("Cancel")).id("cancel").min_width(least).on_click(cx.listener(|_: &mut SetUp, _: &ClickEvent, cx| cx.close_window())))
            .child(Button::new(w("Save")).id("done").default(true).enabled(ready).min_width(least).on_click(cx.listener(|v: &mut SetUp, _: &ClickEvent, cx| v.save(cx))));
        all.child(buttons).into_element()
    }
}
