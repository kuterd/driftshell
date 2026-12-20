//! Small helpers for asking the system things.

use std::{fs, process::Command, thread};

use serde_json::Value;

/// What a command printed, if it ran successfully.
pub fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Runs a command without waiting for it, and reaps it when it exits.
pub fn spawn(program: &'static str, args: Vec<String>) {
    thread::spawn(move || {
        if let Err(error) = Command::new(program).args(args).status() {
            eprintln!("driftshell: {program}: {error}");
        }
    });
}

pub fn hyprctl(what: &str) -> Value {
    output("hyprctl", &["-j", what])
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub struct Battery {
    pub percent: u32,
    /// As the kernel words it, in lower case: "charging", "full" and so on.
    pub state: String,
}

impl Battery {
    pub fn charging(&self) -> bool {
        self.state == "charging"
    }
}

/// The machine's own battery, ignoring those of mice and the like.
pub fn battery() -> Option<Battery> {
    for entry in fs::read_dir("/sys/class/power_supply").ok()?.flatten() {
        let read = |name: &str| fs::read_to_string(entry.path().join(name)).unwrap_or_default();
        if read("type").trim() != "Battery" || read("scope").trim() == "Device" {
            continue;
        }
        if let Ok(percent) = read("capacity").trim().parse() {
            let state = read("status").trim().to_lowercase();
            return Some(Battery { percent, state });
        }
    }
    None
}
