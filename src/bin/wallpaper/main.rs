//! Animated ASCII wallpaper: a slice through 3D Perlin noise that moves along
//! the Z axis when `wallpaperctl` asks it to.
//! Usage: `wallpaper [--seed N] [--speed Z] [--fps N]`

mod control;
mod motion;
mod noise;
#[path = "../../supervisor.rs"]
mod supervisor;

use std::{
    env,
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, Context, Entity, FontId, FontWeight, GlyphId, Hsla, Pixels, Size, TextRun, Window,
    WindowBounds, WindowKind, WindowOptions, canvas, div, fill, font, layer_shell::*, point,
    prelude::*, px, rgb,
};
use gpui_platform::application;
use motion::Motion;
use noise::Perlin;

const CELL_W: f32 = 9.;
const CELL_H: f32 = 15.;
const FONT_SIZE: f32 = 12.;
/// Noise units spanned by one logical pixel.
const SCALE: f32 = 1. / 280.;
/// Gives the 3D noise the same spread as the 2D noise the bands were chosen for.
const GAIN: f32 = 1.11;
const BACKGROUND: u32 = 0x11111b;

/// Upper limit, character and color. `None` leaves the background showing.
const BANDS: [(f32, Option<(char, u32)>); 9] = [
    (-0.30, None),
    (-0.18, Some(('·', 0x313244))),
    (-0.08, Some((':', 0x45475a))),
    (0.02, Some(('-', 0x4a5578))),
    (0.11, Some(('=', 0x56689a))),
    (0.19, Some(('+', 0x6b86c0))),
    (0.27, Some(('*', 0x89b4fa))),
    (0.35, Some(('#', 0xb4befe))),
    (f32::INFINITY, Some(('@', 0xcba6f7))),
];

#[derive(Clone, Copy)]
struct Settings {
    seed: u64,
    /// Noise units per second along Z.
    speed: f32,
    fps: f32,
}

#[derive(Clone, Copy)]
struct Glyph {
    font: FontId,
    id: GlyphId,
    /// Offset that centres the character in its cell.
    offset: (Pixels, Pixels),
    color: Hsla,
}

/// Shapes each band's character once; frames then only place the glyphs.
fn glyphs(window: &mut Window) -> Vec<Option<Glyph>> {
    let mut face = font("JetBrains Mono");
    face.weight = FontWeight::NORMAL;
    BANDS
        .iter()
        .map(|(_, band)| {
            let (character, color) = (*band)?;
            let color: Hsla = rgb(color).into();
            let text = character.to_string();
            let run = TextRun {
                len: text.len(),
                font: face.clone(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window
                .text_system()
                .shape_line(text.into(), px(FONT_SIZE), &[run], None);
            let shaped = line.runs.first()?;
            Some(Glyph {
                font: shaped.font_id,
                id: shaped.glyphs.iter().next()?.id,
                offset: ((px(CELL_W) - line.width) / 2., px(CELL_H * 0.73)),
                color,
            })
        })
        .collect()
}

struct Wallpaper {
    settings: Settings,
    /// Shared, so that every display moves together.
    motion: Entity<Motion>,
}

impl Wallpaper {
    fn new(settings: Settings, motion: Entity<Motion>, cx: &mut Context<Self>) -> Self {
        cx.observe(&motion, |_, _, cx| cx.notify()).detach();
        Wallpaper { settings, motion }
    }
}

/// Waits for requests, and draws frames only while a burst lasts.
fn animate_on_request(settings: Settings, motion: Entity<Motion>, cx: &mut App) {
    let listener = match control::listen() {
        Ok(listener) => listener,
        Err(error) => return eprintln!("wallpaper: cannot open the control socket: {error}"),
    };
    let frame = Duration::from_secs_f32(1. / settings.fps);
    cx.spawn(async move |cx| {
        let mut listener = listener;
        loop {
            let (request, back) = cx
                .background_executor()
                .spawn(async move { (control::receive(&listener), listener) })
                .await;
            listener = back;
            let Some(length) = request else { continue };
            let already_moving = cx.update(|cx| {
                motion.update(cx, |motion, _| {
                    let moving = motion.moving();
                    motion.trigger(Instant::now(), length);
                    moving
                })
            });
            if already_moving {
                continue;
            }
            // A separate task, so that requests are still read while moving.
            let motion = motion.clone();
            cx.spawn(async move |cx| {
                loop {
                    cx.background_executor().timer(frame).await;
                    let moving = cx.update(|cx| {
                        motion.update(cx, |motion, cx| {
                            motion.step(Instant::now(), settings.speed);
                            cx.notify();
                            motion.moving()
                        })
                    });
                    if !moving {
                        break;
                    }
                }
            })
            .detach();
        }
    })
    .detach();
}

impl Render for Wallpaper {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let z = self.motion.read(cx).z as f32;
        let perlin = Perlin::new(self.settings.seed);

        div().size_full().child(
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    window.paint_quad(fill(bounds, rgb(BACKGROUND)));
                    let glyphs = glyphs(window);
                    let columns = (f32::from(bounds.size.width) / CELL_W).ceil() as usize;
                    let rows = (f32::from(bounds.size.height) / CELL_H).ceil() as usize;
                    for row in 0..rows {
                        for column in 0..columns {
                            let (x, y) = (column as f32 * CELL_W, row as f32 * CELL_H);
                            let n = GAIN * perlin.fractal(x * SCALE, y * SCALE, z);
                            let band = BANDS.iter().position(|(limit, _)| n < *limit);
                            let Some(Some(glyph)) = band.map(|b| glyphs[b]) else {
                                continue;
                            };
                            let origin = bounds.origin
                                + point(px(x) + glyph.offset.0, px(y) + glyph.offset.1);
                            let _ = window.paint_glyph(
                                origin,
                                glyph.font,
                                glyph.id,
                                px(FONT_SIZE),
                                glyph.color,
                            );
                        }
                    }
                },
            )
            .size_full(),
        )
    }
}

fn settings() -> Settings {
    let args: Vec<String> = env::args().collect();
    let value = |flag: &str, default: f32| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1)?.parse().ok())
            .unwrap_or(default)
    };
    Settings {
        seed: value("--seed", 7.) as u64,
        speed: value("--speed", 0.2),
        fps: value("--fps", 30.).clamp(1., 60.),
    }
}

fn main() {
    if !env::args().any(|arg| arg == supervisor::UI_FLAG) {
        if let Err(error) = supervisor::run() {
            eprintln!("wallpaper: {error}");
        }
        return;
    }
    let settings = settings();
    application().run(move |cx: &mut App| {
        let motion = cx.new(|_| Motion::default());
        animate_on_request(settings, motion.clone(), cx);
        for display in cx.displays() {
            let size = display.bounds().size;
            cx.open_window(
                WindowOptions {
                    titlebar: None,
                    display_id: Some(display.id()),
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: Size::new(size.width, size.height),
                    })),
                    app_id: Some("wallpaper".to_string()),
                    kind: WindowKind::LayerShell(LayerShellOptions {
                        namespace: "wallpaper".to_string(),
                        layer: Layer::Background,
                        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                        // Cover the whole screen, including behind the bar.
                        exclusive_zone: Some(px(-1.)),
                        keyboard_interactivity: KeyboardInteractivity::None,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                {
                    let motion = motion.clone();
                    move |_, cx| cx.new(|cx| Wallpaper::new(settings, motion, cx))
                },
            )
            .detach_and_log_err(cx);
        }
    });
}
