//! Colors (as 0xRRGGBBAA) and measurements shared by everything that draws.

pub const FONT: &str = "JetBrains Mono";
pub const ICON_FONT: &str = "Font Awesome 7 Free";

pub const BAR_HEIGHT: f32 = 34.;
pub const BAR_TOP: f32 = 4.;
/// Space between the bar, or a panel, and the sides of the screen.
pub const SCREEN_MARGIN: f32 = 10.;

/// Background of the bar's buttons.
pub const PILL: u32 = 0x181825e6;
pub const PANEL: u32 = 0x181825f2;
pub const OUTLINE: u32 = 0xffffff1f;
pub const FAINT: u32 = 0xffffff14;
pub const HOVER: u32 = 0x313244ff;

pub const TEXT: u32 = 0xcdd6f4ff;
pub const BRIGHT_SUBTEXT: u32 = 0xbac2deff;
pub const SUBTEXT: u32 = 0xa6adc8ff;
pub const DIM: u32 = 0x7f849cff;
pub const MUTED: u32 = 0x6c7086ff;
pub const DARK: u32 = 0x11111bff;

pub const BLUE: u32 = 0x89b4faff;
pub const BLUE_HOVER: u32 = 0xb4d0fbff;
pub const LAVENDER: u32 = 0xb4befeff;
pub const MAUVE: u32 = 0xcba6f7ff;
pub const TEAL: u32 = 0x94e2d5ff;
pub const GREEN: u32 = 0xa6e3a1ff;
pub const YELLOW: u32 = 0xf9e2afff;
pub const PEACH: u32 = 0xfab387ff;
pub const RED: u32 = 0xf38ba8ff;
