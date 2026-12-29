//! The right side of the window: one recording, with its transcript.

use std::{rc::Rc, sync::Arc};

use carbon_core::{
    calendar::Planned,
    models,
    player::Player,
    recorder::Trouble,
    service::{Ask, Doing},
    store::{Recording, State, When},
    transcript::{Line, Transcript, clock},
};
use olo_kit::{
    ClickEvent, Cx, Element, FontWeight, Hsla, InteractiveElement as _, IntoElement as _, Menu, MouseButton, MouseDownEvent, ParentElement as _, ScrollHandle, SharedString, Styled as _, WindowCx, canvas, div, metrics as m, palette::Hue, px,
    style, theme, tip,
    widgets::{Button, EmptyState, SCROLL_BAR, ScrollView, StatusBar, StringView, alert_card, banner::Tone, button_width_of, heading, sidebar},
};

use crate::{
    say,
    ticked::ticked,
    win::{Main, Msg},
    words::w,
};

/// The width of the times beside the lines.
const TIME: f32 = 52.0;
/// Over a line where someone else begins.
const APART: f32 = 12.0;
/// The ground of a marked line goes so far past it, sideways and up and down.
const ROUND: (f32, f32) = (8.0, 4.0);
/// Between a name, which can be pressed, and what they say.
const UNDER: f32 = 2.0;
/// The part of the page that the title and the buttons may keep for
/// themselves while the text scrolls.
const HEAD: f32 = 0.4;
/// What a press on a name does: its tip, and what agents read.
const RENAME: &str = "Change this name";

/// A transcript as it was read from the disk.
#[derive(Default)]
pub struct Read {
    pub id: String,
    pub text: Option<Arc<Transcript>>,
    pub second: Option<Arc<Transcript>>,
}

/// What is shown, and how its lines are laid out.
#[derive(Default)]
pub struct Page {
    pub read: Read,
    /// Another one for each text that is shown.
    pub turn: u64,
    /// The new one of two is shown.
    pub new: bool,
    pub scroll: ScrollHandle,
    pub playing: Option<Playing>,
    /// The line that was chosen.
    pub pick: Option<usize>,
    /// Width and scale that the tops are for.
    laid: (u64, u32, u32),
    tops: Rc<[f32]>,
}

pub struct Playing {
    pub player: Player,
    pub line: Option<usize>,
}

impl Page {
    /// An empty one after this one.
    pub fn next(&self) -> Page {
        Page { turn: self.turn + 1, ..Page::default() }
    }

    pub fn text(&self) -> Option<&Arc<Transcript>> {
        self.read.second.as_ref().filter(|_| self.new).or(self.read.text.as_ref())
    }

    /// Which transcript is shown: another one for each text, and for each of
    /// two.
    pub fn shown(&self) -> u64 {
        self.turn * 2 + u64::from(self.new)
    }

    pub fn picked(&self) -> Option<&Line> {
        self.text()?.lines.get(self.pick?)
    }

    /// The line that is spoken at a moment.
    pub fn line_at(&self, ms: i64) -> Option<usize> {
        let t = self.text()?;
        t.lines.iter().rposition(|l| l.from <= ms + 100)
    }

    fn lay(&mut self, wide: f32, scale: f32) {
        let key = (self.shown(), wide.to_bits(), scale.to_bits());
        if self.laid == key {
            return;
        }
        let tops = self.text().map(|t| {
            let high = |i: usize| {
                let words = words(t, i).lines_at(wide - TIME) as f32 * line_height();
                words + over(t, i) + if names(t, i) { style::line_row(style::PLAIN_SIZE) + UNDER } else { 0.0 }
            };
            olo_kit::row_tops((0..t.lines.len()).map(high))
        });
        self.tops = tops.unwrap_or_default();
        self.laid = key;
    }
}

fn line_height() -> f32 {
    style::PLAIN_SIZE * style::LINE_HEIGHT
}

