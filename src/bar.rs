//! The bar along the top of each display.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, ClickEvent, Context, Div, FontWeight, MouseButton, MouseDownEvent, Pixels,
    ScrollDelta, ScrollEvent, Size, Stateful, Task, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions, canvas, div, img, layer_shell::*, point, prelude::*,
    px, rgba,
};
use gpui_platform::application;

use crate::{
    clipboard,
    config::{self, Side},
    custom,
    lockin::{self, Lockin},
    notify,
    panel::{self, Level, Panel, Request},
    status::{self, Network, Status},
    sys,
    theme::{self, BAR_HEIGHT, BAR_TOP, SCREEN_MARGIN},
    tray::{self, Tray},
};

fn pill(color: u32) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(30.))
        .px(px(14.))
        .rounded_full()
        .border_1()
        .border_color(rgba(theme::alpha(theme::overlay(), 0x14)))
        .bg(rgba(theme::alpha(theme::background(), 0xe6)))
        .text_color(rgba(color))
}

fn button(id: &'static str, color: u32) -> Stateful<Div> {
    pill(color)
        .id(id)
        .cursor_pointer()
        .hover(|style| style.bg(rgba(theme::surface())))
}

fn icon(glyph: impl IntoElement) -> Div {
    div()
        .font_family(theme::icon_font())
        .font_weight(FontWeight::BLACK)
        .child(glyph)
}

/// The glyph to draw: the user's choice, or the usual one.
fn glyph(item: &'static config::Item, usual: &'static str) -> Div {
    icon(item.icon.as_deref().unwrap_or(usual))
}

/// The color to draw with: the user's choice, or the usual one.
fn tint(item: &config::Item, usual: u32) -> u32 {
    item.color.map_or(usual, config::Tint::rgba)
}

fn items() -> &'static config::Items {
    &config::get().items
}

fn request(panel: Panel, toggle: bool, cx: &mut App) {
    panel::show(Request { panel, toggle }, cx);
}

/// Hyprland takes Lua when it is configured in Lua, and its older words if not.
fn focus_workspace(id: i64) {
    std::thread::spawn(move || {
        let lua = format!("hl.dsp.focus({{ workspace = {id} }})");
        let said = sys::output("hyprctl", &["dispatch", &lua]);
        if said.is_none_or(|said| said.trim() != "ok") {
            sys::output("hyprctl", &["dispatch", "workspace", &id.to_string()]);
        }
    });
}

struct Bar {
    status: Status,
    /// Replacing or dropping this cancels a panel that is waiting to open.
    pending_panel: Option<Task<()>>,
    /// What the commands of the user's buttons last printed.
    outputs: Vec<String>,
    /// When a scroll last ran something.
    scrolled: Instant,
}

impl custom::Shows for Bar {
    fn set_output(&mut self, index: usize, text: String, cx: &mut Context<Self>) {
        if let Some(output) = self.outputs.get_mut(index)
            && *output != text
        {
            *output = text;
            cx.notify();
        }
    }
}

