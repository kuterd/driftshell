//! Settings, read once at start: the chosen theme, then the user's own file on
//! top of it. The shell reads `config.toml` and the wallpaper `wallpaper.toml`.
//! The supervisor restarts a program when what it read changes.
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
#[serde(default, deny_unknown_fields)]
pub struct Clipboard {
    /// Whether to remember what is copied.
    pub enabled: bool,
    pub limit: usize,
}

impl Default for Clipboard {
    fn default() -> Self {
        Clipboard {
            enabled: true,
            limit: 50,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Lockin {
    /// Lengths on offer, in minutes.
    pub presets: Vec<u32>,
    /// Whether the countdown shows seconds too.
    pub seconds: bool,
}

impl Default for Lockin {
    fn default() -> Self {
        Lockin {
            presets: vec![15, 25],
            seconds: false,
        }
    }
}

/// A color for part of the bar: written out, or named after one of the theme's.
#[derive(Clone, Copy, Debug)]
pub enum Tint {
    Fixed(Color),
    Theme(fn(&Colors) -> Color),
}

impl Tint {
    fn parse(text: &str) -> Option<Tint> {
        if text.starts_with('#') {
            return Color::parse(text).map(Tint::Fixed);
        }
        macro_rules! named {
            ($($name:ident)*) => {
                match text {
                    $(stringify!($name) => Some(Tint::Theme(|colors| colors.$name)),)*
                    _ => None,
                }
            };
        }
        named! {
            foreground subtext muted accent red peach yellow green teal mauve lavender
        }
    }

    /// The color as 0xRRGGBBAA.
    pub fn rgba(self) -> u32 {
        match self {
            Tint::Fixed(color) => color.0,
            Tint::Theme(pick) => pick(&get().colors).0,
        }
    }
}

impl<'de> Deserialize<'de> for Tint {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Tint::parse(&text)
            .ok_or_else(|| D::Error::custom(format!("\"{text}\" is not #rrggbb or a theme color")))
    }
}

/// How one of the bar's own items looks, or whether it is there at all.
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Item {
    pub show: bool,
    /// A glyph to use instead of the usual one.
    pub icon: Option<String>,
    pub color: Option<Tint>,
    /// Text of the apps button.
    pub label: Option<String>,
}

impl Default for Item {
    fn default() -> Self {
        Item {
            show: true,
            icon: None,
            color: None,
            label: None,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Items {
    pub apps: Item,
    pub terminal: Item,
    pub bluetooth: Item,
    pub clipboard: Item,
    pub lockin: Item,
    pub workspaces: Item,
    pub title: Item,
    pub tray: Item,
    pub system: Item,
    pub network: Item,
    pub volume: Item,
    pub battery: Item,
    pub clock: Item,
}

#[derive(Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    #[default]
    Right,
}

/// A button of the user's own.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Button {
    /// Fixed text.
    pub text: Option<String>,
    /// A shell command whose first line of output is shown.
    pub command: Option<String>,
    pub icon: Option<String>,
    pub color: Option<Tint>,
    pub on_click: Option<String>,
    pub on_right_click: Option<String>,
    pub on_scroll_up: Option<String>,
    pub on_scroll_down: Option<String>,
    /// Seconds between runs of `command`.
    #[serde(default = "default_interval")]
    pub interval: u64,
    #[serde(default)]
    pub side: Side,
}

fn default_interval() -> u64 {
    5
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
    /// Left out, the first terminal found installed.
    pub terminal: Option<String>,
    pub hover_delay_ms: u64,
}

impl Default for Bar {
    fn default() -> Self {
        Bar {
            terminal: None,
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
    #[serde(rename = "theme")]
    _theme: Option<String>,
    #[serde(default = "default_font")]
    pub font: String,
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
    #[serde(default)]
    pub items: Items,
    #[serde(default)]
    pub clipboard: Clipboard,
    #[serde(default)]
    pub lockin: Lockin,
    #[serde(default, rename = "button")]
    pub buttons: Vec<Button>,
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

fn parse(text: &str) -> Result<Table, String> {
    text.parse().map_err(|e: toml::de::Error| e.to_string())
}

fn theme_name(settings: &Table) -> Option<&str> {
    settings.get("theme").and_then(Value::as_str)
}

/// A theme's colors. Mocha goes underneath, so that a theme may leave things out.
fn theme(name: &str, theme_file: impl Fn(&str) -> Option<String>) -> Result<Table, String> {
    let text = theme_file(name)
        .or_else(|| built_in(name).map(String::from))
        .ok_or_else(|| format!("there is no theme called \"{name}\""))?;
    let mut merged = parse(built_in("mocha").unwrap_or_default())?;
    merge(&mut merged, parse(&text)?);
    Ok(merged)
}

/// Builds the shell's settings from `config.toml`.
fn shell(user: &str, theme_file: impl Fn(&str) -> Option<String>) -> Result<Config, String> {
    let user = parse(user)?;
    let mut merged = theme(theme_name(&user).unwrap_or("mocha"), theme_file)?;
    // The wallpaper's colors are not the shell's business.
    merged.remove("wallpaper");
    merge(&mut merged, user);
    merged
        .try_into()
        .map_err(|e: toml::de::Error| e.to_string())
}

/// Builds the wallpaper's settings from `wallpaper.toml`. With no theme of its
/// own it takes the shell's.
fn paper(
    user: &str,
    shell_theme: Option<&str>,
    theme_file: impl Fn(&str) -> Option<String>,
) -> Result<Wallpaper, String> {
    let user = parse(user)?;
    let name = theme_name(&user).or(shell_theme).unwrap_or("mocha");
    let mut merged = match theme(name, theme_file)?.remove("wallpaper") {
        Some(Value::Table(table)) => table,
        _ => Table::new(),
    };
    merge(&mut merged, user);
    merged
        .try_into()
        .map_err(|e: toml::de::Error| e.to_string())
}

fn read(file: &str) -> String {
    fs::read_to_string(directory().join(file)).unwrap_or_default()
}

fn theme_file(name: &str) -> Option<String> {
    fs::read_to_string(directory().join(format!("themes/{name}.toml"))).ok()
}

fn shell_theme() -> Option<String> {
    let settings = parse(&read("config.toml")).ok()?;
    theme_name(&settings).map(String::from)
}

struct Loaded<T> {
    settings: T,
    error: Option<String>,
}

/// A typo must not leave the desktop without a bar or wallpaper, so fall back to
/// the defaults and keep the message.
fn or_default<T>(
    file: &str,
    built: Result<T, String>,
    default: impl FnOnce() -> Result<T, String>,
) -> Loaded<T> {
    match built {
        Ok(settings) => Loaded {
            settings,
            error: None,
        },
        Err(error) => {
            eprintln!("{file}: {error}");
            Loaded {
                settings: default().expect("the built-in theme is valid"),
                error: Some(format!("{file}: {error}")),
            }
        }
    }
}

fn loaded_shell() -> &'static Loaded<Config> {
    static LOADED: OnceLock<Loaded<Config>> = OnceLock::new();
    LOADED.get_or_init(|| {
        let built = shell(&read("config.toml"), theme_file);
        or_default("config.toml", built, || shell("", |_| None))
    })
}

fn loaded_wallpaper() -> &'static Loaded<Wallpaper> {
    static LOADED: OnceLock<Loaded<Wallpaper>> = OnceLock::new();
    LOADED.get_or_init(|| {
        let built = paper(
            &read("wallpaper.toml"),
            shell_theme().as_deref(),
            theme_file,
        );
        or_default("wallpaper.toml", built, || paper("", None, |_| None))
    })
}

pub fn get() -> &'static Config {
    &loaded_shell().settings
}

pub fn wallpaper() -> &'static Wallpaper {
    &loaded_wallpaper().settings
}

/// What is wrong with `config.toml`, if it could not be used.
pub fn error() -> Option<&'static str> {
    loaded_shell().error.as_deref()
}

/// What is wrong with `wallpaper.toml`, if it could not be used.
pub fn wallpaper_error() -> Option<&'static str> {
    loaded_wallpaper().error.as_deref()
}

