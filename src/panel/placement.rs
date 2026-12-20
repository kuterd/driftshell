//! Puts each panel under the button that belongs to it.

use std::collections::HashMap;

use gpui::{App, Global};

use super::Panel;
use crate::theme::SCREEN_MARGIN;

/// Where a button's middle is, measured from the nearer end of the bar. That
/// stays right on displays of other widths.
#[derive(Clone, Copy)]
enum Anchor {
    FromLeft(f32),
    FromRight(f32),
}

#[derive(Default)]
struct Buttons(HashMap<Panel, Anchor>);

impl Global for Buttons {}

/// Called by the bar as it lays out a panel's button.
pub fn record_button(panel: Panel, middle: f32, bar_width: f32, cx: &mut App) {
    let anchor = if middle < bar_width / 2. {
        Anchor::FromLeft(middle)
    } else {
        Anchor::FromRight(bar_width - middle)
    };
    cx.default_global::<Buttons>().0.insert(panel, anchor);
}

/// The left edge for a panel: centred on its button, but kept on the screen.
fn centred(anchor: Option<Anchor>, width: f32, screen: f32) -> f32 {
    // The bar starts one margin in from the edges of the screen.
    let middle = match anchor {
        Some(Anchor::FromLeft(x)) => SCREEN_MARGIN + x,
        Some(Anchor::FromRight(x)) => screen - SCREEN_MARGIN - x,
        None => screen / 2.,
    };
    let furthest = (screen - width - SCREEN_MARGIN).max(SCREEN_MARGIN);
    (middle - width / 2.).clamp(SCREEN_MARGIN, furthest)
}

pub(super) fn left(panel: Panel, screen: f32, cx: &App) -> f32 {
    let anchor = cx
        .try_global::<Buttons>()
        .and_then(|buttons| buttons.0.get(&panel).copied());
    centred(anchor, panel.width(), screen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centres_under_the_button_without_leaving_the_screen() {
        // In the middle of the screen the panel is centred on the button.
        assert_eq!(centred(Some(Anchor::FromRight(390.)), 200., 1000.), 500.);
        // At either end it stops one margin short of the edge.
        assert_eq!(centred(Some(Anchor::FromLeft(30.)), 320., 1000.), 10.);
        assert_eq!(centred(Some(Anchor::FromRight(50.)), 340., 1000.), 650.);
    }
}