impl Bar {
    fn new(changed: Arc<AtomicBool>, cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            let mut last = Instant::now();
            loop {
                // Refresh at once on Hyprland events, otherwise every two seconds.
                if changed.swap(false, Ordering::Relaxed) || last.elapsed().as_secs() >= 2 {
                    last = Instant::now();
                    let status = cx
                        .background_executor()
                        .spawn(async { status::read() })
                        .await;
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

        cx.observe_global::<Level>(|bar, cx| {
            let Level(percent, muted) = *cx.global::<Level>();
            bar.status.volume = Some((percent, muted));
            cx.notify();
        })
        .detach();

        cx.observe_global::<Lockin>(|_, cx| cx.notify()).detach();
        // Redraws a running countdown, and only when what it says changes.
        cx.spawn(async move |this, cx| {
            let mut last = String::new();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let alive = this.update(cx, |_, cx| {
                    let seconds = config::get().lockin.seconds;
                    let timer = cx.global::<Lockin>().0;
                    let label = timer.map_or(String::new(), |t| t.label(seconds));
                    if label != last {
                        last = label;
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        cx.observe_global::<Tray>(|_, cx| cx.notify()).detach();

        let buttons = &config::get().buttons;
        for (index, button) in buttons.iter().enumerate() {
            custom::poll(index, button, cx);
        }

        Bar {
            outputs: vec![String::new(); buttons.len()],
            scrolled: Instant::now(),
            status: Status::default(),
            pending_panel: None,
        }
    }

    /// Makes a button open a panel: on click, and on hover if the panel allows.
    /// The volume and lockin buttons decide for themselves what a click does.
    fn opens(&self, button: Stateful<Div>, panel: Panel, cx: &mut Context<Self>) -> Stateful<Div> {
        // Notes where the button ends up, so the panel can appear under it.
        let measure = canvas(
            move |bounds, window, cx| {
                let middle = f32::from(bounds.center().x);
                let bar = f32::from(window.viewport_size().width);
                panel::record_button(panel, middle, bar, cx);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        button
            .relative()
            .child(measure)
            .when(!matches!(panel, Panel::Volume | Panel::Lockin), |button| {
                button.on_click(cx.listener(move |bar, _, _, cx| {
                    bar.pending_panel = None;
                    request(panel, panel.click_closes(), cx);
                }))
            })
            .when(panel.opens_on_hover(), |button| {
                button.on_hover(cx.listener(move |bar, hovered: &bool, _, cx| {
                    bar.pending_panel = hovered.then(|| {
                        cx.spawn(async move |_, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(config::get().bar.hover_delay_ms))
                                .await;
                            cx.update(|cx| request(panel, false, cx));
                        })
                    });
                }))
            })
    }

    fn workspaces(&self) -> Div {
        let active = self.status.active_workspace;
        pill(theme::dim())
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
                    .when(id == active, |d| {
                        let fill = tint(&items().workspaces, theme::accent());
                        d.bg(rgba(fill)).text_color(rgba(theme::dark()))
                    })
                    .when(id != active, |d| {
                        d.hover(|style| style.bg(rgba(theme::surface())))
                    })
                    .on_click(move |_, _, _| focus_workspace(id))
                    .child(id.to_string())
            }))
    }

    fn network(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let (usual, label, color) = match self.status.network {
            Network::Ethernet => ("\u{f796}", "online", theme::teal()),
            Network::Wifi => ("\u{f1eb}", "online", theme::teal()),
            Network::Offline => ("\u{f127}", "offline", theme::red()),
        };
        let item = &items().network;
        let content = button("network", tint(item, color))
            .child(glyph(item, usual))
            .child(label);
        self.opens(content, Panel::Network, cx)
    }

    /// The icons of running apps, if there are any.
    fn tray(&self, cx: &mut Context<Self>) -> Option<Div> {
        let shown: Vec<_> = cx
            .global::<Tray>()
            .items
            .iter()
            .filter(|shown| !shown.item.hidden)
            .map(|shown| (shown.item.clone(), shown.image.clone()))
            .collect();
        if shown.is_empty() {
            return None;
        }
        let icons = shown.into_iter().enumerate().map(|(index, (item, image))| {
            let picture = match image {
                Some(image) => img(image).size(px(16.)).into_any_element(),
                // Stand in with the first letter of its name.
                None => {
                    let letter = item.title.chars().next().unwrap_or('?');
                    div().child(letter.to_string()).into_any_element()
                }
            };
            let (left, middle, right) = (item.clone(), item.clone(), item);
            div()
                .id(("tray", index))
                .flex()
                .items_center()
                .justify_center()
                .size(px(22.))
                .rounded_full()
                .cursor_pointer()
                .hover(|style| style.bg(rgba(theme::surface())))
                .on_click(cx.listener(move |_, event: &ClickEvent, window, cx| {
                    if tray::activate(&left, cx) {
                        Bar::tray_menu(&left, event.position().x, window, cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |_, _, _, cx| tray::secondary_activate(&middle, cx)),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |_, event: &MouseDownEvent, window, cx| {
                        Bar::tray_menu(&right, event.position.x, window, cx);
                    }),
                )
                .child(picture)
        });
        Some(
            pill(theme::foreground())
                .px(px(8.))
                .gap(px(4.))
                .children(icons),
        )
    }

    /// Opens an icon's menu under where it was clicked.
    fn tray_menu(item: &tray::Item, x: Pixels, window: &Window, cx: &mut Context<Self>) {
        let bar = f32::from(window.viewport_size().width);
        panel::record_button(Panel::Tray, f32::from(x), bar, cx);
        tray::open_menu(item, |cx| request(Panel::Tray, false, cx), cx);
    }

    fn bluetooth(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (powered, connected) = self.status.bluetooth?;
        let item = &items().bluetooth;
        let color = if powered {
            tint(item, theme::accent())
        } else {
            theme::muted()
        };
        let symbol = match item.icon.as_deref() {
            Some(chosen) => icon(chosen),
            None => div().font_family(theme::brand_font()).child("\u{f294}"),
        };
        let content = button("bluetooth", color)
            .child(symbol)
            .when(connected > 0, |d| d.child(connected.to_string()));
        Some(self.opens(content, Panel::Bluetooth, cx))
    }

    /// A click opens the choice of lengths, except when the timer is done:
    /// then it starts the same one again. A right click always opens it.
    fn lockin(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let item = &items().lockin;
        let timer = cx.global::<Lockin>().0;
        let usual = match timer {
            Some(timer) if timer.done() => theme::green(),
            Some(_) => theme::peach(),
            None => theme::subtext(),
        };
        let content = button("lockin", tint(item, usual))
            .child(glyph(item, "\u{f252}"))
            .when_some(timer, |d, timer| {
                d.child(timer.label(config::get().lockin.seconds))
            })
            .on_click(cx.listener(|bar, _, _, cx| {
                bar.pending_panel = None;
                match cx.global::<Lockin>().0 {
                    Some(timer) if timer.done() => lockin::start(timer.minutes, cx),
                    _ => request(Panel::Lockin, true, cx),
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_, _, _, cx| request(Panel::Lockin, false, cx)),
            );
        self.opens(content, Panel::Lockin, cx)
    }

    fn volume(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (percent, muted) = self.status.volume?;
        let (label, color) = if muted {
            ("muted".to_string(), theme::muted())
        } else {
            (
                format!("{percent}%"),
                tint(&items().volume, theme::yellow()),
            )
        };
        let content = button("volume", color)
            .on_click(|_, _, _| {
                let args = ["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"];
                sys::spawn("wpctl", args.map(String::from).to_vec());
            })
            .child(glyph(&items().volume, panel::volume_glyph(percent, muted)))
            .child(label);
        Some(self.opens(content, Panel::Volume, cx))
    }

    /// The user's own buttons for one side of the bar.
    fn custom(&self, side: Side, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        config::get()
            .buttons
            .iter()
            .enumerate()
            .filter(|(_, button)| button.side == side)
            .filter_map(|(index, own)| {
                let output = self.outputs.get(index).filter(|text| !text.is_empty());
                // Nothing to show yet, or the command printed nothing.
                if own.icon.is_none() && own.text.is_none() && output.is_none() {
                    return None;
                }
                let color = own.color.map_or(theme::foreground(), config::Tint::rgba);
                let content = pill(color)
                    .id(("custom", index))
                    .when_some(own.icon.as_deref(), |d, glyph| d.child(icon(glyph)))
                    .when_some(own.text.as_deref(), |d, text| d.child(text))
                    .when_some(output, |d, text| d.child(text.clone()));
                let clickable = own.on_click.is_some()
                    || own.on_right_click.is_some()
                    || own.on_scroll_up.is_some()
                    || own.on_scroll_down.is_some();
                if !clickable {
                    return Some(content);
                }
                Some(
                    content
                        .cursor_pointer()
                        .hover(|style| style.bg(rgba(theme::surface())))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            if let Some(action) = &own.on_click {
                                custom::act(index, own, action, cx);
                            }
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |_, _, _, cx| {
                                if let Some(action) = &own.on_right_click {
                                    custom::act(index, own, action, cx);
                                }
                            }),
                        )
                        .on_scroll(cx.listener(move |bar, event: &ScrollEvent, _, cx| {
                            let y = match event.delta {
                                ScrollDelta::Lines(lines) => lines.y,
                                ScrollDelta::Pixels(pixels) => f32::from(pixels.y),
                            };
                            let action = if y > 0. {
                                &own.on_scroll_up
                            } else {
                                &own.on_scroll_down
                            };
                            // A touchpad sends a stream of events; act on a few.
                            let soon = bar.scrolled.elapsed() < Duration::from_millis(120);
                            if let Some(action) = action
                                && y != 0.
                                && !soon
                            {
                                bar.scrolled = Instant::now();
                                custom::act(index, own, action, cx);
                            }
                        })),
                )
            })
            .collect()
    }

    fn battery(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (percent, charging) = self.status.battery?;
        let usual = if charging {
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
        let limits = &config::get().battery;
        let critical = percent <= limits.critical && !charging;
        let color = match percent {
            _ if critical => theme::dark(),
            p if p <= limits.low && !charging => theme::peach(),
            _ => tint(&items().battery, theme::green()),
        };
        let content = button("battery", color)
            .when(critical, |d| {
                d.bg(rgba(theme::red()))
                    .hover(|style| style.bg(rgba(theme::red())))
            })
            .child(glyph(&items().battery, usual))
            .child(format!("{percent}%"));
        Some(self.opens(content, Panel::Power, cx))
    }
}

impl Render for Bar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut title: String = self.status.title.chars().take(24).collect();
        if title.len() < self.status.title.len() {
            title.push('…');
        }

        let items = items();
        let fill = tint(&items.apps, theme::accent());
        let apps = button("apps", theme::dark())
            .bg(rgba(fill))
            // A color of the user's own stays put under the pointer.
            .hover(|style| {
                style.bg(rgba(
                    items.apps.color.map_or(theme::accent_hover(), |_| fill),
                ))
            })
            .font_weight(FontWeight::EXTRA_BOLD)
            .when_some(items.apps.icon.as_deref(), |d, glyph| d.child(icon(glyph)))
            .child(items.apps.label.as_deref().unwrap_or("Apps"));
        let terminal = button("terminal", tint(&items.terminal, theme::green()))
            .on_click(|_, _, _| {
                let configured = config::get().bar.terminal.as_deref();
                sys::spawn(&sys::terminal(configured), vec![]);
            })
            .child(glyph(&items.terminal, "\u{f120}"));
        let left = div()
            .flex()
            .gap(px(8.))
            .when(items.apps.show, |d| {
                d.child(self.opens(apps, Panel::Apps, cx))
            })
            .when(items.terminal.show, |d| d.child(terminal))
            .when(items.workspaces.show, |d| d.child(self.workspaces()))
            .when(items.title.show && !title.is_empty(), |d| {
                let color = tint(&items.title, theme::subtext());
                d.child(
                    pill(color)
                        .when_some(items.title.icon.as_deref(), |d, glyph| d.child(icon(glyph)))
                        .child(title),
                )
            })
            .children(self.custom(Side::Left, cx));

        let copied = button("clipboard", tint(&items.clipboard, theme::lavender()))
            .child(glyph(&items.clipboard, "\u{f328}"));
        let system = button("sysinfo", tint(&items.system, theme::mauve()))
            .child(glyph(&items.system, "\u{f2db}"));
        let clock = button("clock", tint(&items.clock, theme::lavender()))
            .when_some(items.clock.icon.as_deref(), |d, glyph| d.child(icon(glyph)))
            .child(self.status.clock.clone());
        let right = div()
            .flex()
            .gap(px(8.))
            .children(self.custom(Side::Right, cx))
            .children(self.tray(cx).filter(|_| items.tray.show))
            .when(items.lockin.show, |d| d.child(self.lockin(cx)))
            .when(items.clipboard.show && clipboard::available(), |d| {
                d.child(self.opens(copied, Panel::Clipboard, cx))
            })
            .when(items.system.show, |d| {
                d.child(self.opens(system, Panel::System, cx))
            })
            .when(items.bluetooth.show, |d| d.children(self.bluetooth(cx)))
            .when(items.network.show, |d| d.child(self.network(cx)))
            .when(items.volume.show, |d| d.children(self.volume(cx)))
            .when(items.battery.show, |d| d.children(self.battery(cx)))
            .when(items.clock.show, |d| {
                d.child(self.opens(clock, Panel::History, cx))
            });

        // Nothing in the middle: on the Mac's own display that is where the notch is.
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            .font_family(theme::font())
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(12.))
            .text_color(rgba(theme::foreground()))
            .child(left)
            .child(right)
    }
}

pub fn start() {
    application().run(|cx: &mut App| {
        theme::find_icon_fonts(&cx.text_system().all_font_names());
        panel::serve(cx);
        notify::serve(cx);
        tray::serve(cx);
        clipboard::serve(cx);
        lockin::serve(cx);
        // One bar on every display, like Waybar.
        for display in cx.displays() {
            let width = display.bounds().size.width - px(2. * SCREEN_MARGIN);
            let changed = status::watch_hyprland();
            cx.open_window(
                WindowOptions {
                    titlebar: None,
                    display_id: Some(display.id()),
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: Size::new(width, px(BAR_HEIGHT)),
                    })),
                    app_id: Some("bar".to_string()),
                    window_background: WindowBackgroundAppearance::Transparent,
                    kind: WindowKind::LayerShell(LayerShellOptions {
                        namespace: "bar".to_string(),
                        layer: Layer::Top,
                        anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
                        exclusive_zone: Some(px(BAR_HEIGHT)),
                        margin: Some((px(BAR_TOP), px(SCREEN_MARGIN), px(0.), px(SCREEN_MARGIN))),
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
