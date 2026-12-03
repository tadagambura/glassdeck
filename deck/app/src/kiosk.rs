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
