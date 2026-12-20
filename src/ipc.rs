//! The socket through which `driftshell launcher` reaches the running shell.

use std::{
    env, fs,
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    time::Duration,
};

use crate::launcher::{Panel, Request};

pub fn path(extension: &str) -> String {
    let runtime = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    let display = env::var("WAYLAND_DISPLAY").unwrap_or_default();
    format!("{runtime}/driftshell-{display}.{extension}")
}

pub fn send(request: Request) -> std::io::Result<()> {
    let mut stream = UnixStream::connect(path("sock"))?;
    stream.write_all(&[request.panel as u8, request.toggle as u8])
}

pub fn listen() -> std::io::Result<UnixListener> {
    // A previous run may have left the file behind.
    let _ = fs::remove_file(path("sock"));
    UnixListener::bind(path("sock"))
}

/// Waits for the next request.
pub fn receive(listener: &UnixListener) -> Option<Request> {
    let (mut stream, _) = listener.accept().ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    let mut bytes = [0; 2];
    stream.read_exact(&mut bytes).ok()?;
    Some(Request {
        panel: match bytes[0] {
            1 => Panel::System,
            2 => Panel::Power,
            3 => Panel::History,
            4 => Panel::Network,
            _ => Panel::Apps,
        },
        toggle: bytes[1] == 1,
    })
}
