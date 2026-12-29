#![windows_subsystem = "windows"]

mod alerts;
mod backdrop;
mod child;
mod claude;
mod codex;
mod engine;
mod gfx;
mod icons;
mod integration;
mod model;
mod net;
mod nvidia;
mod panel;
mod secret;
mod settings;
mod startup;
mod tail;
mod time;
mod ui;
mod watch;
mod window;

use std::path::PathBuf;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, FILETIME, GetLastError, LPARAM, WPARAM,
};
use windows::Win32::System::Threading::{
    CreateMutexW, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
use windows::core::w;

/// Development builds only; release builds log nothing.
pub fn debug(what: std::fmt::Arguments) {
    if cfg!(debug_assertions) {
        eprintln!("{what}");
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default()
}

pub fn exe_path() -> String {
    std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

pub fn find_in_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(name))
        .find(|p| p.is_absolute() && p.is_file())
}

/// Creation time of a running process as a FILETIME number, or `None` if it is gone.
pub fn process_started(pid: u32) -> Option<u64> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut start, mut exit, mut k, mut u) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let ok = GetProcessTimes(h, &mut start, &mut exit, &mut k, &mut u);
        let _ = CloseHandle(h);
        ok.ok()?;
        let n = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
        // An exit time means the process ended but someone still holds a handle to it.
        (n(exit) == 0).then_some(n(start))
    }
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--statusline") => return integration::forward_stdin(),
        Some("--remove-integration") => {
            // Used by the uninstaller, which stops if the user's status line could not be restored.
            let restored = integration::uninstall().is_ok();
            let _ = startup::set(false);
            let _ = secret::forget();
            std::process::exit(!restored as i32);
        }
        _ => {}
    }
    unsafe {
        let _mutex = CreateMutexW(None, false, w!("Local\\UsageWidgetInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(window::CLASS, None) {
                let _ = PostMessageW(Some(h), window::WM_SHOW, WPARAM(0), LPARAM(0));
            }
            return;
        }
        if let Err(e) = window::run() {
            use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
            MessageBoxW(
                None,
                &windows::core::HSTRING::from(format!("The widget could not start: {e}")),
                w!("Usage Widget"),
                MB_ICONERROR,
            );
        }
    }
}