/// Whether a line says who speaks: someone else than in the one before.
fn names(t: &Transcript, i: usize) -> bool {
    i == 0 || t.lines[i - 1].who != t.lines[i].who
}

/// The room over a line.
fn over(t: &Transcript, i: usize) -> f32 {
    match i {
        0 => 0.0,
        _ if names(t, i) => APART,
        _ => m::TIGHT,
    }
}

/// What a line says, or that nobody could make words of it.
fn spoken(l: &Line) -> String {
    if l.lost { say!("{} here could not be transcribed.", say::length(l.to - l.from)) } else { l.text() }
}

fn words(t: &Transcript, i: usize) -> StringView {
    let l = &t.lines[i];
    StringView::new(spoken(l)).wrap(true).line(line_height()).dim(l.lost)
}

/// Everyone keeps a colour: the same one in every line.
pub fn ink(t: &Transcript, who: &str) -> Hsla {
    const ALL: [Hue; 8] = [Hue::Blue, Hue::Orange, Hue::Green, Hue::Purple, Hue::Teal, Hue::Pink, Hue::Brown, Hue::Red];
    let n = t.speakers.iter().position(|s| s.id == who).unwrap_or(0);
    style::c(theme::palette().hue_text(ALL[n % ALL.len()]))
}

fn spaced() -> Element {
    div().flex().flex_row().flex_wrap().items_center().gap(px(m::TIGHT))
}

