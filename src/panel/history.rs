//! Past notifications.

use gpui::{Context, Div, FontWeight, div, prelude::*, px, rgba};

use super::{PanelWindow, widgets};
use crate::{
    notify::{self, Note},
    theme,
};

fn entry(note: &Note) -> Div {
    let color = if note.urgency == 2 {
        theme::red()
    } else {
        theme::muted()
    };
    let heading = div()
        .flex()
        .justify_between()
        .gap(px(8.))
        .text_color(rgba(color))
        .child(div().truncate().child(note.app.clone()))
        .child(note.time.clone());
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(2.))
        .mb(px(6.))
        .px(px(10.))
        .py(px(8.))
        .rounded(px(10.))
        .bg(rgba(theme::alpha(theme::overlay(), 0x0a)))
        .child(heading)
        .child(
            div()
                .font_weight(FontWeight::EXTRA_BOLD)
                .child(note.summary.clone()),
        )
        .when(!note.body.is_empty(), |d| {
            d.child(div().line_clamp(3).child(note.body.clone()))
        })
}

pub fn view(cx: &mut Context<PanelWindow>) -> Div {
    let entries: Vec<Div> = cx
        .global::<notify::Center>()
        .history
        .iter()
        .map(entry)
        .collect();
    let empty = entries.is_empty();
    let clear = div()
        .id("clear")
        .px(px(10.))
        .py(px(2.))
        .rounded_full()
        .cursor_pointer()
        .bg(rgba(theme::alpha(theme::overlay(), 0x14)))
        .hover(|style| {
            style
                .bg(rgba(theme::accent()))
                .text_color(rgba(theme::dark()))
        })
        .on_click(|_, _, cx| notify::clear(cx))
        .child("Clear");
    let heading = div()
        .flex()
        .justify_between()
        .items_center()
        .pb(px(6.))
        .child("Notifications")
        .when(!empty, |d| d.child(clear));
    widgets::column()
        .child(heading)
        .when(empty, |d| d.child(widgets::note("Nothing yet")))
        .child(
            div()
                .id("history")
                .flex()
                .flex_col()
                .max_h(px(420.))
                .overflow_y_scroll()
                .children(entries),
        )
}
