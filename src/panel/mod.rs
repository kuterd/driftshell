//! The panels that drop down from the bar. Only one is open at a time, in a
//! window that covers the screen below the bar so that a click outside closes it.

mod apps;
mod bluetooth;
mod clipboard;
mod desktop;
mod history;
mod lockin;
mod network;
mod placement;
mod power;
mod system;
mod tray;
mod volume;
mod widgets;
mod windows;

use std::time::Duration;

use gpui::{
    App, Bounds, Context, Div, FocusHandle, FontWeight, Global, KeyDownEvent,
    ModifiersChangedEvent, MouseButton, MouseMoveEvent, ScrollDelta, ScrollEvent, Size, Task,
    Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, div,
    layer_shell::*, point, prelude::*, px, rgba,
};

pub use desktop::find_icon;
pub use placement::record_button;
pub use volume::{Level, glyph as volume_glyph};

use crate::{ipc, notify, sys, theme};

/// Screen height taken by the bar.
const BAR_SPACE: f32 = theme::BAR_TOP + theme::BAR_HEIGHT;

/// The panels there are, and how each behaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Panel {
    Apps,
    System,
    Power,
    History,
    Network,
    Volume,
    Tray,
    Bluetooth,
    Clipboard,
    Lockin,
    Windows,
}

impl Panel {
    pub const ALL: [Panel; 11] = [
        Panel::Apps,
        Panel::System,
        Panel::Power,
        Panel::History,
        Panel::Network,
        Panel::Volume,
        Panel::Tray,
        Panel::Bluetooth,
        Panel::Clipboard,
        Panel::Lockin,
        Panel::Windows,
    ];

    /// The argument to `driftshell launcher` that asks for this panel.
    pub fn flag(self) -> &'static str {
        match self {
            Panel::Apps => "--apps",
            Panel::System => "--sysinfo",
            Panel::Power => "--power",
            Panel::History => "--history",
            Panel::Network => "--network",
            Panel::Volume => "--volume",
            Panel::Tray => "--tray",
            Panel::Bluetooth => "--bluetooth",
            Panel::Clipboard => "--clipboard",
            Panel::Lockin => "--lockin",
            Panel::Windows => "--windows",
        }
    }

    pub fn opens_on_hover(self) -> bool {
        !matches!(
            self,
            Panel::Power | Panel::Tray | Panel::Clipboard | Panel::Lockin | Panel::Windows
        )
    }

    /// Whether clicking the button of an open panel closes it.
    pub fn click_closes(self) -> bool {
        matches!(
            self,
            Panel::Power
                | Panel::History
                | Panel::Network
                | Panel::Bluetooth
                | Panel::Clipboard
                | Panel::Lockin
        )
    }

    /// Panels that open on hover and need no typing must leave the keyboard be.
    fn takes_keyboard(self) -> bool {
        matches!(
            self,
            Panel::Apps | Panel::System | Panel::Power | Panel::Clipboard | Panel::Windows
        )
    }

    fn width(self) -> f32 {
        match self {
            Panel::Lockin => 180.,
            Panel::Tray => 240.,
            Panel::Power => 260.,
            Panel::Volume => 280.,
            Panel::Apps | Panel::Bluetooth => 320.,
            Panel::Clipboard => 380.,
            Panel::Windows => 460.,
            Panel::System | Panel::History | Panel::Network => 340.,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Request {
    pub panel: Panel,
    /// Close the window if it is already open; otherwise leave it open.
    pub toggle: bool,
}

enum View {
    Apps(apps::Apps),
    System(system::Info),
    Power(power::Info),
    History,
    Network(network::Info),
    Volume(volume::Volume),
    Tray,
    Bluetooth(Option<crate::bluetooth::Adapter>),
    Clipboard(clipboard::Clipboard),
    Lockin,
    Windows(windows::Windows),
}

struct PanelWindow {
    panel: Panel,
    view: View,
    focus: FocusHandle,
}

/// Keeps a view up to date for as long as its window is open. `read` runs in the
/// background and `state` carries what it needs from one reading to the next.
fn poll<S, T>(
    cx: &mut Context<PanelWindow>,
    mut wait: Duration,
    every: Duration,
    mut state: S,
    read: fn(&mut S) -> T,
    view: fn(T) -> View,
) where
    S: Send + 'static,
    T: Send + 'static,
{
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(wait).await;
            wait = every;
            let (info, back) = cx
                .background_executor()
                .spawn(async move { (read(&mut state), state) })
                .await;
            state = back;
            let alive = this.update(cx, |window, cx| {
                window.view = view(info);
                cx.notify();
            });
            if alive.is_err() {
                break;
            }
        }
    })
    .detach();
}