fn does(cx: &Cx<Main>, command: &'static str) -> impl Fn(&ClickEvent, &mut WindowCx) + 'static {
    cx.listener(move |v: &mut Main, _: &ClickEvent, cx| _ = v.does(command, cx))
}

fn button(cx: &Cx<Main>, label: impl Into<SharedString>, command: &'static str) -> Button {
    Button::new(label).id(command).on_click(does(cx, command))
}

/// The models to choose from, with how good they are and what this one
/// would cost.
pub fn models_menu(v: &Main, r: &Recording, title: &'static str) -> Menu {
    let files = &v.book.files;
    let sound = r.ms * if r.room { 1 } else { 2 };
    let spoken = files.spoken();
    let mut menu = Menu::new(w(title));
    for model in &models::catalogue().models {
        let here = model.cloud.is_some() || files.there.contains(&model.id);
        let good = model.quality(&spoken).map(|q| say!("{} of {}", q.dots, 5));
        let price = match (&model.cloud, here) {
            (Some(_), _) => say::dollars(model.cost(sound, files.names(r))),
            (_, true) => files.speeds.get(&model.id).map_or_else(|| w("free [price]").into(), |s| say!("free, {}", say::length(s.takes(r.ms)))),
            _ => w("not downloaded").into(),
        };
        let detail = good.into_iter().chain([price]).reduce(|a, b| say!("{}, {}", a, b)).unwrap_or_default();
        menu = menu.item(model.name.clone(), format!("with:{}", model.id)).detail(detail).enabled(here && !r.silent).checked(files.settings.model.as_ref() == Some(&model.id));
    }
    menu.separator().item(w("Models…"), "models")
}

fn facts(v: &Main, r: &Recording, t: Option<&Transcript>) -> String {
    let begun = say::moment(say::unix(&r.started));
    if r.state == State::Recording {
        return begun;
    }
    let mut said = vec![begun, say::length(r.ms)];
    if r.room {
        said.push(w("in a room").into());
    }
    if let Some(t) = t {
        said.push(t.model.clone());
        if r.cost > 0.0 {
            said.push(say::dollars(r.cost));
        }
    }
    said.push(match (r.silent, r.done, v.book.files.settings.keep_days) {
        (true, ..) => w("sound deleted").into(),
        (_, Some(done), Some(days)) => say!("sound kept until {}", say::day(done + i64::from(days) * 86_400)),
        (_, None, Some(_)) => w("sound kept until it is transcribed").into(),
        _ => w("sound kept").into(),
    });
    said.join("  ·  ")
}

/// The title, what is known about it, and what can be done with it.
fn head(v: &Main, r: &Recording, cx: &mut Cx<Main>) -> Element {
    let t = v.page.text().cloned();
    let title = StringView::new(say::title(&r.title)).size(style::LEAD_SIZE).bold(true).wrap(true);
    let title = div().id("title").w_full().on_click(cx.listener(|v: &mut Main, e: &ClickEvent, cx| {
        if e.click_count() == 2 && e.standard_click() {
            v.does("rename", cx);
        }
    })).child(title);
    let mut all = div().w_full().flex().flex_col().gap(px(m::TIGHT)).child(title).child(StringView::new(facts(v, r, t.as_deref())).small(true).dim(true).wrap(true));
    if t.is_none() {
        return all.into_element();
    }
    let mut row = spaced().mt(px(m::TIGHT));
    if !r.silent {
        row = row.child(match &v.page.playing {
            Some(p) => button(cx, format!("{}  {}", w("Stop"), clock(p.player.at())), "play").min_width(96.0),
            None if v.book.now.live.is_some() => button(cx, w("Play"), "play").min_width(96.0).enabled(false).tip(w("Not while you record: it would be in the new recording too")),
            None => button(cx, w("Play"), "play").min_width(96.0),
        });
        let menu = cx.listener(|v: &mut Main, e: &ClickEvent, cx| v.choose_model(e, cx));
        row = row.child(Button::new(w("Transcribe Again")).id("again").menu().on_click(menu));
    }
    row = row.child(button(cx, w("Copy"), "copy").tip(w("Copy the whole transcript")));
    if r.file.is_some() {
        row = row.child(button(cx, w("Open File"), "open-file"));
    } else if v.book.files.settings.when == When::Approved && r.second.is_none() {
        row = row.child(ticked("approve", w("Done"), w("The names are right: put the transcript in the folder"), does(cx, "approve")));
    }
    all = all.child(row);
    all.into_element()
}

/// About how high [`head`] is.
fn head_height(v: &Main, r: &Recording, t: &Transcript, wide: f32) -> f32 {
    let title = StringView::new(say::title(&r.title)).size(style::LEAD_SIZE).bold(true).lines_at(wide) as f32 * style::line_row(style::LEAD_SIZE);
    let facts = StringView::new(facts(v, r, Some(t))).small(true).lines_at(wide) as f32 * style::line_row(style::SMALL_SIZE);
    // (The longest labels that stand there together.)
    let buttons: f32 = ["Play", "Transcribe Again", "Copy", "Open File"].map(|b| button_width_of(w(b), false) + m::TIGHT).iter().sum();
    let rows = if wide < buttons + m::SPACING { 2.0 } else { 1.0 };
    title + facts + rows * (m::CONTROL_HEIGHT + m::TIGHT) + 2.0 * m::TIGHT
}

/// A card about something that needs an answer.
fn cards(v: &Main, r: &Recording, cx: &mut Cx<Main>) -> Vec<Element> {
    let mut out = Vec::new();
    if let (Some(second), Some(first)) = (&v.page.read.second, &v.page.read.text) {
        let row = spaced()
            .child(button(cx, w(if v.page.new { "Show the First" } else { "Show the New One" }), "other").into_element())
            .child(button(cx, say!("Keep {}", first.model), "keep-first").into_element())
            // (Neither is the default button: the other one is deleted.)
            .child(button(cx, say!("Keep {}", second.model), "keep-new").into_element());
        let said = if v.page.new {
            say!("One by {} and a new one by {}. You see the new one. The other is deleted when you choose.", first.model, second.model)
        } else {
            say!("One by {} and a new one by {}. You see the first one. The other is deleted when you choose.", first.model, second.model)
        };
        out.push(alert_card(Tone::Note, w("There are two transcripts"), said, row.into_element()));
    }
    if let (Some(f), Some(_)) = (&r.trouble, v.page.text()) {
        let (title, command) = if r.wants.is_some() { ("It wasn’t transcribed again", "again") } else { ("It isn’t in the folder", "approve") };
        out.push(alert_card(Tone::Warning, w(title), say::fault(f), spaced().child(button(cx, w("Try Again"), command)).into_element()));
    }
    out
}

fn progress(d: &Doing, cx: &mut Cx<Main>) -> Element {
    let (said, part) = say::step(d.step);
    let bar = part.map_or_else(|| StringView::new(said.clone()).into_element(), |p| StatusBar::new(p).label(said.clone()).into_element());
    let name = models::model(&d.model).map_or("", |m| &m.name);
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(m::TIGHT))
        .child(bar)
        .child(div().flex().items_center().gap(px(m::SPACING)).child(div().flex_1().min_w_0().child(StringView::new(say!("With {}", name)).small(true).dim(true))).child(button(cx, w("Cancel"), "cancel")))
        .into_element()
}

