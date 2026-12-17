//! Windows buttons and quick panel chips of the bar that switch something of Windows: the desktop's icons, the mobile hotspot,
//! airplane mode, night light and Do not disturb.
//!
//! - Desktop icons: read from the desktop's list window, which shows or hides with them however they were switched (the desktop's
//!   menu included). A switch first sets the documented folder flag FWF_NOICONS on the desktop's view, found from another process
//!   as in Raymond Chen's "Manipulating the positions of desktop icons" (The Old New Thing, 2013); if the list still shows as it
//!   was, the desktop menu's own Show desktop icons command follows, as Windows 11 may not act on the flag alone. Never a restart of Explorer.
//! - Mobile hotspot: Windows.Networking.NetworkOperators' tethering manager on the internet profile, as Settings' Mobile hotspot
//!   page. Only its state and how many devices use it: never the network's name or password (GetCurrentAccessPointConfiguration)
//!   nor the devices themselves (GetTetheringClients). It needs no administrator and, outside a package, no capability.
//! - Airplane mode: read from the registry value Settings keeps (sysevents.rs `RADIO_STATE`), switched through the Radio
//!   Management service's IRadioManager, the master switch the quick settings use. Undocumented, so a failure opens Settings.
//! - Night light: no API either. Its state is the CloudStore blob Settings writes, which Windows follows as soon as it changes;
//!   only a blob of the known shape is rewritten (`night_of`), anything else opens Settings.
//! - Do not disturb: controls.rs `set_dnd`, Do not disturb alone, without a focus session.

use std::time::{Duration, Instant};

use serde::Serialize;
use windows::core::{w, Interface, PCWSTR};
use windows::Networking::Connectivity::NetworkInformation;
use windows::Networking::NetworkOperators::{NetworkOperatorTetheringManager, TetheringCapability, TetheringOperationStatus, TetheringOperationalState};
use windows::Win32::Foundation::{APPMODEL_ERROR_NO_PACKAGE, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows::Win32::System::Com::{CoCreateInstance, IServiceProvider, CLSCTX_ALL};
use windows::Win32::System::Registry::{RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_BINARY, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{IFolderView2, IShellBrowser, IShellWindows, ShellWindows, SID_STopLevelBrowser, CSIDL_DESKTOP, FWF_NOICONS, SWC_DESKTOP, SWFO_NEEDDISPATCH};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetShellWindow, IsWindowVisible, SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_COMMAND};

use crate::{launcher, quick};

/// The id of the desktop menu's View, Show desktop icons item: Explorer's own command, not an API, and a toggle.
const SHOW_ICONS_COMMAND: usize = 0x7402;
/// How long a switch waits for the desktop's list to show or hide.
const SETTLE: Duration = Duration::from_millis(400);

/// Whether the desktop's folder flags let it show icons.
fn icons_shown(flags: u32) -> bool {
    flags & FWF_NOICONS.0 as u32 == 0
}

/// The desktop's view window and its list of icons: under Progman, or under a WorkerW where a wallpaper slideshow or Task view moved it.
fn desktop() -> Option<(HWND, HWND)> {
    let list = |view: HWND| unsafe { FindWindowExW(Some(view), None, w!("SysListView32"), PCWSTR::null()) }.ok().map(|list| (view, list));
    unsafe {
        let progman = GetShellWindow();
        if !progman.is_invalid() {
            if let Ok(view) = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), PCWSTR::null()) {
                return list(view);
            }
        }
        let mut after = None;
        while let Ok(worker) = FindWindowExW(None, after, w!("WorkerW"), PCWSTR::null()) {
            if let Ok(view) = FindWindowExW(Some(worker), None, w!("SHELLDLL_DefView"), PCWSTR::null()) {
                return list(view);
            }
            after = Some(worker);
        }
    }
    None
}

fn shows(list: HWND) -> bool {
    unsafe { IsWindowVisible(list).as_bool() }
}

