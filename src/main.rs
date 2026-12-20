//! driftshell: the bar, app launcher and notifications, running as one process.
//! `driftshell` starts it; `driftshell launcher [--sysinfo | --power | --history | --network]` opens or closes the
//! launcher in the one that is running.

mod bar;
mod ipc;
mod launcher;
mod notify;
mod status;
mod supervisor;

use std::{env, fs::File};

fn main() {
    let has = |arg: &str| env::args().any(|a| a == arg);
    if has("launcher") {
        let request = launcher::Request {
            panel: if has("--sysinfo") {
                launcher::Panel::System
            } else if has("--power") {
                launcher::Panel::Power
            } else if has("--network") {
                launcher::Panel::Network
            } else if has("--history") {
                launcher::Panel::History
            } else {
                launcher::Panel::Apps
            },
            toggle: true,
        };
        if let Err(error) = ipc::send(request) {
            eprintln!("driftshell: {error}");
        }
    } else if has(supervisor::UI_FLAG) {
        bar::start();
    } else {
        // Only one shell per session; the lock is released when it exits.
        let Ok(lock) = File::create(ipc::path("lock")) else {
            return eprintln!("driftshell: cannot create the lock file");
        };
        if lock.try_lock().is_err() {
            return eprintln!("driftshell: already running");
        }
        if let Err(error) = supervisor::run() {
            eprintln!("driftshell: {error}");
        }
    }
}
