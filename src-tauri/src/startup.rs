//! Start with Windows, for the settings switch and the tray check alike. The GitHub build writes the user's Run key
//! (a Mac uses the autostart plugin's login item); the Store build (feature `store`) uses its package's startup task
//! (packaging/store/AppxManifest.xml), which Windows lists under Task Manager, Startup apps, where the user has the
//! last word.

use tauri::AppHandle;

#[cfg(not(windows))]
pub fn is_enabled(app: &AppHandle) -> bool {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().unwrap_or(false)
}

#[cfg(not(windows))]
pub fn set(app: &AppHandle, enabled: bool) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt;
    let manager = app.autolaunch();
    if enabled { manager.enable() } else { manager.disable() }.map_err(|e| e.to_string())
}

/// The plugin's Windows mode writes the Run key under HKLM when Crest runs elevated, and a normal session can never remove that again.
#[cfg(all(windows, not(feature = "store")))]
fn run_key(app: &AppHandle) -> Result<auto_launch::AutoLaunch, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    auto_launch::AutoLaunchBuilder::new()
        .set_app_name(&app.package_info().name)
        .set_app_path(&quoted_path(&exe))
        .set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser)
        .build()
        .map_err(|e| e.to_string())
}

#[cfg(all(windows, not(feature = "store")))]
fn quoted_path(exe: &std::path::Path) -> String {
    let s = exe.display().to_string();
    if s.starts_with('"') && s.ends_with('"') { s } else { format!("\"{s}\"") }
}

#[cfg(all(windows, not(feature = "store")))]
fn plain_path(p: &str) -> String {
    p.trim_start_matches(r"\\?\").to_lowercase()
}

/// Whether the stored HKCU Run value should be rewritten to `quoted_path(current)` (#122):
/// same exe without quotes, or another exe that no longer exists. Another existing exe is left alone.
#[cfg(all(windows, not(feature = "store")))]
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

/// Shown (translated) when an entry for all users, written by an elevated Crest, stays after switching off.
#[cfg(all(windows, not(feature = "store")))]
const ALL_USERS: &str = "Der Eintrag gilt für alle Benutzer. Crest als Administrator starten und hier ausschalten";

#[cfg(all(windows, not(feature = "store")))]
const RUN_SUBKEY: windows::core::PCWSTR = windows::core::w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

#[cfg(all(windows, not(feature = "store")))]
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

#[cfg(all(windows, not(feature = "store")))]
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
#[cfg(all(windows, not(feature = "store")))]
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

#[cfg(not(all(windows, not(feature = "store"))))]
pub fn refresh(_: &AppHandle) {}

#[cfg(all(windows, not(feature = "store")))]
pub fn is_enabled(app: &AppHandle) -> bool {
    run_key(app).and_then(|k| k.is_enabled().map_err(|e| e.to_string())).unwrap_or(false)
}

#[cfg(all(windows, not(feature = "store")))]
pub fn set(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let key = run_key(app)?;
    if enabled { key.enable() } else { key.disable() }.map_err(|e| e.to_string())?;
    if !enabled && key.is_enabled().unwrap_or(false) {
        return Err(ALL_USERS.into());
    }
    Ok(())
}

#[cfg(all(test, windows, not(feature = "store")))]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn quoted_path_wraps_plain_and_spaced_paths_once() {
        assert_eq!(quoted_path(Path::new(r"C:\Users\John Doe\AppData\Local\Crest\crest.exe")), r#""C:\Users\John Doe\AppData\Local\Crest\crest.exe""#);
        assert_eq!(quoted_path(Path::new(r#""C:\Program Files\Crest\crest.exe""#)), r#""C:\Program Files\Crest\crest.exe""#);
    }

    #[test]
    fn needs_refresh_covers_unquoted_missing_and_existing_other_exe() {
        let current = Path::new(r"C:\Users\John Doe\AppData\Local\Crest\crest.exe");
        let portable = Path::new(r"D:\Portable\Crest\crest.exe");
        let exists = |p: &Path| plain_path(&p.to_string_lossy()) == plain_path(&portable.to_string_lossy());

        // Same exe without quotes -> rewrite quoted.
        assert!(needs_refresh(r"C:\Users\John Doe\AppData\Local\Crest\crest.exe", current, exists));
        assert!(needs_refresh(r"C:\Users\John Doe\AppData\Local\Crest\crest.exe ", current, exists));
        assert!(needs_refresh(r"\\?\C:\Users\John Doe\AppData\Local\Crest\crest.exe", current, exists));
        // Same exe already quoted -> leave alone (case, verbatim prefix and trailing space ignored).
        assert!(!needs_refresh(r#""C:\Users\John Doe\AppData\Local\Crest\crest.exe""#, current, exists));
        assert!(!needs_refresh(r#""c:\users\john doe\appdata\local\crest\crest.exe" "#, current, exists));
        assert!(!needs_refresh(r#""\\?\C:\Users\John Doe\AppData\Local\Crest\crest.exe""#, current, exists));
        // Another exe that no longer exists -> point at current.
        assert!(needs_refresh(r#""C:\Users\John Doe\Downloads\crest.exe""#, current, exists));
        assert!(needs_refresh(r"C:\Users\John Doe\Downloads\crest.exe ", current, exists));
        // Another exe that still exists (e.g. portable copy) -> leave it alone.
        assert!(!needs_refresh(r#""D:\Portable\Crest\crest.exe""#, current, exists));
        assert!(!needs_refresh(r"D:\Portable\Crest\crest.exe ", current, exists));
    }
}

#[cfg(feature = "store")]
use windows::ApplicationModel::{StartupTask, StartupTaskState};

/// The TaskId in the manifest.
#[cfg(feature = "store")]
const TASK: &str = "CrestStartup";

/// Shown (translated) when Windows keeps the task off: the user or a policy switched it off, and no app can override that.
#[cfg(feature = "store")]
const REFUSED: &str = "Von Windows ausgeschaltet. Crest im Task-Manager unter Autostart-Apps einschalten";

/// StartupTask is agile and never prompts a packaged desktop app, so blocking on it is safe on any thread.
#[cfg(feature = "store")]
fn task() -> windows::core::Result<StartupTask> {
    StartupTask::GetAsync(&windows::core::HSTRING::from(TASK))?.join()
}

#[cfg(feature = "store")]
fn on(state: StartupTaskState) -> bool {
    state == StartupTaskState::Enabled || state == StartupTaskState::EnabledByPolicy
}

#[cfg(feature = "store")]
pub fn is_enabled(_: &AppHandle) -> bool {
    task().and_then(|t| t.State()).is_ok_and(on)
}

#[cfg(feature = "store")]
pub fn set(_: &AppHandle, enabled: bool) -> Result<(), String> {
    let task = task().map_err(|e| e.to_string())?;
    if !enabled {
        return task.Disable().map_err(|e| e.to_string());
    }
    // DisabledByUser and DisabledByPolicy come back unchanged: Windows does not let the app turn them on.
    let state = task.RequestEnableAsync().and_then(|op| op.join()).map_err(|e| e.to_string())?;
    if on(state) { Ok(()) } else { Err(REFUSED.into()) }
}
