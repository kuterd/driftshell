//! The socket that `wallpaperctl` talks to. A message is a number of
//! milliseconds to animate for, as text.

use std::{
    env, fs,
    io::Read,
    os::unix::net::UnixListener,
    time::Duration,
};

pub fn socket_path() -> String {
    let runtime = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    let display = env::var("WAYLAND_DISPLAY").unwrap_or_default();
    format!("{runtime}/wallpaper-{display}.sock")
}

pub fn listen() -> std::io::Result<UnixListener> {
    // A previous run may have left the file behind.
    let _ = fs::remove_file(socket_path());
    UnixListener::bind(socket_path())
}

/// Waits for the next request.
pub fn receive(listener: &UnixListener) -> Option<Duration> {
    let (stream, _) = listener.accept().ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    let mut text = String::new();
    stream.take(16).read_to_string(&mut text).ok()?;
    let millis: u64 = text.trim().parse().ok()?;
    Some(Duration::from_millis(millis.min(60_000)))
}