/// Waits up to SETTLE for the list to show (or hide) as asked.
fn settles(list: HWND, show: bool) -> bool {
    let start = Instant::now();
    loop {
        if shows(list) == show {
            return true;
        }
        if start.elapsed() >= SETTLE {
            return false;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The desktop's folder view in Explorer's process. COM, on an STA thread.
unsafe fn desktop_view() -> windows::core::Result<IFolderView2> {
    let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
    let mut hwnd = 0;
    let found = windows.FindWindowSW(&VARIANT::from(CSIDL_DESKTOP as i32), &VARIANT::default(), SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)?;
    let browser: IShellBrowser = found.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
    browser.QueryActiveShellView()?.cast()
}

/// Shows or hides the icons and waits for the list to follow: the folder flag first, then while the list still shows as it was the
/// desktop menu's command, which toggles, so it goes only then.
// shortcut: a folder flag that takes effect only after SETTLE would meet the menu command and undo it; raise SETTLE if a PC shows that
fn switch_icons(show: bool) -> Result<(), &'static str> {
    let (view, list) = desktop().ok_or("desktop")?;
    if shows(list) == show {
        return Ok(());
    }
    if let Ok(folder) = unsafe { desktop_view() } {
        let flags = unsafe { folder.GetCurrentFolderFlags() }.unwrap_or(0);
        if icons_shown(flags) != show {
            let _ = unsafe { folder.SetCurrentFolderFlags(FWF_NOICONS.0 as u32, if show { 0 } else { FWF_NOICONS.0 as u32 }) };
        }
    }
    if settles(list, show) {
        return Ok(());
    }
    unsafe {
        let _ = SendMessageTimeoutW(view, WM_COMMAND, WPARAM(SHOW_ICONS_COMMAND), LPARAM(0), SMTO_ABORTIFHUNG, 1000, None);
    }
    if settles(list, show) { Ok(()) } else { Err("failed") }
}

/// Whether the desktop shows its icons; "desktop" while Explorer's desktop cannot be found (Explorer restarting).
#[tauri::command]
pub async fn taskbar_desktop_icons() -> Result<bool, String> {
    desktop().map(|(_, list)| shows(list)).ok_or_else(|| "desktop".into())
}

/// Shows or hides the desktop's icons; "desktop" or "failed". Off the calling thread: COM into Explorer, then a short wait.
#[tauri::command]
pub async fn taskbar_desktop_icons_set(show: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || launcher::on_sta(move || switch_icons(show)))
        .await
        .map_err(|e| e.to_string())?
        .ok_or("failed")?
        .map_err(Into::into)
}

/// The mobile hotspot: "on", "off", "turning", or why it cannot be used ("offline", "policy", "denied", "unsupported"); how many
/// devices use it and how many may.
#[derive(Serialize, Debug, PartialEq)]
pub struct Hotspot {
    state: &'static str,
    clients: u32,
    max: u32,
}

/// None while the PC may share its connection, else why not: a group policy, the system (a package without wiFiControl), or this PC.
fn capability_state(c: TetheringCapability) -> Option<&'static str> {
    match c {
        TetheringCapability::Enabled => None,
        TetheringCapability::DisabledByGroupPolicy => Some("policy"),
        TetheringCapability::DisabledBySystemCapability => Some("denied"),
        _ => Some("unsupported"),
    }
}

/// An unknown state reads as off: a click then tries to turn it on, and Windows says why not.
fn operational(s: TetheringOperationalState) -> &'static str {
    match s {
        TetheringOperationalState::On => "on",
        TetheringOperationalState::InTransition => "turning",
        _ => "off",
    }
}

/// What a start or stop answered, as the bar's words (toggles.ts hotspotNote).
fn tether_code(s: TetheringOperationStatus) -> Result<(), &'static str> {
    match s {
        TetheringOperationStatus::Success | TetheringOperationStatus::AlreadyOn => Ok(()),
        TetheringOperationStatus::WiFiDeviceOff => Err("wifi-off"),
        TetheringOperationStatus::BluetoothDeviceOff => Err("bt-off"),
        TetheringOperationStatus::NetworkLimitedConnectivity => Err("limited"),
        TetheringOperationStatus::OperationInProgress => Err("busy"),
        TetheringOperationStatus::EntitlementCheckTimeout | TetheringOperationStatus::EntitlementCheckFailure | TetheringOperationStatus::MobileBroadbandDeviceOff => {
            Err("operator")
        }
        _ => Err("failed"),
    }
}

