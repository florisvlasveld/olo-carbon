//! The window where a model is chosen: how good each is for the person's
//! languages, what it costs or how long it takes here, and where the sound
//! goes.

use std::cell::RefCell;

use carbon_core::{
    cloud::Training,
    models::{Model, catalogue, languages},
    service::{Answer, Ask, Fetching},
};
use olo_kit::{
    ClickEvent, Cx, Element, InteractiveElement as _, IntoElement as _, ParentElement as _, ScrollHandle, SharedString, Styled as _, View, WindowCx, WindowHandle, WindowOptions, canvas, div, metrics as m, point, px, style, theme,
    tip,
    widgets::{Banner, Button, MenuField, RadioButton, ScrollView, StatusBar, StringView, Tone, heading},
};

use crate::{
    hub::{Book, Ear, hub},
    say, setup,
    win::MIN,
};

/// The meeting that the times are for.
const LONG: i64 = 90 * 60_000;
/// The columns after the name: quality, cost or time, where or how big, and
/// the memory.
const COLUMNS: [f32; 4] = [76.0, 92.0, 72.0, 88.0];
const BUTTON: f32 = 92.0;
/// Under this width a model's figures stand under its name.
const WIDE: f32 = 660.0;

pub enum Msg {
    Book(Box<Book>),
    Did(Answer),
}

struct Models {
    book: Book,
    _ear: Ear,
    scroll: ScrollHandle,
    /// Why the last thing wasn't done.
    no: Option<SharedString>,
}

thread_local! {
    static KEPT: RefCell<Option<WindowHandle<Models>>> = const { RefCell::new(None) };
}

pub fn open() {
    KEPT.with_borrow_mut(|kept| olo_kit::open_or_raise(kept, WindowOptions::new("Models", 664.0, 600.0).min_size(MIN.0, MIN.1).keep_size("models").child(), Models::new));
}

/// Five dots, so many of them filled.
fn dots(model: &Model, spoken: &[String]) -> Element {
    let Some(q) = model.quality(spoken) else {
        return StringView::new(if spoken.is_empty() { "" } else { "not measured" }).small(true).dim(true).into_element();
    };
    let n = q.dots;
    let row = canvas(move |g, b| {
        let p = theme::palette();
        for i in 0..5u8 {
            let at = point(b.left() + px(5.0 + 13.0 * f32::from(i)), b.center().y);
            let ink = if i < n { p.panel_text } else { olo_kit::palette::mix(p.panel_text, p.panel_background, 0.75) };
            style::dot(g, at, 9.0, style::c(ink));
        }
    })
    .paint_key(u64::from(n))
    .w(px(66.0))
    .h(px(m::CONTROL_HEIGHT));
    let names: Vec<&str> = spoken.iter().filter(|l| !q.unknown.contains(l)).map(|l| say::language(l)).collect();
    let mut said = format!("{n} of 5: about {:.1} wrong words in 100 for {}. {}.", q.wrong, say::all_of(&names), model.source);
    if !q.unknown.is_empty() {
        let names: Vec<&str> = q.unknown.iter().map(|l| say::language(l)).collect();
        said += &format!(" Not measured for {}.", say::all_of(&names));
    }
    // (A tip hears presses, and it would pass for something to press.)
    let row = row.agent("Status", format!("Quality of {}", model.name)).agent_value(said.clone()).agent_clickable(false);
    tip::on(row.into_element(), format!("dots-{}", model.id), said)
}

fn does(cx: &Cx<Models>, ask: Ask) -> impl Fn(&ClickEvent, &mut WindowCx) + 'static {
    cx.listener(move |v: &mut Models, _: &ClickEvent, cx| v.ask(ask.clone(), cx))
}

impl Models {
    fn new(cx: &mut Cx<Models>) -> Models {
        let to = cx.messenger();
        let ear = hub().listen(move |b| _ = to.send(Msg::Book(Box::new(b.clone()))));
        let book = hub().book();
        // (One may have been kept or removed since.)
        hub().look_for_keys();
        Models { book, _ear: ear, scroll: ScrollHandle::new(), no: None }
    }

    fn ask(&self, ask: Ask, cx: &Cx<Self>) {
        let to = cx.messenger();
        hub().ask(ask, move |a| _ = to.send(Msg::Did(a)));
    }

    /// A row of the table, its cells under their titles where there is room.
    fn row(wide: bool, first: Element, cells: [Element; 4], button: Option<Element>) -> Element {
        let mut row = div().w_full().min_h(px(m::CONTROL_HEIGHT)).flex().flex_row().items_center().gap(px(m::TIGHT)).child(div().flex_1().min_w_0().child(first));
        if !wide {
            return row.children(button).into_element();
        }
        for (i, c) in cells.into_iter().enumerate() {
            row = row.child(div().w(px(COLUMNS[i])).flex_shrink_0().child(c));
        }
        row.child(div().w(px(BUTTON)).flex_shrink_0().children(button)).into_element()
    }

