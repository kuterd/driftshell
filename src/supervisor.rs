//! Keeps the bar or wallpaper running. The parent process never touches Wayland: it runs the
//! UI as a child and restarts it when monitors change or when it dies.

use std::{
    env,
    fs::File,
    io::{BufRead, BufReader},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::OnceLock,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use crate::config::Stamp;

/// Argument that makes the program draw the bar instead of supervising it.
pub const UI_FLAG: &str = "--ui";

/// Hyprland's event stream, one event per line.
pub fn event_socket() -> Option<UnixStream> {
    let runtime = env::var("XDG_RUNTIME_DIR").ok()?;
    let instance = env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    UnixStream::connect(format!("{runtime}/hypr/{instance}/.socket2.sock")).ok()
}

/// This program's file, looked up once at start. After a rebuild replaces the
/// file, Linux no longer gives a usable path for the running one.
fn program() -> &'static Path {
    static PROGRAM: OnceLock<PathBuf> = OnceLock::new();
    PROGRAM.get_or_init(|| env::current_exe().unwrap_or_default())
}

fn name() -> String {
    program()
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn start_ui() -> std::io::Result<Child> {
    let mut command = Command::new(program());
    command
        .args(env::args_os().skip(1))
        .arg(UI_FLAG)
        .env("RUST_BACKTRACE", "1");
    let runtime = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    if let Ok(log) = File::options()
        .create(true)
        .append(true)
        .open(format!("{runtime}/{}.log", name()))
    {
        command.stderr(log);
    }
    command.spawn()
}

/// Sends a message for each monitor that is plugged in or removed.
fn monitor_changes() -> mpsc::Receiver<()> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        // Holding on to the sender keeps the channel open without Hyprland.
        let Some(socket) = event_socket() else {
            loop {
                thread::park();
            }
        };
        for line in BufReader::new(socket).split(b'\n') {
            let Ok(line) = line else { break };
            let changed =
                line.starts_with(b"monitoradded>>") || line.starts_with(b"monitorremoved>>");
            if changed && sender.send(()).is_err() {
                break;
            }
        }
    });
    receiver
}

/// `stamp` changes when the settings the UI reads do.
pub fn run(stamp: fn() -> Stamp) -> std::io::Result<()> {
    // Before anything can replace the file.
    program();
    let changes = monitor_changes();
    let mut settings = stamp();
    let mut ui = start_ui()?;
    let mut started = Instant::now();
    let mut quick_failures = 0;

    loop {
        let restart = match changes.recv_timeout(Duration::from_millis(500)) {
            Ok(()) => {
                // Let the layout settle; one unplug can report several events.
                while changes.recv_timeout(Duration::from_secs(1)).is_ok() {}
                quick_failures = 0;
                true
            }
            // New settings are picked up by starting the UI afresh.
            Err(RecvTimeoutError::Timeout) if stamp() != settings => {
                settings = stamp();
                quick_failures = 0;
                true
            }
            Err(RecvTimeoutError::Timeout) => match ui.try_wait()? {
                Some(status) => {
                    eprintln!("{}: UI exited ({status}), restarting", name());
                    quick_failures = if started.elapsed() < Duration::from_secs(10) {
                        quick_failures + 1
                    } else {
                        0
                    };
                    // Back off so a bar that cannot start does not spin.
                    thread::sleep(Duration::from_secs(1 << quick_failures.min(5)));
                    true
                }
                None => false,
            },
            // Hyprland has gone away, so the session is over.
            Err(RecvTimeoutError::Disconnected) => {
                let _ = ui.kill();
                let _ = ui.wait();
                return Ok(());
            }
        };
        if restart {
            let _ = ui.kill();
            let _ = ui.wait();
            ui = start_ui()?;
            started = Instant::now();
        }
    }
}