/// What stands where the transcript will be. In a low window it is a card,
/// which has its button beside it or right under it.
fn nothing_yet(v: &Main, r: &Recording, low: bool, cx: &mut Cx<Main>) -> Element {
    let files = &v.book.files;
    let model = r.wants.as_ref().or(files.settings.model.as_ref()).and_then(|id| models::model(id));
    let sound = r.ms * if r.room { 1 } else { 2 };
    let (title, icon, detail, action) = match (model, &r.trouble) {
        _ if r.silent => ("No transcript", "text", w("The sound was deleted before it was transcribed.").to_string(), None),
        (None, _) => ("Recorded, and not transcribed yet", "text", w("Choose what writes the transcript: a model on this computer, or one in the cloud.").into(), Some(("Choose a Model…", "models"))),
        (_, Some(f)) => ("It isn’t transcribed yet", "warning", say::fault(f), Some(("Try Again", "again"))),
        (Some(model), None) => {
            let what = match (&model.cloud, files.speeds.get(&model.id)) {
                (Some(_), _) => say!("{} does it for about {}.", model.name, say::dollars(model.cost(sound, files.names(r)))),
                (_, Some(s)) => say!("{} does it here, in about {}.", model.name, say::length(s.takes(r.ms))),
                _ => say!("{} does it on this computer.", model.name),
            };
            ("Not transcribed yet", "text", what, Some(("Transcribe", "again")))
        }
    };
    let tone = if icon == "warning" { Tone::Warning } else { Tone::Note };
    let title = w(title);
    match action.map(|(label, command)| (w(label), command)) {
        Some((label, command)) if low => alert_card(tone, title, detail, spaced().child(button(cx, label, command)).into_element()),
        None if low => olo_kit::widgets::alert_card_plain(tone, title, detail).into_element(),
        Some((label, command)) => EmptyState::new(title).icon(icon).detail(detail).action(label, does(cx, command)).into_element(),
        None => EmptyState::new(title).icon(icon).detail(detail).into_element(),
    }
}

