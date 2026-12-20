//! What is using the battery. Linux does not report power per app, so CPU time
//! stands in for it.

use std::{collections::HashMap, fs};

/// Kernel clock ticks per second, as used in `/proc`.
const TICKS: f32 = 100.0;
const ROWS: usize = 6;

/// CPU ticks used so far by each process, with its name.
pub type Sample = HashMap<u32, (String, u64)>;

#[derive(Default, Clone)]
pub struct Power {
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

pub fn sample() -> Sample {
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

fn battery() -> String {
    let supplies = fs::read_dir("/sys/class/power_supply").into_iter().flatten();
    for entry in supplies.flatten() {
        let read = |name: &str| fs::read_to_string(entry.path().join(name)).unwrap_or_default();
        if read("type").trim() == "Battery" && read("scope").trim() != "Device" {
            let state = read("status").trim().to_lowercase();
            return format!("{}%, {state}", read("capacity").trim());
        }
    }
    "No battery".to_string()
}

/// Measures against an earlier sample taken `seconds` ago.
pub fn read(before: Option<(&Sample, f32)>, now: &Sample) -> Power {
    Power {
        battery: battery(),
        apps: before.map(|(before, seconds)| busiest(before, now, seconds)),
    }
}
