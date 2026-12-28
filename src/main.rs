#![windows_subsystem = "windows"]

#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    win::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("DeskTiles runs on Windows only.");
}