    fn titles(wide: bool, first: &'static str, titles: [&'static str; 4]) -> Element {
        let cell = |t: &'static str| StringView::new(t).small(true).dim(true).beside(olo_kit::style::PLAIN_SIZE).into_element();
        Self::row(wide, StringView::new(first).bold(true).into_element(), titles.map(cell), None)
    }

    fn model(&self, model: &'static Model, wide: bool, cx: &mut Cx<Self>) -> Element {
        let files = &self.book.files;
        let s = &files.settings;
        let spoken = files.spoken();
        let there = model.cloud.is_some() || files.there.contains(&model.id);
        let fetch: Option<&Fetching> = self.book.now.fetches.iter().find(|f| f.model == model.id);
        let missing = model.cloud.as_ref().map(|c| c.provider).filter(|p| !self.book.ready(*p));
        let choose = move |_: &(), _: &mut WindowCx| {
            hub().set(|s| s.model = Some(model.id.clone()));
            // (It can't do anything yet without that.)
            if let Some(who) = missing {
                setup::open(who);
            }
        };
        let name = RadioButton::new(model.name.clone(), s.model.as_ref() == Some(&model.id)).id(format!("model-{}", model.id)).enabled(there).on_select(choose).into_element();
        let text = |t: String| StringView::new(t).into_element();
        let takes = files.speeds.get(&model.id).map(|s| say::length(s.takes(LONG)));
        // (The same in words, for a narrow window.)
        let facts = match (&model.cloud, &model.local) {
            (Some(c), _) => format!("{} for an hour  ·  sound goes to {}", say::dollars(model.cost(2 * 3_600_000, !s.names.is_empty())), c.place),
            (_, Some(l)) => {
                let size = format!("{}  ·  up to {} of memory", say::bytes(l.download.bytes), say::bytes(l.memory_mb * 1_000_000));
                takes.as_ref().map_or_else(|| size.clone(), |t| format!("90 min in {t}  ·  {size}"))
            }
            _ => String::new(),
        };
        let (cells, button) = match (&model.cloud, &model.local) {
            (Some(c), _) => ([dots(model, &spoken), text(say::dollars(model.cost(2 * 3_600_000, !s.names.is_empty()))), text(c.place.clone()), text(String::new())], {
                let (who, label) = (c.provider, if missing.is_some() { "Set Up…" } else { "Change…" });
                Some(Button::new(label).id(format!("set-up-{}", model.id)).agent_value(model.name.clone()).min_width(BUTTON).on_click(move |_: &ClickEvent, _| setup::open(who)).into_element())
            }),
            (_, Some(l)) => {
                let cells = [dots(model, &spoken), text(takes.unwrap_or_else(|| "–".into())), text(say::bytes(l.download.bytes)), text(format!("up to {}", say::bytes(l.memory_mb * 1_000_000)))];
                let id = model.id.clone();
                let b = match (fetch.is_some_and(|f| f.fault.is_none()), there) {
                    (true, _) => Button::new("Cancel").on_click(does(cx, Ask::CancelDownload(id))),
                    (_, true) => Button::new("Remove").on_click(does(cx, Ask::Remove(id))),
                    _ => Button::new("Download").on_click(does(cx, Ask::Download(id))),
                };
                (cells, Some(b.id(format!("get-{}", model.id)).agent_value(model.name.clone()).min_width(BUTTON).into_element()))
            }
            _ => ([(); 4].map(|()| text(String::new())), None),
        };
        // (In full once it is chosen. Before that, enough to know it.)
        let trains = model.cloud.as_ref().is_some_and(|c| c.provider.training() == Training::Unseen);
        let chosen = s.model.as_ref() == Some(&model.id);
        let about = format!("{}{}.", if trains && !chosen { "May train on your sound. " } else { "" }, model.about.trim_end_matches('.'));
        let about = StringView::new(about).small(true).dim(true).wrap(true);
        let mut all = div().w_full().flex().flex_col().child(Self::row(wide, name, cells, button));
        if !wide {
            let facts = StringView::new(facts).small(true).cut(true);
            let row = div().w_full().pl(px(m::MARK_SIZE + m::MARK_GAP)).flex().flex_row().items_center().gap(px(m::SPACING));
            all = all.child(row.child(div().flex_shrink_0().child(dots(model, &spoken))).child(div().flex_1().min_w_0().child(facts)));
        }
        all = all.child(div().w_full().pl(px(m::MARK_SIZE + m::MARK_GAP)).child(about));
        if trains && chosen {
            let said = "It trains on your sound unless you switch that off in your account there. Carbon can’t do that for you, and can’t see whether you did. Set Up says where the switch is.";
            all = all.child(div().w_full().pl(px(m::MARK_SIZE + m::MARK_GAP)).pt(px(m::TIGHT)).child(Banner::inline(Tone::Warning, "", said)));
        }
        if let Some(f) = fetch {
            let e = match &f.fault {
                Some(fault) => StringView::new(say::fault(fault)).small(true).wrap(true).into_element(),
                None if f.measuring => StringView::new("Measuring how fast it is on this computer…").small(true).into_element(),
                None => StatusBar::new(f.done as f32 / f.of.max(1) as f32).trailing(format!("{} of {}", say::bytes(f.done), say::bytes(f.of))).into_element(),
            };
            all = all.child(div().w_full().pt(px(m::TIGHT)).child(e));
        }
        all.into_element()
    }
}

