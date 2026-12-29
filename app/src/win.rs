//! The window: the recordings at the left, one of them at the right, and
//! over both what is being recorded.

use std::{sync::Arc, time::Duration};

use carbon_core::{
    calendar::Planned,
    cloud::Provider,
    mic::Mic,
    player::Player,
    service::{Answer, Ask, Lesson, No},
    store::{Recording, State, When},
    transcript::clock,
};
use olo_kit::{
    ClickEvent, Cx, Element, FocusHandle, FontWeight, InteractiveElement as _, IntoElement as _, KeyDownEvent, Menu, MenuBar, ParentElement as _, Pixels, Point, ScrollHandle, SharedString, Styled as _, View, WindowHandle,
    WindowOptions, app_menu, canvas, div, metrics as m, palette::Hue, point, px, style, theme,
    widgets::{
        Button, Column, ColumnListView, LinkButton, ListModel, Sidebar, StringView, open_alert, side_divider_within,
        side_pane::{Front, Panes, SidePane},
        sidebar::{self, Row},
    },
};
use serde::{Deserialize, Serialize};

use crate::{
    forms,
    hub::{Book, Ear, hub},
    page::{self, Page, Playing, Read},
    say,
    update::{self, Update},
    words::w,
};

/// The smallest a window gets: with its frame, a third of a screen of 1280
/// by 800 points, upright or lying.
pub const MIN: (f32, f32) = (411.0, 230.0);
/// What the page needs at least, beside the list.
const LEAST_PAGE: f32 = 300.0;
/// So many meetings stand over the recordings, when there is room.
const MEETINGS: usize = 5;
const TODAY: &str = "today";

pub enum Msg {
    Book(Box<Book>),
    Read(Box<Read>),
    Chosen,
    Opened,
    /// A recording in the list was right-clicked: its row, and where.
    Menu(usize, Point<Pixels>),
    /// What was chosen there, for the recording with this ID.
    On(String, String),
    /// A line of the transcript was right-clicked: which one, and where.
    Line(usize, Point<Pixels>),
    /// A meeting of today, by its key.
    Meeting(String),
    /// One was pressed: with the pointer, not reached with a key.
    Pressed,
    /// The arrow keys went past the last meeting, or before the first
    /// recording.
    PastMeetings,
    PastRecordings,
    Command(String),
    /// A line of the transcript was pressed, and pressed twice.
    Pick(usize),
    PlayFrom(i64),
    /// A speaker's name was pressed.
    Who(String),
    /// This speaker in this recording is the person themselves.
    Mine(String, String),
    Plays(u64, Result<Player, String>),
    Tick(u64),
    /// What came of something that was asked.
    Did(Box<Ask>, Box<Answer>),
    /// About a new version of Carbon.
    Update(update::Heard),
    Moved,
}

/// The window as it was, for after an update.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub on: Option<String>,
    pub width: Option<f32>,
    pub away: bool,
}

impl Saved {
    /// From what every window kept.
    pub fn of(state: &str) -> Option<Saved> {
        let windows: Vec<String> = serde_json::from_str(state).ok()?;
        windows.iter().find_map(|w| serde_json::from_str(w).ok())
    }
}

pub struct Main {
    pub book: Book,
    _ear: Ear,
    list: ListModel,
    pane: SidePane,
    /// The recording that is shown.
    on: Option<String>,
    /// It was in the list. (One that just began comes a moment later.)
    met: bool,
    /// The meeting that is shown instead, by its key.
    plan: Option<String>,
    pub plan_scroll: ScrollHandle,
    pub page: Page,
    /// Another one for each time playing begins.
    turn: u64,
    focus: FocusHandle,
    /// The files that the page was read from.
    seen: Option<(String, u64)>,
    pub update: Update,
}

pub fn open(saved: Saved) -> WindowHandle<Main> {
    olo_kit::open_window(WindowOptions::new("Carbon", 900.0, 560.0).min_size(MIN.0, MIN.1).keep_size("main"), move |cx| Main::new(saved, cx))
}

/// What every window's first menu begins with. (`Menu::app_items` names an
/// app that isn't one of Olo's by its ID.)
fn first_items(menu: Menu) -> Menu {
    menu.item("About Carbon", app_menu::ABOUT).separator().item("Keyboard Shortcuts…", app_menu::SHORTCUTS)
}

fn about(cx: &mut olo_kit::WindowCx) {
    let said = format!("Carbon {}\n\n{}", crate::version(), w("Records meetings, and writes down who said what."));
    open_alert(cx, "About Carbon", crate::APP_ID, &said, &["OK"], |_, _| {});
}

impl Main {
    fn new(saved: Saved, cx: &mut Cx<Main>) -> Main {
        app_menu::on_about(cx, about);
        let to = cx.messenger();
        let ear = hub().listen(move |b| _ = to.send(Msg::Book(Box::new(b.clone()))));
        let focus = FocusHandle::new();
        let mut v = Main {
            book: hub().book(),
            _ear: ear,
            list: ListModel::new(false),
            pane: SidePane::new(232.0, 180.0).first(Front::Pane).restored(saved.width, saved.away),
            on: saved.on,
            met: true,
            plan: None,
            plan_scroll: ScrollHandle::default(),
            page: Page::default(),
            turn: 0,
            focus,
            seen: None,
            update: Update::default(),
        };
        v.list.focus(cx);
        v.fits(cx);
        update::consider(&mut v, cx);
        v
    }

