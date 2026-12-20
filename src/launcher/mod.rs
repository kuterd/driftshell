//! App launcher and system info panel, shown inside the running shell.

mod apps;
mod network;
mod power;
mod sysinfo;

use std::{
    process::Command,
    time::{Duration, Instant},
};

use crate::{ipc, notify};
use gpui::{
    App, Bounds, Context, Div, FocusHandle, FontWeight, Global, KeyDownEvent, MouseButton, ScrollDelta,
    ScrollEvent, Size, Window, WindowBackgroundAppearance, WindowBounds, WindowKind,
    Task, WindowHandle, WindowOptions, div, img, layer_shell::*, point, prelude::*, px, relative, rgba,
};

const PANEL: u32 = 0x181825f2;
const TRACK: u32 = 0xffffff14;
const TEXT: u32 = 0xcdd6f4ff;
const MUTED: u32 = 0x6c7086ff;
const BLUE: u32 = 0x89b4faff;
const DARK: u32 = 0x11111bff;
const ROWS: usize = 7;
/// Screen height taken by the bar, which this window stays clear of.
const BAR: f32 = 38.;

enum View {
    Apps {
        apps: Vec<apps::App>,
        query: String,
        selected: usize,
        /// Index of the first row on screen.
        first: usize,
    },
    System(sysinfo::Info),
    Power(power::Power),
    History,
    Network(network::Connections),
}

struct Launcher {
    view: View,
    focus: FocusHandle,
}

/// Indexes of the apps that match, best first.
fn matches(apps: &[apps::App], query: &str) -> Vec<usize> {
    let mut found: Vec<(u32, usize)> = apps
        .iter()
        .enumerate()
        .filter_map(|(i, app)| Some((apps::score(app, query)?, i)))
        .collect();
    found.sort_unstable();
    found.into_iter().map(|(_, i)| i).collect()
}

