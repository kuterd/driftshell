//! The bar along the top of each display.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, ClickEvent, Context, Div, FontWeight, MouseButton, MouseDownEvent, Pixels, Size,
    Stateful, Task, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
    canvas, div, img, layer_shell::*, point, prelude::*, px, rgba,
};
use gpui_platform::application;

use crate::{
    config, notify,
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

fn icon(glyph: &'static str) -> Div {
    div()
        .font_family(theme::ICON_FONT)
        .font_weight(FontWeight::BLACK)
        .child(glyph)
}

fn request(panel: Panel, toggle: bool, cx: &mut App) {
    panel::show(Request { panel, toggle }, cx);
}

struct Bar {
    status: Status,
    /// Replacing or dropping this cancels a panel that is waiting to open.
    pending_panel: Option<Task<()>>,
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

        cx.observe_global::<Tray>(|_, cx| cx.notify()).detach();

        Bar {
            status: Status::default(),
            pending_panel: None,
        }
    }

    /// Makes a button open a panel: on click, and on hover if the panel allows.
    /// The volume button keeps its click for muting.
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
            .when(panel != Panel::Volume, |button| {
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
                        d.bg(rgba(theme::accent())).text_color(rgba(theme::dark()))
                    })
                    .when(id != active, |d| {
                        d.hover(|style| style.bg(rgba(theme::surface())))
                    })
                    .on_click(move |_, _, _| {
                        let lua = format!("hl.dsp.focus({{ workspace = {id} }})");
                        sys::spawn("hyprctl", vec!["dispatch".into(), lua]);
                    })
                    .child(id.to_string())
            }))
    }

    fn network(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let (glyph, label, color) = match self.status.network {
            Network::Ethernet => ("\u{f796}", "online", theme::teal()),
            Network::Wifi => ("\u{f1eb}", "online", theme::teal()),
            Network::Offline => ("\u{f127}", "offline", theme::red()),
        };
        let content = button("network", color).child(icon(glyph)).child(label);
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

    fn volume(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (percent, muted) = self.status.volume?;
        let (label, color) = if muted {
            ("muted".to_string(), theme::muted())
        } else {
            (format!("{percent}%"), theme::yellow())
        };
        let content = button("volume", color)
            .on_click(|_, _, _| {
                let args = ["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"];
                sys::spawn("wpctl", args.map(String::from).to_vec());
            })
            .child(icon(panel::volume_glyph(percent, muted)))
            .child(label);
        Some(self.opens(content, Panel::Volume, cx))
    }

    fn battery(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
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
        let limits = &config::get().battery;
        let critical = percent <= limits.critical && !charging;
        let color = match percent {
            _ if critical => theme::dark(),
            p if p <= limits.low && !charging => theme::peach(),
            _ => theme::green(),
        };
        let content = button("battery", color)
            .when(critical, |d| {
                d.bg(rgba(theme::red()))
                    .hover(|style| style.bg(rgba(theme::red())))
            })
            .child(icon(glyph))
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

        let apps = button("apps", theme::dark())
            .bg(rgba(theme::accent()))
            .hover(|style| style.bg(rgba(theme::accent_hover())))
            .font_weight(FontWeight::EXTRA_BOLD)
            .child("Apps");
        let terminal = button("terminal", theme::green())
            .on_click(|_, _, _| sys::spawn(&config::get().bar.terminal, vec![]))
            .child(icon("\u{f120}"));
        let left = div()
            .flex()
            .gap(px(8.))
            .child(self.opens(apps, Panel::Apps, cx))
            .child(terminal)
            .child(self.workspaces())
            .when(!title.is_empty(), |d| {
                d.child(pill(theme::subtext()).child(title))
            });

        let system = button("sysinfo", theme::mauve()).child(icon("\u{f2db}"));
        let clock = button("clock", theme::lavender()).child(self.status.clock.clone());
        let right = div()
            .flex()
            .gap(px(8.))
            .children(self.tray(cx))
            .child(self.opens(system, Panel::System, cx))
            .child(self.network(cx))
            .children(self.volume(cx))
            .children(self.battery(cx))
            .child(self.opens(clock, Panel::History, cx));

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
        panel::serve(cx);
        notify::serve(cx);
        tray::serve(cx);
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