impl PanelWindow {
    fn new(panel: Panel, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let (now, second) = (Duration::ZERO, Duration::from_secs(1));
        let view = match panel {
            Panel::Apps => View::Apps(apps::Apps::load()),
            Panel::System => {
                // CPU use is measured over an interval, so wait for a first one.
                let wait = Duration::from_millis(200);
                let state = system::State::new();
                poll(cx, wait, second, state, system::read, View::System);
                View::System(Default::default())
            }
            Panel::Power => {
                let state = power::State::default();
                poll(cx, now, second * 2, state, power::read, View::Power);
                View::Power(Default::default())
            }
            Panel::Network => {
                let state = network::State::default();
                poll(cx, now, second * 2, state, network::read, View::Network);
                View::Network(Default::default())
            }
            Panel::Volume => {
                // Follow changes made elsewhere, such as by the volume keys.
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(second).await;
                        let level = cx
                            .background_executor()
                            .spawn(async { sys::volume() })
                            .await;
                        let alive = this.update(cx, |shown, cx| {
                            if let View::Volume(volume) = &mut shown.view {
                                volume.refresh(level);
                                cx.notify();
                            }
                        });
                        if alive.is_err() {
                            break;
                        }
                    }
                })
                .detach();
                View::Volume(volume::Volume::new())
            }
            Panel::Bluetooth => {
                let read = |_: &mut ()| crate::bluetooth::read();
                poll(cx, now, second * 2, (), read, View::Bluetooth);
                View::Bluetooth(crate::bluetooth::read())
            }
            Panel::Clipboard => {
                cx.observe_global::<crate::clipboard::History>(|_, cx| cx.notify())
                    .detach();
                View::Clipboard(Default::default())
            }
            Panel::Lockin => View::Lockin,
            Panel::Windows => View::Windows(windows::Windows::load()),
            Panel::Tray => {
                cx.observe_global::<crate::tray::Menu>(|_, cx| cx.notify())
                    .detach();
                View::Tray
            }
            Panel::History => {
                cx.observe_global::<notify::Center>(|_, cx| cx.notify())
                    .detach();
                View::History
            }
        };
        PanelWindow { panel, view, focus }
    }

    fn content(&self, cx: &mut Context<Self>) -> Div {
        match &self.view {
            View::Apps(apps) => apps.view(cx),
            View::System(info) => system::view(info),
            View::Power(info) => power::view(info),
            View::History => history::view(cx),
            View::Network(info) => network::view(info),
            View::Volume(volume) => volume.view(cx),
            View::Tray => tray::view(cx),
            View::Bluetooth(adapter) => bluetooth::view(adapter, cx),
            View::Clipboard(history) => history.view(cx),
            View::Lockin => lockin::view(cx),
            View::Windows(windows) => windows.view(cx),
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            window.remove_window();
        } else if let View::Apps(apps) = &mut self.view {
            apps.key(event, window);
            cx.notify();
        } else if let View::Clipboard(history) = &mut self.view {
            history.key(event, window, cx);
            cx.notify();
        } else if let View::Windows(windows) = &mut self.view {
            windows.key(event, window);
            cx.notify();
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let y = match event.delta {
            ScrollDelta::Lines(lines) => lines.y,
            ScrollDelta::Pixels(pixels) => f32::from(pixels.y),
        };
        if y == 0. {
            return;
        }
        match &mut self.view {
            View::Apps(apps) => apps.move_by(if y > 0. { -1 } else { 1 }),
            View::Volume(volume) => volume.step(if y > 0. { 5 } else { -5 }, cx),
            View::Clipboard(history) => history.move_by(if y > 0. { -1 } else { 1 }, cx),
            View::Windows(windows) => windows.step(if y > 0. { -1 } else { 1 }),
            _ => return,
        }
        cx.notify();
    }

    /// Letting go of Super picks the window in the switcher.
    fn modifiers(
        &mut self,
        event: &ModifiersChangedEvent,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        if let View::Windows(windows) = &mut self.view {
            windows.modifiers(event.modifiers, window);
        }
    }

    /// A slider drag carries on even when the pointer strays off the slider.
    fn drag(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let View::Volume(volume) = &mut self.view {
            let held = event.pressed_button == Some(MouseButton::Left);
            volume.drag(event.position.x, held, cx);
            cx.notify();
        }
    }
}

