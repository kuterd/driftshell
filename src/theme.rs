//! How things look: colors and fonts from the settings, and fixed measurements.

use crate::config;

pub const ICON_FONT: &str = "Font Awesome 7 Free";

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
