//! The sign in the Deskbar while something is recorded: a level for each
//! track, how long it has been going on, and Pause and Stop. It is a
//! StatusNotifierItem, which Olo's Deskbar and others show.

use std::collections::HashMap;

use carbon_core::service::{Live, Now};
use olo_sync::Mutex;
use std::sync::Arc;
use zbus::{
    blocking::{Connection, connection},
    object_server::SignalEmitter,
    zvariant::{ObjectPath, OwnedValue, StructureBuilder, Value},
};

use crate::{say, words::w};

const ITEM: &str = "/StatusNotifierItem";
const MENU: &str = "/Menu";
const SIDE: usize = 64;

/// What was chosen from its menu, or a click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Do {
    Show,
    Pause(bool),
    Stop,
    Discard,
}

/// What it shows, to know when it has to be drawn again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Sign {
    title: String,
    minutes: i64,
    paused: bool,
    /// From 0 to 8.
    levels: [u8; 2],
    computer: bool,
}

impl Sign {
    fn of(l: &Live) -> Sign {
        Sign { title: say::title(&l.title).to_string(), minutes: l.ms / 60_000, paused: l.paused, levels: l.levels.map(|v| (v * 8.0).round() as u8), computer: !l.room }
    }
}

type Shown = Arc<Mutex<Option<Sign>>>;
type Acts = Arc<dyn Fn(Do) + Send + Sync>;

pub struct Tray {
    conn: Connection,
    shown: Shown,
}

/// A red light and a bar for each track, 64 dots square: ARGB, the first
/// byte first.
fn picture(s: &Sign) -> Vec<u8> {
    let mut out = vec![0u8; SIDE * SIDE * 4];
    let red = if s.paused { [0x90, 0x90, 0x90] } else { [0xe0, 0x3a, 0x30] };
    let bars = if s.computer { &s.levels[..] } else { &s.levels[..1] };
    let mut dot = |x: usize, y: usize, c: [u8; 3], a: f32| {
        let at = (y * SIDE + x) * 4;
        out[at..at + 4].copy_from_slice(&[(a.clamp(0.0, 1.0) * 255.0) as u8, c[0], c[1], c[2]]);
    };
    for y in 0..SIDE {
        for x in 0..SIDE {
            let far = ((x as f32 - 17.5).powi(2) + (y as f32 - 31.5).powi(2)).sqrt();
            if far < 16.0 {
                dot(x, y, red, 16.0 - far);
            }
        }
    }
    for (i, level) in bars.iter().enumerate() {
        let left = 38 + i * 14;
        let high = if s.paused { 0 } else { 6 * usize::from(*level) };
        for y in 8..56 {
            let lit = 56 - y <= high;
            for x in left..left + 10 {
                dot(x, y, if lit { [0x35, 0xa8, 0x53] } else { [0x90, 0x90, 0x90] }, if lit { 1.0 } else { 0.55 });
            }
        }
    }
    out
}

struct Item {
    shown: Shown,
    acts: Acts,
}

