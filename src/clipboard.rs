//! Clipboard history, fed by `wl-paste --watch` from wl-clipboard.
//!
//! It is kept in the runtime directory, which is private to the user and gone
//! after a reboot. Text that a password manager marks as secret is left out.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    process::{Command, Stdio},
    thread,
};

use gpui::{App, Global};

use crate::{config, ipc, sys};

/// Anything longer is not kept.
const LONGEST: usize = 100_000;

#[derive(Default)]
pub struct History {
    /// Newest first.
    pub entries: Vec<String>,
}

impl Global for History {}

pub fn available() -> bool {
    config::get().clipboard.enabled && sys::installed("wl-paste") && sys::installed("wl-copy")
}

fn save(entries: &[String]) {
    // Readable by nobody else, whatever the umask says.
    let file = fs::File::options()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(ipc::path("clipboard"));
    let written = file.and_then(|mut f| f.write_all(&serde_json::to_vec(entries)?));
    if let Err(error) = written {
        eprintln!("driftshell: clipboard: {error}");
    }
}

/// Puts `text` at the top, without keeping it twice.
fn add(entries: &mut Vec<String>, text: String, limit: usize) {
    entries.retain(|entry| *entry != text);
    entries.insert(0, text);
    entries.truncate(limit);
}

/// Whether what is offered, listed by type, is text that may be remembered.
fn wanted(types: &str) -> bool {
    let secret = types.lines().any(|t| t == "x-kde-passwordManagerHint");
    let text = types
        .lines()
        .any(|t| t.starts_with("text/plain") || t == "UTF8_STRING");
    text && !secret
}

fn current() -> Option<String> {
    let types = sys::output("wl-paste", &["--list-types"])?;
    if !wanted(&types) {
        return None;
    }
    let text = sys::output("wl-paste", &["--no-newline", "--type", "text"])?;
    (!text.trim().is_empty() && text.len() <= LONGEST).then_some(text)
}

/// Sends the clipboard's text each time it changes.
fn watch(found: async_channel::Sender<String>) {
    thread::spawn(move || {
        let mut command = Command::new("wl-paste");
        command.args(["--watch", "echo"]).stdout(Stdio::piped());
        // SAFETY: prctl is safe to call between fork and exec. It ends the
        // watcher along with the shell, which would otherwise leave it running.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let Ok(mut child) = command.spawn() else {
            return eprintln!("driftshell: cannot watch the clipboard");
        };
        if let Some(out) = child.stdout.take() {
            for line in BufReader::new(out).lines() {
                if line.is_err() {
                    break;
                }
                if let Some(text) = current()
                    && found.send_blocking(text).is_err()
                {
                    break;
                }
            }
        }
        let _ = child.wait();
    });
}

pub fn serve(cx: &mut App) {
    let entries = fs::read(ipc::path("clipboard"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    cx.set_global(History { entries });
    if !available() {
        return;
    }
    let (found, updates) = async_channel::unbounded();
    watch(found);
    cx.spawn(async move |cx| {
        while let Ok(text) = updates.recv().await {
            cx.update(|cx| {
                let history = cx.global_mut::<History>();
                add(&mut history.entries, text, config::get().clipboard.limit);
                save(&history.entries);
            });
        }
    })
    .detach();
}

/// Puts an earlier entry back on the clipboard.
pub fn copy(text: String) {
    thread::spawn(move || {
        let child = Command::new("wl-copy")
            .args(["--type", "text/plain;charset=utf-8"])
            .stdin(Stdio::piped())
            .spawn();
        let done = child.and_then(|mut child| {
            if let Some(mut input) = child.stdin.take() {
                input.write_all(text.as_bytes())?;
            }
            child.wait()
        });
        if let Err(error) = done {
            eprintln!("driftshell: wl-copy: {error}");
        }
    });
}

/// Forgets everything, the clipboard itself included, so that it does not come
/// straight back.
pub fn clear(cx: &mut App) {
    cx.global_mut::<History>().entries.clear();
    save(&[]);
    sys::spawn("wl-copy", vec!["--clear".into()]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_first_without_repeats() {
        let mut entries = Vec::new();
        for text in ["a", "b", "a", "c"] {
            add(&mut entries, text.into(), 2);
        }
        assert_eq!(entries, ["c", "a"]);
    }

    #[test]
    fn secrets_and_pictures_are_left_out() {
        assert!(wanted("text/plain;charset=utf-8\nTEXT"));
        assert!(!wanted("text/plain\nx-kde-passwordManagerHint"));
        assert!(!wanted("image/png"));
    }
}
