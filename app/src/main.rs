//! Carbon: records meetings and writes down who said what. See
//! `docs/DESIGN.md`.

mod cli;
mod costs;
mod filled;
mod forms;
mod hub;
mod models;
mod page;
mod say;
mod service;
mod setup;
mod ticked;
mod tray;
mod update;
mod voice;
mod win;
mod words;

use std::{cell::RefCell, process::ExitCode};

use olo_kit::{
    WindowHandle,
    instance::{self, Launch},
};
use win::Msg;

pub const APP_ID: &str = "io.github.florisvlasveld.Carbon";

/// The release this is, "2026.12.23-1", or the Olo release it was built
/// for from source, "2026.12.23-dev".
pub fn version() -> String {
    let of = |tag: &str| tag.trim_start_matches('v').to_owned();
    match (update::release(), option_env!("CARBON_OLO_TAG")) {
        (Some(release), _) => of(&release),
        (_, tag) => format!("{}-dev", of(tag.unwrap_or(env!("CARGO_PKG_VERSION")))),
    }
}

/// What a launch asks of the window.
fn command(args: &[String]) -> Option<String> {
    let at = args.iter().position(|a| a == "--show")?;
    let what = args.get(at + 1)?;
    Some(if matches!(what.as_str(), "models" | "costs" | "voice") { what.clone() } else { format!("show:{what}") })
}

thread_local! {
    static WINDOW: RefCell<Option<WindowHandle<win::Main>>> = const { RefCell::new(None) };
}

/// The window comes to the front, or is opened, and does this.
fn front(command: Option<String>) {
    WINDOW.with_borrow_mut(|w| {
        if !olo_kit::raise(w.as_ref()) {
            *w = Some(win::open(win::Saved::default()));
        }
        if let (Some(c), Some(w)) = (command, w) {
            w.messenger().send(Msg::Command(c));
        }
    });
}

/// Shows a recording in the window.
pub fn show(id: &str) {
    front(Some(format!("show:{id}")));
}

fn main() -> ExitCode {
    olo_crash::install();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let service = args.first().is_some_and(|a| a == "--service");
    let quiet = if service || args.is_empty() { "info" } else { "error" };
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(quiet));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).try_init();
    if service {
        return service::run();
    }
    // (Before a window that is open gets to see them.)
    if let Some(code) = olo_app_update::command(update::app(), &args, update::busy_service) {
        return code;
    }
    if let Some(code) = cli::run(&args) {
        return code;
    }
    if instance::forward(APP_ID, &args) {
        return ExitCode::SUCCESS;
    }
    olo_kit::run(APP_ID, |app| {
        // (Not before the kit starts: it takes every program that is started
        // by then for one of a version before this, and hears its end.)
        hub::hub().start();
        olo_kit::on_upgrade(|windows| serde_json::to_string(&windows).ok());
        olo_kit::upgrade_waits_while(forms::is_open);
        let first = win::open(olo_kit::restored_state().and_then(|s| win::Saved::of(&s)).unwrap_or_default());
        if let Some(c) = command(&args) {
            first.messenger().send(Msg::Command(c));
        }
        WINDOW.set(Some(first));
        instance::listen(APP_ID, olo_kit::proxy());
        olo_kit::message_handler(app, move |message, _| {
            let Ok(launch) = message.downcast::<Launch>() else { return };
            front(command(&launch.args));
        });
    });
    ExitCode::SUCCESS
}
