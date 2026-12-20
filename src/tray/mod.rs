//! The system tray: icons that running apps put in the bar.

mod item;
pub mod menu;
mod watcher;

use std::{sync::Arc, sync::mpsc, thread};

use gpui::{App, Global, ImageSource, RenderImage};
use zbus::{MatchRule, blocking::Connection, blocking::MessageIterator, message::Type};

use item::Icon;
pub use item::Item;

pub struct Shown {
    pub item: Item,
    /// `None` if the app gave nothing that can be drawn.
    pub image: Option<ImageSource>,
}

#[derive(Default)]
pub struct Tray {
    pub items: Vec<Shown>,
    connection: Option<Connection>,
}

impl Global for Tray {}

/// The menu that the tray panel is showing.
#[derive(Default)]
pub struct Menu {
    item: Option<Item>,
    pub title: String,
    pub entries: Vec<menu::Entry>,
}

impl Global for Menu {}

/// Sends a signal to `changed` for every bus message that matches.
fn follow(
    connection: &Connection,
    rule: MatchRule<'static>,
    changed: mpsc::Sender<()>,
) -> zbus::Result<()> {
    let messages = MessageIterator::for_match_rule(rule, connection, None)?;
    thread::spawn(move || {
        for _ in messages {
            if changed.send(()).is_err() {
                break;
            }
        }
    });
    Ok(())
}

/// Starts the watcher and a thread that reads the icons whenever one changes.
fn start(found: async_channel::Sender<Vec<Item>>) -> zbus::Result<Connection> {
    let (changed, changes) = mpsc::channel();
    let connection = watcher::start(changed.clone())?;
    let new_icon = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.kde.StatusNotifierItem")?
        .build();
    follow(&connection, new_icon, changed.clone())?;
    // An app leaving the bus takes its icon with it.
    let owners = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .arg(2, "")?
        .build();
    follow(&connection, owners, changed.clone())?;
    let _ = changed.send(());

    let worker = connection.clone();
    thread::spawn(move || {
        let mut last = Vec::new();
        while changes.recv().is_ok() {
            // Several signals often arrive together.
            while changes.try_recv().is_ok() {}
            let Ok(addresses) = watcher::items(&worker) else {
                continue;
            };
            let mut items = Vec::new();
            let mut gone = Vec::new();
            for address in addresses {
                match item::read(&worker, &address) {
                    Ok(item) => items.push(item),
                    Err(_) => gone.push(address),
                }
            }
            if !gone.is_empty() {
                let _ = watcher::remove(&worker, &gone);
            }
            if items != last {
                last = items.clone();
                if found.send_blocking(items).is_err() {
                    break;
                }
            }
        }
    });
    Ok(connection)
}

fn image(icon: &Icon) -> Option<ImageSource> {
    match icon {
        Icon::File(path) => Some(path.clone().into()),
        Icon::Pixels {
            width,
            height,
            data,
        } => {
            let buffer = image::RgbaImage::from_raw(*width, *height, data.clone())?;
            let frames = vec![image::Frame::new(buffer)];
            Some(Arc::new(RenderImage::new(frames)).into())
        }
        Icon::Missing => None,
    }
}

pub fn serve(cx: &mut App) {
    cx.set_global(Menu::default());
    let (found, updates) = async_channel::unbounded();
    let connection = match start(found) {
        Ok(connection) => Some(connection),
        Err(error) => {
            eprintln!("driftshell: no system tray: {error}");
            None
        }
    };
    cx.set_global(Tray {
        items: Vec::new(),
        connection,
    });
    cx.spawn(async move |cx| {
        while let Ok(items) = updates.recv().await {
            cx.update(|cx| {
                let tray = cx.global_mut::<Tray>();
                let mut old = std::mem::take(&mut tray.items);
                tray.items = items
                    .into_iter()
                    .map(|item| {
                        // Reuse the picture unless it changed.
                        let same = old.iter().position(|o| {
                            o.item.address == item.address && o.item.icon == item.icon
                        });
                        let image = match same {
                            Some(i) => old.swap_remove(i).image,
                            None => image(&item.icon),
                        };
                        Shown { item, image }
                    })
                    .collect();
                // Free the pictures no longer used.
                for shown in old {
                    if let Some(ImageSource::Render(image)) = shown.image {
                        cx.drop_image(image, None);
                    }
                }
            });
        }
    })
    .detach();
}

/// Calls the app in the background, so a slow one cannot stall the bar.
fn call(item: &Item, method: &'static str, cx: &App) {
    let Some(connection) = cx.global::<Tray>().connection.clone() else {
        return;
    };
    let address = item.address.clone();
    thread::spawn(move || {
        if let Err(error) = item::call(&connection, &address, method) {
            eprintln!("driftshell: tray {method}: {error}");
        }
    });
}

/// Reads an app's menu and then runs `show`. Apps without one are asked to
/// show their own.
pub fn open_menu(item: &Item, show: impl FnOnce(&mut App) + 'static, cx: &mut App) {
    let Some(path) = item.menu.clone() else {
        return call(item, "ContextMenu", cx);
    };
    let Some(connection) = cx.global::<Tray>().connection.clone() else {
        return;
    };
    let item = item.clone();
    cx.spawn(async move |cx| {
        let address = item.address.clone();
        let entries = cx
            .background_executor()
            .spawn(async move { menu::read(&connection, &address, &path) })
            .await;
        match entries {
            Ok(entries) => cx.update(|cx| {
                cx.set_global(Menu {
                    title: item.title.clone(),
                    item: Some(item),
                    entries,
                });
                show(cx);
            }),
            Err(error) => eprintln!("driftshell: tray menu: {error}"),
        }
    })
    .detach();
}

/// A left click. Returns whether the item wants its menu opened instead.
pub fn activate(item: &Item, cx: &App) -> bool {
    if item.menu_only {
        return true;
    }
    call(item, "Activate", cx);
    false
}

pub fn secondary_activate(item: &Item, cx: &App) {
    call(item, "SecondaryActivate", cx);
}

/// Chooses an entry of the menu being shown.
pub fn choose(id: i32, cx: &App) {
    let shown = cx.global::<Menu>();
    let Some(item) = &shown.item else { return };
    let (Some(path), Some(connection)) =
        (item.menu.clone(), cx.global::<Tray>().connection.clone())
    else {
        return;
    };
    let address = item.address.clone();
    thread::spawn(move || {
        if let Err(error) = menu::click(&connection, &address, &path, id) {
            eprintln!("driftshell: tray menu: {error}");
        }
    });
}
