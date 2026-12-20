//! The volume slider.

use std::{cell::Cell, rc::Rc, sync::mpsc, thread};

use gpui::{
    App, Bounds, Context, Div, Global, MouseButton, Pixels, canvas, div, prelude::*, px, relative,
    rgba,
};

use super::{PanelWindow, View, widgets};
use crate::{sys, theme};

const SINK: &str = "@DEFAULT_AUDIO_SINK@";

/// The level last chosen here, so the bar can follow without waiting.
#[derive(Clone, Copy)]
pub struct Level(pub u32, pub bool);

impl Global for Level {}

pub fn glyph(percent: u32, muted: bool) -> &'static str {
    match percent {
        _ if muted => "\u{f6a9}",
        0..34 => "\u{f026}",
        34..67 => "\u{f027}",
        _ => "\u{f028}",
    }
}

enum Change {
    Percent(u32),
    Muted(bool),
}

/// Applies changes one at a time and in order. A drag produces them faster than
/// `wpctl` runs, so of those waiting only the newest level matters.
fn worker() -> mpsc::Sender<Change> {
    let (sender, changes) = mpsc::channel::<Change>();
    thread::spawn(move || {
        while let Ok(first) = changes.recv() {
            let (mut percent, mut muted) = (None, None);
            for change in std::iter::once(first).chain(changes.try_iter()) {
                match change {
                    Change::Percent(p) => percent = Some(p),
                    Change::Muted(m) => muted = Some(m),
                }
            }
            if let Some(percent) = percent {
                sys::output("wpctl", &["set-volume", SINK, &format!("{percent}%")]);
            }
            if let Some(muted) = muted {
                sys::output("wpctl", &["set-mute", SINK, if muted { "1" } else { "0" }]);
            }
        }
    });
    sender
}

pub struct Volume {
    /// Percent and whether muted; `None` if there is no audio output.
    level: Option<(u32, bool)>,
    /// Where the slider was last drawn, to turn a pointer position into a level.
    track: Rc<Cell<Bounds<Pixels>>>,
    dragging: bool,
    changes: mpsc::Sender<Change>,
}

impl Volume {
    pub fn new() -> Self {
        Volume {
            level: sys::volume(),
            track: Default::default(),
            dragging: false,
            changes: worker(),
        }
    }

    /// Takes in a level read from the system, unless a drag is deciding it.
    pub fn refresh(&mut self, level: Option<(u32, bool)>) {
        if !self.dragging {
            self.level = level;
        }
    }

    fn set(&mut self, percent: u32, muted: bool, cx: &mut App) {
        self.level = Some((percent, muted));
        let _ = self.changes.send(Change::Percent(percent));
        let _ = self.changes.send(Change::Muted(muted));
        cx.set_global(Level(percent, muted));
    }

    /// Moving the slider also unmutes.
    fn drag_to(&mut self, x: Pixels, cx: &mut App) {
        let track = self.track.get();
        if track.size.width > px(0.) {
            let fraction = ((x - track.left()) / track.size.width).clamp(0., 1.);
            self.set((fraction * 100.).round() as u32, false, cx);
        }
    }

    pub fn drag(&mut self, x: Pixels, held: bool, cx: &mut App) {
        self.dragging &= held;
        if self.dragging {
            self.drag_to(x, cx);
        }
    }

    pub fn release(&mut self) {
        self.dragging = false;
    }

    pub fn step(&mut self, step: i32, cx: &mut App) {
        if let Some((percent, _)) = self.level {
            self.set(percent.saturating_add_signed(step).min(100), false, cx);
        }
    }

    pub fn view(&self, cx: &mut Context<PanelWindow>) -> Div {
        let Some((percent, muted)) = self.level else {
            return widgets::column().child(widgets::note("No audio output"));
        };
        let mute = div()
            .id("mute")
            .w(px(28.))
            .h(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|style| style.bg(rgba(theme::surface())))
            .font_family(theme::icon_font())
            .text_color(rgba(if muted {
                theme::muted()
            } else {
                theme::yellow()
            }))
            .on_click(cx.listener(|shown, _, _, cx| {
                if let View::Volume(volume) = &mut shown.view
                    && let Some((percent, muted)) = volume.level
                {
                    volume.set(percent, !muted, cx);
                    cx.notify();
                }
            }))
            .child(glyph(percent, muted));

        let track = self.track.clone();
        let fill = if muted {
            theme::muted()
        } else {
            theme::yellow()
        };
        let slider = div()
            .relative()
            .flex_1()
            .h(px(24.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(
                canvas(move |bounds, _, _| track.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
            .child(
                div()
                    .w_full()
                    .h(px(8.))
                    .rounded_full()
                    .bg(rgba(theme::alpha(theme::overlay(), 0x14)))
                    .child(
                        div()
                            .h_full()
                            .w(relative(percent.min(100) as f32 / 100.))
                            .rounded_full()
                            .bg(rgba(fill)),
                    ),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shown, event: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if let View::Volume(volume) = &mut shown.view {
                        volume.dragging = true;
                        volume.drag_to(event.position.x, cx);
                        cx.notify();
                    }
                }),
            );

        widgets::column().child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(mute)
                .child(slider)
                .child(
                    div()
                        .w(px(34.))
                        .flex()
                        .justify_end()
                        .child(format!("{percent}%")),
                ),
        )
    }
}
