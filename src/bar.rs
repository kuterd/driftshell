//! The bar along the top of each display.

use std::{
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, Context, Div, FontWeight, Size, Stateful, Task, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions, div, layer_shell::*, point, prelude::*, px, rgba,
};
use gpui_platform::application;

use crate::{
    launcher, notify,
    status::{self, Network, Status},
};

const HEIGHT: f32 = 34.;
const SIDE_MARGIN: f32 = 10.;
/// How long the pointer must rest on a button before its menu opens.
const HOVER_DELAY: Duration = Duration::from_millis(250);
const ICON_FONT: &str = "Font Awesome 7 Free";

// Colors from the Waybar style, as 0xRRGGBBAA.
const PILL: u32 = 0x181825e6;
const BORDER: u32 = 0xffffff14;
const HOVER: u32 = 0x313244ff;
const TEXT: u32 = 0xcdd6f4ff;
const DIM: u32 = 0x7f849cff;
const MUTED: u32 = 0x6c7086ff;
const SUBTEXT: u32 = 0xa6adc8ff;
const BLUE: u32 = 0x89b4faff;
const BLUE_HOVER: u32 = 0xb4d0fbff;
const DARK: u32 = 0x11111bff;
const GREEN: u32 = 0xa6e3a1ff;
const MAUVE: u32 = 0xcba6f7ff;
const TEAL: u32 = 0x94e2d5ff;
const YELLOW: u32 = 0xf9e2afff;
const PEACH: u32 = 0xfab387ff;
const RED: u32 = 0xf38ba8ff;
const LAVENDER: u32 = 0xb4befeff;

/// Runs a command without blocking the UI, and reaps it when it exits.
fn run(program: &'static str, args: Vec<String>) {
    thread::spawn(move || {
        if let Err(error) = Command::new(program).args(args).status() {
            eprintln!("bar: {program}: {error}");
        }
    });
}

fn pill(color: u32) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(30.))
        .px(px(14.))
        .rounded_full()
        .border_1()
        .border_color(rgba(BORDER))
        .bg(rgba(PILL))
        .text_color(rgba(color))
}

fn button(id: &'static str, color: u32) -> Stateful<Div> {
    pill(color)
        .id(id)
        .cursor_pointer()
        .hover(|style| style.bg(rgba(HOVER)))
}

fn icon(glyph: &'static str) -> Div {
    div()
        .font_family(ICON_FONT)
        .font_weight(FontWeight::BLACK)
        .child(glyph)
}

#[derive(Clone, Copy)]
enum Menu {
    Apps,
    SystemInfo,
    History,
    Network,
}

impl Menu {
    fn open(self, cx: &mut App) {
        let request = launcher::Request {
            panel: match self {
                Menu::Apps => launcher::Panel::Apps,
                Menu::SystemInfo => launcher::Panel::System,
                Menu::History => launcher::Panel::History,
                Menu::Network => launcher::Panel::Network,
            },
            toggle: false,
        };
        launcher::show(request, cx);
    }
}

struct Bar {
    status: Status,
    /// Replacing or dropping this cancels a menu that is waiting to open.
    pending_menu: Option<Task<()>>,
}

impl Bar {
    fn new(changed: Arc<AtomicBool>, cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            let mut last = Instant::now();
            loop {
                // Refresh at once on Hyprland events, otherwise every two seconds.
                if changed.swap(false, Ordering::Relaxed) || last.elapsed().as_secs() >= 2 {
                    last = Instant::now();
                    let status = cx.background_executor().spawn(async { status::read() }).await;
                    let alive = this.update(cx, |bar, cx| {
                        if bar.status != status {
                            bar.status = status;
                            cx.notify();
                        }
                    });
                    if alive.is_err() {
                        break;
                    }
                }
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
        })
        .detach();