fn row(t: &Transcript, i: usize, (lit, picked): (bool, bool), (across, high): (f32, f32), target: &olo_kit::Messenger<Msg>) -> Element {
    let l = &t.lines[i];
    let p = theme::palette();
    let named = names(t, i);
    let mut said = div().w(px(across - TIME)).flex_shrink_0().flex().flex_col();
    if named {
        let (who, to) = (l.who.clone(), target.clone());
        let called = say::person(t.name(&l.who));
        let name = StringView::new(called.clone()).bold(true).color(ink(t, &l.who)).height(style::line_row(style::PLAIN_SIZE)).unlabelled();
        let name = div().id("name").agent("Button", called).agent_value(w(RENAME)).flex_shrink_0().cursor_pointer().child(name).on_click(move |e: &ClickEvent, cx| {
            if e.standard_click() {
                // (Not also the line, which would play.)
                cx.stop_propagation();
                to.send(Msg::Who(who.clone()));
            }
        });
        said = said.child(div().w_full().pb(px(UNDER)).flex().flex_row().child(tip::on(name.into_element(), format!("name-{i}"), w(RENAME))));
    }
    let time = StringView::new(clock(l.from)).small(true).dim(true).beside(style::PLAIN_SIZE).height(if named { style::line_row(style::PLAIN_SIZE) } else { line_height() }).unlabelled();
    // (For agents: as large as its words, because a press in the middle of the
    // whole row can meet the name.)
    let line = div().w_full().agent("ListItem", spoken(l)).agent_value(if lit { format!("{}, {}", clock(l.from), w("playing")) } else { clock(l.from) }).agent_selected(Some(picked)).agent_clickable(true).child(words(t, i).unlabelled());
    let (from, menu, target) = (l.from, target.clone(), target.clone());
    let mut row = div().id(i).relative().w_full().h(px(high)).pt(px(over(t, i))).flex().flex_row().items_start();
    if lit || picked {
        let ground = if lit { olo_kit::palette::mix(p.document_background, p.hue(Hue::Yellow), 0.25) } else { style::selection_ground(&p, p.document_background, false) };
        let mark = canvas(move |g, b| style::fill_rect(g, b, style::c(ground))).paint_key(1 + u64::from(lit)).absolute();
        let mark = mark.top(px(over(t, i) - ROUND.1)).bottom(px(-ROUND.1)).left(px(-ROUND.0)).right(px(-ROUND.0));
        row = row.child(mark);
    }
    row.on_click(move |e: &ClickEvent, _| {
        // (The kit calls any button's a click. The right one is the menu's.)
        match e.click_count() {
            _ if !e.standard_click() => {}
            1 => _ = target.send(Msg::Pick(i)),
            2 => _ = target.send(Msg::PlayFrom(from)),
            _ => {}
        }
    })
    .on_mouse_down(MouseButton::Right, move |e: &MouseDownEvent, _| _ = menu.send(Msg::Line(i, e.position)))
    .child(div().w(px(TIME)).flex_shrink_0().child(time))
    .child(said.child(line))
    .into_element()
}

/// So many guests are named.
const GUESTS: usize = 24;

/// A meeting in the calendar that can be recorded.
fn meeting(v: &Main, p: &Planned, cx: &mut Cx<Main>) -> Element {
    let live = v.book.now.live.is_some();
    let mut facts = vec![say!("{} to {}", say::time(p.from), say::time(p.to))];
    if p.on(v.book.today.at) {
        facts.push(w("going on now").into());
    }
    if !p.place.is_empty() {
        facts.push(p.place.clone());
    }
    let record = |label: &'static str, command: &'static str, likely: bool| {
        let b = Button::new(w(label)).id(format!("{command}-this")).default(likely && !live).enabled(!live).on_click(does(cx, command));
        if live { b.tip(w("Something is being recorded already")) } else { b }
    };
    let guests = &p.meeting.guests;
    let mut all = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(m::TIGHT))
        .px(px(m::WINDOW_INSET))
        .py(px(m::WINDOW_INSET))
        .child(StringView::new(p.meeting.title.clone()).size(style::LEAD_SIZE).bold(true).wrap(true))
        .child(StringView::new(facts.join("  ·  ")).small(true).dim(true).wrap(true))
        .child(spaced().mt(px(m::TIGHT)).child(record("Record This Call", "record", p.video)).child(record("Record This in a Room", "room", !p.video)));
    if !guests.is_empty() {
        let mut named: Vec<String> = guests.iter().take(GUESTS).cloned().collect();
        if guests.len() > GUESTS {
            named.push(say!("{} more [guests]", guests.len() - GUESTS));
        }
        let named = say::all_of(&named);
        all = all.child(div().mt(px(m::SPACING)).child(heading(w("Guests")))).child(StringView::new(named).wrap(true));
    }
    let gets = match &guests[..] {
        [] => w("The recording gets this title.").to_string(),
        [one] if p.meeting.two => say!("The recording gets this title. When one other person speaks, that is {}, unless you change it.", one),
        _ => w("The recording gets this title, and these names to choose from when you say who is who.").into(),
    };
    all.child(div().mt(px(m::SPACING)).child(StringView::new(gets).small(true).dim(true).wrap(true))).into_element()
}