type Pictures = Vec<(i32, i32, Vec<u8>)>;

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        "carbon"
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        "Carbon"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        if self.shown.lock().unwrap().is_some() { "Active" } else { "Passive" }
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Pictures {
        self.shown.lock().unwrap().as_ref().map(|s| (SIDE as i32, SIDE as i32, picture(s))).into_iter().collect()
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Pictures, String, String) {
        let said = self.shown.lock().unwrap().as_ref().map(tip).unwrap_or_default();
        (String::new(), Vec::new(), said, String::new())
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'_> {
        ObjectPath::from_static_str_unchecked(MENU)
    }

    fn activate(&self, _x: i32, _y: i32) {
        (self.acts)(Do::Show);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {
        (self.acts)(Do::Show);
    }

    fn context_menu(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(signal)]
    async fn new_icon(e: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_tool_tip(e: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_status(e: &SignalEmitter<'_>, status: &str) -> zbus::Result<()>;
}

fn tip(s: &Sign) -> String {
    let long = say::length(s.minutes * 60_000);
    match (s.paused, s.minutes) {
        (true, _) => say!("Paused: {}, {}", s.title, long),
        (false, 0) => say!("Recording {}", s.title),
        (false, _) => say!("Recording {}, {}", s.title, long),
    }
}

struct Entries {
    shown: Shown,
    acts: Acts,
}

/// What each number in the menu does.
const TITLE: i32 = 1;
const PAUSE: i32 = 2;
const STOP: i32 = 3;
const DROP: i32 = 4;
const REALLY: i32 = 5;
const LINE: i32 = 6;

type Node = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

fn own<'a>(v: impl Into<Value<'a>>) -> OwnedValue {
    v.into().try_into().expect("no file descriptor in it")
}

fn node(id: i32, props: Vec<(&str, OwnedValue)>, children: Vec<OwnedValue>) -> Node {
    (id, props.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(), children)
}

fn child(n: Node) -> OwnedValue {
    let s = StructureBuilder::new().add_field(n.0).add_field(n.1).add_field(n.2.into_iter().map(Value::from).collect::<Vec<Value>>()).build().expect("three fields");
    own(Value::from(s))
}

impl Entries {
    fn all(&self) -> Node {
        let s = self.shown.lock().unwrap().clone().unwrap_or_default();
        // (An underscore marks an access key there.)
        let label = |t: &str| own(t.replace('_', "__"));
        let item = |id: i32, t: &str| child(node(id, vec![("label", label(t))], Vec::new()));
        let children = vec![
            child(node(TITLE, vec![("label", label(&tip(&s))), ("enabled", own(false))], Vec::new())),
            child(node(LINE, vec![("type", own("separator"))], Vec::new())),
            item(PAUSE, &w(if s.paused { "Go On" } else { "Pause" })),
            item(STOP, &w("Stop")),
            child(node(DROP, vec![("label", label(&w("Don’t Keep This One"))), ("children-display", own("submenu"))], vec![item(REALLY, &w("Delete the Recording"))])),
        ];
        node(0, vec![("children-display", own("submenu"))], children)
    }
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Entries {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    fn get_layout(&self, _parent: i32, _depth: i32, _names: Vec<String>) -> (u32, Node) {
        (1, self.all())
    }

    fn get_group_properties(&self, _ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, HashMap<String, OwnedValue>)> {
        Vec::new()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn event(&self, id: i32, what: &str, _data: Value<'_>, _at: u32) {
        if what != "clicked" {
            return;
        }
        let paused = self.shown.lock().unwrap().as_ref().is_some_and(|s| s.paused);
        match id {
            PAUSE => (self.acts)(Do::Pause(!paused)),
            STOP => (self.acts)(Do::Stop),
            REALLY => (self.acts)(Do::Discard),
            _ => {}
        }
    }

    #[zbus(signal)]
    async fn layout_updated(e: &SignalEmitter<'_>, revision: u32, parent: i32) -> zbus::Result<()>;
}

impl Tray {
    pub fn new(acts: impl Fn(Do) + Send + Sync + 'static) -> zbus::Result<Tray> {
        let (shown, acts): (Shown, Acts) = (Arc::default(), Arc::new(acts));
        let item = Item { shown: shown.clone(), acts: acts.clone() };
        let conn = connection::Builder::session()?.serve_at(ITEM, item)?.serve_at(MENU, Entries { shown: shown.clone(), acts })?.build()?;
        Ok(Tray { conn, shown })
    }

    /// Shows what is recorded now, or nothing.
    pub fn show(&self, now: &Now) {
        let new = now.live.as_ref().map(Sign::of);
        let was = std::mem::replace(&mut *self.shown.lock().unwrap(), new.clone());
        if was == new {
            return;
        }
        if was.is_none() {
            // (Said again each time: a Deskbar that was started later, or
            // anew, hasn't heard it.)
            let name = self.conn.unique_name().map(|n| n.to_string()).unwrap_or_default();
            let watcher = Some("org.kde.StatusNotifierWatcher");
            if let Err(e) = self.conn.call_method(watcher, "/StatusNotifierWatcher", watcher, "RegisterStatusNotifierItem", &(name,)) {
                tracing::info!("nobody shows a sign: {e}");
            }
        }
        let paused = |s: &Option<Sign>| s.as_ref().map(|s| s.paused);
        let told = (|| {
            let item = self.conn.object_server().interface::<_, Item>(ITEM)?;
            let status = if new.is_some() { "Active" } else { "Passive" };
            zbus::block_on(async {
                if was.is_some() != new.is_some() {
                    Item::new_status(item.signal_emitter(), status).await?;
                }
                Item::new_icon(item.signal_emitter()).await
            })?;
            if paused(&was) != paused(&new) {
                let menu = self.conn.object_server().interface::<_, Entries>(MENU)?;
                zbus::block_on(Entries::layout_updated(menu.signal_emitter(), 1, 0))?;
            }
            zbus::Result::Ok(())
        })();
        if let Err(e) = told {
            tracing::warn!("the sign wasn't told: {e}");
        }
    }
}