    /// The meeting that is shown.
    pub fn meeting(&self) -> Option<&Planned> {
        let key = self.plan.as_ref()?;
        self.book.meetings().find(|p| p.meeting.key == *key)
    }

    /// The recording that is shown.
    pub fn chosen(&self) -> Option<&Recording> {
        let on = self.on.as_ref().filter(|_| self.plan.is_none())?;
        self.book.files.recordings.iter().find(|r| r.id == *on)
    }

    /// Shows another recording, or this one as it is now.
    fn show(&mut self, id: Option<String>, cx: &mut Cx<Self>) {
        self.plan = None;
        if self.on != id {
            self.on = id;
            self.met = false;
            self.page = self.page.next();
        }
        self.fits(cx);
    }

    fn show_meeting(&mut self, key: String, cx: &mut Cx<Self>) {
        self.plan = Some(key);
        self.plan_scroll = ScrollHandle::default();
        self.page.playing = None;
        self.fits(cx);
    }

    /// After the book or the choice changed: the row, and the page's text.
    fn fits(&mut self, cx: &mut Cx<Self>) {
        if self.meeting().is_none()
            && let Some(key) = self.plan.take()
        {
            // (It is over, or it went from the calendar, or it is recorded.)
            if let Some(r) = self.book.files.recordings.iter().find(|r| r.meeting == key) {
                self.on = Some(r.id.clone());
                self.page = self.page.next();
            }
            self.list.focus(cx);
        }
        let rs = &self.book.files.recordings;
        let there = self.on.as_ref().is_some_and(|on| rs.iter().any(|r| r.id == *on));
        if there {
            self.met = true;
        } else if self.book.loaded && self.on.is_some() && self.met {
            // (It was deleted: the one that took its place.)
            let at = self.list.selected_row().unwrap_or(0).min(rs.len().saturating_sub(1));
            self.on = rs.get(at).map(|r| r.id.clone());
            self.page = self.page.next();
        } else if self.on.is_none() {
            self.on = rs.first().map(|r| r.id.clone());
        }
        if self.plan.is_some() {
            self.list.state_mut().selected.clear();
        } else if let Some(at) = self.on.as_ref().and_then(|on| self.book.files.recordings.iter().position(|r| r.id == *on))
            && self.list.selected_row() != Some(at)
        {
            self.list.select_row(at);
        }
        let Some(on) = self.on.clone() else { return cx.invalidate() };
        let want = Some((on.clone(), Arc::as_ptr(&self.book.files) as u64));
        if self.seen != want {
            self.seen = want;
            let read = move || {
                let store = carbon_core::store::Store::open().ok();
                let text = store.as_ref().and_then(|s| s.transcript(&on)).map(Arc::new);
                let second = store.as_ref().and_then(|s| s.second(&on)).map(Arc::new);
                Read { id: on, text, second }
            };
            cx.work(read, |r| Msg::Read(Box::new(r)));
        }
        cx.invalidate();
    }

    fn ask(&self, ask: Ask, cx: &Cx<Self>) {
        let (to, asked) = (cx.messenger(), Box::new(ask.clone()));
        hub().ask(ask, move |a| _ = to.send(Msg::Did(asked, Box::new(a))));
    }

    fn did(&mut self, asked: Ask, answer: Answer, cx: &mut Cx<Self>) {
        let no = match answer {
            Answer::Done(id) => {
                if let (Ask::Start { .. }, Some(_)) = (&asked, &id) {
                    self.show(id, cx);
                }
                return;
            }
            Answer::No(n) => n,
            Answer::Now(_) => return,
        };
        let (view, said) = (cx.view_ref(), say::no(&no));
        match (no, asked) {
            (No::Limit { .. }, Ask::Transcribe { id, model, .. }) => {
                let over = Ask::Transcribe { id, model, over: true };
                open_alert(cx, &w("This would pass your limit"), crate::APP_ID, &said, &["Cancel", &w("Transcribe Anyway")], move |b, cx| {
                    if *b == Some(1) {
                        let over = over.clone();
                        view.update(cx, move |v: &mut Main, cx| v.ask(over, cx));
                    }
                });
            }
            (No::NoModel | No::NoProject(_), _) => {
                open_alert(cx, &w("Choose a model first"), crate::APP_ID, &said, &["Cancel", &w("Models…")], |b, _| {
                    if *b == Some(1) {
                        crate::models::open();
                    }
                });
            }
            _ => _ = open_alert(cx, &w("That didn’t work"), crate::APP_ID, &said, &["OK"], |_, _| {}),
        }
    }

    pub fn choose_model(&mut self, e: &ClickEvent, cx: &mut Cx<Self>) {
        let Some(r) = self.chosen() else { return };
        let (menu, to) = (page::models_menu(self, r, "Transcribe Again With"), cx.messenger());
        olo_kit::menu::context_menu(cx, menu, e.position(), move |c, _| _ = to.send(Msg::Command(c.to_owned())));
    }