/// The page, in a room so wide and so high.
pub fn view(v: &mut Main, wide: f32, high: f32, cx: &mut Cx<Main>) -> Element {
    let p = theme::palette();
    let p_ground = p.document_background;
    let low = high < 300.0;
    let ground = |e: Element| div().size_full().bg(style::c(p.document_background)).child(e).into_element();
    if let Some(p) = v.meeting().cloned() {
        let all = meeting(v, &p, cx);
        return ground(ScrollView::new(&v.plan_scroll).border(false).auto_hide(true).background(p_ground).child(all).into_element());
    }
    let Some(r) = v.chosen().cloned() else {
        let e = if v.book.files.recordings.is_empty() {
            let detail = w("Carbon records your microphone and what the computer plays, and writes down who said what. Nothing is sent anywhere unless you choose a cloud model.");
            EmptyState::new(w("No recordings yet")).icon("microphone").detail(detail).action(w("Record a Call"), does(cx, "record"))
        } else {
            EmptyState::new(w("No recording chosen")).icon("microphone").detail(w("Choose one from the list to read what was said."))
        };
        return ground(e.compact(low).into_element());
    };
    let inner = (wide - 2.0 * m::WINDOW_INSET).max(120.0);
    let loaded = v.page.read.id == r.id;
    let text = v.page.text().cloned().filter(|_| loaded);
    // The title and the buttons stay in sight while the text scrolls, where
    // that leaves enough of it to read.
    let stays = text.as_ref().is_some_and(|t| !t.lines.is_empty() && r.state != State::Recording && head_height(v, &r, t, inner) <= HEAD * high);
    let top = head(v, &r, cx);
    let all = div().w_full().flex().flex_col().gap(px(m::SPACING)).px(px(m::WINDOW_INSET)).pb(px(m::SECTION));
    let (top, mut all) = if stays { (Some(top), all.pt(px(m::SPACING))) } else { (None, all.pt(px(m::WINDOW_INSET)).child(top)) };
    if let Some(live) = v.book.now.live.as_ref().filter(|l| l.id == r.id) {
        for t in live.trouble.iter().filter(|t| !matches!(t, Trouble::Heard(_) | Trouble::Back(_) | Trouble::Chosen)) {
            let (said, more) = say::trouble(t);
            all = all.child(olo_kit::widgets::alert_card_plain(Tone::Warning, said, more));
        }
        all = all.child(StringView::new(w("The transcript is made after you stop. Everything that is heard is on the disk already.")).dim(true).wrap(true));
        return ground(ScrollView::new(&v.page.scroll).border(false).auto_hide(true).background(p.document_background).child(all).into_element());
    }
    let doing = v.book.now.tasks.iter().find(|t| t.id == r.id).cloned();
    if let Some(d) = &doing {
        all = all.child(progress(d, cx));
    }
    for c in cards(v, &r, cx) {
        all = all.child(c);
    }
    let Some(t) = text else {
        if doing.is_some() || !loaded || r.state == State::Done {
            return ground(all.into_element());
        }
        if low {
            all = all.child(nothing_yet(v, &r, low, cx));
            return ground(ScrollView::new(&v.page.scroll).border(false).auto_hide(true).background(p.document_background).child(all).into_element());
        }
        return ground(div().size_full().flex().flex_col().child(all).child(div().flex_1().min_h_0().w_full().child(nothing_yet(v, &r, low, cx))).into_element());
    };
    if t.lines.is_empty() {
        all = all.child(StringView::new(w("Nobody says anything in this recording.")).dim(true));
        return ground(all.into_element());
    }
    // (Beside the scroll bar, whether there is one or not: what is measured
    // is as wide as what is drawn.)
    let across = inner - SCROLL_BAR;
    v.page.lay(across, cx.scale_factor());
    let (tops, target) = (v.page.tops.clone(), cx.messenger());
    let (lit, pick) = (v.page.playing.as_ref().and_then(|p| p.line), v.page.pick);
    let make = {
        let tops = tops.clone();
        move |near: std::ops::Range<usize>| near.map(|i| row(&t, i, (lit == Some(i), pick == Some(i)), (across, tops[i + 1] - tops[i]), &target)).collect()
    };
    let turn = v.page.laid;
    let rows = olo_kit::sized_rows(tops, make).row_key_by::<Main>(move |_, i| style::key((turn, i, lit == Some(i), pick == Some(i))));
    all = all.child(rows);
    let scrolls = ScrollView::new(&v.page.scroll).border(false).auto_hide(true).background(p.document_background).child(all).into_element();
    let Some(top) = top else { return ground(scrolls) };
    let edge = sidebar::edge(&p);
    let line = canvas(move |g, b| style::fill_rect(g, b, edge)).paint_key(0).w_full().h(px(1.0)).flex_shrink_0();
    let top = div().w_full().flex_shrink_0().px(px(m::WINDOW_INSET)).pt(px(m::WINDOW_INSET)).pb(px(m::SPACING)).child(top);
    ground(div().size_full().flex().flex_col().child(top).child(line).child(div().flex_1().min_h_0().w_full().child(scrolls)).into_element())
}