/// Differs whenever a program's settings have changed.
#[derive(PartialEq)]
pub struct Stamp {
    files: Vec<(PathBuf, SystemTime)>,
    followed_theme: Option<String>,
}

fn stamp(file: &str, followed_theme: Option<String>) -> Stamp {
    let themes = fs::read_dir(directory().join("themes"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path());
    let mut files: Vec<_> = std::iter::once(directory().join(file))
        .chain(themes)
        .filter_map(|path| {
            let modified = fs::metadata(&path).ok()?.modified().ok()?;
            Some((path, modified))
        })
        .collect();
    files.sort();
    Stamp {
        files,
        followed_theme,
    }
}

pub fn shell_stamp() -> Stamp {
    stamp("config.toml", None)
}

/// The wallpaper also cares which theme the shell uses, but nothing else of it.
pub fn wallpaper_stamp() -> Stamp {
    stamp("wallpaper.toml", shell_theme())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_theme_loads() {
        for (name, _) in BUILT_IN {
            let user = format!("theme = \"{name}\"");
            shell(&user, |_| None).unwrap_or_else(|e| panic!("{name}: {e}"));
            paper(&user, None, |_| None).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        shell(include_str!("../config.example.toml"), |_| None).unwrap();
        let example = include_str!("../wallpaper.example.toml");
        paper(example, None, |_| None).unwrap();
    }

    #[test]
    fn the_users_file_overrides_the_theme() {
        let user = "theme = \"nord\"\n[colors]\naccent = \"#ff000080\"";
        let config = shell(user, |_| None).unwrap();
        assert_eq!(config.colors.accent, Color(0xff000080));
        assert_eq!(config.colors.background, Color(0x2e3440ff));
    }

    #[test]
    fn the_wallpaper_follows_the_shell_unless_told_otherwise() {
        let background = |user, shell| paper(user, shell, |_| None).unwrap().background;
        assert_eq!(background("", Some("nord")), Color(0x242933ff));
        assert_eq!(
            background("theme = \"gruvbox\"", Some("nord")),
            Color(0x1d2021ff)
        );
    }

    #[test]
    fn items_and_buttons_are_read() {
        let user = "[items.clock]\nshow = false\n[[button]]\ntext = \"hi\"\ncolor = \"teal\"";
        let config = shell(user, |_| None).unwrap();
        assert!(!config.items.clock.show && config.items.apps.show);
        assert_eq!(config.buttons.len(), 1);
        assert_eq!(config.buttons[0].interval, 5);
    }

    #[test]
    fn mistakes_are_reported() {
        for user in [
            "theme = \"nope\"",
            "[colors]\naccent = \"blue\"",
            "[bar]\ntypo = 1",
            "[items.clok]\nshow = false",
            "[[button]]\ncolor = \"blue\"",
        ] {
            assert!(shell(user, |_| None).is_err(), "{user}");
        }
        assert!(paper("typo = 1", None, |_| None).is_err());
    }
}
