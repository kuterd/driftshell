//! Bluetooth through BlueZ's D-Bus service, which every distribution that
//! supports Bluetooth ships. Without it, or without an adapter, there is nothing
//! to show and nothing here fails.

use std::{collections::HashMap, sync::OnceLock, time::Duration};

use zbus::{
    blocking::{Connection, connection::Builder},
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

const SERVICE: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";

type Interfaces = HashMap<String, HashMap<String, OwnedValue>>;
type Objects = HashMap<OwnedObjectPath, Interfaces>;

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub path: String,
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Adapter {
    pub path: String,
    pub powered: bool,
    /// Paired devices, the connected ones first.
    pub devices: Vec<Device>,
}

fn connect_bus(timeout: Duration) -> Option<Connection> {
    Builder::system().ok()?.method_timeout(timeout).build().ok()
}

/// For reading, which must never hold the bar up for long.
fn reader() -> Option<&'static Connection> {
    static BUS: OnceLock<Option<Connection>> = OnceLock::new();
    BUS.get_or_init(|| connect_bus(Duration::from_secs(2)))
        .as_ref()
}

/// For actions: connecting to a device can take a while.
fn actor() -> Option<&'static Connection> {
    static BUS: OnceLock<Option<Connection>> = OnceLock::new();
    BUS.get_or_init(|| connect_bus(Duration::from_secs(30)))
        .as_ref()
}

fn flag(properties: &HashMap<String, OwnedValue>, key: &str) -> bool {
    properties
        .get(key)
        .and_then(|v| v.downcast_ref::<bool>().ok())
        .unwrap_or(false)
}

fn parse(objects: &Objects) -> Option<Adapter> {
    // The first adapter, usually hci0.
    let (path, properties) = objects
        .iter()
        .filter_map(|(path, all)| Some((path.as_str(), all.get(ADAPTER)?)))
        .min_by_key(|(path, _)| *path)?;
    let mut devices: Vec<Device> = objects
        .iter()
        .filter_map(|(device, all)| {
            let properties = all.get(DEVICE)?;
            let ours = device.as_str().starts_with(&format!("{path}/"));
            if !ours || !flag(properties, "Paired") {
                return None;
            }
            let battery = all
                .get("org.bluez.Battery1")
                .and_then(|b| b.get("Percentage"))
                .and_then(|v| v.downcast_ref::<u8>().ok());
            let name = ["Alias", "Name", "Address"]
                .iter()
                .find_map(|key| properties.get(*key)?.downcast_ref::<&str>().ok())
                .unwrap_or("Unnamed device");
            Some(Device {
                path: device.to_string(),
                name: name.to_string(),
                connected: flag(properties, "Connected"),
                battery,
            })
        })
        .collect();
    devices.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    Some(Adapter {
        path: path.to_string(),
        powered: flag(properties, "Powered"),
        devices,
    })
}

pub fn read() -> Option<Adapter> {
    let reply = reader()?
        .call_method(
            Some(SERVICE),
            "/",
            Some("org.freedesktop.DBus.ObjectManager"),
            "GetManagedObjects",
            &(),
        )
        .ok()?;
    parse(&reply.body().deserialize::<Objects>().ok()?)
}

pub fn set_powered(adapter: &str, on: bool) -> zbus::Result<()> {
    let bus = actor().ok_or(zbus::Error::Failure("no system bus".into()))?;
    bus.call_method(
        Some(SERVICE),
        adapter,
        Some("org.freedesktop.DBus.Properties"),
        "Set",
        &(ADAPTER, "Powered", Value::from(on)),
    )?;
    Ok(())
}

pub fn set_connected(device: &str, on: bool) -> zbus::Result<()> {
    let bus = actor().ok_or(zbus::Error::Failure("no system bus".into()))?;
    let method = if on { "Connect" } else { "Disconnect" };
    bus.call_method(Some(SERVICE), device, Some(DEVICE), method, &())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a stand-in for BlueZ on the bus named by DBUS_SYSTEM_BUS_ADDRESS.
    #[test]
    #[ignore]
    fn against_a_stand_in() {
        let before = read().expect("an adapter");
        let device = &before.devices[0];
        set_connected(&device.path, !device.connected).unwrap();
        set_powered(&before.path, !before.powered).unwrap();
        let after = read().unwrap();
        assert_eq!(after.powered, !before.powered);
        let same = after
            .devices
            .iter()
            .find(|d| d.path == device.path)
            .unwrap();
        assert_eq!(same.connected, !device.connected);
    }
}