/// How loud something is, now.
pub fn level(i: usize, level: f32, name: Option<&'static str>, tells: &'static str) -> Element {
    let tells = w(tells);
    let bar = canvas(move |g, b| {
        let p = theme::palette();
        olo_kit::widgets::level_bar(g, b, level, Some(style::c(p.success)), &p);
    })
    .paint_key(style::key((level * 60.0) as u32))
    .w(px(64.0))
    .h(px(10.0))
    .agent("Meter", tells.clone())
    .agent_value(format!("{:.0}%", level.clamp(0.0, 1.0) * 100.0))
    // (A tip hears presses, and it would pass for something to press.)
    .agent_clickable(false);
    let bar = tip::on(bar.into_element(), format!("level-{i}"), tells);
    let mut e = div().flex().flex_row().items_center().gap(px(m::TIGHT)).flex_shrink_0();
    if let Some(name) = name {
        e = e.child(StringView::new(w(name)).small(true).dim(true));
    }
    e.child(bar).into_element()
}

/// The two levels: yours, and the call's.
pub fn levels(levels: [f32; 2], room: bool, names: bool) -> Element {
    let named = |n: &'static str| names.then_some(n);
    let mut all = div().flex().flex_row().items_center().gap(px(m::SPACING)).flex_shrink_0().child(level(0, levels[0], named(if room { "Room" } else { "You [level]" }), "Your microphone"));
    if !room {
        all = all.child(level(1, levels[1], named("Call [level]"), "What the computer plays"));
    }
    all.into_element()
}

/// The clock of a recording, with a red light.
pub fn light(ms: i64, paused: bool) -> Element {
    let p = theme::palette();
    let ink = if paused { style::secondary_text(&p) } else { style::c(p.hue(Hue::Red)) };
    let dot = canvas(move |g, b| style::dot(g, b.center(), 10.0, ink)).paint_key(u64::from(paused)).w(px(12.0)).h(px(12.0)).flex_shrink_0();
    let said = if paused { say!("{} paused", clock(ms)) } else { clock(ms) };
    div().flex().flex_row().items_center().gap(px(m::TIGHT)).flex_shrink_0().child(dot).child(div().font_weight(FontWeight::BOLD).child(StringView::new(said).bold(true))).into_element()
}

/// What a command on the page asks of the service.
pub fn ask(command: &str, r: &Recording) -> Option<Ask> {
    let id = r.id.clone();
    Some(match command {
        "again" => Ask::Transcribe { id, model: r.wants.clone(), over: false },
        "cancel" => Ask::Cancel(id),
        "approve" => Ask::Approve(id),
        "keep-first" => Ask::Choose { id, new: false },
        "keep-new" => Ask::Choose { id, new: true },
        _ => Ask::Transcribe { id, model: Some(command.strip_prefix("with:")?.into()), over: false },
    })
}
