//! What is using the battery. Linux does not report power per app, so CPU time
//! stands in for it.

use std::{collections::HashMap, fs, time::Instant};

use gpui::{Div, div, prelude::*, px};

use super::widgets;
use crate::sys;

/// Kernel clock ticks per second, as used in `/proc`.
const TICKS: f32 = 100.0;
const ROWS: usize = 6;

/// CPU ticks used so far by each process, with its name.
type Sample = HashMap<u32, (String, u64)>;

#[derive(Default, Clone)]
pub struct Info {
    /// For example "47%, charging".
    pub battery: String,
    /// App name and percent of one core, busiest first. `None` until measured.
    pub apps: Option<Vec<(String, f32)>>,
}

fn parse(stat: &str) -> Option<(String, u64)> {
    // The name is in parentheses and may itself contain spaces or parentheses.
    let (start, end) = (stat.find('(')?, stat.rfind(')')?);
    let name = stat.get(start + 1..end)?.to_string();
    let mut fields = stat[end + 1..].split_whitespace().skip(11);
    let user: u64 = fields.next()?.parse().ok()?;
    let system: u64 = fields.next()?.parse().ok()?;
    Some((name, user + system))
}

fn sample() -> Sample {
    let Ok(entries) = fs::read_dir("/proc") else {
        return Sample::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            let stat = fs::read_to_string(entry.path().join("stat")).ok()?;
            Some((pid, parse(&stat)?))
        })
        .collect()
}

/// Processes of the same name are added together.
fn busiest(before: &Sample, after: &Sample, seconds: f32) -> Vec<(String, f32)> {
    let mut totals: HashMap<&str, u64> = HashMap::new();
    for (pid, (name, ticks)) in after {
        if let Some((_, earlier)) = before.get(pid) {
            *totals.entry(name).or_default() += ticks.saturating_sub(*earlier);
        }
    }
    let mut apps: Vec<(String, f32)> = totals
        .into_iter()
        .map(|(name, ticks)| (name.to_string(), ticks as f32 / TICKS / seconds * 100.0))
        .filter(|(_, percent)| *percent >= 0.5)
        .collect();
    apps.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    apps.truncate(ROWS);
    apps
}

/// The previous sample and when it was taken.
#[derive(Default)]
pub struct State(Option<(Sample, Instant)>);

pub fn read(previous: &mut State) -> Info {
    let now = sample();
    let apps = previous
        .0
        .as_ref()
        .map(|(before, at)| busiest(before, &now, at.elapsed().as_secs_f32()));
    previous.0 = Some((now, Instant::now()));
    let battery = match sys::battery() {
        Some(b) => format!("{}%, {}", b.percent, b.state),
        None => "No battery".to_string(),
    };
    Info { battery, apps }
}

pub fn view(info: &Info) -> Div {
    let note = |text| widgets::note(text).h(px(20.));
    let list = widgets::column()
        .child(div().h(px(22.)).child(format!("Battery {}", info.battery)))
        .child(note("Using the most CPU").pt(px(4.)));
    match &info.apps {
        None => list.child(note("Measuring...")),
        Some(apps) if apps.is_empty() => list.child(note("Nothing much")),
        Some(apps) => list.children(
            apps.iter()
                .map(|(name, percent)| widgets::spread(name, format!("{percent:.0}%"))),
        ),
    }
}
