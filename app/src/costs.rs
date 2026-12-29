//! The window with what cloud models cost: a month, the months before it,
//! and what each meeting cost.

use std::{cell::RefCell, path::PathBuf};

use carbon_core::{
    costs::{self, Cost, Month},
    models::{catalogue, model},
};
use jiff::{Zoned, tz::TimeZone};
use olo_kit::{
    Child, ClickEvent, Cx, Element, FontWeight, InteractiveElement as _, IntoElement as _, MouseButton, MouseDownEvent, ParentElement as _, SharedString, Styled as _, View, WindowHandle, WindowOptions,
    canvas, clock, div,
    file_panel::{self, FilePanel, PanelResult},
    metrics as m,
    palette::{self, Hue},
    point, px, size,
    style::{self, decimal_mark},
    theme, tip,
    widgets::{Button, Column, ColumnListView, ListModel, MenuField, SCROLL_BAR, StatusBar, StringView, TextControl, TextField, TextFieldEvent, open_alert, sidebar, text_field},
};

use crate::{
    hub::{Book, Ear, hub},
    say,
    win::MIN,
    words::{count, fill, w},
};

/// The columns after the meeting: when, the model, the sound that was sent,
/// and the cost.
const COLUMNS: [f32; 4] = [116.0, 144.0, 84.0, 64.0];
/// Under this width the model and the sound are left out.
const WIDE: f32 = 560.0;
/// Under this height the bars are left out.
const HIGH: f32 = 420.0;
const BARS: f32 = 96.0;

pub enum Msg {
    Book(Box<Book>),
    Month((i16, i8)),
    Open(usize),
    Save(PathBuf),
    Saved(Result<(), String>),
}

struct Costs {
    book: Book,
    _ear: Ear,
    /// The month that is shown. None: all of them.
    on: Option<(i16, i8)>,
    list: ListModel,
    limit: Child<TextField>,
}

thread_local! {
    static KEPT: RefCell<Option<WindowHandle<Costs>>> = const { RefCell::new(None) };
}

pub fn open() {
    KEPT.with_borrow_mut(|kept| olo_kit::open_or_raise(kept, WindowOptions::new(w("Costs"), 640.0, 520.0).min_size(MIN.0, MIN.1).keep_size("costs").child(), Costs::new));
}

/// "December 2026".
fn said((year, month): (i16, i8)) -> String {
    clock::month_year(year.into(), month as u8, false)
}

fn model_name(id: &str) -> String {
    model(id).map_or_else(|| id.to_owned(), |m| m.name.clone())
}

impl Costs {
    fn new(cx: &mut Cx<Costs>) -> Costs {
        let to = cx.messenger();
        let ear = hub().listen(move |b| _ = to.send(Msg::Book(Box::new(b.clone()))));
        let book = hub().book();
        let limit = book.files.settings.limit.map(|l| format!("{l}").replace('.', &decimal_mark().to_string())).unwrap_or_default();
        let limit = text_field(cx, |f| f.name(w("Limit for a month in dollars")).hint(w("none")).max_len(8).with_text(limit));
        cx.subscribe(&limit, |v: &mut Costs, e: &TextFieldEvent, cx| {
            if let TextFieldEvent::Changed = e {
                let limit = v.limit.read(cx).text().trim().trim_start_matches('$').replace(',', ".").parse().ok().filter(|l: &f64| l.is_finite() && *l >= 0.0);
                hub().set(|s| s.limit = limit);
            }
        });
        Costs { book, _ear: ear, on: Some(costs::before(&Zoned::now(), 0)), list: ListModel::new(false), limit }
    }

    fn month(&self, on: (i16, i8)) -> Option<&Month> {
        self.book.files.months.iter().find(|m| (m.year, m.month) == on)
    }

    /// What the table shows.
    fn rows(&self) -> Vec<&Cost> {
        self.book.files.months.iter().filter(|m| self.on.is_none_or(|on| on == (m.year, m.month))).flat_map(|m| &m.costs).collect()
    }

    fn save(&self, cx: &mut Cx<Self>) {
        let name = self.on.map_or_else(|| format!("{}.csv", w("Carbon costs")), |(y, m)| format!("{} {y}-{m:02}.csv", w("Carbon costs")));
        let to = cx.messenger();
        let at = std::env::home_dir().unwrap_or_default();
        file_panel::show(w("Save as CSV"), FilePanel::save(at, name).types(&["csv"]), move |a| {
            if let PanelResult::Chosen(path) = a.result {
                let _ = to.send(Msg::Save(path));
            }
        });
    }

