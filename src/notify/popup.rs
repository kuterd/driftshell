//! The popups in the top right corner.

use gpui::{
    App, Bounds, Context, FontWeight, MouseButton, Size, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions, div, layer_shell::*, point, prelude::*, px, rgba,
};

use super::{Center, DISMISSED, Note, activate, close};
use crate::theme;

const WIDTH: f32 = 340.;
const HEIGHT: f32 = 96.;
const GAP: f32 = 8.;

pub struct Stack {
    notes: Vec<Note>,
}

fn card(note: &Note, cx: &mut Context<Stack>) -> impl IntoElement + use<> {
    let id = note.id;
    let accent = match note.urgency {
        0 => theme::muted(),
        2 => theme::red(),
        _ => theme::accent(),
    };
    let heading = div()
        .flex()
        .items_center()
        .gap(px(7.))
        .text_size(px(11.))
        .text_color(rgba(theme::dim()))
        .child(
            div()
                .size(px(7.))
                .flex_shrink_0()
                .rounded_full()
                .bg(rgba(accent)),
        )
        .child(div().flex_1().truncate().child(note.app.clone()))
        .child(note.time.clone());
    div()
        .id(("note", id as usize))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(2.))
        .h(px(HEIGHT))
        .px(px(16.))
        .rounded(px(14.))
        .border_1()
        .border_color(rgba(if note.urgency == 2 {
            theme::alpha(theme::red(), 0x80)
        } else {
            theme::alpha(theme::overlay(), 0x1f)
        }))
        .bg(rgba(theme::alpha(theme::background(), 0xf5)))
        .overflow_hidden()
        .cursor_pointer()
        .hover(|style| style.bg(rgba(theme::surface_dim())))
        .on_click(cx.listener(move |_, _, _, cx| activate(id, cx)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |_, _, _, cx| close(id, DISMISSED, cx)),
        )
        .child(heading)
        .child(
            div()
                .font_weight(FontWeight::EXTRA_BOLD)
                .truncate()
                .child(note.summary.clone()),
        )
        .child(
            div()
                .text_color(rgba(theme::bright_subtext()))
                .line_clamp(2)
                .child(note.body.clone()),
        )
}

impl Render for Stack {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .font_family(theme::font())
            .text_size(px(12.))
            .text_color(rgba(theme::foreground()))
            .children(self.notes.iter().map(|note| card(note, cx)))
    }
}

/// Replaces the popup window with one that fits what is showing now.
pub fn refresh(cx: &mut App) {
    let center = cx.global_mut::<Center>();
    center.serial += 1;
    let serial = center.serial;
    let notes: Vec<Note> = center.popups.iter().map(|p| p.note.clone()).collect();
    let old = center.window.take();
    // This may be called from a click in the old window, so remove it afterwards.
    cx.defer(move |cx| {
        if let Some(old) = old {
            let _ = old.update(cx, |_, window, _| window.remove_window());
        }
        // A later change opens its own window.
        if notes.is_empty() || cx.global::<Center>().serial != serial {
            return;
        }
        let height = notes.len() as f32 * (HEIGHT + GAP) - GAP;
        let opening = cx.open_window(
            WindowOptions {
                titlebar: None,
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: point(px(0.), px(0.)),
                    size: Size::new(px(WIDTH), px(height)),
                })),
                app_id: Some("notifications".to_string()),
                window_background: WindowBackgroundAppearance::Transparent,
                kind: WindowKind::LayerShell(LayerShellOptions {
                    namespace: "notifications".to_string(),
                    layer: Layer::Overlay,
                    anchor: Anchor::TOP | Anchor::RIGHT,
                    margin: Some((px(12.), px(12.), px(0.), px(0.))),
                    keyboard_interactivity: KeyboardInteractivity::None,
                    ..Default::default()
                }),
                ..Default::default()
            },
            |_, cx| cx.new(|_| Stack { notes }),
        );
        cx.spawn(async move |cx| match opening.await {
            Ok(window) => cx.update(|cx| {
                if cx.global::<Center>().serial == serial {
                    cx.global_mut::<Center>().window = Some(window);
                } else {
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                }
            }),
            Err(error) => eprintln!("driftshell: popup: {error}"),
        })
        .detach();
    });
}
