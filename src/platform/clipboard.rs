//! Platform system clipboard abstraction with in-memory fallback buffer.
//! Supports Linux/FreeBSD (`wl-copy`/`wl-paste`, `xclip`, `xsel`) and Windows (`clip`, PowerShell).
//! Maintains `INTERNAL_CLIPBOARD` for embedded targets, WASM, and unit tests.

static INTERNAL_CLIPBOARD: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
#[cfg(all(not(test), any(target_os = "linux", target_os = "freebsd", target_os = "windows")))]
static SYSTEM_CLIPBOARD_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn get_clipboard() -> String {
    #[cfg(all(not(test), any(target_os = "linux", target_os = "freebsd")))]
    {
        let on_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let read_x11 = || {
            read_from_command(
                std::process::Command::new("xclip").args(["-selection", "clipboard", "-o"]),
            )
            .or_else(|| {
                read_from_command(
                    std::process::Command::new("xsel").args(["--clipboard", "--output"]),
                )
            })
        };
        let read_wayland = || {
            read_from_command(std::process::Command::new("wl-paste").arg("--no-newline"))
        };
        let system_text = if on_wayland {
            read_wayland().or_else(read_x11)
        } else {
            read_x11().or_else(read_wayland)
        };
        if let Some(text) = system_text {
            return text;
        }
    }

    #[cfg(all(not(test), target_os = "windows"))]
    {
        if let Some(text) = read_from_command(
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", "Get-Clipboard"]),
        ) {
            return text;
        }
    }

    if let Ok(g) = INTERNAL_CLIPBOARD.lock() {
        g.clone()
    } else {
        String::new()
    }
}

pub fn set_clipboard(text: &str) {
    if let Ok(mut g) = INTERNAL_CLIPBOARD.lock() {
        *g = text.to_string();
    }

    #[cfg(all(not(test), any(target_os = "linux", target_os = "freebsd", target_os = "windows")))]
    {
        let text = text.to_string();
        if let Err(error) = std::thread::Builder::new()
            .name("clipboard-write".to_string())
            .spawn(move || set_system_clipboard(&text))
        {
            crate::log_warn!("Clipboard", "Could not start clipboard worker: {}", error);
        }
    }
}

#[cfg(test)]
pub(crate) fn internal_clipboard_text() -> String {
    INTERNAL_CLIPBOARD
        .lock()
        .expect("clipboard lock poisoned")
        .clone()
}

#[cfg(test)]
pub(crate) static CLIPBOARD_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(all(not(test), any(target_os = "linux", target_os = "freebsd")))]
fn set_system_clipboard(text: &str) {
    let _guard = SYSTEM_CLIPBOARD_LOCK.lock().ok();
    let on_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let write_x11 = || {
        write_to_command(
            std::process::Command::new("xclip").args(["-selection", "clipboard", "-in"]),
            text,
        ) || write_to_command(
            std::process::Command::new("xsel").args(["--clipboard", "--input"]),
            text,
        )
    };
    let write_wayland = || {
        write_to_command(
            std::process::Command::new("wl-copy").args(["--type", "text/plain;charset=utf-8"]),
            text,
        )
    };
    let copied = if on_wayland {
        write_wayland() || write_x11()
    } else {
        write_x11() || write_wayland()
    };
    if !copied {
        crate::log_warn!("Clipboard", "No supported system clipboard command succeeded");
    }
}

#[cfg(all(not(test), target_os = "windows"))]
fn set_system_clipboard(text: &str) {
    let _guard = SYSTEM_CLIPBOARD_LOCK.lock().ok();
    if !write_to_command(&mut std::process::Command::new("clip"), text)
        && !write_to_command(
            std::process::Command::new("powershell").args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[Console]::In.ReadToEnd() | Set-Clipboard",
            ]),
            text,
        )
    {
        crate::log_warn!("Clipboard", "Could not access system clipboard");
    }
}

#[cfg(all(not(test), any(target_os = "linux", target_os = "freebsd", target_os = "windows")))]
fn read_from_command(command: &mut std::process::Command) -> Option<String> {
    let out = command.stderr(std::process::Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8(out.stdout).ok()?;
    let trimmed = s.trim_matches(|c| c == '\r' || c == '\n').to_string();
    (!trimmed.is_empty()).then_some(trimmed)
}

#[cfg(all(not(test), any(target_os = "linux", target_os = "freebsd", target_os = "windows")))]
fn write_to_command(command: &mut std::process::Command, text: &str) -> bool {
    use std::io::Write;
    let Ok(mut child) = command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    let Some(mut stdin) = child.stdin.take() else {
        return false;
    };
    if stdin.write_all(text.as_bytes()).is_err() {
        return false;
    }
    drop(stdin);
    child.wait().map(|status| status.success()).unwrap_or(false)
}

