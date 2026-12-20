//! An app's menu, offered over `com.canonical.dbusmenu`.

use std::{
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};

use zbus::{
    blocking::Connection,
    zvariant::{OwnedValue, Value},
};

use super::watcher::Address;

const INTERFACE: &str = "com.canonical.dbusmenu";

#[derive(Debug, PartialEq)]
pub struct Entry {
    pub id: i32,
    /// Empty for a separator.
    pub label: String,
    pub enabled: bool,
    /// Ticked check box or radio button.
    pub ticked: bool,
    /// How many submenus deep. Submenus are listed under their heading.
    pub depth: u8,
    /// A submenu's title, which cannot be clicked.
    pub heading: bool,
}

/// An underscore marks a shortcut letter; two stand for one underscore.
fn label(text: &str) -> String {
    let mut letters = text.chars();
    let mut out = String::new();
    while let Some(c) = letters.next() {
        if c == '_' {
            out.extend(letters.next());
        } else {
            out.push(c);
        }
    }
    out
}

/// Adds the entries described by `children`, each an (id, properties, children).
fn flatten(children: &[Value], depth: u8, out: &mut Vec<Entry>) {
    for child in children {
        let child = match child {
            Value::Value(inner) => inner,
            other => other,
        };
        let Value::Structure(node) = child else {
            continue;
        };
        let [Value::I32(id), Value::Dict(properties), Value::Array(below)] = node.fields() else {
            continue;
        };
        let text = |key: &'static str| {
            properties
                .get::<_, Value>(&Value::from(key))
                .ok()
                .flatten()
                .and_then(|value| value.downcast_ref::<&str>().ok().map(String::from))
                .unwrap_or_default()
        };
        let flag = |key: &'static str| properties.get::<&str, bool>(&key).ok().flatten();
        if flag("visible") == Some(false) {
            continue;
        }
        let separator = text("type") == "separator";
        let heading = !below.is_empty();
        out.push(Entry {
            id: *id,
            label: if separator {
                String::new()
            } else {
                label(&text("label"))
            },
            enabled: flag("enabled") != Some(false),
            ticked: properties.get::<&str, i32>(&"toggle-state").ok().flatten() == Some(1),
            depth,
            heading,
        });
        if depth < 3 {
            flatten(below, depth + 1, out);
        }
    }
}

pub fn read(connection: &Connection, address: &Address, path: &str) -> zbus::Result<Vec<Entry>> {
    // Lets the app fill the menu in first. Not every app implements it.
    let _ = connection.call_method(
        Some(address.bus.as_str()),
        path,
        Some(INTERFACE),
        "AboutToShow",
        &0i32,
    );
    let reply = connection.call_method(
        Some(address.bus.as_str()),
        path,
        Some(INTERFACE),
        "GetLayout",
        &(0i32, -1i32, Vec::<&str>::new()),
    )?;
    type Node = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);
    let (_revision, (_, _, children)): (u32, Node) = reply.body().deserialize()?;
    let children: Vec<Value> = children.into_iter().map(Value::from).collect();
    let mut entries = Vec::new();
    flatten(&children, 0, &mut entries);
    Ok(entries)
}

/// Tells the app that an entry was chosen.
pub fn click(connection: &Connection, address: &Address, path: &str, id: i32) -> zbus::Result<()> {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs() as u32);
    connection.call_method(
        Some(address.bus.as_str()),
        path,
        Some(INTERFACE),
        "Event",
        &(id, "clicked", Value::from(0i32), time),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_marks_are_removed() {
        assert_eq!(label("_Quit"), "Quit");
        assert_eq!(label("my__file"), "my_file");
    }
}
