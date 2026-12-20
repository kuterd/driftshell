//! How things look: colors and fonts from the settings, and fixed measurements.

use std::sync::OnceLock;

use crate::config;

static ICON_FONTS: OnceLock<(String, String)> = OnceLock::new();

/// Picks the newest Font Awesome that is installed; distributions differ.
pub fn find_icon_fonts(installed: &[String]) {
    let find = |kind: &str| {
        ["7", "6", "5"]
            .iter()
            .flat_map(|v| {
                [
                    format!("Font Awesome {v} {kind}"),
                    format!("Font Awesome {v} {kind} Solid"),
                ]
            })
            .find(|name| installed.contains(name))
            .unwrap_or_else(|| format!("Font Awesome 7 {kind}"))
    };
    let _ = ICON_FONTS.set((find("Free"), find("Brands")));
}

pub fn icon_font() -> &'static str {
    ICON_FONTS.get().map_or("Font Awesome 7 Free", |f| &f.0)
}

/// Logos, Bluetooth's among them, are in a font of their own.
pub fn brand_font() -> &'static str {
    ICON_FONTS.get().map_or("Font Awesome 7 Brands", |f| &f.1)
}

pub const BAR_HEIGHT: f32 = 34.;
pub const BAR_TOP: f32 = 4.;
/// Space between the bar, or a panel, and the sides of the screen.
pub const SCREEN_MARGIN: f32 = 10.;

pub fn font() -> &'static str {
    &config::get().font
}

/// Every color the shell draws with, each as 0xRRGGBBAA.
macro_rules! colors {
    ($($name:ident)*) => {
        $(pub fn $name() -> u32 {
            config::get().colors.$name.0
        })*
    };
}

colors! {
    background foreground bright_subtext subtext dim muted surface surface_dim dark
    accent accent_hover overlay red peach yellow green teal mauve lavender
}

/// The same color, more or less see-through.
pub fn alpha(color: u32, alpha: u8) -> u32 {
    color & 0xffff_ff00 | u32::from(alpha)
}
