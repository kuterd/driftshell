//! Live system figures: processor, memory, disk and the heaviest processes.

use std::{fs, thread};

use gpui::{Div, div, prelude::*, px, relative, rgba};

use super::widgets;
use crate::{sys, theme};

#[derive(Default, Clone)]
pub struct Info {
    /// Label, fraction used, and the text beside the meter.
    pub meters: Vec<(&'static str, f32, String)>,
    pub lines: Vec<(&'static str, String)>,
    pub processes: Vec<(String, u64)>,
}

/// Total and idle CPU time at the previous reading.
pub struct State(u64, u64);

impl State {
    pub fn new() -> Self {
        let (total, idle) = cpu_times();
        State(total, idle)
    }
}

/// Total and idle CPU time since boot.
fn cpu_times() -> (u64, u64) {
    let stat = fs::read_to_string("/proc/stat").unwrap_or_default();
    let fields: Vec<u64> = stat
        .lines()
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .skip(1)
        .take(8)
        .filter_map(|f| f.parse().ok())
        .collect();
    let idle = fields.get(3).unwrap_or(&0) + fields.get(4).unwrap_or(&0);
    (fields.iter().sum(), idle)
}

pub fn read(previous: &mut State) -> Info {
    let mut info = Info::default();

    let now = cpu_times();
    let total = now.0.saturating_sub(previous.0).max(1);
    let busy = total.saturating_sub(now.1.saturating_sub(previous.1));
    *previous = State(now.0, now.1);
    let cpu = busy as f32 / total as f32;
    let cores = thread::available_parallelism().map_or(1, |n| n.get());
    info.meters
        .push(("CPU", cpu, format!("{:.0}% of {cores} cores", cpu * 100.0)));

    let meminfo = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kib = |key: &str| -> f32 {
        meminfo
            .lines()
            .find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse().ok())
            .unwrap_or(0.0)
    };
    let gib = 1048576.0;
    for (label, total, free) in [
        ("Memory", kib("MemTotal:"), kib("MemAvailable:")),
        ("Swap", kib("SwapTotal:"), kib("SwapFree:")),
    ] {
        if total > 0.0 {
            let used = total - free;
            let text = format!("{:.1} / {:.1} GiB", used / gib, total / gib);
            info.meters.push((label, used / total, text));
        }
    }

    let disk = sys::output("df", &["-h", "/"]).unwrap_or_default();
    if let Some(line) = disk.lines().nth(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() > 4 {
            let used = f[4].trim_end_matches('%').parse().unwrap_or(0.0_f32) / 100.0;
            info.meters
                .push(("Disk", used, format!("{} / {}", f[2], f[1])));
        }
    }

    let load = fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let load: Vec<&str> = load.split_whitespace().take(3).collect();
    info.lines.push(("Load", load.join("  ")));

    let uptime = fs::read_to_string("/proc/uptime").unwrap_or_default();
    let minutes = uptime
        .split('.')
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0)
        / 60;
    let text = format!(
        "{}d {}h {}m",
        minutes / 1440,
        minutes % 1440 / 60,
        minutes % 60
    );
    info.lines.push(("Uptime", text));

    info.processes = sys::output("ps", &["-eo", "rss=,comm=", "--sort=-rss"])
        .unwrap_or_default()
        .lines()
        .take(4)
        .filter_map(|line| {
            let (rss, name) = line.trim().split_once(' ')?;
            Some((name.trim().to_string(), rss.parse::<u64>().ok()? / 1024))
        })
        .collect();
    info
}

fn meter(used: f32) -> Div {
    div()
        .w(px(90.))
        .h(px(6.))
        .mr(px(10.))
        .rounded_full()
        .bg(rgba(theme::alpha(theme::overlay(), 0x14)))
        .child(
            div()
                .h_full()
                .w(relative(used.clamp(0., 1.)))
                .rounded_full()
                .bg(rgba(theme::accent())),
        )
}

pub fn view(info: &Info) -> Div {
    let label = |text: &'static str| widgets::note(text).w(px(64.));
    let meters = info.meters.iter().map(|(name, used, text)| {
        div()
            .flex()
            .items_center()
            .h(px(22.))
            .child(label(name))
            .child(meter(*used))
            .child(text.clone())
    });
    let lines = info.lines.iter().map(|(name, text)| {
        div()
            .flex()
            .h(px(22.))
            .child(label(name))
            .child(text.clone())
    });
    let processes = info
        .processes
        .iter()
        .map(|(name, mib)| widgets::spread(name, format!("{mib} MiB")));
    widgets::column()
        .children(meters)
        .children(lines)
        .child(widgets::note("Top memory").pt(px(8.)))
        .children(processes)
}
