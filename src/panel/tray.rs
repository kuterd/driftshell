//! A tray icon's menu.

use gpui::{Context, Div, div, prelude::*, px, rgba};

use super::{PanelWindow, widgets};
use crate::{theme, tray};

pub fn view(cx: &mut Context<PanelWindow>) -> Div {
    let menu = cx.global::<tray::Menu>();
    if menu.entries.is_empty() {
        return widgets::column().child(widgets::note("No menu"));
    }
    let title = div()
        .px(px(8.))
        .pb(px(4.))
        .text_color(rgba(theme::muted()))
        .child(menu.title.clone());
    let rows: Vec<_> = menu
        .entries
        .iter()
        .map(|entry| {
            if entry.label.is_empty() {
                return div()
                    .my(px(4.))
                    .mx(px(8.))
                    .h(px(1.))
                    .bg(rgba(theme::alpha(theme::overlay(), 0x1f)))
                    .into_any_element();
            }
            let id = entry.id;
            let clickable = entry.enabled && !entry.heading;
            div()
                .id(("entry", id as usize))
                .flex()
                .justify_between()
                .items_center()
                .h(px(26.))
                .pl(px(8. + 12. * f32::from(entry.depth)))
                .pr(px(8.))
                .rounded(px(8.))
                .when(!clickable, |row| row.text_color(rgba(theme::muted())))
                .when(clickable, |row| {
                    row.cursor_pointer()
                        .hover(|style| style.bg(rgba(theme::surface())))
                        .on_click(move |_, window, cx| {
                            tray::choose(id, cx);
                            window.remove_window();
                        })
                })
                .child(entry.label.clone())
                .when(entry.ticked, |row| {
                    row.child(div().font_family(theme::icon_font()).child("\u{f00c}"))
                })
                .into_any_element()
        })
        .collect();
    div().flex().flex_col().child(title).children(rows)
}
