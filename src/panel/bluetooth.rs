//! Bluetooth: power, and connecting to devices already paired.

use std::collections::HashSet;

use gpui::{App, Context, Div, Global, SharedString, div, prelude::*, px, rgba};

use super::{PanelWindow, widgets};
use crate::{bluetooth, theme};

/// Things asked of BlueZ that it has not finished.
#[derive(Default)]
pub struct Busy(HashSet<String>);

impl Global for Busy {}

fn act(path: String, action: impl FnOnce() -> zbus::Result<()> + Send + 'static, cx: &mut App) {
    if !cx.default_global::<Busy>().0.insert(path.clone()) {
        return;
    }
    cx.spawn(async move |cx| {
        let done = cx
            .background_executor()
            .spawn(async move { action() })
            .await;
        if let Err(error) = done {
            eprintln!("driftshell: bluetooth: {error}");
        }
        cx.update(|cx| {
            cx.default_global::<Busy>().0.remove(&path);
            cx.refresh_windows();
        });
    })
    .detach();
}

fn row(id: impl Into<SharedString>) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .justify_between()
        .items_center()
        .h(px(26.))
        .px(px(8.))
        .rounded(px(8.))
        .cursor_pointer()
        .hover(|style| style.bg(rgba(theme::surface())))
}

pub fn view(adapter: &Option<bluetooth::Adapter>, cx: &mut Context<PanelWindow>) -> Div {
    let Some(adapter) = adapter else {
        return widgets::column().child(widgets::note("No Bluetooth adapter found"));
    };
    let busy = cx
        .try_global::<Busy>()
        .map(|busy| busy.0.clone())
        .unwrap_or_default();

    let (path, powered) = (adapter.path.clone(), adapter.powered);
    let state = match () {
        _ if busy.contains(&path) => "…",
        _ if powered => "On",
        _ => "Off",
    };
    let power = row("power")
        .child("Bluetooth")
        .child(
            div()
                .text_color(rgba(if powered {
                    theme::accent()
                } else {
                    theme::muted()
                }))
                .child(state),
        )
        .on_click(cx.listener(move |_, _, _, cx| {
            let adapter = path.clone();
            act(
                path.clone(),
                move || bluetooth::set_powered(&adapter, !powered),
                cx,
            );
            cx.notify();
        }));

    let devices = adapter.devices.iter().map(|device| {
        let (path, connected) = (device.path.clone(), device.connected);
        let mut state = match () {
            _ if busy.contains(&path) => "…".to_string(),
            _ if connected => "Connected".to_string(),
            _ => "Connect".to_string(),
        };
        if let Some(percent) = device.battery {
            state = format!("{percent}%  {state}");
        }
        row(path.clone())
            .child(device.name.clone())
            .child(
                div()
                    .text_color(rgba(if connected {
                        theme::green()
                    } else {
                        theme::muted()
                    }))
                    .child(state),
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                let device = path.clone();
                let action = move || bluetooth::set_connected(&device, !connected);
                act(path.clone(), action, cx);
                cx.notify();
            }))
    });

    let empty = powered && adapter.devices.is_empty();
    div()
        .flex()
        .flex_col()
        .child(power)
        .when(powered, |d| d.children(devices))
        .when(empty, |d| {
            d.child(widgets::column().child(widgets::note("No paired devices")))
        })
}
