//! Pieces that several panels are built from.

use gpui::{Div, div, prelude::*, px, rgba};

use crate::theme;

/// A panel's content: rows stacked, inset from its edges.
pub fn column() -> Div {
    div().flex().flex_col().px(px(8.))
}

pub fn note(text: &'static str) -> Div {
    div().text_color(rgba(theme::muted())).child(text)
}

/// A name on the left and a figure on the right.
pub fn spread(name: &str, value: String) -> Div {
    div()
        .flex()
        .justify_between()
        .h(px(20.))
        .child(name.to_string())
        .child(value)
}
