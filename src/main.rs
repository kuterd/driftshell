//! driftshell: the bar, its panels and notifications, running as one process.
//! `driftshell` starts it. `driftshell launcher [--sysinfo | --power |
//! --history | --network | --volume | --tray |
//! --bluetooth | --clipboard | --lockin |
//! --windows]` opens or closes a panel of the one that is running.

mod bar;
mod bluetooth;
mod clipboard;
mod config;
mod custom;
mod ipc;
mod lockin;
mod notify;
mod panel;
mod status;
mod supervisor;
mod sys;
mod theme;
mod tray;

use std::{env, fs::File};

use panel::{Panel, Request};

fn main() {
    let has = |arg: &str| env::args().any(|a| a == arg);
    if has("launcher") {
        let panel = Panel::ALL.into_iter().find(|p| has(p.flag()));
        let request = Request {
            panel: panel.unwrap_or(Panel::Apps),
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
        if let Err(error) = supervisor::run(config::shell_stamp) {
            eprintln!("driftshell: {error}");
        }
    }
}