impl View for Models {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Book(b) => self.book = *b,
            Msg::Did(Answer::No(n)) => self.no = Some(say::no(&n).into()),
            Msg::Did(_) => self.no = None,
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        if command == "close" {
            cx.close_window();
        }
        command == "close"
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let p = theme::palette();
        let wide = f32::from(cx.viewport_size().width) >= WIDE;
        let files = self.book.files.clone();
        let spoken = &files.settings.languages;
        let about = if spoken.is_empty() {
            format!("Until you choose, the dots under Quality are for {}. Point at them for the figures.", say::all_of(&files.spoken().iter().map(|l| say::language(l)).collect::<Vec<_>>()))
        } else {
            "The dots under Quality are for these languages. Point at them for the figures.".into()
        };
        let codes = languages();
        let mut named: Vec<(&str, &str)> = codes.iter().map(|c| (*c, say::language(c))).collect();
        named.sort_by_key(|l| l.1);
        let codes: Vec<String> = named.iter().map(|l| l.0.to_owned()).collect();
        let field = MenuField::many("languages", named.iter().map(|l| SharedString::from(l.1.to_owned())).collect(), codes.iter().map(|c| spoken.contains(c)).collect(), "Choose…")
            .label("In your meetings:")
            .said(say::all_of(&spoken.iter().map(|l| say::language(l)).collect::<Vec<_>>()))
            .on_chosen(move |on, _| {
                let chosen = codes.iter().zip(on).filter(|(_, on)| **on).map(|(c, _)| c.clone()).collect();
                hub().set(|s| s.languages = chosen);
            });
        let mut all = div().w_full().flex().flex_col().gap(px(m::STACK)).p(px(m::WINDOW_INSET)).child(heading("Languages")).child(field);
        all = all.child(StringView::new(about).small(true).dim(true).wrap(true));
        all = all.child(div().h(px(m::TIGHT))).child(Self::titles(wide, "In the cloud", ["Quality", "An hour costs", "Sound goes to", ""]));
        for model in catalogue().models.iter().filter(|m| m.cloud.is_some()) {
            all = all.child(self.model(model, wide, cx));
        }
        all = all.child(StringView::new(format!("Prices of {}, for both sides of a call. None trains on your sound unless it says so.", say::day(say::unix(&format!("{}T12:00:00Z", catalogue().prices_of))))).small(true).dim(true).wrap(true));
        all = all.child(div().h(px(m::TIGHT))).child(Self::titles(wide, "On this computer", ["Quality", "90 min takes", "Download", "Memory"]));
        for model in catalogue().models.iter().filter(|m| m.local.is_some()) {
            all = all.child(self.model(model, wide, cx));
        }
        all = all.child(StringView::new("These work without a network, on the processor. The sound stays here.").small(true).dim(true).wrap(true));
        if let Some(no) = &self.no {
            all = all.child(StringView::new(no.clone()).wrap(true));
        }
        let (spent, sent) = files.spent();
        let of = files.settings.limit.map_or(String::new(), |l| format!(", of a limit of {}", say::dollars(l)));
        let month = format!("{} for {} of sound{of}", say::dollars(spent), say::length(sent));
        let costs = Button::new("Costs…").id("costs").on_click(|_, _| crate::costs::open());
        let row = div().w_full().flex().flex_row().items_center().gap(px(m::SPACING)).child(div().flex_1().min_w_0().child(StringView::new(month).wrap(true))).child(costs);
        all = all.child(div().h(px(m::TIGHT))).child(heading("This Month")).child(row);
        div().size_full().bg(style::c(p.panel_background)).child(ScrollView::new(&self.scroll).border(false).background(p.panel_background).child(all)).into_element()
    }
}
