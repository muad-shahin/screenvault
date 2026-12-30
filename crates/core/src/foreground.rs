//! Foreground-window detection: which app is the user looking at?
//!
//! Unlike the dictation app (which deliberately never reads window
//! titles), ScreenVault DOES collect the foreground window title: "find
//! the frame where that document/tab was open" is a core search use
//! case, and the title is stored locally only. The privacy guard runs on
//! this info *before* capture, so sensitive windows (password managers,
//! private browsing, banking) are never captured or stored at all.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForegroundWindow {
    /// Process image name, e.g. `chrome.exe`.
    pub process_name: String,
    /// Display name derived from the process, e.g. `Chrome`.
    pub display_name: String,
    /// Window title text (may be empty).
    pub window_title: String,
}

pub trait ForegroundProvider {
    /// Current foreground window, or `None` when it cannot be determined
    /// (desktop focused, permission error, unsupported platform). The
    /// pipeline treats `None` as "unknown app" and still captures —
    /// the privacy guard simply has nothing to match against.
    fn foreground(&self) -> Option<ForegroundWindow>;
}

/// Configurable mock for tests/demo; also the Linux fallback.
#[derive(Debug, Clone, Default)]
pub struct MockForegroundProvider {
    window: Option<ForegroundWindow>,
}

impl MockForegroundProvider {
    pub fn new(window: Option<ForegroundWindow>) -> Self {
        Self { window }
    }

    pub fn with_app(process_name: &str, window_title: &str) -> Self {
        Self::new(Some(ForegroundWindow {
            process_name: process_name.to_string(),
            display_name: display_name_for_process(process_name),
            window_title: window_title.to_string(),
        }))
    }
}

impl ForegroundProvider for MockForegroundProvider {
    fn foreground(&self) -> Option<ForegroundWindow> {
        self.window.clone()
    }
}

/// Derive a display name from a process image name: strip directories and
/// the `.exe` suffix, then title-case the first letter
/// (`chrome.exe` -> `Chrome`, `Code.exe` -> `Code`). Reading the real
/// FileDescription from version resources is a Stage-3 nicety; the stem
/// is recognizable and stable for grouping/filtering.
pub fn display_name_for_process(process_name: &str) -> String {
    let base = process_name
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(process_name);
    let stem = base
        .strip_suffix(".exe")
        .or_else(|| base.strip_suffix(".EXE"))
        .unwrap_or(base);
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// Windows foreground detection via Win32:
/// `GetForegroundWindow` -> `GetWindowThreadProcessId` ->
/// `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` +
/// `QueryFullProcessImageNameW` for the process name, and
/// `GetWindowTextW` for the title. Any failure degrades to `None` or an
/// empty field rather than an error: capture should not die because a
/// title could not be read.
#[cfg(windows)]
#[derive(Debug, Default)]
pub struct WindowsForegroundProvider;

#[cfg(windows)]
impl ForegroundProvider for WindowsForegroundProvider {
    fn foreground(&self) -> Option<ForegroundWindow> {
        use windows::core::PWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
        };

        // SAFETY: all calls use valid handles/buffers owned by this fn.
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() {
                return None;
            }

            let mut title_buf = [0u16; 512];
            let title_len = GetWindowTextW(hwnd, &mut title_buf);
            let window_title = if title_len > 0 {
                String::from_utf16_lossy(&title_buf[..title_len as usize])
            } else {
                String::new()
            };

            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let mut process_name = String::new();
            if pid != 0 {
                if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                    let mut path_buf = [0u16; 1024];
                    let mut size = path_buf.len() as u32;
                    if QueryFullProcessImageNameW(
                        handle,
                        PROCESS_NAME_WIN32,
                        PWSTR(path_buf.as_mut_ptr()),
                        &mut size,
                    )
                    .is_ok()
                    {
                        let path = String::from_utf16_lossy(&path_buf[..size as usize]);
                        process_name = path.rsplit('\\').next().unwrap_or(&path).to_string();
                    }
                    let _ = CloseHandle(handle);
                }
            }

            Some(ForegroundWindow {
                display_name: display_name_for_process(&process_name),
                process_name,
                window_title,
            })
        }
    }
}

/// Platform default provider: real Win32 on Windows, mock (`None`) on
/// Linux so headless builds/tests behave deterministically.
#[cfg(windows)]
pub type PlatformForegroundProvider = WindowsForegroundProvider;
#[cfg(not(windows))]
pub type PlatformForegroundProvider = MockForegroundProvider;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_name_derivation() {
        assert_eq!(display_name_for_process("chrome.exe"), "Chrome");
        assert_eq!(display_name_for_process("Code.exe"), "Code");
        assert_eq!(
            display_name_for_process(r"C:\Program Files\1Password\1Password.exe"),
            "1Password"
        );
        assert_eq!(display_name_for_process("firefox"), "Firefox");
        assert_eq!(display_name_for_process(""), "");
    }

    #[test]
    fn mock_returns_configured_window() {
        let mock = MockForegroundProvider::with_app("notepad.exe", "notes.txt - Notepad");
        let fg = mock.foreground().unwrap();
        assert_eq!(fg.process_name, "notepad.exe");
        assert_eq!(fg.display_name, "Notepad");
        assert_eq!(fg.window_title, "notes.txt - Notepad");
        assert!(MockForegroundProvider::default().foreground().is_none());
    }
}