        Bar {
            status: Status::default(),
            pending_menu: None,
        }
    }

    fn hover_menu(&mut self, menu: Menu, hovered: bool, cx: &mut Context<Self>) {
        self.pending_menu = hovered.then(|| {
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(HOVER_DELAY).await;
                cx.update(|cx| menu.open(cx));
            })
        });
    }

    fn workspaces(&self) -> Div {
        let active = self.status.active_workspace;
        pill(DIM)
            .px(px(4.))
            .gap(px(4.))
            .children(self.status.workspaces.iter().map(|&id| {
                div()
                    .id(("workspace", id as usize))
                    .flex()
                    .justify_center()
                    .items_center()
                    .h(px(22.))
                    .min_w(px(if id == active { 34. } else { 22. }))
                    .rounded_full()
                    .cursor_pointer()
                    .when(id == active, |d| d.bg(rgba(BLUE)).text_color(rgba(DARK)))
                    .when(id != active, |d| d.hover(|style| style.bg(rgba(HOVER))))
                    .on_click(move |_, _, _| {
                        let lua = format!("hl.dsp.focus({{ workspace = {id} }})");
                        run("hyprctl", vec!["dispatch".into(), lua]);
                    })
                    .child(id.to_string())
            }))
    }

    fn network(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let (glyph, label, color) = match self.status.network {
            Network::Ethernet => ("\u{f796}", "online", TEAL),
            Network::Wifi => ("\u{f1eb}", "online", TEAL),
            Network::Offline => ("\u{f127}", "offline", RED),
        };
        button("network", color)
            .on_click(cx.listener(|bar, _, _, cx| {
                bar.pending_menu = None;
                let request = launcher::Request {
                    panel: launcher::Panel::Network,
                    toggle: true,
                };
                launcher::show(request, cx);
            }))
            .on_hover(cx.listener(|bar, hovered: &bool, _, cx| {
                bar.hover_menu(Menu::Network, *hovered, cx)
            }))
            .child(icon(glyph))
            .child(label)
    }

    fn volume(&self) -> Option<Stateful<Div>> {
        let (percent, muted) = self.status.volume?;
        let (glyph, label, color) = if muted {
            ("\u{f6a9}", "muted".to_string(), MUTED)
        } else {
            let glyph = match percent {
                0..34 => "\u{f026}",
                34..67 => "\u{f027}",
                _ => "\u{f028}",
            };
            (glyph, format!("{percent}%"), YELLOW)
        };
        Some(
            button("volume", color)
                .on_click(|_, _, _| {
                    let args = ["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"];
                    run("wpctl", args.map(String::from).to_vec());
                })
                .child(icon(glyph))
                .child(label),
        )
    }

    fn battery(&self) -> Option<Stateful<Div>> {
        let (percent, charging) = self.status.battery?;
        let glyph = if charging {
            "\u{f0e7}"
        } else {
            match percent {
                0..13 => "\u{f244}",
                13..38 => "\u{f243}",
                38..63 => "\u{f242}",
                63..88 => "\u{f241}",
                _ => "\u{f240}",
            }
        };
        let critical = percent <= 15 && !charging;
        let color = match percent {
            _ if critical => DARK,
            0..=30 if !charging => PEACH,
            _ => GREEN,
        };
        Some(
            button("battery", color)
                .when(critical, |d| d.bg(rgba(RED)).hover(|style| style.bg(rgba(RED))))
                .on_click(|_, _, cx| {
                    let request = launcher::Request {
                        panel: launcher::Panel::Power,
                        toggle: true,
                    };
                    launcher::show(request, cx);
                })
                .child(icon(glyph))
                .child(format!("{percent}%")),
        )
    }
}

impl Render for Bar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut title: String = self.status.title.chars().take(24).collect();
        if title.len() < self.status.title.len() {
            title.push('…');
        }

        let left = div()
            .flex()
            .gap(px(8.))
            .child(
                button("apps", DARK)
                    .bg(rgba(BLUE))
                    .hover(|style| style.bg(rgba(BLUE_HOVER)))
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .on_click(cx.listener(|bar, _, _, cx| {
                        bar.pending_menu = None;
                        Menu::Apps.open(cx);
                    }))
                    .on_hover(cx.listener(|bar, hovered: &bool, _, cx| {
                        bar.hover_menu(Menu::Apps, *hovered, cx)
                    }))
                    .child("Apps"),
            )
            .child(
                button("terminal", GREEN)
                    .on_click(|_, _, _| run("terminator", vec![]))
                    .child(icon("\u{f120}")),
            )
            .child(self.workspaces())
            .when(!title.is_empty(), |d| d.child(pill(SUBTEXT).child(title)));

        let right = div()
            .flex()
            .gap(px(8.))
            .child(
                button("sysinfo", MAUVE)
                    .on_click(cx.listener(|bar, _, _, cx| {
                        bar.pending_menu = None;
                        Menu::SystemInfo.open(cx);
                    }))
                    .on_hover(cx.listener(|bar, hovered: &bool, _, cx| {
                        bar.hover_menu(Menu::SystemInfo, *hovered, cx)
                    }))
                    .child(icon("\u{f2db}")),
            )
            .child(self.network(cx))
            .children(self.volume())
            .children(self.battery())
            .child(
                button("clock", LAVENDER)
                    .on_click(cx.listener(|bar, _, _, cx| {
                        bar.pending_menu = None;
                        let request = launcher::Request {
                            panel: launcher::Panel::History,
                            toggle: true,
                        };
                        launcher::show(request, cx);
                    }))
                    .on_hover(cx.listener(|bar, hovered: &bool, _, cx| {
                        bar.hover_menu(Menu::History, *hovered, cx)
                    }))
                    .child(self.status.clock.clone()),
            );

        // Nothing in the middle: on the Mac's own display that is where the notch is.
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            .font_family("JetBrains Mono")
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(12.))
            .text_color(rgba(TEXT))
            .child(left)
            .child(right)
    }
}

pub fn start() {
    application().run(|cx: &mut App| {
        launcher::serve(cx);
        notify::serve(cx);
        // One bar on every display, like Waybar.
        for display in cx.displays() {
            let width = display.bounds().size.width - px(2. * SIDE_MARGIN);
            let changed = status::watch_hyprland();
            cx.open_window(
                WindowOptions {
                    titlebar: None,
                    display_id: Some(display.id()),
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: Size::new(width, px(HEIGHT)),
                    })),
                    app_id: Some("bar".to_string()),
                    window_background: WindowBackgroundAppearance::Transparent,
                    kind: WindowKind::LayerShell(LayerShellOptions {
                        namespace: "bar".to_string(),
                        layer: Layer::Top,
                        anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
                        exclusive_zone: Some(px(HEIGHT)),
                        margin: Some((px(4.), px(SIDE_MARGIN), px(0.), px(SIDE_MARGIN))),
                        keyboard_interactivity: KeyboardInteractivity::None,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |_, cx| cx.new(|cx| Bar::new(changed, cx)),
            )
            .detach_and_log_err(cx);
        }
    });
}
