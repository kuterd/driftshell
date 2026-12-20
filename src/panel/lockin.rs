//! Choosing how long to lock in for.

use gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px, rgba};

use super::PanelWindow;
use crate::{
    config,
    lockin::{self, Lockin},
    theme,
};

fn row(id: impl Into<SharedString>, text: String) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .items_center()
        .h(px(26.))
        .px(px(8.))
        .rounded(px(8.))
        .cursor_pointer()
        .hover(|style| style.bg(rgba(theme::surface())))
        .child(text)
}

pub fn view(cx: &mut Context<PanelWindow>) -> Div {
    let running = cx.global::<Lockin>().0.is_some_and(|timer| !timer.done());
    let presets = config::get().lockin.presets.iter().map(|&minutes| {
        row(format!("preset-{minutes}"), format!("{minutes} minutes")).on_click(
            move |_, window, cx| {
                lockin::start(minutes, cx);
                window.remove_window();
            },
        )
    });
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(8.))
                .pb(px(4.))
                .text_color(rgba(theme::muted()))
                .child("lockin-timer"),
        )
        .children(presets)
        .when(running, |d| {
            d.child(
                row("stop", "Stop".into())
                    .text_color(rgba(theme::red()))
                    .on_click(|_, window, cx| {
                        lockin::stop(cx);
                        window.remove_window();
                    }),
            )
        })
}
