#![cfg_attr(windows, windows_subsystem = "windows")]

mod activity;
mod bridge;
#[cfg(windows)]
mod dictation;
mod markdown;
mod orbit;
mod session;
#[cfg(windows)]
mod window;
mod workshop;

use session::{Action, Model};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

enum Input {
    Ui(Action),
    FromWorker(u64, bridge::Output),
    Built(String, bool, String, bool),
    Close,
}

#[cfg(windows)]
fn main() -> Result<()> {
    window::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("L’interface de bureau nécessite Windows et WebView2.");
}
