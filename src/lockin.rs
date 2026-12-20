//! lockin-timer: commit to one thing for a preset number of minutes. It counts
//! down in the bar and then says "done", with no sound, popup or blinking.

use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};

use gpui::{App, Global};

use crate::ipc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timer {
    /// The preset it was started with, for starting it again.
    pub minutes: u32,
    /// When it is done, in seconds since 1970.
    ends: u64,
}

#[derive(Default)]
pub struct Lockin(pub Option<Timer>);

impl Global for Lockin {}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs())
}

impl Timer {
    fn left(&self, now: u64) -> u64 {
        self.ends.saturating_sub(now)
    }

    pub fn done(&self) -> bool {
        self.left(now()) == 0
    }

    /// What the bar says: whole minutes unless seconds were asked for.
    pub fn label(&self, seconds: bool) -> String {
        label(self.left(now()), seconds)
    }
}

fn label(left: u64, seconds: bool) -> String {
    match left {
        0 => "done".into(),
        s if seconds => format!("{}:{:02}", s / 60, s % 60),
        // Rounded up, so a fresh 15 minute timer reads 15m.
        s => format!("{}m", s.div_ceil(60)),
    }
}

fn parse(text: &str) -> Option<Timer> {
    let (minutes, ends) = text.trim().split_once(' ')?;
    Some(Timer {
        minutes: minutes.parse().ok()?,
        ends: ends.parse().ok()?,
    })
}

/// Picks up a timer from before the shell was restarted.
pub fn serve(cx: &mut App) {
    let stored = fs::read_to_string(ipc::path("lockin")).ok();
    cx.set_global(Lockin(stored.as_deref().and_then(parse)));
}

pub fn start(minutes: u32, cx: &mut App) {
    let ends = now() + u64::from(minutes) * 60;
    let _ = fs::write(ipc::path("lockin"), format!("{minutes} {ends}"));
    cx.set_global(Lockin(Some(Timer { minutes, ends })));
}

pub fn stop(cx: &mut App) {
    let _ = fs::remove_file(ipc::path("lockin"));
    cx.set_global(Lockin(None));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_down_and_says_done() {
        assert_eq!(label(900, false), "15m");
        assert_eq!(label(841, false), "15m");
        assert_eq!(label(59, false), "1m");
        assert_eq!(label(61, true), "1:01");
        assert_eq!(label(0, false), "done");
        let timer = parse("25 1000\n").unwrap();
        assert_eq!(
            (timer.minutes, timer.left(400), timer.left(2000)),
            (25, 600, 0)
        );
    }
}
