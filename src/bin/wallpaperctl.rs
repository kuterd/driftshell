//! Controls the animated wallpaper: `wallpaperctl animate [seconds]`.

#[path = "wallpaper/control.rs"]
#[allow(dead_code)]
mod control;

use std::{env, io::Write, os::unix::net::UnixStream, process::ExitCode};

const USAGE: &str = "usage: wallpaperctl animate [seconds]";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let seconds = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        // Zero leaves the length to the wallpaper's settings.
        ["animate"] => Some(0.),
        ["animate", seconds] => seconds.parse::<f64>().ok().filter(|s| *s > 0.),
        _ => None,
    };
    let Some(seconds) = seconds else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    let sent = UnixStream::connect(control::socket_path())
        .and_then(|mut socket| write!(socket, "{}", (seconds * 1000.) as u64));
    match sent {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("wallpaperctl: cannot reach the wallpaper: {error}");
            ExitCode::FAILURE
        }
    }
}
