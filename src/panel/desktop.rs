//! Installed applications, read from desktop entries.

use std::{
    collections::{HashMap, HashSet},
    env, fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::{config, sys};

pub struct App {
    id: String,
    pub name: String,
    pub icon: Option<PathBuf>,
    /// Extra text that the search also looks at.
    pub keywords: String,
    exec: String,
    terminal: bool,
}

fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_default())
}

/// XDG data directories, the user's own first so that it overrides the system.
fn data_dirs() -> Vec<PathBuf> {
    let user = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/share"));
    let system = env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    std::iter::once(user)
        .chain(system.split(':').map(PathBuf::from))
        .collect()
}

pub fn find_icon(name: &str) -> Option<PathBuf> {
    if name.starts_with('/') {
        return Path::new(name).exists().then(|| name.into());
    }
    const SIZES: [&str; 7] = [
        "scalable", "64x64", "48x48", "128x128", "256x256", "32x32", "512x512",
    ];
    for dir in data_dirs() {
        for theme in ["hicolor", "Adwaita", "breeze"] {
            for size in SIZES {
                for kind in ["apps", "status", "devices"] {
                    for ext in ["svg", "png"] {
                        let file = format!("icons/{theme}/{size}/{kind}/{name}.{ext}");
                        let path = dir.join(file);
                        if path.exists() {
                            return Some(path);
                        }
                    }
                }
            }
        }
    }
    ["svg", "png"]
        .iter()
        .map(|ext| PathBuf::from(format!("/usr/share/pixmaps/{name}.{ext}")))
        .find(|path| path.exists())
}

fn parse(id: String, text: &str) -> Option<App> {
    let mut fields = HashMap::new();
    let mut in_entry = false;
    for line in text.lines() {
        if line.starts_with('[') {
            in_entry = line.trim() == "[Desktop Entry]";
        } else if in_entry && let Some((key, value)) = line.split_once('=') {
            fields.insert(key.trim(), value.trim());
        }
    }
    let get = |key: &str| fields.get(key).copied().unwrap_or_default();

    let desktop = env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "Hyprland".into());
    let listed = |list: &str| list.split(';').any(|d| desktop.split(':').any(|c| c == d));
    let hidden = get("Type") != "Application"
        || get("NoDisplay") == "true"
        || get("Hidden") == "true"
        || (!get("OnlyShowIn").is_empty() && !listed(get("OnlyShowIn")))
        || listed(get("NotShowIn"));
    if hidden || get("Name").is_empty() || get("Exec").is_empty() {
        return None;
    }

    // Drop field codes such as %U; there are never files to pass.
    let exec = get("Exec")
        .split_whitespace()
        .filter(|word| !(word.len() == 2 && word.starts_with('%')))
        .collect::<Vec<_>>()
        .join(" ");

    Some(App {
        id,
        name: get("Name").to_string(),
        icon: find_icon(get("Icon")),
        keywords: format!("{} {}", get("GenericName"), get("Keywords")),
        exec,
        terminal: get("Terminal") == "true",
    })
}

fn history_path() -> PathBuf {
    env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".cache"))
        .join("launcher-history")
}

/// How many times each app has been launched.
fn history() -> HashMap<String, u32> {
    fs::read_to_string(history_path())
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (count, id) = line.split_once(' ')?;
            Some((id.to_string(), count.parse().ok()?))
        })
        .collect()
}

/// All apps, most often launched first and then by name.
pub fn load() -> Vec<App> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for dir in data_dirs() {
        let Ok(entries) = fs::read_dir(dir.join("applications")) else {
            continue;
        };
        for path in entries.flatten().map(|e| e.path()) {
            if path.extension().is_none_or(|ext| ext != "desktop") {
                continue;
            }
            let id = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(app) = fs::read_to_string(&path).ok().and_then(|t| parse(id, &t)) {
                apps.push(app);
            }
        }
    }
    let counts = history();
    apps.sort_by_key(|app| {
        let count = counts.get(&app.id).copied().unwrap_or(0);
        (std::cmp::Reverse(count), app.name.to_lowercase())
    });
    apps
}

impl App {
    pub fn launch(&self) {
        let mut command = if self.terminal {
            let terminal = sys::terminal(config::get().bar.terminal.as_deref());
            let mut c = Command::new(&terminal);
            c.args(sys::run_in_terminal(&terminal));
            c.args(["sh", "-c", &self.exec]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", &self.exec]);
            c
        };
        // Its own process group, so it outlives the launcher.
        let started = command
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match started {
            // Collect its exit status, as the launcher keeps running.
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(error) => return eprintln!("launcher: {}: {error}", self.name),
        }
        let mut counts = history();
        *counts.entry(self.id.clone()).or_default() += 1;
        let text: String = counts.iter().map(|(id, n)| format!("{n} {id}\n")).collect();
        let path = history_path();
        let _ = path.parent().map(fs::create_dir_all);
        let _ = fs::write(path, text);
    }
}

/// Lower is better; `None` means no match. Matches the query's letters in order.
pub fn score(app: &App, query: &str) -> Option<u32> {
    let query = query.to_lowercase();
    let name = app.name.to_lowercase();
    if name.starts_with(&query) {
        return Some(0);
    }
    if name.contains(&query) {
        return Some(1);
    }
    if app.keywords.to_lowercase().contains(&query) {
        return Some(2);
    }
    let mut letters = name.chars();
    query.chars().all(|q| letters.any(|c| c == q)).then_some(3)
}