impl Render for PanelWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = self.panel.width();
        let screen = f32::from(window.viewport_size().width);
        let panel = div()
            .absolute()
            .top(px(6.))
            .left(px(placement::left(self.panel, screen, cx)))
            .w(px(width))
            .p(px(10.))
            .rounded(px(14.))
            .border_1()
            .border_color(rgba(theme::alpha(theme::overlay(), 0x1f)))
            .bg(rgba(theme::alpha(theme::background(), 0xf2)))
            // Clicks inside the panel must not reach the backdrop.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.content(cx));

        div()
            .size_full()
            .font_family(theme::font())
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(12.))
            .text_color(rgba(theme::foreground()))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_modifiers_changed(cx.listener(Self::modifiers))
            .on_scroll(cx.listener(Self::scroll))
            .on_mouse_move(cx.listener(Self::drag))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|shown, _, _, _| {
                    if let View::Volume(volume) = &mut shown.view {
                        volume.release();
                    }
                }),
            )
            .on_mouse_down(MouseButton::Left, |_, window, _| window.remove_window())
            .on_mouse_down(MouseButton::Right, |_, window, _| window.remove_window())
            .child(panel)
    }
}

/// Logical size of the focused monitor.
fn screen_size() -> Option<(f32, f32)> {
    let monitors = sys::hyprctl("monitors");
    let m = monitors.as_array()?.iter().find(|m| m["focused"] == true)?;
    let scale = m["scale"].as_f64()?;
    Some((
        (m["width"].as_f64()? / scale) as f32,
        (m["height"].as_f64()? / scale) as f32,
    ))
}

fn open_window(panel: Panel, cx: &mut App) -> Task<anyhow::Result<WindowHandle<PanelWindow>>> {
    let (width, height) = screen_size().unwrap_or((1280., 720.));
    let keyboard = if panel.takes_keyboard() {
        KeyboardInteractivity::Exclusive
    } else {
        KeyboardInteractivity::None
    };
    cx.open_window(
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.), px(0.)),
                size: Size::new(px(width), px(height - BAR_SPACE)),
            })),
            app_id: Some("launcher".to_string()),
            window_background: WindowBackgroundAppearance::Transparent,
            kind: WindowKind::LayerShell(LayerShellOptions {
                namespace: "launcher".to_string(),
                layer: Layer::Overlay,
                anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                keyboard_interactivity: keyboard,
                ..Default::default()
            }),
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| PanelWindow::new(panel, window, cx)),
    )
}

#[derive(Default)]
struct Open {
    window: Option<WindowHandle<PanelWindow>>,
    /// A window has been asked for and is not there yet.
    opening: bool,
}

impl Global for Open {}

/// Opens, replaces or closes the panel window as the request asks.
pub fn show(request: Request, cx: &mut App) {
    let open = cx.default_global::<Open>();
    if open.opening {
        return;
    }
    if let Some(window) = open.window {
        // This fails if the window has already closed itself.
        let done = window.update(cx, |shown, window, cx| {
            let same = shown.panel == request.panel;
            // Asking for the switcher again steps to the next window.
            if same
                && request.toggle
                && let View::Windows(windows) = &mut shown.view
            {
                windows.step(1);
                cx.notify();
                return true;
            }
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
    cx.global_mut::<Open>().opening = true;
    let opening = open_window(request.panel, cx);
    cx.spawn(async move |cx| {
        let window = opening.await;
        cx.update(|cx| {
            let open = cx.global_mut::<Open>();
            open.opening = false;
            open.window = window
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