    fn rename_speaker(&self, who: &str, cx: &mut Cx<Self>) {
        let (Some(r), Some(t)) = (self.chosen(), self.page.text()) else { return };
        let (id, speaker) = (r.id.clone(), who.to_owned());
        let named = |g: &String| t.speakers.iter().any(|s| s.name == *g);
        // (In a room nobody is "Me" by themselves.)
        let me = Some("Me".to_owned()).filter(|m| r.room && !named(m));
        let offers = me.into_iter().chain(r.guests.iter().filter(|g| !named(g)).cloned()).map(|n| say::person(&n).to_string()).collect();
        let learns = r.room && !r.silent && self.book.files.voice.is_none();
        let to = cx.messenger();
        forms::speaker(t.name(who).to_owned(), offers, move |name| {
            let name = say::kept_person(name);
            if learns && name == "Me" {
                let _ = to.send(Msg::Mine(id.clone(), speaker.clone()));
            }
            let ask = Ask::Name { id: id.clone(), speaker: speaker.clone(), name };
            hub().ask(ask, |a| {
                if let Answer::No(n) = a {
                    tracing::warn!("the name wasn't kept: {n:?}");
                }
            });
        });
    }

    /// Whether the recording that is shown can be heard now. Not while
    /// something is recorded: it would be in that recording as well.
    pub fn plays(&self) -> bool {
        self.book.now.live.is_none() && self.chosen().is_some_and(|r| !r.silent && r.state != State::Recording)
    }

    fn play(&mut self, from: i64, cx: &mut Cx<Self>) {
        if !self.plays() {
            return;
        }
        let Some(r) = self.chosen() else { return };
        let folder = carbon_core::store::Store::open().ok().map(|s| s.folder(&r.id));
        let Some(folder) = folder else { return };
        self.page.playing = None;
        self.turn += 1;
        let n = self.turn;
        cx.work(move || Player::start(&folder, from).map_err(|f| say::fault(&f)), move |p| Msg::Plays(n, p));
    }

    /// The menu of a recording in the list. Its commands are those of the
    /// menu bar, and it shows their keys: a right click chooses the row, so
    /// they are for the same recording.
    fn menu(&mut self, id: String, at: Point<Pixels>, cx: &mut Cx<Self>) {
        let Some(r) = self.book.files.recordings.iter().find(|r| r.id == id) else { return };
        let mut menu = Menu::new(w("Recording")).item(w("Rename…"), "rename");
        if r.state == State::Recording {
            menu = menu.separator().item(w("Don’t Keep This One…"), "discard");
        } else {
            menu = menu.submenu(page::models_menu(self, r, "Transcribe With")).enabled(!r.silent);
            let (text, file) = (r.model.is_some(), r.file.is_some());
            if text || file {
                menu = menu.separator();
            }
            if text {
                menu = menu.item(w("Copy Transcript"), "copy");
            }
            if file {
                menu = menu.item(w("Open File"), "open-file").item(w("Show File in Tracker"), "show-file");
            }
            menu = menu.separator().item(w("Delete…"), "delete");
        }
        let mut bar = self.menus();
        olo_kit::menu::resolve(&mut bar, false);
        menu.keys_from(&bar);
        let to = cx.messenger();
        olo_kit::menu::context_menu(cx, menu, at, move |c, _| _ = to.send(Msg::On(id.clone(), c.to_owned())));
    }

    /// Chooses a line of the transcript: what plays begins there.
    fn pick(&mut self, i: usize, cx: &mut Cx<Self>) {
        self.page.pick = Some(i);
        cx.invalidate();
    }

    /// The menu of a line of the transcript.
    fn line_menu(&mut self, i: usize, at: Point<Pixels>, cx: &mut Cx<Self>) {
        let Some(l) = self.page.text().and_then(|t| t.lines.get(i)) else { return };
        let (from, who, said) = (l.from, l.who.clone(), l.text());
        let mut menu = Menu::new(w("Line")).item(w("Play from Here"), "from-here").enabled(self.plays()).item(w("Copy Line"), "copy-line").enabled(!l.lost).separator().item(w("Change Name…"), "who");
        let mut bar = self.menus();
        olo_kit::menu::resolve(&mut bar, false);
        menu.keys_from(&bar);
        let (view, shown) = (cx.view_ref(), self.page.shown());
        olo_kit::menu::context_menu(cx, menu, at, move |c, cx| {
            if c == "copy-line" {
                return olo_kit::clipboard::write(olo_kit::ClipboardItem::new_string(said.clone()));
            }
            let (plays, who) = (c == "from-here", who.clone());
            view.update(cx, move |v: &mut Main, cx| {
                // (In another transcript this speaker can be someone else.)
                match v.page.shown() == shown {
                    true if plays => v.play(from, cx),
                    true => v.rename_speaker(&who, cx),
                    false => {}
                }
            });
        });
    }

    fn delete(&mut self, id: Option<String>, cx: &mut Cx<Self>) {
        let Some(r) = self.book.files.recordings.iter().find(|r| Some(&r.id) == id.as_ref()) else { return };
        let (live, id) = (r.state == State::Recording, r.id.clone());
        let (title, said, verb) = if live {
            (w("Stop, and keep nothing?"), say!("Everything recorded of “{}” is deleted.", say::title(&r.title)), w("Don’t Keep It"))
        } else {
            let title = say::title(&r.title);
            let said = if r.file.is_some() {
                say!("“{}” is deleted, with its sound and its transcript. The file in your folder stays.", title)
            } else {
                say!("“{}” is deleted, with its sound and its transcript.", title)
            };
            (w("Delete this recording?"), said, w("Delete"))
        };
        let view = cx.view_ref();
        open_alert(cx, &title, "warning", &said, &["Cancel", &verb], move |b, cx| {
            if *b == Some(1) {
                let ask = if live { Ask::Discard } else { Ask::Delete(id.clone()) };
                view.update(cx, move |v: &mut Main, cx| v.ask(ask, cx));
            }
        });
    }

