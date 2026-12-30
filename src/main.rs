#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod windows_app;

#[cfg(windows)]
fn main() {
    if let Err(error) = windows_app::run() {
        eprintln!("LATCH could not start: {error}");
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("LATCH 0.0.0.11 is a Windows application. Build it for x86_64-pc-windows-msvc.");
}
