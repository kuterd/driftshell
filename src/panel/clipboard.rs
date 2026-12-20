//! Clipboard history: type to search, then pick an entry to copy it again.

use gpui::{App, Context, Div, KeyDownEvent, Window, div, prelude::*, px, rgba};

use super::{PanelWindow, View};
use crate::{
    clipboard::{self, History},
    theme,
};

const ROWS: usize = 9;
/// Characters of an entry that a row shows.
const PREVIEW: usize = 44;

#[derive(Default)]
pub struct Clipboard {
    query: String,
    selected: usize,
    /// Index of the first row on screen.
    first: usize,
}

/// An entry on one line.
fn preview(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().take(PREVIEW).collect();
    let mut line: String = words.join(" ").chars().take(PREVIEW).collect();
    if line.len() < text.trim().len() {
        line.push('…');
    }
    line
}

impl Clipboard {
    /// The entries that match the search, newest first.
    fn matches<'a>(&self, cx: &'a App) -> Vec<&'a String> {
        let query = self.query.to_lowercase();
        cx.global::<History>()
            .entries
            .iter()
            .filter(|entry| entry.to_lowercase().contains(&query))
            .collect()
    }

    /// Moves the selection, keeping it on screen.
    pub fn move_by(&mut self, step: isize, cx: &App) {
        let last = self.matches(cx).len().saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(step).min(last);
        self.first = self
            .first
            .clamp(self.selected.saturating_sub(ROWS - 1), self.selected);
    }

    fn pick(&self, row: usize, window: &mut Window, cx: &App) {
        if let Some(&entry) = self.matches(cx).get(row) {
            clipboard::copy(entry.clone());
            window.remove_window();
        }
    }

    pub fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &App) {
        let key = &event.keystroke;
        let control = key.modifiers.control;
        match key.key.as_str() {
            "up" => return self.move_by(-1, cx),
            "down" => return self.move_by(1, cx),
            "tab" => return self.move_by(if key.modifiers.shift { -1 } else { 1 }, cx),
            "p" if control => return self.move_by(-1, cx),
            "n" if control => return self.move_by(1, cx),
            "enter" => return self.pick(self.selected, window, cx),
            "u" | "backspace" if control => self.query.clear(),
            "backspace" => {
                self.query.pop();
            }
            _ if control || key.modifiers.platform || key.modifiers.alt => return,
            _ => match &key.key_char {
                Some(text) => self.query.push_str(text),
                None => return,
            },
        }
        // The search changed, so start again from the top.
        self.selected = 0;
        self.first = 0;
    }

    pub fn view(&self, cx: &mut Context<PanelWindow>) -> Div {
        let search = if self.query.is_empty() {
            div()
                .text_color(rgba(theme::muted()))
                .child("Search clipboard...")
        } else {
            div().child(self.query.clone())
        };
        let clear = div()
            .id("clear")
            .px(px(8.))
            .rounded(px(8.))
            .cursor_pointer()
            .text_color(rgba(theme::red()))
            .hover(|style| style.bg(rgba(theme::surface())))
            .on_click(cx.listener(|_, _, _, cx| {
                clipboard::clear(cx);
                cx.notify();
            }))
            .child("Clear");
        let entries: Vec<String> = self
            .matches(cx)
            .into_iter()
            .skip(self.first)
            .take(ROWS)
            .map(|entry| preview(entry))
            .collect();
        let empty = entries.is_empty();
        let rows = entries.into_iter().enumerate().map(|(on_screen, text)| {
            let row = self.first + on_screen;
            div()
                .id(("entry", row))
                .flex()
                .items_center()
                .h(px(26.))
                .px(px(8.))
                .rounded(px(8.))
                .overflow_hidden()
                .whitespace_nowrap()
                .cursor_pointer()
                .when(row == self.selected, |d| {
                    d.bg(rgba(theme::accent())).text_color(rgba(theme::dark()))
                })
                .on_mouse_move(cx.listener(move |shown, _, _, cx| {
                    if let View::Clipboard(history) = &mut shown.view
                        && history.selected != row
                    {
                        history.selected = row;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |shown, _, window, cx| {
                    if let View::Clipboard(history) = &shown.view {
                        history.pick(row, window, cx);
                    }
                }))
                .child(text)
        });
        let header = div()
            .flex()
            .justify_between()
            .pl(px(8.))
            .pb(px(8.))
            .child(search)
            .child(clear);
        div()
            .flex()
            .flex_col()
            .child(header)
            .children(rows)
            .when(empty, |d| {
                d.child(
                    div()
                        .px(px(8.))
                        .text_color(rgba(theme::muted()))
                        .child("Nothing here"),
                )
            })
    }
}
