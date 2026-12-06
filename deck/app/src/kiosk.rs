//! A deck that lives on a desk (docs/DECK.md §3): full screen, and the
//! screen kept on, but only while GlassDeck is the window in front.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Manager, WebviewWindow};

#[derive(Debug)]
pub struct Awake {
    /// The person turned "keep the screen on" on.
    wanted: AtomicBool,
    /// GlassDeck is the window in front.
    focused: AtomicBool,
}

impl Default for Awake {
    fn default() -> Self {
        Self { wanted: AtomicBool::new(false), focused: AtomicBool::new(true) }
    }
}

fn apply(app: &AppHandle) {
    let st = app.state::<Awake>();
    let on = st.wanted.load(Ordering::Relaxed) && st.focused.load(Ordering::Relaxed);
    // Windows keeps this per thread, so it's always set from the main thread.
    let _ = app.run_on_main_thread(move || power::keep_awake(on));
}

/// Called on every focus change of the deck window.
pub fn focus_changed(app: &AppHandle, focused: bool) {
    app.state::<Awake>().focused.store(focused, Ordering::Relaxed);
    apply(app);
}

/// GlassDeck was launched again while it's already running: show the window
/// that's there. Each step is best effort; the window may still be starting.
pub fn bring_to_front(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Full screen on or off. Returns whether it's full screen now.
#[tauri::command]
pub fn deck_fullscreen(window: WebviewWindow, on: bool) -> Result<bool, String> {
    window.set_fullscreen(on).map_err(|e| e.to_string())?;
    window.is_fullscreen().map_err(|e| e.to_string())
}

/// Keep the screen on (and the PC from sleeping) while GlassDeck is in front.
#[tauri::command]
pub fn deck_keep_awake(app: AppHandle, on: bool) {
    app.state::<Awake>().wanted.store(on, Ordering::Relaxed);
    apply(&app);
}

/// A host name, IPv4 or bracketed IPv6 for the RDP client: letters, digits,
/// '.', '-', ':' and brackets only, so it can't become a client option.
pub fn rdp_target_ok(t: &str) -> bool {
    !t.is_empty()
        && t.len() <= 253
        && !t.starts_with(['-', '/', '.', ':'])
        && t.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c))
}

/// Opens a PC's screen in the system's remote desktop client (Mobile Display).
#[tauri::command]
pub fn deck_remote_desktop(target: String) -> Result<(), String> {
    if !rdp_target_ok(&target) {
        return Err(format!("\u{201c}{target}\u{201d} isn't a PC address."));
    }
    open_rdp(&target)
}

#[cfg(windows)]
fn open_rdp(target: &str) -> Result<(), String> {
    std::process::Command::new("mstsc.exe")
        .arg(format!("/v:{target}"))
        .spawn()
        .map(drop)
        .map_err(|e| format!("Couldn't open Remote Desktop: {e}"))
}

#[cfg(not(windows))]
fn open_rdp(_target: &str) -> Result<(), String> {
    Err("Remote desktop opens from the Windows deck. Here, use an RDP app.".into())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::rdp_target_ok;

    #[test]
    fn rdp_targets() {
        for ok in ["100.88.10.30", "archie-ms-7d46.tailc1b5c5.ts.net", "[fd7a:115c::1]", "pc:3390"] {
            assert!(rdp_target_ok(ok), "{ok}");
        }
        for bad in ["", "-admin", "/prompt", "a b", "pc /admin", "pc\\x", "pc;calc", "..", ".x"] {
            assert!(!rdp_target_ok(bad), "{bad}");
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod power {
    use windows_sys::Win32::System::Power::{
        ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };

    pub fn keep_awake(on: bool) {
        let flags = if on { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
        // SAFETY: no pointers; it only sets this thread's execution state.
        unsafe { SetThreadExecutionState(flags) };
    }
}

#[cfg(not(windows))]
mod power {
    /// Only the Windows deck keeps the screen on.
    pub fn keep_awake(_on: bool) {}
}