    fn choose_folder(&self) {
        let now = self.folder();
        let panel = olo_kit::file_panel::FilePanel::folder(now);
        olo_kit::file_panel::show(w("Folder for Transcripts"), panel, |a| {
            if let olo_kit::file_panel::PanelResult::Chosen(dir) = a.result {
                hub().set(move |s| s.folder = Some(dir));
            }
        });
    }

    /// Records another microphone from now on. Without a name, the one that
    /// Olo uses.
    fn choose_mic(&self, name: &str, cx: &mut Cx<Self>) {
        let there = self.book.mics.iter().find(|m| m.name == name);
        let chosen = there.map(|m| Mic { name: m.name.clone(), label: m.description.clone() });
        if chosen.is_none() && !name.is_empty() {
            // (The one that isn't connected: it is chosen already.)
            return;
        }
        hub().set(|s| s.mic = chosen);
        // (Nobody hears a headset but the person at it.)
        if let Some(m) = there.filter(|m| !m.is_default && !m.private) {
            let said = say!("Olo takes the sound of your speakers out of the microphone it uses, and not out of “{}”. In a call without headphones, what the others say could be written down as yours.", m.description);
            open_alert(cx, &w("Wear headphones"), crate::APP_ID, &said, &["OK"], |_, _| {});
        }
    }

    fn folder(&self) -> std::path::PathBuf {
        carbon_core::store::Store::open().map(|s| s.out()).unwrap_or_default()
    }

    /// Does what a button or a menu says. False for what it doesn't know.
    pub fn does(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        if update::act(self, command, cx) {
            return true;
        }
        let live = self.book.now.live.clone();
        match command {
            "record" | "room" => {
                // (Without one that is shown, the calendar says which it is.)
                let meeting = self.meeting().map(|p| p.meeting.clone()).unwrap_or_default();
                self.ask(Ask::Start { room: command == "room", meeting }, cx);
            }
            "pause" => self.ask(Ask::Pause(!live.is_some_and(|l| l.paused)), cx),
            "stop" => self.ask(Ask::Stop, cx),
            "discard" => {
                if let Some(l) = live {
                    self.show(Some(l.id.clone()), cx);
                    self.delete(Some(l.id), cx);
                }
            }
            "models" => crate::models::open(),
            "costs" => crate::costs::open(),
            "names" => forms::names(),
            "voice" => crate::voice::open(),
            "folder" => self.choose_folder(),
            "open-folder" => {
                let at = self.folder();
                std::thread::spawn(move || {
                    let _ = std::fs::create_dir_all(&at);
                    if let Err(e) = olo_kit::tracker::open(&at) {
                        tracing::warn!("Tracker: {e}");
                    }
                });
            }
            "close" => cx.close_window(),
            "sidebar" => {
                self.pane.toggle();
                cx.invalidate();
            }
            "delete" => self.delete(self.chosen().map(|r| r.id.clone()), cx),
            "play" => {
                if self.page.playing.take().is_none() {
                    let from = self.page.picked().map_or(0, |l| l.from);
                    self.play(from, cx);
                }
                cx.invalidate();
            }
            "other" => {
                self.page.new = !self.page.new;
                (self.page.playing, self.page.pick) = (None, None);
                cx.invalidate();
            }
            "copy" => {
                let Some(id) = self.chosen().map(|r| r.id.clone()) else { return true };
                // (The page of one that was chosen just now may not be read yet.)
                let read = || carbon_core::store::Store::open().ok().and_then(|s| s.second(&id).or_else(|| s.transcript(&id))).map(Arc::new);
                if let Some(t) = self.page.text().cloned().or_else(read) {
                    olo_kit::clipboard::write(olo_kit::ClipboardItem::new_string(t.markdown()));
                }
            }
            "copy-line" => {
                if let Some(l) = self.page.picked().filter(|l| !l.lost) {
                    olo_kit::clipboard::write(olo_kit::ClipboardItem::new_string(l.text()));
                }
            }
            "ask" => hub().set(|s| s.ask = !s.ask),
            "rename" => {
                let Some(r) = self.chosen() else { return true };
                let id = r.id.clone();
                let began = say::unix(&r.started);
                let ended = if r.state == State::Recording { olo_kit::when::now() } else { began + r.ms / 1000 };
                forms::title(say::title(&r.title).to_string(), (began, ended), move |title, meeting| hub().ask(Ask::Title { id: id.clone(), title: say::kept_title(title), meeting }, |_| ()));
            }
            "open-file" | "show-file" => {
                let Some(file) = self.chosen().and_then(|r| r.file.clone()) else { return true };
                let (at, show) = (self.folder().join(format!("{file}.md")), command == "show-file");
                std::thread::spawn(move || {
                    let did = if show { olo_kit::tracker::open(&at) } else { olo_xdg::open::open(&olo_xdg::open::Target::Path(at)) };
                    if let Err(e) = did {
                        tracing::warn!("the transcript's file: {e}");
                    }
                });
            }
            _ => {
                if let Some(id) = command.strip_prefix("show:") {
                    self.pane.show_rest();
                    self.show(Some(id.to_owned()), cx);
                } else if let Some(n) = command.strip_prefix("meeting:").and_then(|n| n.parse().ok()) {
                    let Some(key) = self.book.meetings().nth(n).map(|p| p.meeting.key.clone()) else { return false };
                    self.pane.show_rest();
                    self.show_meeting(key, cx);
                } else if let Some(p) = command.strip_prefix("set-up:").and_then(|id| Provider::ALL.into_iter().find(|p| p.id() == id)) {
                    crate::setup::open(p);
                } else if let Some(who) = command.strip_prefix("who:") {
                    self.rename_speaker(who, cx);
                } else if let Some(name) = command.strip_prefix("mic:") {
                    self.choose_mic(name, cx);
                } else if let Some(days) = command.strip_prefix("keep:") {
                    let days = days.parse().ok();
                    hub().set(|s| s.keep_days = days);
                } else if let Some(when) = command.strip_prefix("when:") {
                    let when = if when == "approved" { When::Approved } else { When::Transcribed };
                    hub().set(|s| s.when = when);
                } else if let Some(ask) = self.chosen().and_then(|r| page::ask(command, r)) {
                    self.ask(ask, cx);
                } else {
                    return false;
                }
            }
        }
        true
    }

