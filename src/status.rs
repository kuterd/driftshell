//! Everything the bar displays, read from Hyprland, PipeWire and sysfs.

use std::{
    fs,
    io::{BufRead, BufReader},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{supervisor::event_socket, sys};

#[derive(Default, Clone, PartialEq)]
pub struct Status {
    pub workspaces: Vec<i64>,
    pub active_workspace: i64,
    pub title: String,
    pub network: Network,
    /// (percent, muted)
    pub volume: Option<(u32, bool)>,
    /// (percent, charging)
    pub battery: Option<(u32, bool)>,
    pub clock: String,
}

#[derive(Default, Clone, Copy, PartialEq)]
pub enum Network {
    #[default]
    Offline,
    Ethernet,
    Wifi,
}

/// Sets the returned flag whenever Hyprland reports an event.
pub fn watch_hyprland() -> Arc<AtomicBool> {
    let changed = Arc::new(AtomicBool::new(true));
    let flag = changed.clone();
    thread::spawn(move || {
        let Some(socket) = event_socket() else {
            return;
        };
        for line in BufReader::new(socket).split(b'\n') {
            if line.is_err() {
                break;
            }
            flag.store(true, Ordering::Relaxed);
        }
    });
    changed
}

fn network() -> Network {
    let Ok(entries) = fs::read_dir("/sys/class/net") else {
        return Network::Offline;
    };
    let mut found = Network::Offline;
    for entry in entries.flatten() {
        let path = entry.path();
        // Only physical devices have a `device` link; this skips lo, bridges and tunnels.
        let up = fs::read_to_string(path.join("operstate")).is_ok_and(|s| s.trim() == "up");
        if !up || !path.join("device").exists() {
            continue;
        }
        if !path.join("wireless").exists() {
            return Network::Ethernet;
        }
        found = Network::Wifi;
    }
    found
}

fn volume() -> Option<(u32, bool)> {
    // "Volume: 0.45" or "Volume: 0.45 [MUTED]"
    let out = sys::output("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])?;
    let level: f32 = out.split_whitespace().nth(1)?.parse().ok()?;
    Some(((level * 100.0).round() as u32, out.contains("MUTED")))
}

pub fn read() -> Status {
    let mut workspaces: Vec<i64> = sys::hyprctl("workspaces")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| w["id"].as_i64())
        .filter(|id| *id > 0) // special workspaces have negative ids
        .collect();
    workspaces.sort_unstable();

    Status {
        workspaces,
        active_workspace: sys::hyprctl("activeworkspace")["id"].as_i64().unwrap_or(1),
        title: sys::hyprctl("activewindow")["title"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        network: network(),
        volume: volume(),
        battery: sys::battery().map(|b| (b.percent, b.charging())),
        clock: chrono::Local::now()
            .format("%a %e %b  ·  %H:%M")
            .to_string(),
    }
}