impl Launcher {
    fn new(panel: Panel, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let view = if panel == Panel::System {
            cx.spawn(async move |this, cx| {
                let mut previous = sysinfo::cpu_times();
                let mut wait = Duration::from_millis(200);
                loop {
                    cx.background_executor().timer(wait).await;
                    wait = Duration::from_secs(1);
                    let (info, now) = cx
                        .background_executor()
                        .spawn(async move { (sysinfo::read(previous), sysinfo::cpu_times()) })
                        .await;
                    previous = now;
                    let alive = this.update(cx, |launcher, cx| {
                        launcher.view = View::System(info);
                        cx.notify();
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            })
            .detach();
            View::System(Default::default())
        } else if panel == Panel::Power {
            cx.spawn(async move |this, cx| {
                let mut before: Option<(power::Sample, Instant)> = None;
                loop {
                    let (info, now) = cx
                        .background_executor()
                        .spawn(async move {
                            let now = power::sample();
                            let earlier = before
                                .as_ref()
                                .map(|(s, at)| (s, at.elapsed().as_secs_f32()));
                            (power::read(earlier, &now), now)
                        })
                        .await;
                    before = Some((now, Instant::now()));
                    let alive = this.update(cx, |launcher, cx| {
                        launcher.view = View::Power(info);
                        cx.notify();
                    });
                    if alive.is_err() {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                }
            })
            .detach();
            View::Power(Default::default())
        } else if panel == Panel::Network {
            cx.spawn(async move |this, cx| {
                let mut before: Option<(network::Counters, Instant)> = None;
                loop {
                    let (info, now) = cx
                        .background_executor()
                        .spawn(async move {
                            let now = network::counters();
                            let earlier = before
                                .as_ref()
                                .map(|(c, at)| (c, at.elapsed().as_secs_f32()));
                            (network::read(earlier, &now), now)
                        })
                        .await;
                    before = Some((now, Instant::now()));
                    let alive = this.update(cx, |launcher, cx| {
                        launcher.view = View::Network(info);
                        cx.notify();
                    });
                    if alive.is_err() {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                }
            })
            .detach();
            View::Network(Default::default())
        } else if panel == Panel::History {
            cx.observe_global::<notify::Center>(|_, cx| cx.notify())
                .detach();
            View::History
        } else {
            View::Apps {
                apps: apps::load(),
                query: String::new(),
                selected: 0,
                first: 0,
            }
        };
        Launcher { view, focus }
    }

    /// Moves the selection, keeping it on screen.
    fn move_by(&mut self, step: isize, cx: &mut Context<Self>) {
        if let View::Apps { apps, query, selected, first } = &mut self.view {
            let count = matches(apps, query).len();
            *selected = selected
                .saturating_add_signed(step)
                .min(count.saturating_sub(1));
            *first = (*first).clamp(selected.saturating_sub(ROWS - 1), *selected);
            cx.notify();
        }
    }

    fn panel(&self) -> Panel {
        match self.view {
            View::Apps { .. } => Panel::Apps,
            View::System(_) => Panel::System,
            View::Power(_) => Panel::Power,
            View::History => Panel::History,
            View::Network(_) => Panel::Network,
        }
    }

    fn launch(&self, row: usize, window: &mut Window, _: &mut Context<Self>) {
        if let View::Apps { apps, query, .. } = &self.view
            && let Some(&i) = matches(apps, query).get(row)
        {
            apps[i].launch();
            window.remove_window();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let control = key.modifiers.control;
        match key.key.as_str() {
            "escape" => return window.remove_window(),
            "up" => return self.move_by(-1, cx),
            "down" => return self.move_by(1, cx),
            "tab" => return self.move_by(if key.modifiers.shift { -1 } else { 1 }, cx),
            "p" if control => return self.move_by(-1, cx),
            "n" if control => return self.move_by(1, cx),
            _ => {}
        }
        let View::Apps { query, selected, first, .. } = &mut self.view else {
            return;
        };
        match key.key.as_str() {
            "enter" => {
                let row = *selected;
                return self.launch(row, window, cx);
            }
            "backspace" if control => query.clear(),
            "u" if control => query.clear(),
            "backspace" => {
                query.pop();
            }
            _ if control || key.modifiers.platform || key.modifiers.alt => return,
            _ => match &key.key_char {
                Some(text) => query.push_str(text),
                None => return,
            },
        }
        *selected = 0;
        *first = 0;
        cx.notify();
    }

    fn app_list(&self, cx: &mut Context<Self>) -> Div {
        let View::Apps { apps, query, selected, first } = &self.view else {
            return div();
        };
        let search = if query.is_empty() {
            div().text_color(rgba(MUTED)).child("Search apps...")
        } else {
            div().child(query.clone())
        };
        let rows = matches(apps, query)
            .into_iter()
            .enumerate()
            .skip(*first)
            .take(ROWS)
            .map(|(row, i)| {
                let app = &apps[i];
                div()
                    .id(("app", row))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(26.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(row == *selected, |d| d.bg(rgba(BLUE)).text_color(rgba(DARK)))
                    .on_mouse_move(cx.listener(move |launcher, _, _, cx| {
                        if let View::Apps { selected, .. } = &mut launcher.view
                            && *selected != row
                        {
                            *selected = row;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |launcher, _, window, cx| {
                        launcher.launch(row, window, cx)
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

    fn system(&self, info: &sysinfo::Info) -> Div {
        let label = |text: &'static str| div().w(px(64.)).text_color(rgba(MUTED)).child(text);
        let meters = info.meters.iter().map(|(name, used, text)| {
            div()
                .flex()
                .items_center()
                .h(px(22.))
                .child(label(name))
                .child(
                    div()
                        .w(px(90.))
                        .h(px(6.))
                        .mr(px(10.))
                        .rounded_full()
                        .bg(rgba(TRACK))
                        .child(
                            div()
                                .h_full()
                                .w(relative(used.clamp(0., 1.)))
                                .rounded_full()
                                .bg(rgba(BLUE)),
                        ),
                )
                .child(text.clone())
        });
        let lines = info.lines.iter().map(|(name, text)| {
            div().flex().h(px(22.)).child(label(name)).child(text.clone())
        });
        let processes = info.processes.iter().map(|(name, mib)| {
            div()
                .flex()
                .justify_between()
                .h(px(20.))
                .child(name.clone())
                .child(format!("{mib} MiB"))
        });
        div()
            .flex()
            .flex_col()
            .px(px(8.))
            .children(meters)
            .children(lines)
            .child(div().pt(px(8.)).text_color(rgba(MUTED)).child("Top memory"))
            .children(processes)
    }
}

impl Launcher {
    fn power(&self, info: &power::Power) -> Div {
        let note = |text: &'static str| div().h(px(20.)).text_color(rgba(MUTED)).child(text);
        let list = div()
            .flex()
            .flex_col()
            .px(px(8.))
            .child(div().h(px(22.)).child(format!("Battery {}", info.battery)))
            .child(note("Using the most CPU").pt(px(4.)));
        match &info.apps {
            None => list.child(note("Measuring...")),
            Some(apps) if apps.is_empty() => list.child(note("Nothing much")),
            Some(apps) => list.children(apps.iter().map(|(name, percent)| {
                div()
                    .flex()
                    .justify_between()
                    .h(px(20.))
                    .child(name.clone())
                    .child(format!("{percent:.0}%"))
            })),
        }
    }
}

impl Launcher {
    fn history(&self, cx: &mut Context<Self>) -> Div {
        let notes = &cx.global::<notify::Center>().history;
        let rows: Vec<Div> = notes
            .iter()
            .map(|note| {
                let heading = div()
                    .flex()
                    .justify_between()
                    .gap(px(8.))
                    .text_color(rgba(if note.urgency == 2 { 0xf38ba8ff } else { MUTED }))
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
                    .bg(rgba(0xffffff0a))
                    .child(heading)
                    .child(div().font_weight(FontWeight::EXTRA_BOLD).child(note.summary.clone()))
                    .when(!note.body.is_empty(), |d| {
                        d.child(div().line_clamp(3).child(note.body.clone()))
                    })
            })
            .collect();
        let clear = div()
            .id("clear")
            .px(px(10.))
            .py(px(2.))
            .rounded_full()
            .cursor_pointer()
            .bg(rgba(TRACK))
            .hover(|style| style.bg(rgba(BLUE)).text_color(rgba(DARK)))
            .on_click(|_, _, cx| notify::clear(cx))
            .child("Clear");
        let empty = rows.is_empty();
        div()
            .flex()
            .flex_col()
            .px(px(8.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .pb(px(6.))
                    .child("Notifications")
                    .when(!empty, |d| d.child(clear)),
            )
            .when(empty, |d| d.child(div().text_color(rgba(MUTED)).child("Nothing yet")))
            .child(
                div()
                    .id("history")
                    .flex()
                    .flex_col()
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .children(rows),
            )
    }
}

impl Launcher {
    fn network(&self, info: &network::Connections) -> Div {
        let note = |text: &'static str| div().text_color(rgba(MUTED)).child(text);
        let links = info.links.iter().map(|link| {
            div()
                .flex()
                .flex_col()
                .pb(px(6.))
                .child(
                    div()
                        .h(px(22.))
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .child(format!("{} ({})", link.kind, link.name)),
                )
                .children(link.rows.iter().map(|(label, value)| {
                    div()
                        .flex()
                        .min_h(px(19.))
                        .child(note(label).w(px(76.)).flex_shrink_0())
                        .child(div().flex_1().child(value.clone()))
                }))
        });
        div()
            .flex()
            .flex_col()
            .px(px(8.))
            .children(links)
            .when(info.links.is_empty(), |d| d.child(note("Not connected")))
            .when(info.virtual_machine, |d| {
                d.child(note("Virtual machine: shares the host's connection"))
            })
    }
}

impl Render for Launcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Width, and the gap to the right edge for the panels on that side.
        let (content, width, from_right) = match &self.view {
            View::Apps { .. } => (self.app_list(cx), 320., None),
            View::System(info) => (self.system(info), 340., Some(10.)),
            // Ends under the battery button, just left of the clock.
            View::Power(info) => (self.power(info), 260., Some(176.)),
            View::History => (self.history(cx), 340., Some(10.)),
            View::Network(info) => (self.network(info), 340., Some(200.)),
        };
        let panel = div()
            .w(px(width))
            .px(px(10.))
            .py(px(10.))
            .rounded(px(14.))
            .border_1()
            .border_color(rgba(0xffffff1f))
            .bg(rgba(PANEL))
            // Clicks inside the panel must not reach the backdrop.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(content);

        // The window covers everything below the bar, so a click there closes it.
        div()
            .size_full()
            .flex()
            .items_start()
            .when(from_right.is_some(), |d| d.justify_end())
            .pt(px(6.))
            .pl(px(10.))
            .pr(px(from_right.unwrap_or(10.)))
            .font_family("JetBrains Mono")
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(12.))
            .text_color(rgba(TEXT))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_scroll(cx.listener(|launcher, event: &ScrollEvent, _, cx| {
                let y = match event.delta {
                    ScrollDelta::Lines(lines) => lines.y,
                    ScrollDelta::Pixels(pixels) => f32::from(pixels.y),
                };
                if y != 0. {
                    launcher.move_by(if y > 0. { -1 } else { 1 }, cx);
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.remove_window())
            .on_mouse_down(MouseButton::Right, |_, window, _| window.remove_window())
            .child(panel)
    }
}

/// Logical size of the focused monitor.
fn screen_size() -> Option<(f32, f32)> {
    let out = Command::new("hyprctl").args(["-j", "monitors"]).output().ok()?;
    let monitors: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let m = monitors.as_array()?.iter().find(|m| m["focused"] == true)?;
    let scale = m["scale"].as_f64()?;
    Some((
        (m["width"].as_f64()? / scale) as f32,
        (m["height"].as_f64()? / scale) as f32,
    ))
}

fn open_window(panel: Panel, cx: &mut App) -> Task<anyhow::Result<WindowHandle<Launcher>>> {
    let (width, height) = screen_size().unwrap_or((1280., 720.));
    cx.open_window(
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.), px(0.)),
                size: Size::new(px(width), px(height - BAR)),
            })),
            app_id: Some("launcher".to_string()),
            window_background: WindowBackgroundAppearance::Transparent,
            kind: WindowKind::LayerShell(LayerShellOptions {
                namespace: "launcher".to_string(),
                layer: Layer::Overlay,
                anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                // These open on hover, so they must not take over typing.
                keyboard_interactivity: if matches!(panel, Panel::History | Panel::Network) {
                    KeyboardInteractivity::None
                } else {
                    KeyboardInteractivity::Exclusive
                },
                ..Default::default()
            }),
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| Launcher::new(panel, window, cx)),
    )
}

#[derive(Clone, Copy, PartialEq)]
pub enum Panel {
    Apps,
    System,
    Power,
    History,
    Network,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Request {
    pub panel: Panel,
    /// Close the window if it is already open; otherwise leave it open.
    pub toggle: bool,
}

#[derive(Default)]
struct State {
    window: Option<WindowHandle<Launcher>>,
    /// A window has been asked for and is not there yet.
    opening: bool,
}

impl Global for State {}

/// Opens, replaces or closes the launcher window as the request asks.
pub fn show(request: Request, cx: &mut App) {
    let state = cx.default_global::<State>();
    if state.opening {
        return;
    }
    if let Some(open) = state.window {
        // This fails if the window has already closed itself.
        let done = open.update(cx, |launcher, window, _| {
            let same = launcher.panel() == request.panel;
            if same && !request.toggle {
                return true;
            }
            window.remove_window();
            same
        });
        if matches!(done, Ok(true)) {
            return;
        }
    }
    // The history shows everything the popups do, in the same corner.
    if request.panel == Panel::History {
        notify::dismiss_popups(cx);
    }
    cx.global_mut::<State>().opening = true;
    let opening = open_window(request.panel, cx);
    cx.spawn(async move |cx| {
        let window = opening.await;
        cx.update(|cx| {
            let state = cx.global_mut::<State>();
            state.opening = false;
            state.window = window
                .map_err(|error| eprintln!("driftshell: {error}"))
                .ok();
        });
    })
    .detach();
}

/// Serves requests from `driftshell launcher`.
pub fn serve(cx: &mut App) {
    let mut listener = match ipc::listen() {
        Ok(listener) => listener,
        Err(error) => return eprintln!("driftshell: cannot open the socket: {error}"),
    };
    cx.spawn(async move |cx| {
        loop {
            let (request, back) = cx
                .background_executor()
                .spawn(async move { (ipc::receive(&listener), listener) })
                .await;
            listener = back;
            if let Some(request) = request {
                cx.update(|cx| show(request, cx));
            }
        }
    })
    .detach();
}