    fn menus(&self) -> Vec<Menu> {
        let (s, live) = (&self.book.files.settings, self.book.now.live.as_ref());
        let mut keep = Menu::new(w("Keep Sound"));
        for (days, said) in [(Some(0), "Until It Is Transcribed"), (Some(1), "For 1 Day"), (Some(2), "For 2 Days"), (Some(7), "For a Week"), (Some(30), "For 30 Days"), (None, "Always")] {
            keep = keep.item(w(said), format!("keep:{}", days.map_or("always".into(), |d: u32| d.to_string()))).checked(s.keep_days == days);
        }
        let write = Menu::new(w("Put Transcripts in the Folder"))
            .item(w("When They Are Ready"), "when:transcribed")
            .checked(s.when == When::Transcribed)
            .item(w("After I Say They Are Done"), "when:approved")
            .checked(s.when == When::Approved)
            .separator()
            .item(w("Choose Folder…"), "folder");
        let mut carbon = first_items(Menu::new("Carbon"));
        if update::updates().is_some() {
            carbon = carbon.item(w("Check for Updates…"), "check-updates").item(w("Check for Updates Automatically"), "updates").checked(s.updates);
        }
        let carbon = carbon
            .separator()
            .item(w("Models…"), "models")
            .item(w("Costs…"), "costs")
            .item(w("Names and Terms…"), "names")
            .item(w("Your Voice…"), "voice")
            .item(w("Ask to Record Calls"), "ask")
            .checked(s.ask)
            .submenu(keep)
            .submenu(write)
            .item(w("Open Folder"), "open-folder")
            .separator()
            .item(w("Close"), "close")
            .english("Close")
            .key("w");
        let mut mics = Menu::new(w("Microphone")).item(w("The One Olo Uses"), "mic:").checked(s.mic.is_none());
        if let Some(m) = self.book.mics.iter().find(|m| m.is_default) {
            mics = mics.detail(m.description.clone());
        }
        mics = mics.separator();
        for m in &*self.book.mics {
            mics = mics.item(m.description.clone(), format!("mic:{}", m.name)).checked(s.mic.as_ref().is_some_and(|c| c.name == m.name));
        }
        if let Some(gone) = s.mic.as_ref().filter(|c| !self.book.mics.iter().any(|m| m.name == c.name)) {
            mics = mics.item(gone.label.clone(), format!("mic:{}", gone.name)).checked(true).detail(w("not connected"));
        }
        let record = Menu::new(w("Record"))
            .item(w("Record a Call"), "record")
            .key("r")
            .enabled(live.is_none())
            .item(w("Record in a Room"), "room")
            .shift_key("r")
            .enabled(live.is_none())
            .separator()
            .item(w(if live.is_some_and(|l| l.paused) { "Go On" } else { "Pause" }), "pause")
            .enabled(live.is_some())
            .item(w("Stop"), "stop")
            .key(".")
            .enabled(live.is_some())
            .separator()
            .item(w("Don’t Keep This One…"), "discard")
            .enabled(live.is_some())
            .separator()
            .submenu(mics);
        let r = self.chosen();
        let (text, still) = (r.is_some() && self.page.text().is_some(), r.is_some_and(|r| r.state != State::Recording));
        let mut t = Menu::new(w("Transcript")).item(w(if self.page.playing.is_some() { "Stop Playing" } else { "Play" }), "play").key("p").enabled(self.plays());
        t = match r {
            Some(r) if still => t.submenu(page::models_menu(self, r, "Transcribe With")),
            _ => t,
        };
        let filed = r.is_some_and(|r| r.file.is_some());
        t = t
            .separator()
            .item(w("Rename…"), "rename")
            .enabled(r.is_some())
            .item(w("Open File"), "open-file")
            .key("o")
            .enabled(filed)
            .item(w("Show File in Tracker"), "show-file")
            .enabled(filed)
            .separator()
            .item(w("Delete…"), "delete")
            .enabled(still);
        let line = still && self.page.picked().is_some_and(|l| !l.lost);
        let edit = Menu::new(w("Edit")).item(w("Copy Line"), "copy-line").key("c").enabled(line).item(w("Copy Transcript"), "copy").english("Copy Transcript").shift_key("c").enabled(text);
        vec![carbon, edit, record, t, Menu::new(w("View")).item(w("Recordings"), "sidebar").shift_key("l").checked(!self.pane.collapsed())]
    }

