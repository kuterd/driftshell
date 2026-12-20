//! Notifications: receiving them, popping them up and remembering them.

mod battery;
mod popup;
mod server;

use std::{fs, time::Duration};

use gpui::{App, Global, WindowHandle};
use serde_json::{Value, json};
use zbus::blocking::Connection;

use crate::{config, ipc};
use server::{Event, Incoming};

const HISTORY_LIMIT: usize = 50;
const POPUP_LIMIT: usize = 4;
const DEFAULT_TIMEOUT: i32 = 6000;

/// Why a notification closed, as numbered by the specification.
const EXPIRED: u32 = 1;
const DISMISSED: u32 = 2;
const CLOSED: u32 = 3;

#[derive(Clone)]
pub struct Note {
    pub id: u32,
    pub app: String,
    pub summary: String,
    pub body: String,
    pub urgency: u8,
    /// When it arrived, as shown in the history.
    pub time: String,
}

struct Popup {
    note: Note,
    has_default_action: bool,
    /// Tells a replaced notification's timer from the newer one's.
    serial: u64,
}

#[derive(Default)]
pub struct Center {
    /// Newest first.
    pub history: Vec<Note>,
    popups: Vec<Popup>,
    connection: Option<Connection>,
    window: Option<WindowHandle<popup::Stack>>,
    /// Counts changes to the popups.
    serial: u64,
}

impl Global for Center {}

/// The history survives the shell restarting, but not the session.
fn load() -> Vec<Note> {
    let text = fs::read_to_string(ipc::path("notifications.json")).unwrap_or_default();
    let items: Vec<Value> = serde_json::from_str(&text).unwrap_or_default();
    items
        .iter()
        .map(|v| {
            let text = |key: &str| v[key].as_str().unwrap_or_default().to_string();
            Note {
                id: v["id"].as_u64().unwrap_or(0) as u32,
                app: text("app"),
                summary: text("summary"),
                body: text("body"),
                urgency: v["urgency"].as_u64().unwrap_or(1) as u8,
                time: text("time"),
            }
        })
        .collect()
}

fn save(history: &[Note]) {
    let items: Vec<Value> = history
        .iter()
        .map(|n| {
            json!({"id": n.id, "app": n.app, "summary": n.summary, "body": n.body,
                   "urgency": n.urgency, "time": n.time})
        })
        .collect();
    if let Err(error) = fs::write(ipc::path("notifications.json"), json!(items).to_string()) {
        eprintln!("driftshell: cannot save notifications: {error}");
    }
}

fn signal<B>(cx: &App, name: &str, body: &B)
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    if let Some(connection) = &cx.global::<Center>().connection {
        let result = connection.emit_signal(None::<&str>, server::PATH, server::NAME, name, body);
        if let Err(error) = result {
            eprintln!("driftshell: {name}: {error}");
        }
    }
}

fn show(incoming: Incoming, cx: &mut App) {
    let timeout = match incoming.timeout {
        t if t < 0 && incoming.urgency == 2 => 0,
        t if t < 0 => DEFAULT_TIMEOUT,
        t => t,
    };
    let note = Note {
        id: incoming.id,
        app: incoming.app,
        summary: incoming.summary,
        body: incoming.body,
        urgency: incoming.urgency,
        time: chrono::Local::now().format("%H:%M").to_string(),
    };

    let center = cx.global_mut::<Center>();
    center.serial += 1;
    let (id, serial) = (note.id, center.serial);
    center.history.retain(|n| n.id != id);
    center.history.insert(0, note.clone());
    center.history.truncate(HISTORY_LIMIT);
    save(&center.history);
    center.popups.retain(|p| p.note.id != id);
    center.popups.insert(
        0,
        Popup {
            note,
            has_default_action: incoming.has_default_action,
            serial,
        },
    );
    center.popups.truncate(POPUP_LIMIT);
    popup::refresh(cx);

    if timeout > 0 {
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(timeout as u64))
                .await;
            cx.update(|cx| {
                let current = cx
                    .global::<Center>()
                    .popups
                    .iter()
                    .any(|p| p.serial == serial);
                if current {
                    close(id, EXPIRED, cx);
                }
            });
        })
        .detach();
    }
}

/// Takes a popup off the screen; it stays in the history.
fn close(id: u32, reason: u32, cx: &mut App) {
    let popups = &mut cx.global_mut::<Center>().popups;
    let before = popups.len();
    popups.retain(|p| p.note.id != id);
    if popups.len() != before {
        signal(cx, "NotificationClosed", &(id, reason));
        popup::refresh(cx);
    }
}

/// A click on a popup: tells the app, if it asked to know, and closes it.
fn activate(id: u32, cx: &mut App) {
    let wants = cx
        .global::<Center>()
        .popups
        .iter()
        .any(|p| p.note.id == id && p.has_default_action);
    if wants {
        signal(cx, "ActionInvoked", &(id, "default"));
    }
    close(id, DISMISSED, cx);
}

/// Takes every popup off the screen, keeping the history.
pub fn dismiss_popups(cx: &mut App) {
    let shown: Vec<u32> = cx
        .global::<Center>()
        .popups
        .iter()
        .map(|p| p.note.id)
        .collect();
    for id in shown {
        close(id, DISMISSED, cx);
    }
}

/// Empties the history and removes any popups.
pub fn clear(cx: &mut App) {
    dismiss_popups(cx);
    let center = cx.global_mut::<Center>();
    center.history.clear();
    save(&center.history);
}

pub fn serve(cx: &mut App) {
    let history = load();
    // The shell's own warnings use the very top ids, which apps never reach.
    let last_id = history
        .iter()
        .map(|n| n.id)
        .filter(|id| *id < battery::ID)
        .max()
        .unwrap_or(0);
    cx.set_global(Center {
        history,
        ..Default::default()
    });
    let (sender, events) = async_channel::unbounded();
    battery::watch(cx);

    cx.spawn(async move |cx| {
        // Another daemon may still be running, so keep trying.
        let mut reported = false;
        loop {
            match server::start(sender.clone(), last_id) {
                Ok(connection) => {
                    cx.update(|cx| cx.global_mut::<Center>().connection = Some(connection));
                    break;
                }
                Err(error) if !reported => {
                    eprintln!("driftshell: notifications unavailable: {error}");
                    reported = true;
                }
                Err(_) => {}
            }
            cx.background_executor().timer(Duration::from_secs(5)).await;
        }
        if let Some(error) = config::error() {
            cx.update(|cx| show(Incoming::config_error(error), cx));
        }
        while let Ok(event) = events.recv().await {
            cx.update(|cx| match event {
                Event::Show(incoming) => show(incoming, cx),
                Event::Close(id) => close(id, CLOSED, cx),
            });
        }
    })
    .detach();
}
