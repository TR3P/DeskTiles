mod app;
mod clock;
mod customize;
mod desktop;
mod drop;
mod feeds;
mod log;
mod menu;
mod net;
mod paint;
mod preview;
mod recycle;
mod sampler;
mod startup;
mod tray;
mod wallpaper;

use std::process::ExitCode;
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_SETFOREGROUND};

/// Only one copy of any version runs at a time.
const INSTANCE: PCWSTR = w!(r"Local\DeskTiles_v01");
/// Set by a second copy, to open the menu of the one that is running.
const SHOW_EVENT: PCWSTR = w!(r"Local\DeskTilesShow_v1");

pub fn run() -> ExitCode {
    let has = |flag: &str| std::env::args().skip(1).any(|a| a == flag);
    if has("--smoke-test") {
        return preview::smoke_test();
    }
    // Draws the tiles into a file, to look at them without touching the desktop.
    if let Some(file) = std::env::args().skip_while(|a| a != "--preview").nth(1) {
        return preview::save(&file);
    }
    let at_startup = has("--startup");
    std::panic::set_hook(Box::new(|p| log::add(&format!("Stopped by an error: {p}"))));
    let result = unsafe {
        let Ok(mutex) = CreateMutexW(None, false, INSTANCE) else { return ExitCode::FAILURE };
        let got = WaitForSingleObject(mutex, 0);
        if got != WAIT_OBJECT_0 && got != WAIT_ABANDONED {
            if !at_startup && signal_running_copy().is_err() {
                warn("Exit the running DeskTiles version before opening this one.");
            }
            return ExitCode::SUCCESS;
        }
        // Windows releases the mutex when the process ends.
        app::run(at_startup)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log::add(&format!("Could not start: {e}"));
            warn(&format!("DeskTiles could not start.\n\n{e}"));
            ExitCode::FAILURE
        }
    }
}

unsafe fn signal_running_copy() -> Result<()> {
    SetEvent(OpenEventW(EVENT_MODIFY_STATE, false, SHOW_EVENT)?)
}

/// A UTF-16 string that ends with a zero.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Copies text into a fixed-size field, always leaving room for the final zero.
pub fn fill(dst: &mut [u16], s: &str) {
    let mut n = 0;
    for c in s.chars() {
        let mut buf = [0; 2];
        let units = c.encode_utf16(&mut buf);
        if n + units.len() >= dst.len() {
            break;
        }
        dst[n..n + units.len()].copy_from_slice(units);
        n += units.len();
    }
    dst[n] = 0;
}

/// The text before the first zero.
pub fn from_wide(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())])
}

pub fn warn(text: &str) {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("DeskTiles"), MB_ICONWARNING | MB_SETFOREGROUND) };
}