    /// Over the whole width: what to record, or what is being recorded.
    fn strip(&self, wide: f32, cx: &mut Cx<Self>) -> Element {
        let p = theme::palette();
        let does = |command: &'static str| cx.listener(move |v: &mut Main, _: &ClickEvent, cx| _ = v.does(command, cx));
        let mut row = div().w_full().h(px(m::TOOLBAR_HEIGHT)).px(px(m::SPACING)).flex().flex_row().items_center().gap(px(m::SPACING)).flex_shrink_0();
        if self.pane.alone() && !self.pane.showing() {
            row = row.child(Button::new(w("Recordings")).id("back").on_click(does("sidebar")));
        }
        let space = || div().flex_1().min_w_0();
        if let Some(l) = &self.book.now.live {
            row = row.child(page::light(l.ms, l.paused));
            let title = StringView::new(say::title(&l.title)).cut(true);
            row = row.child(space().child(title));
            if wide >= 520.0 {
                row = row.child(page::levels(l.levels, l.room, wide >= 640.0));
            }
            // (Return presses neither: a stray one would end the recording.)
            row = row.child(Button::new(w(if l.paused { "Go On" } else { "Pause" })).id("pause").on_click(does("pause"))).child(Button::new(w("Stop")).id("stop").on_click(does("stop")));
        } else {
            row = row.child(Button::new(w("Record a Call")).id("record").on_click(does("record"))).child(Button::new(w("Record in a Room")).id("room").on_click(does("room"))).child(space());
            let f = &self.book.files;
            let spent = f.spent().0;
            if (spent > 0.0 || f.settings.limit.is_some()) && wide >= 640.0 {
                let month = match f.settings.limit {
                    Some(l) => say!("{} of {} this month", say::dollars(spent), say::dollars(l)),
                    None => say!("{} this month", say::dollars(spent)),
                };
                // (The point: at 1.25 times it is rounded out of its inset.)
                row = row.child(div().pr(px(1.0)).child(LinkButton::new(month).id("costs").on_click(does("costs"))));
            }
        }
        let line = canvas(move |g, b| style::fill_rect(g, b, sidebar::edge(&p))).paint_key(0).w_full().h(px(1.0)).flex_shrink_0();
        div().w_full().flex().flex_col().flex_shrink_0().child(row).child(line).into_element()
    }

    /// Under a recording's title: when, how long, and what is going on.
    fn state(&self, r: &Recording) -> (SharedString, bool) {
        if let Some(l) = self.book.now.live.as_ref().filter(|l| l.id == r.id) {
            return (format!("{}  {}", w(if l.paused { "Paused" } else { "Recording [now]" }), clock(l.ms)).into(), true);
        }
        let task = self.book.now.tasks.iter().find(|t| t.id == r.id);
        let last = match task {
            Some(t) => say::step(t.step).1.map_or_else(|| w("transcribing").to_string(), |f| say!("transcribing {}%", (f * 100.0).round() as u32)),
            None if r.trouble.is_some() => w("needs attention").into(),
            None if r.second.is_some() => w("two transcripts").into(),
            None if r.state == State::Recorded => w("no transcript").into(),
            None => String::new(),
        };
        // (Its length is on its page. A row has room for one of the two.)
        let last = if last.is_empty() { say::length(r.ms) } else { last };
        (format!("{}  ·  {last}", say::moment(say::unix(&r.started))).into(), false)
    }

    /// Today's meetings, over the recordings: as many as fit in half of the
    /// list, and at least one. None when there are none.
    fn meetings(&self, high: f32, cx: &mut Cx<Self>) -> Option<(f32, Element)> {
        let some = !self.book.files.recordings.is_empty();
        let mut rows = vec![Row::heading(w("Today"))];
        if some {
            rows.push(Row::heading(w("Recordings")));
        }
        let room = if some { high / 2.0 } else { high };
        let fit = ((room - sidebar::height(&rows)) / sidebar::ROW).clamp(1.0, MEETINGS as f32) as usize;
        let shown: Vec<&Planned> = self.book.meetings().take(fit).collect();
        if shown.is_empty() {
            return None;
        }
        let at = self.book.today.at;
        let when = |p: &Planned| if p.on(at) { w("now").to_string() } else { say::time(p.from) };
        rows.splice(1..1, shown.iter().map(|p| Row::new("", p.meeting.title.clone()).value(when(p))));
        let keys: Vec<String> = shown.iter().map(|p| p.meeting.key.clone()).collect();
        let chosen = self.plan.as_ref().and_then(|k| keys.iter().position(|key| key == k)).map(|i| i + 1);
        let tall = sidebar::height(&rows);
        let list = Sidebar::new(TODAY, rows, 0)
            .chosen(chosen)
            .bare()
            .tab_stop(self.plan.is_some())
            .on_choose(cx.msg_with(move |i: &usize| Msg::Meeting(keys[*i - 1].clone())))
            .on_press(cx.msg_with(|_: &usize| Msg::Pressed))
            .on_past_end(cx.msg_with(|down: &bool| if *down { Msg::PastMeetings } else { Msg::Moved }))
            .build(cx);
        Some((tall, list))
    }

