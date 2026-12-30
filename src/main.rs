#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod windows_app;

#[cfg(windows)]
fn main() {
    windows_app::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("LATCH 0.0.0.4 is a Windows application. Build it for x86_64-pc-windows-msvc.");
}