    /// The last twelve months. A press on one shows it.
    fn bars(&self, wide: f32, cx: &mut Cx<Self>) -> Element {
        let now = Zoned::now();
        let twelve: Vec<((i16, i8), f64)> = (0..12).rev().map(|n| costs::before(&now, n)).map(|on| (on, self.month(on).map_or(0.0, Month::dollars))).collect();
        let most = twelve.iter().map(|m| m.1).fold(0.0, f64::max).max(0.01);
        let each = (wide - 2.0 * m::WINDOW_INSET) / 12.0;
        let mut row = div().w_full().h(px(BARS)).flex_shrink_0().flex().flex_row();
        for (on, dollars) in twelve {
            let chosen = self.on == Some(on);
            let bar = canvas(move |g, b| {
                let p = theme::palette();
                let foot = b.bottom() - px(18.0);
                let quiet = style::secondary_text(&p);
                let ink = if chosen { style::c(p.panel_text) } else { quiet };
                let font = style::ui_font(if chosen { FontWeight::BOLD } else { FontWeight::NORMAL });
                style::label(g, b.center().x, b.bottom() - px(8.0), style::Align::Center, clock::month_name(on.1 as u8, true), style::SMALL_SIZE, font.clone(), ink);
                // (Room for the amount over the highest.)
                let tall = ((f32::from(foot - b.top()) - 16.0) * (dollars / most) as f32).max(if dollars > 0.0 { 2.0 } else { 0.0 });
                let thick = px((f32::from(b.size.width) * 0.6).min(28.0));
                let at = point(b.center().x - thick / 2.0, foot - px(tall));
                let fill = if chosen { p.hue(Hue::Blue) } else { palette::mix(p.hue(Hue::Blue), p.panel_background, 0.55) };
                style::fill_rect(g, olo_kit::Bounds::new(at, size(thick, px(tall))), style::c(fill));
                style::fill_rect(g, olo_kit::Bounds::new(point(b.left(), foot), size(b.size.width, px(1.0))), sidebar::edge(&p));
                if dollars > 0.0 {
                    style::label(g, b.center().x, at.y - px(8.0), style::Align::Center, say::money(dollars), style::SMALL_SIZE, font, ink);
                }
            })
            .paint_key(style::key((on.0, on.1, chosen, (dollars * 100.0) as i64, (most * 100.0) as i64)))
            .size_full();
            let cell = div().w(px(each)).h_full().agent("ListItem", said(on)).agent_value(say::dollars(dollars)).agent_selected(Some(chosen)).child(bar).on_mouse_down(MouseButton::Left, cx.listener(move |_: &mut Costs, _: &MouseDownEvent, cx| cx.send(Msg::Month(on))));
            row = row.child(tip::on(cell.into_element(), format!("month-{}-{}", on.0, on.1), format!("{}: {}", said(on), say::dollars(dollars))));
        }
        row.into_element()
    }

    fn table(&self, wide: f32, cx: &mut Cx<Self>) -> Element {
        let full = wide >= WIDE;
        let inner = wide - 2.0 * m::WINDOW_INSET - SCROLL_BAR - 4.0;
        // (As wide as their words at least, with the room that a cell keeps.)
        let room = |t: SharedString| say::wide(&t, style::PLAIN_SIZE) + 2.0 * m::SPACING;
        let mut columns = [("When", 0), ("Model", 1), ("Sound Sent", 2), ("Cost", 3)].map(|(t, i)| COLUMNS[i].max(room(w(t))));
        for c in self.rows() {
            columns[0] = columns[0].max(room(say::moment(c.at).into()));
            columns[2] = columns[2].max(room(say::length(c.ms).into()));
        }
        let used = if full { columns.iter().sum::<f32>() } else { columns[0] + columns[3] };
        let first = Column::new(w("Meeting"), (inner - used).max(80.0)).no_sort();
        let when = Column::new(w("When"), columns[0]).no_sort();
        let cost = Column::new(w("Cost"), columns[3]).right().no_sort();
        let columns = if full {
            vec![first, when, Column::new(w("Model"), columns[1]).no_sort(), Column::new(w("Sound Sent"), columns[2]).right().no_sort(), cost]
        } else {
            vec![first, when, cost]
        };
        let last = columns.len() - 1;
        let rows = self.rows().len();
        ColumnListView::new(cx, "costs", &self.list, columns, rows, move |v: &Self, cell, g| {
            let rows = v.rows();
            let Some(c) = rows.get(cell.row) else { return };
            let quiet = if cell.selected { cell.text_color } else { style::secondary_text(&theme::palette()) };
            let plain = style::ui_font(FontWeight::NORMAL);
            match cell.column {
                0 => match &c.title {
                    Some(t) => cell.text(g, say::title(t)),
                    None => cell.text_with(g, w("Deleted recording"), plain, quiet),
                },
                1 => cell.text(g, say::moment(c.at)),
                n if n == last => cell.text(g, say::dollars(c.dollars)),
                2 => cell.text(g, model_name(&c.model)),
                _ => cell.text(g, say::length(c.ms)),
            }
        })
        .row_key(|v: &Self, row| v.rows().get(row).map_or(0, |c| style::key((&c.id, &c.title, &c.model, c.at, c.ms))))
        .empty_text(w("Nothing was sent to a cloud. Models on this computer cost nothing."))
        .on_open(cx.msg_with(|row: &usize| Msg::Open(*row)))
        .into_element()
    }
}