    fn side(&self, high: f32, cx: &mut Cx<Self>) -> Element {
        let meetings = self.meetings(high, cx);
        let rows = self.book.files.recordings.len();
        let list = ColumnListView::new(cx, "recordings", &self.list, [Column::new(w("Recording"), 120.0)], rows, |v: &Self, cell, g| {
            let Some(r) = v.book.files.recordings.get(cell.row) else { return };
            let p = theme::palette();
            let b = cell.bounds;
            let quiet = if cell.selected { cell.text_color } else { style::secondary_text(&p) };
            let (first, second) = style::two_line_centres(b);
            let (line, live) = v.state(r);
            let (mut left, right) = (b.left() + px(m::WINDOW_INSET), b.right() - px(m::WINDOW_INSET));
            style::label_fit(g, left, first, style::Align::Left, say::title(&r.title), style::PLAIN_SIZE, style::ui_font(FontWeight::BOLD), cell.text_color, right - left);
            if live {
                style::dot(g, point(left + px(4.0), second), 7.0, style::c(p.hue(Hue::Red)));
                left += px(8.0 + m::TIGHT);
            }
            style::label_fit(g, left, second, style::Align::Left, line.clone(), style::SMALL_SIZE, style::ui_font(FontWeight::NORMAL), quiet, right - left);
            cell.say(format!("{}  {line}", say::title(&r.title)));
        })
        .no_header()
        .bare()
        .tab_stop(self.plan.is_none())
        .on_past_end(cx.msg_with(|down: &bool| if *down { Msg::Moved } else { Msg::PastRecordings }))
        .row_height(sidebar::TWO_LINE_ROW)
        .row_key(|v: &Self, row| v.book.files.recordings.get(row).map_or(0, |r| style::key((&r.id, &r.title, v.state(r).0))))
        .type_select(|v: &Self, row| v.book.files.recordings.get(row).map(|r| say::title(&r.title)).unwrap_or_default())
        .on_context(cx.msg_with(|(row, at): &(usize, Point<Pixels>)| Msg::Menu(*row, *at)))
        .on_select(cx.msg_with(|_: &()| Msg::Chosen));
        // (Beside the page there is nothing to open, and Return is for the
        // default button.)
        let list = if self.pane.alone() { list.on_open(cx.msg_with(|_: &usize| Msg::Opened)) } else { list };
        let ground = canvas(|g, b| {
            let p = theme::palette();
            style::fill_rect(g, b, sidebar::ground(&p));
        })
        .paint_key(0)
        .absolute()
        .inset_0();
        let meetings = meetings.map(|(tall, e)| div().w_full().h(px(tall)).flex_shrink_0().child(e));
        div().relative().size_full().child(ground).child(div().size_full().flex().flex_col().children(meetings).child(div().flex_1().min_h_0().w_full().child(list))).into_element()
    }
}