/// The tethering manager of the internet profile, or why there is none: "offline" without internet, else the capability's word.
/// Creating it changes nothing.
fn manager() -> Result<NetworkOperatorTetheringManager, &'static str> {
    let profile = NetworkInformation::GetInternetConnectionProfile().map_err(|_| "offline")?;
    let capability = NetworkOperatorTetheringManager::GetTetheringCapabilityFromConnectionProfile(&profile).map_err(|_| "unsupported")?;
    if let Some(why) = capability_state(capability) {
        return Err(why);
    }
    NetworkOperatorTetheringManager::CreateFromConnectionProfile(&profile).map_err(|_| "denied")
}

fn hotspot_now() -> Hotspot {
    match manager() {
        Ok(m) => Hotspot {
            state: operational(m.TetheringOperationalState().unwrap_or(TetheringOperationalState::Unknown)),
            clients: m.ClientCount().unwrap_or(0),
            max: m.MaxClientCount().unwrap_or(0),
        },
        Err(why) => Hotspot { state: why, clients: 0, max: 0 },
    }
}

/// The mobile hotspot's state and how many devices use it; never the network's name, its password or the devices' names.
#[tauri::command]
pub async fn taskbar_hotspot() -> Result<Hotspot, String> {
    quick::blocking(hotspot_now).await
}

/// Turns the mobile hotspot on or off, as the click asks; already so, it asks Windows nothing. Rejects with tether_code's words,
/// "offline" or "failed".
#[tauri::command]
pub async fn taskbar_hotspot_set(on: bool) -> Result<(), String> {
    quick::blocking(move || -> Result<(), String> {
        let m = manager()?;
        let want = if on { TetheringOperationalState::On } else { TetheringOperationalState::Off };
        if m.TetheringOperationalState().is_ok_and(|s| s == want) {
            return Ok(());
        }
        // Waits while Windows turns it on or off, seconds at most: on the blocking pool, never the main thread.
        let done = if on { m.StartTetheringAsync() } else { m.StopTetheringAsync() };
        let status = done.and_then(|d| d.join()).and_then(|r| r.Status()).map_err(|_| "failed")?;
        Ok(tether_code(status)?)
    })
    .await?
}

/// Airplane mode as Settings keeps it; None when the value cannot be read.
fn airplane() -> Option<bool> {
    let (mut value, mut size) = (0u32, 4u32);
    let read = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, crate::sysevents::RADIO_STATE, PCWSTR::null(), RRF_RT_REG_DWORD, None, Some(&mut value as *mut u32 as *mut _), Some(&mut size)) };
    read.is_ok().then_some(value != 0)
}

/// The Radio Management service's master switch (RadioManagementAPI): only the slots up to SetSystemRadioState matter.
#[allow(non_snake_case, dead_code)]
mod radio {
    use windows::core::{interface, IUnknown, IUnknown_Vtbl, GUID, HRESULT};

    const RADIO_MANAGEMENT: GUID = GUID::from_u128(0x581333f6_28db_41be_bc7a_ff201f12f3f6);

    #[interface("db3afbfb-08e6-46c6-aa70-bf9a34c30ab7")]
    unsafe trait IRadioManager: IUnknown {
        fn IsRMSupported(&self, state: *mut u32) -> HRESULT;
        fn GetUIRadioInstances(&self, list: *mut *mut core::ffi::c_void) -> HRESULT;
        fn GetSystemRadioState(&self, enabled: *mut i32, hardware: *mut i32, cause: *mut i32) -> HRESULT;
        /// 1 lets the radios on (airplane mode off), 0 turns them all off.
        fn SetSystemRadioState(&self, enabled: i32) -> HRESULT;
    }

    /// Turns airplane mode on or off. COM must be initialised on this thread.
    pub fn set_airplane(on: bool) -> windows::core::Result<()> {
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_LOCAL_SERVER};
        unsafe {
            let manager: IRadioManager = CoCreateInstance(&RADIO_MANAGEMENT, None, CLSCTX_LOCAL_SERVER)?;
            manager.SetSystemRadioState(i32::from(!on)).ok()
        }
    }
}

/// Night light's state, where Settings keeps it.
const NIGHT: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate");
const BLOB_HEAD: [u8; 4] = [0x43, 0x42, 0x01, 0x00];

