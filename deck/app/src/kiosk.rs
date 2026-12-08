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

/// Launched again before the app could find its own window.
static SHOW_WHEN_READY: AtomicBool = AtomicBool::new(false);

/// GlassDeck was launched again while it's already running: show the window
/// that's there. Each step is best effort.
pub fn bring_to_front(app: &AppHandle) {
    // Tauri only knows the window once its webview has started. On a PC that
    // starts it for the first time the window is on screen seconds before that.
    // Noted before looking, so `window_ready` can't miss it.
    SHOW_WHEN_READY.store(true, Ordering::SeqCst);
    let Some(w) = app.get_webview_window("main") else {
        eprintln!("launched again: still loading, so the window is shown after that");
        return;
    };
    SHOW_WHEN_READY.store(false, Ordering::SeqCst);
    let was = w.is_minimized();
    for (step, done) in [("unminimize", w.unminimize()), ("show", w.show()), ("focus", w.set_focus())] {
        if let Err(e) = done {
            eprintln!("launched again: {step}: {e}");
        }
    }
    eprintln!("launched again: minimised before {was:?}, after {:?}", w.is_minimized());
}

/// Called once the window can be found: does what `bring_to_front` couldn't yet.
pub fn window_ready(app: &AppHandle) {
    if SHOW_WHEN_READY.swap(false, Ordering::SeqCst) {
        bring_to_front(app);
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

/// A sign-in name for the RDP client: "archie", "PC\\name" or "name@domain".
pub fn rdp_user_ok(u: &str) -> bool {
    !u.is_empty()
        && u.len() <= 104
        && !u.starts_with(['-', '/', '\\'])
        && !u.ends_with('\\')
        && u.chars().all(|c| c.is_alphanumeric() || "._-@\\".contains(c))
}

/// Opens a PC's screen in the system's remote desktop client (Displays › Remote Desktop).
/// With `user`, its sign-in prompt starts with that name filled in. The
/// password is only ever typed into that prompt.
#[tauri::command]
pub fn deck_remote_desktop(target: String, user: Option<String>) -> Result<(), String> {
    if !rdp_target_ok(&target) {
        return Err(format!("\u{201c}{target}\u{201d} isn't a PC address."));
    }
    if let Some(user) = user.filter(|u| !u.is_empty()) {
        if !rdp_user_ok(&user) {
            return Err(format!("\u{201c}{user}\u{201d} isn't a sign-in name."));
        }
        // best effort: without it the prompt still opens, with no name filled in
        if let Err(e) = hint_user(&target, &user) {
            eprintln!("remote desktop: couldn't fill in the name: {e}");
        }
    }
    open_rdp(&target)
}

/// "pc:3390" → "pc", "[::1]:3390" → "[::1]"; an address without a port as it is.
pub fn rdp_host(target: &str) -> &str {
    match target.rsplit_once(':') {
        Some((h, port))
            if !port.is_empty()
                && port.chars().all(|c| c.is_ascii_digit())
                && (h.ends_with(']') || !h.contains(':')) =>
        {
            h
        }
        _ => target,
    }
}

/// mstsc has no option for the name. It reads the last one used for each
/// address from the registry, so that's where the deck puts it: under the
/// address with its port and without, whichever mstsc looks up. The deck
/// writes it before every connection, so the two logins of a PC don't mix.
#[cfg(windows)]
fn hint_user(target: &str, user: &str) -> Result<(), String> {
    let host = rdp_host(target);
    if host != target {
        hint_at(host, user)?;
    }
    hint_at(target, user)
}

#[cfg(windows)]
fn hint_at(server: &str, user: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let key = format!(r"HKCU\Software\Microsoft\Terminal Server Client\Servers\{server}");
    let st = std::process::Command::new("reg.exe")
        .args(["add", &key, "/v", "UsernameHint", "/t", "REG_SZ", "/d", user, "/f"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if st.success() { Ok(()) } else { Err(format!("reg add: {st}")) }
}

#[cfg(not(windows))]
fn hint_user(_target: &str, _user: &str) -> Result<(), String> {
    Ok(())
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
    use super::{rdp_host, rdp_target_ok, rdp_user_ok};

    #[test]
    fn rdp_targets() {
        for ok in ["100.88.10.30", "archie-ms-7d46.tailc1b5c5.ts.net", "[fd7a:115c::1]", "pc:3390"] {
            assert!(rdp_target_ok(ok), "{ok}");
        }
        for bad in ["", "-admin", "/prompt", "a b", "pc /admin", "pc\\x", "pc;calc", "..", ".x"] {
            assert!(!rdp_target_ok(bad), "{bad}");
        }
    }

    #[test]
    fn rdp_hosts() {
        for (t, h) in
            [("pc:3390", "pc"), ("pc", "pc"), ("1.2.3.4:3390", "1.2.3.4"), ("[::1]:3390", "[::1]"), ("[::1]", "[::1]")]
        {
            assert_eq!(rdp_host(t), h);
        }
    }

    #[test]
    fn rdp_users() {
        for ok in ["archie", "tada.g", r"PC\tada", "me@example.com", "José"] {
            assert!(rdp_user_ok(ok), "{ok}");
        }
        for bad in ["", "/f", "-x", "a b", "a\"b", r"\x", r"x\", "a%PATH%", "a\nb"] {
            assert!(!rdp_user_ok(bad), "{bad}");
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