impl View for Main {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Book(b) => {
                let first = !self.book.loaded && b.loaded;
                self.book = *b;
                if first {
                    update::consider(self, cx);
                }
                update::go_on(self, cx);
                if self.book.now.live.is_some() {
                    self.page.playing = None;
                }
                self.fits(cx);
            }
            Msg::Read(r) => {
                if self.on.as_deref() != Some(&r.id) {
                    return;
                }
                let same = self.page.read.id == r.id && self.page.read.text == r.text && self.page.read.second == r.second;
                if !same {
                    // (A new one is shown when it comes, until one is chosen.)
                    if r.second.is_some() != self.page.read.second.is_some() {
                        self.page.new = r.second.is_some();
                    }
                    // (With another name in it, it has the same lines.)
                    let was = self.page.text().cloned();
                    self.page.read = *r;
                    self.page.turn += 1;
                    if was.map(|t| t.lines.len()) != self.page.text().map(|t| t.lines.len()) {
                        self.page.pick = None;
                    }
                }
                cx.invalidate();
            }
            Msg::Chosen => {
                let id = self.list.selected_row().and_then(|r| self.book.files.recordings.get(r)).map(|r| r.id.clone());
                if id.is_some() {
                    self.show(id, cx);
                }
            }
            Msg::Opened => {
                self.pane.show_rest();
                cx.invalidate();
            }
            Msg::Menu(row, at) => {
                if let Some(id) = self.book.files.recordings.get(row).map(|r| r.id.clone()) {
                    self.menu(id, at, cx);
                }
            }
            Msg::On(id, command) => {
                // (Another one can be shown by the time that something is chosen.)
                if self.book.files.recordings.iter().any(|r| r.id == id) {
                    if self.chosen().is_none_or(|r| r.id != id) {
                        self.show(Some(id), cx);
                    }
                    self.does(&command, cx);
                }
            }
            Msg::Pick(i) => self.pick(i, cx),
            Msg::Line(i, at) => {
                self.pick(i, cx);
                self.line_menu(i, at, cx);
            }
            Msg::Meeting(key) => self.show_meeting(key, cx),
            Msg::Pressed => {
                // (In a narrow window the page takes the list's place.)
                if self.pane.alone() {
                    self.pane.show_rest();
                }
                cx.invalidate();
            }
            Msg::PastMeetings => {
                if let Some(first) = self.book.files.recordings.first().map(|r| r.id.clone()) {
                    self.show(Some(first), cx);
                    self.list.focus(cx);
                }
            }
            Msg::PastRecordings => {
                if let Some(last) = self.book.meetings().take(MEETINGS).last().map(|p| p.meeting.key.clone()) {
                    self.show_meeting(last, cx);
                    sidebar::focus(cx, TODAY);
                }
            }
            Msg::Command(c) => _ = self.does(&c, cx),
            Msg::PlayFrom(ms) => self.play(ms, cx),
            Msg::Who(who) => self.rename_speaker(&who, cx),
            Msg::Mine(id, speaker) => {
                let said = w("Carbon can recognise you in the next room by itself. It keeps 256 numbers that describe your voice, on this computer, and no sound.");
                open_alert(cx, &w("Remember your voice?"), crate::APP_ID, &said, &["Not Now", &w("Remember It")], move |b, _| {
                    if *b == Some(1) {
                        crate::voice::ask(Ask::Learn(Lesson::Speaker { id: id.clone(), speaker: speaker.clone() }));
                        crate::voice::open();
                    }
                });
            }
            Msg::Plays(n, _) if n != self.turn => {}
            Msg::Plays(_, Err(e)) => _ = open_alert(cx, &w("It can’t be played"), crate::APP_ID, &e, &["OK"], |_, _| {}),
            Msg::Plays(n, Ok(player)) => {
                self.page.playing = Some(Playing { player, line: None });
                cx.send(Msg::Tick(n));
            }
            Msg::Tick(n) => {
                if n != self.turn {
                    return;
                }
                let Some(at) = self.page.playing.as_ref().map(|p| (p.player.at(), p.player.over())) else { return };
                if at.1 {
                    self.page.playing = None;
                } else {
                    let line = self.page.line_at(at.0);
                    if let Some(p) = &mut self.page.playing {
                        p.line = line;
                    }
                    cx.after(Duration::from_millis(250), Msg::Tick(n));
                }
                cx.invalidate();
            }
            Msg::Did(ask, answer) => self.did(*ask, *answer, cx),
            Msg::Update(said) => update::heard(self, said, cx),
            Msg::Moved => cx.invalidate(),
        }
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        self.does(command, cx)
    }

    fn window_activated(&mut self, active: bool, cx: &mut Cx<Self>) {
        if active {
            update::consider(self, cx);
        }
    }

    fn save_state(&mut self, _cx: &mut Cx<Self>) -> Option<String> {
        serde_json::to_string(&Saved { on: self.on.clone(), width: Some(self.pane.width()), away: self.pane.collapsed() }).ok()
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let p = theme::palette();
        let size = cx.viewport_size();
        let (wide, high) = (f32::from(size.width), f32::from(size.height) - olo_kit::menu::BAR_HEIGHT - m::TOOLBAR_HEIGHT - 1.0);
        let foot = update::foot(self, wide, cx);
        let high = if foot.is_some() { high - update::HIGH } else { high };
        // (First where the pane is: the strip has a way back to it.)
        let bare = self.book.files.recordings.is_empty() && self.book.meetings().next().is_none();
        let panes = if bare { Panes::Rest } else { self.pane.panes(wide, LEAST_PAGE) };
        let strip = self.strip(wide, cx);
        let main = match panes {
            Panes::Pane => self.side(high, cx),
            Panes::Rest => page::view(self, wide, high, cx),
            Panes::Both(at) => {
                let (side, page) = (self.side(high, cx), page::view(self, wide - at, high, cx));
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_row()
                    .child(div().w(px(at)).h_full().flex_shrink_0().child(side))
                    .child(div().flex_1().min_w_0().h_full().child(page))
                    .child(side_divider_within(&self.pane, at, "Recordings", cx.msg_with(|_: &()| Msg::Moved)))
                    .into_element()
            }
        };
        let bar = MenuBar::of(self, cx, |v, _| v.menus());
        let focus = self.focus.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(style::c(p.panel_background))
            .track_focus(&focus)
            .on_key_down(cx.listener(|v: &mut Main, e: &KeyDownEvent, cx| {
                if e.keystroke.key == "enter" && v.plan.is_some() && v.pane.alone() {
                    v.pane.show_rest();
                    cx.stop_propagation();
                    cx.invalidate();
                } else if e.keystroke.key == "space" && v.chosen().is_some() && v.page.text().is_some() {
                    v.does("play", cx);
                    cx.stop_propagation();
                } else if e.keystroke.key == "escape" && v.page.pick.take().is_some() {
                    cx.stop_propagation();
                    cx.invalidate();
                }
            }))
            .child(bar)
            .child(strip)
            .child(div().flex_1().min_h_0().w_full().child(main))
            .children(foot)
            .into_element()
    }
}
