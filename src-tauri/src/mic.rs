//! The microphone mute: Overview's Microphone switch and the optional global shortcut (Settings, Window).
//!
//! - Windows: `IAudioEndpointVolume::SetMute` on the default capture device, the same switch as Sound settings. Calls use the
//!   other default too (the one Windows keeps for calls), so Teams or Zoom on that device are muted along with a browser on this one.
//!
//! Nothing here runs by itself: the state is read when Overview asks (`quick_get`), and changed on a click or the shortcut.
//! The shortcut sends `status://mic` so the closed notch can say it (status alert "Microphone"); a mute from anywhere else (a key on the
//! laptop, Windows' settings, another app) comes from sysevents.rs, whose alert skips the changes made here. The bar's Microphone widget
//! hears every mute through sysevents.rs's `status://microphone`, these included.

use tauri::{AppHandle, Emitter};

/// Sent after the shortcut toggled the mute.
const EVENT: &str = "status://mic";

#[cfg(windows)]
mod sys {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{eCapture, eCommunications, eConsole, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};

    /// The default microphone for apps and the one for calls, usually the same device. None when the PC has none.
    fn endpoints() -> Vec<IAudioEndpointVolume> {
        unsafe {
            // A blocking-pool thread, reused across calls: MTA, and "already initialized" on a reused one is fine.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(devices) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return Vec::new() };
            [eConsole, eCommunications]
                .into_iter()
                .filter_map(|role| devices.GetDefaultAudioEndpoint(eCapture, role).ok()?.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok())
                .collect()
        }
    }

    /// Muted when every default microphone is; None without a microphone.
    pub fn muted() -> Option<bool> {
        let endpoints = endpoints();
        (!endpoints.is_empty()).then(|| endpoints.iter().all(|e| unsafe { e.GetMute() }.is_ok_and(|m| m.as_bool())))
    }

    pub fn set_muted(on: bool) -> Result<(), String> {
        let endpoints = endpoints();
        if endpoints.is_empty() {
            return Err("none".into());
        }
        for e in &endpoints {
            // Tagged as Ridge's own, so the status alert's watcher (sysevents.rs) leaves it to the shortcut, which says it itself.
            unsafe { e.SetMute(on, &crate::controls::OWN_CHANGE) }.map_err(|e| e.message())?;
        }
        Ok(())
    }
}

/// Muted or not, None without a microphone. Blocking: COM.
pub fn muted() -> Option<bool> {
    sys::muted()
}

/// Mutes (`on`) or unmutes the default microphone.
#[tauri::command]
pub async fn mic_mute(on: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || sys::set_muted(on)).await.map_err(|e| e.to_string())?
}

/// The shortcut: flips the mute and tells the interface. Without a microphone it does nothing.
pub fn toggle(app: &AppHandle) {
    let Some(now) = sys::muted() else { return };
    if sys::set_muted(!now).is_ok() {
        let _ = app.emit(EVENT, serde_json::json!({ "muted": !now }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flips the real default microphone for a moment and puts it back: `cargo test --lib mic::tests::live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_mute_round_trip() {
        let Some(was) = muted() else { return eprintln!("no microphone") };
        sys::set_muted(!was).unwrap();
        let flipped = muted();
        sys::set_muted(was).unwrap();
        eprintln!("was muted {was}, flipped reads {flipped:?}, now {:?}", muted());
        assert_eq!(flipped, Some(!was));
        assert_eq!(muted(), Some(was));
    }
}
