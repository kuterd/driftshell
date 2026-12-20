//! Warns when the battery runs low.

use std::time::Duration;

use gpui::App;

use super::{CLOSED, close, server::Incoming, show};
use crate::{config, sys};

const CHECK_EVERY: Duration = Duration::from_secs(30);
/// Above any id handed to apps, so a new warning replaces the old one.
pub const ID: u32 = u32::MAX - 1;

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Level {
    #[default]
    Fine,
    Low,
    Critical,
}

fn level(percent: u32, discharging: bool, low: u32, critical: u32) -> Level {
    match percent {
        _ if !discharging => Level::Fine,
        p if p <= critical => Level::Critical,
        p if p <= low => Level::Low,
        _ => Level::Fine,
    }
}

fn warning(level: Level, percent: u32) -> Incoming {
    let critical = level == Level::Critical;
    let summary = if critical {
        "Battery critically low"
    } else {
        "Battery low"
    };
    Incoming {
        id: ID,
        app: "Battery".into(),
        summary: summary.into(),
        body: format!("{percent}% left. Plug in soon."),
        urgency: if critical { 2 } else { 1 },
        has_default_action: false,
        // The first warning fades; the critical one waits to be seen.
        timeout: if critical { 0 } else { 10_000 },
    }
}

/// Checks now and then, warning once each time a lower level is reached.
pub fn watch(cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut warned = Level::Fine;
        loop {
            let battery = cx
                .background_executor()
                .spawn(async { sys::battery() })
                .await;
            if let Some(battery) = battery {
                let limits = &config::get().battery;
                let discharging = battery.state == "discharging";
                let now = level(battery.percent, discharging, limits.low, limits.critical);
                if now > warned {
                    cx.update(|cx| show(warning(now, battery.percent), cx));
                    warned = now;
                } else if !discharging {
                    // Plugged in, so take the warning away and start over.
                    if warned != Level::Fine {
                        cx.update(|cx| close(ID, CLOSED, cx));
                    }
                    warned = Level::Fine;
                }
            }
            cx.background_executor().timer(CHECK_EVERY).await;
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert_eq!(level(31, true, 30, 15), Level::Fine);
        assert_eq!(level(30, true, 30, 15), Level::Low);
        assert_eq!(level(15, true, 30, 15), Level::Critical);
        assert_eq!(level(5, false, 30, 15), Level::Fine);
    }
}
