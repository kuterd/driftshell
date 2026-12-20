//! The `org.freedesktop.Notifications` D-Bus service, which apps send to.

use std::collections::HashMap;

use zbus::{blocking::Connection, zvariant::OwnedValue};

pub const PATH: &str = "/org/freedesktop/Notifications";
pub const NAME: &str = "org.freedesktop.Notifications";

pub struct Incoming {
    pub id: u32,
    pub app: String,
    pub summary: String,
    pub body: String,
    /// 0 low, 1 normal, 2 critical.
    pub urgency: u8,
    /// Whether clicking it can be reported back to the app.
    pub has_default_action: bool,
    /// Milliseconds; -1 leaves it to us and 0 means never.
    pub timeout: i32,
}

impl Incoming {
    /// The shell's own warning that the settings file was not used.
    pub fn config_error(error: &str) -> Self {
        Incoming {
            id: u32::MAX,
            app: "driftshell".into(),
            summary: "Settings not applied".into(),
            body: error.into(),
            urgency: 2,
            has_default_action: false,
            timeout: -1,
        }
    }
}

pub enum Event {
    Show(Incoming),
    Close(u32),
}

struct Server {
    events: async_channel::Sender<Event>,
    last_id: u32,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        app_name: String,
        replaces_id: u32,
        _app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id > 0 {
            replaces_id
        } else {
            self.last_id += 1;
            self.last_id
        };
        let urgency = hints
            .get("urgency")
            .and_then(|v| v.downcast_ref::<u8>().ok())
            .unwrap_or(1);
        let _ = self.events.try_send(Event::Show(Incoming {
            id,
            app: app_name,
            summary,
            body,
            urgency,
            // Actions come in pairs of key and label.
            has_default_action: actions.iter().step_by(2).any(|key| key == "default"),
            timeout: expire_timeout,
        }));
        id
    }

    fn close_notification(&mut self, id: u32) {
        let _ = self.events.try_send(Event::Close(id));
    }

    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".into(), "actions".into()]
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        let version = env!("CARGO_PKG_VERSION");
        (
            "driftshell".into(),
            "driftshell".into(),
            version.into(),
            "1.2".into(),
        )
    }
}

/// Claims the service; fails while another notification daemon holds it.
pub fn start(events: async_channel::Sender<Event>, last_id: u32) -> zbus::Result<Connection> {
    zbus::blocking::connection::Builder::session()?
        .serve_at(PATH, Server { events, last_id })?
        .name(NAME)?
        .build()
}
