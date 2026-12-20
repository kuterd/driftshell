//! Talks to one app's `org.kde.StatusNotifierItem`.

use std::{collections::HashMap, fs, path::Path, path::PathBuf};

use zbus::{blocking::Connection, zvariant::OwnedValue};

use super::watcher::Address;
use crate::panel::find_icon;

const INTERFACE: &str = "org.kde.StatusNotifierItem";
/// Icons are drawn this many pixels wide, or more on a scaled display.
const WANTED: i32 = 32;

#[derive(Clone, PartialEq)]
pub enum Icon {
    File(PathBuf),
    /// Pixels in blue, green, red, alpha order.
    Pixels {
        width: u32,
        height: u32,
        data: Vec<u8>,
    },
    Missing,
}

#[derive(Clone, PartialEq)]
pub struct Item {
    pub address: Address,
    pub title: String,
    pub icon: Icon,
    /// Path of its menu, if it has one.
    pub menu: Option<String>,
    /// Whether it wants a click to open the menu.
    pub menu_only: bool,
    /// Apps mark an icon passive to have it hidden.
    pub hidden: bool,
}

/// The bus sends pixels as alpha, red, green, blue; the renderer wants them
/// the other way round.
fn pixels(mut sizes: Vec<(i32, i32, Vec<u8>)>) -> Option<Icon> {
    sizes.retain(|(w, h, data)| *w > 0 && *h > 0 && data.len() == *w as usize * *h as usize * 4);
    sizes.sort_by_key(|(w, ..)| *w);
    let big_enough = sizes.iter().position(|(w, ..)| *w >= WANTED);
    let chosen = big_enough.unwrap_or(sizes.len().checked_sub(1)?);
    let (width, height, mut data) = sizes.swap_remove(chosen);
    data.as_chunks_mut::<4>()
        .0
        .iter_mut()
        .for_each(|pixel| pixel.reverse());
    Some(Icon::Pixels {
        width: width as u32,
        height: height as u32,
        data,
    })
}

/// Looks through an app's own icon folder for an icon of this name.
fn search(directory: &Path, name: &str, depth: u8) -> Option<PathBuf> {
    let mut folders = Vec::new();
    for entry in fs::read_dir(directory).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            folders.push(path);
        } else if path.file_stem().is_some_and(|stem| stem == name) {
            return Some(path);
        }
    }
    let depth = depth.checked_sub(1)?;
    folders
        .iter()
        .find_map(|folder| search(folder, name, depth))
}

pub fn read(connection: &Connection, address: &Address) -> zbus::Result<Item> {
    let reply = connection.call_method(
        Some(address.bus.as_str()),
        address.path.as_str(),
        Some("org.freedesktop.DBus.Properties"),
        "GetAll",
        &INTERFACE,
    )?;
    let mut all: HashMap<String, OwnedValue> = reply.body().deserialize()?;
    let text = |all: &HashMap<String, OwnedValue>, key: &str| {
        all.get(key)
            .and_then(|v| v.downcast_ref::<&str>().ok())
            .unwrap_or_default()
            .to_string()
    };

    let status = text(&all, "Status");
    let prefix = if status == "NeedsAttention" {
        "Attention"
    } else {
        ""
    };
    let mut name = text(&all, &format!("{prefix}IconName"));
    if name.is_empty() {
        name = text(&all, "IconName");
    }
    let own_folder = text(&all, "IconThemePath");
    let file = (!name.is_empty())
        .then(|| {
            (!own_folder.is_empty())
                .then(|| search(Path::new(&own_folder), &name, 4))
                .flatten()
                .or_else(|| find_icon(&name))
        })
        .flatten();
    let mut pixmap = |key: String| {
        let value = all.remove(&key)?;
        pixels(Vec::<(i32, i32, Vec<u8>)>::try_from(value).ok()?)
    };
    let icon = match file {
        Some(path) => Icon::File(path),
        None => pixmap(format!("{prefix}IconPixmap"))
            .or_else(|| pixmap("IconPixmap".into()))
            .unwrap_or(Icon::Missing),
    };

    let menu = all
        .get("Menu")
        .and_then(|v| v.downcast_ref::<zbus::zvariant::ObjectPath>().ok())
        .map(|path| path.to_string())
        .filter(|path| path != "/" && path != "/NO_DBUSMENU");
    let title = match text(&all, "Title") {
        title if title.is_empty() => text(&all, "Id"),
        title => title,
    };
    Ok(Item {
        address: address.clone(),
        title,
        icon,
        menu,
        menu_only: all
            .get("ItemIsMenu")
            .and_then(|v| v.downcast_ref::<bool>().ok())
            .unwrap_or(false),
        hidden: status == "Passive",
    })
}

/// Calls `Activate`, `SecondaryActivate` or `ContextMenu`.
pub fn call(connection: &Connection, address: &Address, method: &str) -> zbus::Result<()> {
    connection.call_method(
        Some(address.bus.as_str()),
        address.path.as_str(),
        Some(INTERFACE),
        method,
        &(0i32, 0i32),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_a_fitting_size_and_reorders_the_bytes() {
        let size = |w: i32| (w, w, [1, 2, 3, 4].repeat((w * w) as usize));
        let Some(Icon::Pixels { width, data, .. }) = pixels(vec![size(64), size(16), size(32)])
        else {
            panic!("no icon");
        };
        assert_eq!(width, 32);
        assert_eq!(data[..4], [4, 3, 2, 1]);
        // Data that does not match its size is ignored.
        assert!(pixels(vec![(8, 8, vec![0; 3])]).is_none());
    }
}
