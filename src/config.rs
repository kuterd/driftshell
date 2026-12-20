//! Settings, read once at start: the chosen theme, then the user's own file on
//! top of it. The supervisor restarts the program when either changes.
// Shared by several programs, each of which reads only part of it.
#![allow(dead_code)]

use std::{env, fs, path::PathBuf, sync::OnceLock, time::SystemTime};

use serde::{Deserialize, Deserializer, de::Error};
use toml::{Table, Value};

const BUILT_IN: [(&str, &str); 3] = [
    ("mocha", include_str!("../themes/mocha.toml")),
    ("gruvbox", include_str!("../themes/gruvbox.toml")),
    ("nord", include_str!("../themes/nord.toml")),
];

/// A color as 0xRRGGBBAA, written "#rrggbb" or "#rrggbbaa".
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub u32);

impl Color {
    fn parse(text: &str) -> Option<Color> {
        let hex = text.strip_prefix('#')?;
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(hex, 16).ok()?;
        match hex.len() {
            6 => Some(Color(value << 8 | 0xff)),
            8 => Some(Color(value)),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Color::parse(&text)
            .ok_or_else(|| D::Error::custom(format!("\"{text}\" is not a color like #89b4fa")))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Colors {
    pub background: Color,
    pub foreground: Color,
    pub bright_subtext: Color,
    pub subtext: Color,
    pub dim: Color,
    pub muted: Color,
    pub surface: Color,
    pub surface_dim: Color,
    pub dark: Color,
    pub accent: Color,
    pub accent_hover: Color,
    /// Laid faintly over the background for outlines and tracks.
    pub overlay: Color,
    pub red: Color,
    pub peach: Color,
    pub yellow: Color,
    pub green: Color,
    pub teal: Color,
    pub mauve: Color,
    pub lavender: Color,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bar {
    pub terminal: String,
    pub hover_delay_ms: u64,
}

impl Default for Bar {
    fn default() -> Self {
        Bar {
            terminal: "terminator".into(),
            hover_delay_ms: 250,
        }
    }
}

/// Percentages at which the battery is warned about, and colored in the bar.
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Battery {
    pub low: u32,
    pub critical: u32,
}

impl Default for Battery {
    fn default() -> Self {
        Battery {
            low: 30,
            critical: 15,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wallpaper {
    pub background: Color,
    pub colors: [Color; 8],
    #[serde(default = "default_characters")]
    pub characters: String,
    #[serde(default = "default_speed")]
    pub speed: f32,
    #[serde(default = "default_burst")]
    pub burst_seconds: f32,
    #[serde(default = "default_fps")]
    pub fps: f32,
    #[serde(default = "default_seed")]
    pub seed: u64,
}

fn default_characters() -> String {
    "·:-=+*#@".into()
}
fn default_speed() -> f32 {
    0.2
}
fn default_burst() -> f32 {
    0.8
}
fn default_fps() -> f32 {
    30.
}
fn default_seed() -> u64 {
    7
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(rename = "theme")]
    _theme: Option<String>,
    #[serde(default = "default_font")]
    pub font: String,
    pub colors: Colors,
    #[serde(default)]
    pub bar: Bar,
    #[serde(default)]
    pub battery: Battery,
    pub wallpaper: Wallpaper,
}

fn default_font() -> String {
    "JetBrains Mono".into()
}

fn directory() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".config"))
        .join("driftshell")
}

/// Puts `over` on top of `base`, table by table.
fn merge(base: &mut Table, over: Table) {
    for (key, value) in over {
        match (base.get_mut(&key), value) {
            (Some(Value::Table(base)), Value::Table(over)) => merge(base, over),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

fn built_in(name: &str) -> Option<&'static str> {
    BUILT_IN.iter().find(|(n, _)| *n == name).map(|(_, t)| *t)
}

/// Builds the configuration from the user's file and a way to find themes.
fn build(user: &str, theme_file: impl Fn(&str) -> Option<String>) -> Result<Config, String> {
    let parse = |text: &str| text.parse::<Table>().map_err(|e| e.to_string());
    let user = parse(user)?;
    let name = user.get("theme").and_then(Value::as_str).unwrap_or("mocha");
    let theme = theme_file(name)
        .or_else(|| built_in(name).map(String::from))
        .ok_or_else(|| format!("there is no theme called \"{name}\""))?;
    // Mocha first, so that a theme may leave things out.
    let mut merged = parse(built_in("mocha").unwrap_or_default())?;
    merge(&mut merged, parse(&theme)?);
    merge(&mut merged, user);
    merged.try_into().map_err(|e| e.to_string())
}

struct Loaded {
    config: Config,
    error: Option<String>,
}

fn loaded() -> &'static Loaded {
    static LOADED: OnceLock<Loaded> = OnceLock::new();
    LOADED.get_or_init(|| {
        let user = fs::read_to_string(directory().join("config.toml")).unwrap_or_default();
        let theme_file =
            |name: &str| fs::read_to_string(directory().join(format!("themes/{name}.toml"))).ok();
        match build(&user, theme_file) {
            Ok(config) => Loaded {
                config,
                error: None,
            },
            // A typo must not leave the desktop without a bar.
            Err(error) => {
                eprintln!("config: {error}");
                Loaded {
                    config: build("", |_| None).expect("the built-in theme is valid"),
                    error: Some(error),
                }
            }
        }
    })
}

pub fn get() -> &'static Config {
    &loaded().config
}

/// What is wrong with the user's settings, if they could not be used.
pub fn error() -> Option<&'static str> {
    loaded().error.as_deref()
}

/// Changes whenever the settings or a theme file do.
pub fn stamp() -> Vec<(PathBuf, SystemTime)> {
    let themes = fs::read_dir(directory().join("themes"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path());
    let mut files: Vec<_> = std::iter::once(directory().join("config.toml"))
        .chain(themes)
        .filter_map(|path| {
            let modified = fs::metadata(&path).ok()?.modified().ok()?;
            Some((path, modified))
        })
        .collect();
    files.sort();
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_theme_loads() {
        for (name, _) in BUILT_IN {
            let user = format!("theme = \"{name}\"");
            build(&user, |_| None).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        let example = include_str!("../config.example.toml");
        build(example, |_| None).unwrap();
    }

    #[test]
    fn the_users_file_overrides_the_theme() {
        let user = "theme = \"nord\"\n[colors]\naccent = \"#ff000080\"";
        let config = build(user, |_| None).unwrap();
        assert_eq!(config.colors.accent, Color(0xff000080));
        assert_eq!(config.colors.background, Color(0x2e3440ff));
    }

    #[test]
    fn mistakes_are_reported() {
        for user in [
            "theme = \"nope\"",
            "[colors]\naccent = \"blue\"",
            "[bar]\ntypo = 1",
        ] {
            assert!(build(user, |_| None).is_err(), "{user}");
        }
    }
}
