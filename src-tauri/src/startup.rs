//! Start with Windows, for the settings switch and the tray check alike: the user's Run key.

use tauri::AppHandle;

/// auto-launch's default mode writes the Run key under HKLM when Ridge runs elevated, and a normal session can never remove that again.
#[cfg(windows)]
fn run_key(app: &AppHandle) -> Result<auto_launch::AutoLaunch, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    auto_launch::AutoLaunchBuilder::new()
        .set_app_name(&app.package_info().name)
        .set_app_path(&quoted_path(&exe))
        .set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser)
        .build()
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
fn quoted_path(exe: &std::path::Path) -> String {
    let s = exe.display().to_string();
    if s.starts_with('"') && s.ends_with('"') { s } else { format!("\"{s}\"") }
}

#[cfg(windows)]
fn plain_path(p: &str) -> String {
    p.trim_start_matches(r"\\?\").to_lowercase()
}

/// Whether the stored HKCU Run value should be rewritten to `quoted_path(current)` (#122):
/// same exe without quotes, or another exe that no longer exists. Another existing exe is left alone.
#[cfg(windows)]
fn needs_refresh(registered: &str, current: &std::path::Path, exists: impl Fn(&std::path::Path) -> bool) -> bool {
    let trimmed = registered.trim();
    let stored = trimmed.trim_matches('"');
    if stored.is_empty() {
        return true;
    }
    if plain_path(stored) == plain_path(&current.to_string_lossy()) {
        !(trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
    } else {
        !exists(std::path::Path::new(stored))
    }
}

/// Shown (translated) when an entry for all users, written by an elevated Ridge, stays after switching off.
#[cfg(windows)]
const ALL_USERS: &str = "Der Eintrag gilt für alle Benutzer. Ridge als Administrator starten und hier ausschalten";

#[cfg(windows)]
const RUN_SUBKEY: windows::core::PCWSTR = windows::core::w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

#[cfg(windows)]
fn read_hkcu_run(name: &str) -> Option<String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let value = windows::core::PCWSTR(wide.as_ptr());
    let mut size = 0u32;
    if unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_SUBKEY, value, RRF_RT_REG_SZ, None, None, Some(&mut size)) } != ERROR_SUCCESS {
        return None;
    }
    let mut buf = vec![0u16; size as usize / 2 + 1];
    let mut size = (buf.len() * 2) as u32;
    let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_SUBKEY, value, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) } == ERROR_SUCCESS;
    ok.then(|| String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]))
}

#[cfg(windows)]
fn write_hkcu_run(name: &str, command: &str) {
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let name_w: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let cmd_w: Vec<u16> = command.encode_utf16().chain([0]).collect();
    let _ = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN_SUBKEY,
            windows::core::PCWSTR(name_w.as_ptr()),
            REG_SZ.0,
            Some(cmd_w.as_ptr().cast()),
            (cmd_w.len() * 2) as u32,
        )
    };
}

/// Repairs a stale or unquoted HKCU Run entry when autostart is already enabled (never re-enables one disabled in Task Manager, #122).
#[cfg(windows)]
pub fn refresh(app: &AppHandle) {
    if crate::portable::is_portable() || !is_enabled(app) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let name = &app.package_info().name;
    let Some(registered) = read_hkcu_run(name) else { return };
    if needs_refresh(&registered, &exe, |p| p.exists()) {
        write_hkcu_run(name, &quoted_path(&exe));
    }
}

#[cfg(windows)]
pub fn is_enabled(app: &AppHandle) -> bool {
    run_key(app).and_then(|k| k.is_enabled().map_err(|e| e.to_string())).unwrap_or(false)
}

#[cfg(windows)]
pub fn set(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let key = run_key(app)?;
    if enabled { key.enable() } else { key.disable() }.map_err(|e| e.to_string())?;
    if !enabled && key.is_enabled().unwrap_or(false) {
        return Err(ALL_USERS.into());
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn quoted_path_wraps_plain_and_spaced_paths_once() {
        assert_eq!(quoted_path(Path::new(r"C:\Users\John Doe\AppData\Local\Ridge\ridge.exe")), r#""C:\Users\John Doe\AppData\Local\Ridge\ridge.exe""#);
        assert_eq!(quoted_path(Path::new(r#""C:\Program Files\Ridge\ridge.exe""#)), r#""C:\Program Files\Ridge\ridge.exe""#);
    }

    #[test]
    fn needs_refresh_covers_unquoted_missing_and_existing_other_exe() {
        let current = Path::new(r"C:\Users\John Doe\AppData\Local\Ridge\ridge.exe");
        let portable = Path::new(r"D:\Portable\Ridge\ridge.exe");
        let exists = |p: &Path| plain_path(&p.to_string_lossy()) == plain_path(&portable.to_string_lossy());

        // Same exe without quotes -> rewrite quoted.
        assert!(needs_refresh(r"C:\Users\John Doe\AppData\Local\Ridge\ridge.exe", current, exists));
        assert!(needs_refresh(r"C:\Users\John Doe\AppData\Local\Ridge\ridge.exe ", current, exists));
        assert!(needs_refresh(r"\\?\C:\Users\John Doe\AppData\Local\Ridge\ridge.exe", current, exists));
        // Same exe already quoted -> leave alone (case, verbatim prefix and trailing space ignored).
        assert!(!needs_refresh(r#""C:\Users\John Doe\AppData\Local\Ridge\ridge.exe""#, current, exists));
        assert!(!needs_refresh(r#""c:\users\john doe\appdata\local\ridge\ridge.exe" "#, current, exists));
        assert!(!needs_refresh(r#""\\?\C:\Users\John Doe\AppData\Local\Ridge\ridge.exe""#, current, exists));
        // Another exe that no longer exists -> point at current.
        assert!(needs_refresh(r#""C:\Users\John Doe\Downloads\ridge.exe""#, current, exists));
        assert!(needs_refresh(r"C:\Users\John Doe\Downloads\ridge.exe ", current, exists));
        // Another exe that still exists (e.g. portable copy) -> leave it alone.
        assert!(!needs_refresh(r#""D:\Portable\Ridge\ridge.exe""#, current, exists));
        assert!(!needs_refresh(r"D:\Portable\Ridge\ridge.exe ", current, exists));
    }
}
