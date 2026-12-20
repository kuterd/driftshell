//! The window switcher. Hold Super and tap Tab to step through the open
//! windows, most recently used first, and let go to jump to one. Typing
//! narrows the list, and Enter or a click jumps too.

use std::path::PathBuf;

use gpui::{Context, Div, KeyDownEvent, Modifiers, Window, div, img, prelude::*, px, rgba};
use serde_json::Value;

use super::{PanelWindow, View, desktop::find_icon};
use crate::{sys, theme};

const ROWS: usize = 9;

struct Open {
    address: String,
    title: String,
    class: String,
    workspace: String,
    /// 0 is the focused window, 1 the one before it, and so on.
    recency: i64,
    icon: Option<PathBuf>,
}

pub struct Windows {
    all: Vec<Open>,
    query: String,
    selected: usize,
    /// Index of the first row on screen.
    first: usize,
    /// Whether Super has been seen held, so that letting go can mean "jump".
    held: bool,
}

fn parse(clients: &Value) -> Vec<Open> {
    let text = |client: &Value, key: &str| client[key].as_str().unwrap_or_default().to_string();
    let mut found: Vec<Open> = clients
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["mapped"] == true)
        .map(|c| {
            let class = text(c, "class");
            Open {
                address: text(c, "address"),
                title: text(c, "title"),
                workspace: c["workspace"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .trim_start_matches("special:")
                    .to_string(),
                recency: c["focusHistoryID"].as_i64().unwrap_or(i64::MAX),
                icon: None,
                class,
            }
        })
        .collect();
    found.sort_by_key(|w| w.recency);
    found
}

/// Focuses a window, going to its workspace and tab.
fn focus(address: String) {
    std::thread::spawn(move || {
        let lua = format!("hl.dsp.focus({{ window = \"address:{address}\" }})");
        let said = sys::output("hyprctl", &["dispatch", &lua]);
        if said.is_none_or(|said| said.trim() != "ok") {
            let window = format!("address:{address}");
            sys::output("hyprctl", &["dispatch", "focuswindow", &window]);
        }
    });
}

impl Windows {
    pub fn load() -> Self {
        let mut all = parse(&sys::hyprctl("clients"));
        for open in &mut all {
            open.icon = find_icon(&open.class).or_else(|| find_icon(&open.class.to_lowercase()));
        }
        // Start on the previous window, so a quick tap swaps between two.
        let selected = usize::from(all.len() > 1);
        Windows {
            all,
            query: String::new(),
            selected,
            first: 0,
            held: false,
        }
    }

    /// Indexes of the windows that match the search.
    fn matches(&self) -> Vec<usize> {
        let query = self.query.to_lowercase();
        (0..self.all.len())
            .filter(|&i| {
                let w = &self.all[i];
                w.title.to_lowercase().contains(&query) || w.class.to_lowercase().contains(&query)
            })
            .collect()
    }

    /// Moves the selection, going round at the ends.
    pub fn step(&mut self, step: isize) {
        let count = self.matches().len() as isize;
        if count == 0 {
            return;
        }
        self.selected = (self.selected as isize + step).rem_euclid(count) as usize;
        self.first = self
            .first
            .clamp(self.selected.saturating_sub(ROWS - 1), self.selected);
    }

    fn jump(&self, row: usize, window: &mut Window) {
        if let Some(&i) = self.matches().get(row) {
            focus(self.all[i].address.clone());
        }
        window.remove_window();
    }

    pub fn modifiers(&mut self, now: Modifiers, window: &mut Window) {
        if now.platform {
            self.held = true;
        } else if self.held && self.query.is_empty() {
            self.jump(self.selected, window);
        }
    }

    pub fn key(&mut self, event: &KeyDownEvent, window: &mut Window) {
        let key = &event.keystroke;
        let control = key.modifiers.control;
        match key.key.as_str() {
            "up" => return self.step(-1),
            "down" => return self.step(1),
            "tab" => return self.step(if key.modifiers.shift { -1 } else { 1 }),
            "p" if control => return self.step(-1),
            "n" if control => return self.step(1),
            "enter" => return self.jump(self.selected, window),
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
                .child("Switch window...")
        } else {
            div().child(self.query.clone())
        };
        let matches = self.matches();
        let empty = matches.is_empty();
        let rows = matches
            .into_iter()
            .enumerate()
            .skip(self.first)
            .take(ROWS)
            .map(|(row, i)| {
                let open = &self.all[i];
                div()
                    .id(("window", row))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(row == self.selected, |d| {
                        d.bg(rgba(theme::accent())).text_color(rgba(theme::dark()))
                    })
                    .on_click(cx.listener(move |shown, _, window, _| {
                        if let View::Windows(windows) = &shown.view {
                            windows.jump(row, window);
                        }
                    }))
                    .child(match &open.icon {
                        Some(path) => div().child(img(path.clone()).size(px(18.))),
                        None => div().size(px(18.)),
                    })
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(open.title.clone()),
                    )
                    .child(open.workspace.clone())
            });
        div()
            .flex()
            .flex_col()
            .child(div().px(px(8.)).pb(px(8.)).child(search))
            .children(rows)
            .when(empty, |d| {
                d.child(
                    div()
                        .px(px(8.))
                        .text_color(rgba(theme::muted()))
                        .child("No windows"),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn most_recently_used_first() {
        let clients = serde_json::json!([
            {"address": "0x1", "mapped": true, "focusHistoryID": 2},
            {"address": "0x2", "mapped": true, "focusHistoryID": 0},
            {"address": "0x3", "mapped": false, "focusHistoryID": 1},
        ]);
        let found: Vec<String> = parse(&clients).into_iter().map(|w| w.address).collect();
        assert_eq!(found, ["0x2", "0x1"]);
    }
}