/// The time field and current state. Windows sometimes omits the outer `02 01` field.
fn night_layout(d: &[u8]) -> Option<(usize, bool)> {
    let time = match d.strip_prefix(&BLOB_HEAD)? {
        [0x0a, 0x02, 0x01, 0x00, 0x2a, 0x06, ..] => 10,
        [0x0a, 0x00, 0x2a, 0x06, ..] => 8,
        _ => return None,
    };
    let stamp = d.get(time..time + 5)?;
    if stamp[..4].iter().any(|b| b & 0x80 == 0) || stamp[4] & 0x80 != 0 || d.get(time + 9..time + 13)? != BLOB_HEAD {
        return None;
    }
    match (*d.get(time + 8)?, d.get(time + 13..time + 15)?) {
        (0x15, [0x10, 0x00]) => Some((time, true)),
        (0x13, _) => Some((time, false)),
        _ => None,
    }
}

fn night_of(d: &[u8]) -> Option<bool> {
    night_layout(d).map(|(_, on)| on)
}

fn next_night_timestamp(d: &[u8], time: usize, now: u64) -> u64 {
    let previous = d[time..time + 5].iter().enumerate().fold(0, |stamp, (i, byte)| stamp | (u64::from(byte & 0x7f) << (7 * i)));
    now.max(previous + 1)
}

/// The blob with night light `on` and the change time `now` (Unix seconds), which Windows needs newer to act on it.
fn night_blob(d: &[u8], on: bool, now: u64) -> Option<Vec<u8>> {
    let (time, was_on) = night_layout(d)?;
    let state = time + 13;
    let mut d = d.to_vec();
    if was_on != on {
        if on {
            d.splice(state..state, [0x10, 0x00]);
            d[time + 8] = 0x15;
        } else {
            d.drain(state..state + 2);
            d[time + 8] = 0x13;
        }
    }
    for i in 0..5 {
        d[time + i] = ((now >> (7 * i)) & 0x7f) as u8 | if i < 4 { 0x80 } else { 0 };
    }
    Some(d)
}

fn night_read() -> Option<Vec<u8>> {
    let mut size = 0u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, NIGHT, w!("Data"), RRF_RT_REG_BINARY, None, None, Some(&mut size)) }.ok().ok()?;
    let mut d = vec![0u8; size as usize];
    unsafe { RegGetValueW(HKEY_CURRENT_USER, NIGHT, w!("Data"), RRF_RT_REG_BINARY, None, Some(d.as_mut_ptr().cast()), Some(&mut size)) }.ok().ok()?;
    d.truncate(size as usize);
    Some(d)
}

/// Packaged Windows builds write to a virtualized registry, so only unpackaged builds can switch Night Light.
fn night_writes_supported() -> bool {
    !cfg!(feature = "store") && {
        let mut length = 0;
        let status = unsafe { GetCurrentPackageFullName(&mut length, None) };
        status == APPMODEL_ERROR_NO_PACKAGE
    }
}

pub(crate) fn night_light() -> Option<bool> {
    if !night_writes_supported() {
        return None;
    }
    night_read().and_then(|data| night_of(&data))
}

/// Airplane mode and night light for the quick panel's chips; None where Ridge cannot tell, and the chip then opens Settings.
#[derive(Serialize, Debug)]
pub struct Toggles {
    airplane: Option<bool>,
    night: Option<bool>,
}

#[tauri::command]
pub async fn taskbar_toggles() -> Toggles {
    Toggles { airplane: airplane(), night: night_light() }
}

/// Turns airplane mode on or off; "failed" when the service refuses, and the chip opens Settings.
#[tauri::command]
pub async fn taskbar_airplane_set(on: bool) -> Result<(), String> {
    quick::blocking(move || radio::set_airplane(on).map_err(|_| "failed".to_string())).await?
}

