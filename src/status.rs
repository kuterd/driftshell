//! Everything the bar displays, read from Hyprland, PipeWire and sysfs.

use std::{
    fs,
    io::{BufRead, BufReader},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use serde_json::Value;

use crate::supervisor::event_socket;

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

fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn hyprctl(what: &str) -> Value {
    output("hyprctl", &["-j", what])
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null)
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
    let out = output("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])?;
    let level: f32 = out.split_whitespace().nth(1)?.parse().ok()?;
    Some(((level * 100.0).round() as u32, out.contains("MUTED")))
}

fn battery() -> Option<(u32, bool)> {
    for entry in fs::read_dir("/sys/class/power_supply").ok()?.flatten() {
        let read = |name: &str| fs::read_to_string(entry.path().join(name)).unwrap_or_default();
        if read("type").trim() != "Battery" || read("scope").trim() == "Device" {
            continue;
        }
        if let Ok(percent) = read("capacity").trim().parse() {
            return Some((percent, read("status").trim() == "Charging"));
        }
    }
    None
}

pub fn read() -> Status {
    let mut workspaces: Vec<i64> = hyprctl("workspaces")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| w["id"].as_i64())
        .filter(|id| *id > 0) // special workspaces have negative ids
        .collect();
    workspaces.sort_unstable();

    Status {
        workspaces,
        active_workspace: hyprctl("activeworkspace")["id"].as_i64().unwrap_or(1),
        title: hyprctl("activewindow")["title"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        network: network(),
        volume: volume(),
        battery: battery(),
        clock: chrono::Local::now()
            .format("%a %e %b  ·  %H:%M")
            .to_string(),
    }
}
