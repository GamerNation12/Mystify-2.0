//! Mystify: Spotify's page in a window of its own, with Spicetify in it.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod window;

#[cfg(windows)]
fn main() {
    // `--check <folder>` starts, writes down whether everything works, and ends. Meant for CI.
    let mut args = std::env::args_os().skip(1);
    let check = args.next().filter(|a| a == "--check").and_then(|_| args.next()).map(Into::into);
    std::process::exit(window::run(check));
}
#[cfg(not(windows))]
fn main() {
    eprintln!("Mystify needs the browser engine of Windows (WebView2), so it only runs there.");
    std::process::exit(1);
}