/// Turns night light on or off; "settings" when its blob has a shape Ridge does not know.
#[tauri::command]
pub async fn taskbar_night_set(on: bool) -> Result<(), String> {
    if !night_writes_supported() {
        return Err("settings".into());
    }
    // Overview and the taskbar share this setting, including writes within the same second.
    static LAST_WRITE: std::sync::Mutex<u64> = std::sync::Mutex::new(0);
    let mut last_write = LAST_WRITE.lock().map_err(|_| "failed")?;
    let current = night_read().ok_or("settings")?;
    let (time, is_on) = night_layout(&current).ok_or("settings")?;
    if is_on == on {
        return Ok(());
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_| "failed")?.as_secs();
    let stamp = next_night_timestamp(&current, time, now.max(*last_write + 1));
    let d = night_blob(&current, on, stamp).ok_or("settings")?;
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, NIGHT, w!("Data"), REG_BINARY.0, Some(d.as_ptr().cast()), d.len() as u32) }.ok().map_err(|_| "failed")?;
    *last_write = stamp;
    Ok(())
}

/// Do not disturb alone, as the quick settings' chip: no focus session.
#[tauri::command]
pub async fn taskbar_dnd_set(on: bool) -> Result<(), String> {
    crate::sysevents::own(crate::sysevents::Own::Focus);
    tauri::async_runtime::spawn_blocking(move || crate::controls::set_dnd(on)).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A night light blob as Windows 11 26300 writes it with night light off.
    const OFF: [u8; 41] = [
        0x43, 0x42, 0x01, 0x00, 0x0a, 0x02, 0x01, 0x00, 0x2a, 0x06, 0x9b, 0xcc, 0xac, 0xd8, 0x06, 0x2a, 0x2b, 0x0e, 0x13, 0x43, 0x42, 0x01, 0x00, 0xd0,
        0x0a, 0x02, 0xc6, 0x14, 0xc0, 0xc8, 0x90, 0x95, 0xb8, 0xed, 0xdf, 0xee, 0x01, 0x00, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn night_light_turns_on_and_back_off_in_its_blob() {
        assert_eq!(night_of(&OFF), Some(false));
        let on = night_blob(&OFF, true, 1_795_900_000).unwrap();
        assert_eq!(night_of(&on), Some(true));
        assert_eq!(on.len(), OFF.len() + 2);
        assert_eq!(&on[23..25], &[0x10, 0x00]);
        // The time written back as it was gives the same blob.
        assert_eq!(night_blob(&on, false, 1_795_892_763).unwrap(), OFF.to_vec());
    }

    #[test]
    fn night_light_round_trips_when_windows_omits_the_outer_field() {
        let mut off = OFF.to_vec();
        off.drain(5..7);
        assert_eq!(night_of(&off), Some(false));
        let on = night_blob(&off, true, 1_795_900_000).unwrap();
        assert_eq!(night_of(&on), Some(true));
        assert_eq!(night_blob(&on, false, 1_795_892_763).unwrap(), off);
    }

    #[test]
    fn night_light_writes_get_newer_timestamps_within_the_same_second() {
        let now = 1_795_900_000;
        let (time, _) = night_layout(&OFF).unwrap();
        let on = night_blob(&OFF, true, next_night_timestamp(&OFF, time, now)).unwrap();
        let off = night_blob(&on, false, next_night_timestamp(&on, time, now)).unwrap();
        assert_eq!(night_of(&off), Some(false));
        assert_eq!(next_night_timestamp(&off, time, now), now + 2);
    }

    #[test]
    fn night_light_availability_matches_the_build_in_an_unpacked_process() {
        assert_eq!(night_writes_supported(), !cfg!(feature = "store"));
        if cfg!(feature = "store") {
            assert_eq!(night_light(), None);
            assert_eq!(tauri::async_runtime::block_on(taskbar_night_set(true)), Err("settings".into()));
        }
    }

    #[test]
    fn a_night_light_blob_of_another_shape_is_left_alone() {
        assert_eq!(night_of(&OFF[..20]), None);
        let mut other = OFF;
        other[18] = 0x17;
        assert_eq!(night_of(&other), None);
        other = OFF;
        other[19] = 0;
        assert_eq!(night_blob(&other, true, 1), None);
    }

    #[test]
    fn only_the_no_icons_flag_hides_them() {
        assert!(icons_shown(0));
        assert!(!icons_shown(0x1000));
        // FWF_NOICONS among the desktop's other flags (FWF_DESKTOP, FWF_NOCLIENTEDGE, FWF_NOSCROLL, FWF_SNAPTOGRID...).
        assert!(!icons_shown(0x1225));
        assert!(icons_shown(0x0225));
    }

    #[test]
    fn each_capability_says_why_it_cannot_share() {
        assert_eq!(capability_state(TetheringCapability::Enabled), None);
        assert_eq!(capability_state(TetheringCapability::DisabledByGroupPolicy), Some("policy"));
        assert_eq!(capability_state(TetheringCapability::DisabledBySystemCapability), Some("denied"));
        for c in [
            TetheringCapability::DisabledByHardwareLimitation,
            TetheringCapability::DisabledByOperator,
            TetheringCapability::DisabledBySku,
            TetheringCapability::DisabledByRequiredAppNotInstalled,
            TetheringCapability::DisabledDueToUnknownCause,
        ] {
            assert_eq!(capability_state(c), Some("unsupported"), "{c:?}");
        }
    }

    #[test]
    fn each_state_reads_as_the_button_draws_it() {
        assert_eq!(operational(TetheringOperationalState::On), "on");
        assert_eq!(operational(TetheringOperationalState::Off), "off");
        assert_eq!(operational(TetheringOperationalState::InTransition), "turning");
        assert_eq!(operational(TetheringOperationalState::Unknown), "off");
    }

    #[test]
    fn each_answer_of_a_switch_has_its_word() {
        use TetheringOperationStatus as S;
        assert_eq!(tether_code(S::Success), Ok(()));
        // A start that finds it on did what the click asked.
        assert_eq!(tether_code(S::AlreadyOn), Ok(()));
        assert_eq!(tether_code(S::WiFiDeviceOff), Err("wifi-off"));
        assert_eq!(tether_code(S::BluetoothDeviceOff), Err("bt-off"));
        assert_eq!(tether_code(S::NetworkLimitedConnectivity), Err("limited"));
        assert_eq!(tether_code(S::OperationInProgress), Err("busy"));
        assert_eq!(tether_code(S::EntitlementCheckTimeout), Err("operator"));
        assert_eq!(tether_code(S::EntitlementCheckFailure), Err("operator"));
        assert_eq!(tether_code(S::MobileBroadbandDeviceOff), Err("operator"));
        for s in [S::Unknown, S::RadioRestriction, S::BandInterference, TetheringOperationStatus(99)] {
            assert_eq!(tether_code(s), Err("failed"), "{s:?}");
        }
    }
}

#[cfg(test)]
mod live {
    //! Reads only, never switches, so it is safe on any PC: `cargo test --lib taskbar::toggles::live -- --ignored --nocapture`.
    use super::*;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

    /// The desktop's list, its folder flags and the HideIcons value Explorer keeps for its menu.
    #[test]
    #[ignore]
    fn reads_the_desktop_icons() {
        let found = desktop();
        eprintln!("view and list {found:?}, list shows {:?}", found.map(|(_, list)| shows(list)));
        let flags = launcher::on_sta(|| unsafe { desktop_view().and_then(|v| v.GetCurrentFolderFlags()) });
        eprintln!("folder flags {:x?}, icons shown by flags {:?}", flags, flags.as_ref().map(|f| f.as_ref().map(|&f| icons_shown(f))));
        let mut value = 0u32;
        let mut size = 4u32;
        let read = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"), w!("HideIcons"), RRF_RT_REG_DWORD, None, Some(&mut value as *mut u32 as *mut _), Some(&mut size))
        };
        eprintln!("HideIcons {:?}", read.is_ok().then_some(value));
    }

    /// Airplane mode from the registry and night light from its blob, as the chips read them; switches nothing.
    #[test]
    #[ignore]
    fn reads_airplane_and_night_light() {
        eprintln!("airplane {:?}, night blob {:x?}", airplane(), night_read());
        eprintln!("{:?}", tauri::async_runtime::block_on(taskbar_toggles()));
    }

    /// The hotspot's capability and state, from this unpackaged process; turns nothing on.
    #[test]
    #[ignore]
    fn reads_the_hotspot() {
        let h = tauri::async_runtime::block_on(taskbar_hotspot());
        eprintln!("hotspot {h:?}");
    }
}
