//! The app launcher: a search box over the installed applications.

use gpui::{Context, Div, KeyDownEvent, Window, div, img, prelude::*, px, rgba};

use super::{PanelWindow, View, desktop};
use crate::theme;

const ROWS: usize = 7;

pub struct Apps {
    all: Vec<desktop::App>,
    query: String,
    selected: usize,
    /// Index of the first row on screen.
    first: usize,
}

impl Apps {
    pub fn load() -> Self {
        Apps {
            all: desktop::load(),
            query: String::new(),
            selected: 0,
            first: 0,
        }
    }

    /// Indexes of the apps that match the search, best first.
    fn matches(&self) -> Vec<usize> {
        let mut found: Vec<(u32, usize)> = self
            .all
            .iter()
            .enumerate()
            .filter_map(|(i, app)| Some((desktop::score(app, &self.query)?, i)))
            .collect();
        found.sort_unstable();
        found.into_iter().map(|(_, i)| i).collect()
    }

    /// Moves the selection, keeping it on screen.
    pub fn move_by(&mut self, step: isize) {
        let last = self.matches().len().saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(step).min(last);
        self.first = self
            .first
            .clamp(self.selected.saturating_sub(ROWS - 1), self.selected);
    }

    fn launch(&self, row: usize, window: &mut Window) {
        if let Some(&i) = self.matches().get(row) {
            self.all[i].launch();
            window.remove_window();
        }
    }

    pub fn key(&mut self, event: &KeyDownEvent, window: &mut Window) {
        let key = &event.keystroke;
        let control = key.modifiers.control;
        match key.key.as_str() {
            "up" => return self.move_by(-1),
            "down" => return self.move_by(1),
            "tab" => return self.move_by(if key.modifiers.shift { -1 } else { 1 }),
            "p" if control => return self.move_by(-1),
            "n" if control => return self.move_by(1),
            "enter" => return self.launch(self.selected, window),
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
                .child("Search apps...")
        } else {
            div().child(self.query.clone())
        };
        let rows = self
            .matches()
            .into_iter()
            .enumerate()
            .skip(self.first)
            .take(ROWS)
            .map(|(row, i)| {
                let app = &self.all[i];
                div()
                    .id(("app", row))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(26.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(row == self.selected, |d| {
                        d.bg(rgba(theme::accent())).text_color(rgba(theme::dark()))
                    })
                    .on_mouse_move(cx.listener(move |shown, _, _, cx| {
                        if let View::Apps(apps) = &mut shown.view
                            && apps.selected != row
                        {
                            apps.selected = row;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |shown, _, window, _| {
                        if let View::Apps(apps) = &shown.view {
                            apps.launch(row, window);
                        }
                    }))
                    .child(match &app.icon {
                        Some(path) => div().child(img(path.clone()).size(px(18.))),
                        None => div().size(px(18.)),
                    })
                    .child(app.name.clone())
            });
        div()
            .flex()
            .flex_col()
            .child(div().px(px(8.)).pb(px(8.)).child(search))
            .children(rows)
    }
}
