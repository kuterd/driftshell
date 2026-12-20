//! Animated ASCII wallpaper: a slice through 3D Perlin noise that moves along
//! the Z axis when `wallpaperctl` asks it to. Set up in driftshell's
//! `wallpaper.toml`.

#[path = "../../config.rs"]
mod config;
mod control;
mod motion;
mod noise;
#[path = "../../supervisor.rs"]
mod supervisor;

use std::{
    env,
    process::Command,
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, Context, Entity, FontId, FontWeight, GlyphId, Hsla, Pixels, Size, TextRun, Window,
    WindowBounds, WindowKind, WindowOptions, canvas, div, fill, font, layer_shell::*, point,
    prelude::*, px, rgba,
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
/// Upper limit of each band of noise. The first is left blank and the others
/// take the configured characters and colors in turn.
const BANDS: [f32; 9] = [
    -0.30,
    -0.18,
    -0.08,
    0.02,
    0.11,
    0.19,
    0.27,
    0.35,
    f32::INFINITY,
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
    let settings = config::wallpaper();
    let mut face = font(settings.font.clone());
    face.weight = FontWeight::NORMAL;
    let drawn = settings.characters.chars().zip(settings.colors).map(Some);
    std::iter::once(None)
        .chain(drawn)
        .map(|band| {
            let (character, color) = band?;
            let color: Hsla = rgba(color.0).into();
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
            // Zero asks for the configured length.
            let length = if length.is_zero() {
                Duration::from_secs_f32(config::wallpaper().burst_seconds.clamp(0.1, 60.))
            } else {
                length
            };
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
                    let background = config::wallpaper().background;
                    window.paint_quad(fill(bounds, rgba(background.0)));
                    let glyphs = glyphs(window);
                    let columns = (f32::from(bounds.size.width) / CELL_W).ceil() as usize;
                    let rows = (f32::from(bounds.size.height) / CELL_H).ceil() as usize;
                    for row in 0..rows {
                        for column in 0..columns {
                            let (x, y) = (column as f32 * CELL_W, row as f32 * CELL_H);
                            let n = GAIN * perlin.fractal(x * SCALE, y * SCALE, z);
                            let band = BANDS.iter().position(|limit| n < *limit);
                            let Some(Some(glyph)) = band.and_then(|b| glyphs.get(b).copied())
                            else {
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
    let wallpaper = config::wallpaper();
    Settings {
        seed: wallpaper.seed,
        speed: wallpaper.speed,
        fps: wallpaper.fps.clamp(1., 60.),
    }
}

fn main() {
    if !env::args().any(|arg| arg == supervisor::UI_FLAG) {
        if let Err(error) = supervisor::run(config::wallpaper_stamp) {
            eprintln!("wallpaper: {error}");
        }
        return;
    }
    let settings = settings();
    if let Some(error) = config::wallpaper_error() {
        // driftshell shows it.
        let args = ["-a", "wallpaper", "Settings not applied", error];
        if let Err(error) = Command::new("notify-send").args(args).status() {
            eprintln!("wallpaper: notify-send: {error}");
        }
    }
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
