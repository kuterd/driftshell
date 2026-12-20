//! The `org.kde.StatusNotifierWatcher` service, where apps announce tray icons.

use std::{fs, sync::mpsc};

use zbus::{blocking::Connection, message::Header, object_server::SignalEmitter};

use crate::ipc;

pub const NAME: &str = "org.kde.StatusNotifierWatcher";
const PATH: &str = "/StatusNotifierWatcher";

/// Where one app's icon is: its name on the bus and the object there.
#[derive(Clone, Debug, PartialEq)]
pub struct Address {
    pub bus: String,
    pub path: String,
}

impl Address {
    /// Apps give either a bus name or an object path on their own connection.
    fn new(service: &str, sender: &str) -> Self {
        let (bus, path) = if service.starts_with('/') {
            (sender, service)
        } else {
            (service, "/StatusNotifierItem")
        };
        Address {
            bus: bus.into(),
            path: path.into(),
        }
    }

    pub fn id(&self) -> String {
        format!("{}{}", self.bus, self.path)
    }
}

pub struct Watcher {
    pub items: Vec<Address>,
    changed: mpsc::Sender<()>,
}

impl Watcher {
    /// Remembered on disk, as apps do not all announce themselves again when
    /// the shell restarts.
    pub fn new(changed: mpsc::Sender<()>) -> Self {
        let items = fs::read_to_string(ipc::path("tray"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| line.split_once(' '))
            .map(|(bus, path)| Address {
                bus: bus.into(),
                path: path.into(),
            })
            .collect();
        Watcher { items, changed }
    }

    pub fn save(&self) {
        let text: String = self
            .items
            .iter()
            .map(|a| format!("{} {}\n", a.bus, a.path))
            .collect();
        let _ = fs::write(ipc::path("tray"), text);
    }
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    async fn register_status_notifier_item(
        &mut self,
        service: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) {
        let sender = header.sender().map(|s| s.to_string()).unwrap_or_default();
        let address = Address::new(&service, &sender);
        if !self.items.contains(&address) {
            let _ = Self::status_notifier_item_registered(&emitter, &address.id()).await;
            self.items.push(address);
            self.save();
        }
        let _ = self.changed.send(());
    }

    fn register_status_notifier_host(&self, _service: String) {}

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.iter().map(Address::id).collect()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }

    #[zbus(signal)]
    async fn status_notifier_item_registered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;
}

pub fn start(changed: mpsc::Sender<()>) -> zbus::Result<Connection> {
    zbus::blocking::connection::Builder::session()?
        // An app that hangs must not freeze the whole tray.
        .method_timeout(std::time::Duration::from_secs(2))
        .serve_at(PATH, Watcher::new(changed))?
        .name(NAME)?
        .build()
}

pub fn items(connection: &Connection) -> zbus::Result<Vec<Address>> {
    let watcher = connection.object_server().interface::<_, Watcher>(PATH)?;
    let items = watcher.get().items.clone();
    Ok(items)
}

/// Forgets icons whose apps have gone.
pub fn remove(connection: &Connection, gone: &[Address]) -> zbus::Result<()> {
    let watcher = connection.object_server().interface::<_, Watcher>(PATH)?;
    let mut watcher = watcher.get_mut();
    watcher.items.retain(|a| !gone.contains(a));
    watcher.save();
    Ok(())
}
