//! The user's own buttons: what their commands print, and what clicks run.

use std::{process::Command, time::Duration};

use gpui::{AsyncApp, Context};

use crate::{config::Button, sys};

/// Longest text a button shows.
const LIMIT: usize = 40;

/// Runs a line in the shell and returns the first line it prints. A command
/// that hangs is given up on, so it cannot pile up.
fn run(line: &str) -> String {
    let output = Command::new("timeout")
        .args(["5", "sh", "-c", line])
        .output();
    let text = output.map(|o| o.stdout).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    text.lines()
        .next()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(LIMIT)
        .collect()
}

/// Something that holds the text of each button.
pub trait Shows: 'static {
    fn set_output(&mut self, index: usize, text: String, cx: &mut Context<Self>)
    where
        Self: Sized;
}

async fn refresh<T: Shows>(
    this: &gpui::WeakEntity<T>,
    index: usize,
    command: String,
    cx: &mut AsyncApp,
) -> bool {
    let text = cx
        .background_executor()
        .spawn(async move { run(&command) })
        .await;
    this.update(cx, |shown, cx| shown.set_output(index, text, cx))
        .is_ok()
}

/// Keeps a button's text up to date.
pub fn poll<T: Shows>(index: usize, button: &'static Button, cx: &mut Context<T>) {
    let Some(command) = button.command.clone() else {
        return;
    };
    let every = Duration::from_secs(button.interval.max(1));
    cx.spawn(async move |this, cx| {
        while refresh(&this, index, command.clone(), cx).await {
            cx.background_executor().timer(every).await;
        }
    })
    .detach();
}

/// Runs what a click asks for, then reads the text again straight away.
pub fn act<T: Shows>(
    index: usize,
    button: &'static Button,
    action: &'static str,
    cx: &mut Context<T>,
) {
    // Not `run`: what is started here may be meant to stay open.
    sys::spawn("sh", vec!["-c".into(), action.to_string()]);
    cx.spawn(async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(150))
            .await;
        if let Some(command) = button.command.clone() {
            refresh(&this, index, command, cx).await;
        }
    })
    .detach();
}