impl View for Costs {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Book(b) => self.book = *b,
            Msg::Month(on) => self.on = Some(on),
            Msg::Open(row) => {
                if let Some(c) = self.rows().get(row).filter(|c| c.title.is_some()) {
                    crate::show(&c.id);
                }
            }
            Msg::Save(path) => {
                let costs: Vec<Cost> = self.rows().into_iter().cloned().collect();
                let write = move || carbon_core::store::replace(&path, costs::csv(&costs, model_name, &TimeZone::system()).as_bytes()).map_err(|e| e.to_string());
                cx.work(write, Msg::Saved);
            }
            Msg::Saved(Ok(())) => {}
            Msg::Saved(Err(e)) => _ = open_alert(cx, &w("The file wasn’t saved"), crate::APP_ID, &e, &["OK"], |_, _| {}),
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command {
            "close" => cx.close_window(),
            "save" => self.save(cx),
            _ => return false,
        }
        true
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let p = theme::palette();
        let view = cx.viewport_size();
        let (wide, high) = (f32::from(view.width), f32::from(view.height));
        let files = self.book.files.clone();
        let rows = self.rows();
        let (dollars, ms) = (rows.iter().map(|c| c.dollars).sum::<f64>(), rows.iter().map(|c| c.ms).sum::<i64>());
        let mut ids: Vec<&str> = rows.iter().map(|c| c.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        let meetings = ids.len();

        let known: Vec<(i16, i8)> = files.months.iter().map(|m| (m.year, m.month)).collect();
        // (A month with nothing in it can be chosen from the bars.)
        let mut listed = known;
        if let Some(on) = self.on.filter(|on| !listed.contains(on)) {
            listed.push(on);
            listed.sort_by_key(|m| std::cmp::Reverse(*m));
        }
        let at = self.on.and_then(|on| listed.iter().position(|m| *m == on)).unwrap_or(listed.len());
        let names: Vec<SharedString> = listed.iter().map(|m| said(*m).into()).chain([w("All months")]).collect();
        let period = MenuField::new("period", names, at).name(w("Period")).on_change(cx.listener(move |v: &mut Costs, i: &usize, cx| {
            v.on = listed.get(*i).copied();
            cx.invalidate();
        }));
        let save = Button::new(w("Save as CSV…")).id("save").enabled(!rows.is_empty()).on_click(cx.listener(|v: &mut Costs, _: &ClickEvent, cx| v.save(cx)));
        let top = div().w_full().flex().flex_row().items_center().flex_shrink_0().child(period).child(div().flex_1()).child(save);

        // (The limit is for a month.)
        let limit = files.settings.limit.filter(|l| *l > 0.0 && self.on.is_some());
        let sent = match meetings {
            0 => w("nothing sent").to_string(),
            n => fill(count(n as u64, "{} of sound from 1 meeting", "{} of sound from {n} meetings").into(), &[&say::length(ms)]),
        };
        let total = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(m::SPACING))
            .flex_shrink_0()
            .child(StringView::new(say::dollars(dollars)).bold(true).size(20.0))
            .child(StringView::new(limit.map_or_else(|| sent.clone(), |l| format!("{}  ·  {sent}", say!("of your limit of {}", say::dollars(l))))).dim(true).cut(true).beside(20.0));
        let mut all = div().size_full().flex().flex_col().gap(px(m::STACK)).p(px(m::WINDOW_INSET)).child(top).child(total);
        if let Some(limit) = limit {
            all = all.child(div().w_full().flex_shrink_0().child(StatusBar::new((dollars / limit).min(1.0) as f32)));
        }
        if high >= HIGH && files.months.iter().any(|m| !m.costs.is_empty()) {
            all = all.child(self.bars(wide, cx));
        }
        let limit = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(m::SPACING))
            .flex_shrink_0()
            .child(StringView::new(w("Ask before a month costs more than $")))
            .child(div().w(px(72.0)).flex_shrink_0().child(TextControl::new(cx, &self.limit)));
        let prices = say::day(say::unix(&format!("{}T12:00:00Z", catalogue().prices_of)));
        let note = say!("Worked out from the price lists of {}, without tax. The provider’s bill is what counts.", prices);
        all = all.child(div().w_full().flex_1().min_h(px(60.0)).child(self.table(wide, cx))).child(limit);
        all = all.child(div().w_full().flex_shrink_0().child(StringView::new(note).small(true).dim(true).wrap(true)));
        div().size_full().bg(style::c(p.panel_background)).child(all).into_element()
    }
}
