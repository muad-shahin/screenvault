//! Launch-at-startup.
//!
//! Windows: the per-user `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
//! key, value `ScreenVault` = quoted path to the current exe. This is
//! the standard, no-admin, user-visible mechanism (it shows up in Task
//! Manager → Startup). Implemented directly with the `windows` crate
//! instead of `tauri-plugin-autostart` to keep the dependency surface
//! small and the behavior obvious.
//!
//! Other platforms: documented no-op (Linux is a dev/demo target;
//! macOS is not a shipping target for ScreenVault). The settings toggle
//! still persists so the choice survives, it just has no OS effect
//! there — the UI labels it accordingly via `get_status.platform`.

/// Apply the launch-at-startup preference. Errors are returned as
/// strings for the UI; a failure here never blocks saving settings.
pub fn set_launch_at_startup(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows_impl::set(enabled)
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        eprintln!(
            "[screenvault] launch-at-startup is a no-op on this platform \
             (Windows Run key only); preference persisted"
        );
        Ok(())
    }
}

#[cfg(windows)]
mod windows_impl {
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };

    const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const VALUE_NAME: PCWSTR = w!("ScreenVault");

    pub fn set(enabled: bool) -> Result<(), String> {
        let mut key = HKEY::default();
        // SAFETY: RUN_KEY is a static null-terminated wide string; `key`
        // is closed on every path below.
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, Some(0), KEY_SET_VALUE, &mut key) };
        if status.0 != 0 {
            return Err(format!("could not open Run key: {status:?}"));
        }
        let result = if enabled {
            let exe =
                std::env::current_exe().map_err(|e| format!("could not resolve exe path: {e}"))?;
            // Quoted: install paths contain spaces ("Program Files").
            let command = format!("\"{}\"", exe.display());
            let wide: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes: &[u8] =
                unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
            let status = unsafe { RegSetValueExW(key, VALUE_NAME, Some(0), REG_SZ, Some(bytes)) };
            if status.0 != 0 {
                Err(format!("could not write Run value: {status:?}"))
            } else {
                Ok(())
            }
        } else {
            let status = unsafe { RegDeleteValueW(key, VALUE_NAME) };
            // ERROR_FILE_NOT_FOUND (2) = already absent = success.
            if status.0 != 0 && status.0 != 2 {
                Err(format!("could not delete Run value: {status:?}"))
            } else {
                Ok(())
            }
        };
        unsafe {
            let _ = RegCloseKey(key);
        }
        result
    }
}
