//! Translated in part from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceUse.cs and src/BrimDeck/Native/DeviceUse.cs. Copyright the BrimDeck authors; modified for Ridge.
//!
//! Device use is based on the identity in a raw input header.
//! Mouse and keyboard collections are matched by the exact Windows device path. The report body
//! is never read. If a registration or identity is unavailable, the battery reader continues to poll.

use super::hid::{DeviceKind, HidCollectionInfo};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const LEASE: Duration = Duration::from_secs(300);
const CLASS: windows::core::PCWSTR = w!("RidgeBatteryDeviceUse");

struct Observed {
    device: String,
    kind: DeviceKind,
    path: String,
    since: Instant,
    last: Instant,
}

#[derive(Default)]
struct State {
    running: bool,
    window: usize,
    requested: Option<Instant>,
    observations: HashMap<usize, Observed>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Default::default)
}

fn registered() -> Option<Vec<RAWINPUTDEVICE>> {
    let mut count = 0;
    let size = std::mem::size_of::<RAWINPUTDEVICE>() as u32;
    unsafe {
        if GetRegisteredRawInputDevices(None, &mut count, size) == u32::MAX {
            return None;
        }
        if count == 0 {
            return Some(Vec::new());
        }
        let mut values = vec![RAWINPUTDEVICE::default(); count as usize];
        let read = GetRegisteredRawInputDevices(Some(values.as_mut_ptr()), &mut count, size);
        if read == u32::MAX {
            return None;
        }
        values.truncate(read as usize);
        Some(values)
    }
}

fn raw_devices() -> Option<Vec<RAWINPUTDEVICELIST>> {
    let size = std::mem::size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut count = 0;
    unsafe {
        if GetRawInputDeviceList(None, &mut count, size) == u32::MAX {
            return None;
        }
        if count == 0 {
            return Some(Vec::new());
        }
        let mut values = vec![RAWINPUTDEVICELIST::default(); count as usize];
        let read = GetRawInputDeviceList(Some(values.as_mut_ptr()), &mut count, size);
        if read == u32::MAX {
            return None;
        }
        values.truncate(read as usize);
        Some(values)
    }
}

fn path(handle: HANDLE) -> Option<String> {
    let mut count = 0;
    unsafe {
        if GetRawInputDeviceInfoW(Some(handle), RIDI_DEVICENAME, None, &mut count) == u32::MAX
            || count == 0
        {
            return None;
        }
        let mut buf = vec![0u16; count as usize + 1];
        if GetRawInputDeviceInfoW(
            Some(handle),
            RIDI_DEVICENAME,
            Some(buf.as_mut_ptr().cast()),
            &mut count,
        ) == u32::MAX
        {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]).to_ascii_lowercase())
    }
}

fn usage(kind: DeviceKind) -> u16 {
    match kind {
        DeviceKind::Mouse => 2,
        DeviceKind::Keyboard => 6,
        _ => 0,
    }
}

pub fn refresh(collections: &[HidCollectionInfo]) {
    let mut book = state().lock().unwrap_or_else(PoisonError::into_inner);
    book.requested = Some(Instant::now());
    if !book.running {
        book.running = true;
        std::thread::spawn(listen);
    }
    if book.window == 0 {
        return;
    }
    let (Some(registrations), Some(devices)) = (registered(), raw_devices()) else {
        book.observations.clear();
        return;
    };
    let now = Instant::now();
    let mut observed = HashMap::new();
    for raw in devices {
        let kind = match raw.dwType {
            RIM_TYPEMOUSE => DeviceKind::Mouse,
            RIM_TYPEKEYBOARD => DeviceKind::Keyboard,
            _ => continue,
        };
        if !registrations.iter().any(|r| {
            r.usUsagePage == 1 && r.usUsage == usage(kind) && r.hwndTarget.0 as usize == book.window
        }) {
            continue;
        }
        let Some(path) = path(raw.hDevice) else {
            continue;
        };
        let Some(col) = collections
            .iter()
            .find(|c| c.path.eq_ignore_ascii_case(&path))
        else {
            continue;
        };
        let device = col.device_id();
        let handle = raw.hDevice.0 as usize;
        let value = book
            .observations
            .remove(&handle)
            .filter(|old| old.device == device && old.kind == kind && old.path == path)
            .unwrap_or(Observed {
                device,
                kind,
                path,
                since: now,
                last: now,
            });
        observed.insert(handle, value);
    }
    book.observations = observed;
}

/// True is returned when usage monitoring cannot identify this device, including startup and replug.
pub fn used_since(col: &HidCollectionInfo, kind: DeviceKind, asked_at: Instant) -> bool {
    if kind == DeviceKind::Headphones {
        return audio_in_use(col).unwrap_or(true);
    }
    let book = state().lock().unwrap_or_else(PoisonError::into_inner);
    let device = col.device_id();
    let mut matching = book
        .observations
        .values()
        .filter(|o| o.device == device && o.kind == kind)
        .peekable();
    matching.peek().is_none() || matching.any(|o| o.since >= asked_at || o.last > asked_at)
}

fn listen() {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            let mut book = state().lock().unwrap_or_else(PoisonError::into_inner);
            book.running = false;
            book.window = 0;
            book.observations.clear();
        }
    }
    let _reset = Reset;
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let _ = RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: module.into(),
            lpszClassName: CLASS,
            ..Default::default()
        });
        let Ok(window) = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS,
            w!(""),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(module.into()),
            None,
        ) else {
            return;
        };
        if let Some(registrations) = registered() {
            for id in [2, 6] {
                // Windows allows only one window per device class in a process. Leave an existing
                // input registration alone and continue polling that class normally.
                if registrations
                    .iter()
                    .any(|r| r.usUsagePage == 1 && (r.usUsage == id || r.usUsage == 0))
                {
                    continue;
                }
                let device = RAWINPUTDEVICE {
                    usUsagePage: 1,
                    usUsage: id,
                    dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
                    hwndTarget: window,
                };
                let _ = RegisterRawInputDevices(
                    &[device],
                    std::mem::size_of::<RAWINPUTDEVICE>() as u32,
                );
            }
        }
        state()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .window = window.0 as usize;
        let timer = SetTimer(Some(window), 1, 30_000, None);
        if timer != 0 {
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = DispatchMessageW(&message);
            }
            let _ = KillTimer(Some(window), timer);
        }
        if let Some(registrations) = registered() {
            for reg in registrations.into_iter().filter(|r| r.hwndTarget == window) {
                let remove = RAWINPUTDEVICE {
                    dwFlags: RIDEV_REMOVE,
                    hwndTarget: HWND::default(),
                    ..reg
                };
                let _ = RegisterRawInputDevices(
                    &[remove],
                    std::mem::size_of::<RAWINPUTDEVICE>() as u32,
                );
            }
        }
        let _ = DestroyWindow(window);
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_INPUT => {
            let mut header = RAWINPUTHEADER::default();
            let mut size = std::mem::size_of::<RAWINPUTHEADER>() as u32;
            let read = unsafe {
                GetRawInputData(
                    HRAWINPUT(lparam.0 as *mut _),
                    RID_HEADER,
                    Some((&mut header as *mut RAWINPUTHEADER).cast()),
                    &mut size,
                    std::mem::size_of::<RAWINPUTHEADER>() as u32,
                )
            };
            if read != u32::MAX {
                if let Some(o) = state()
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .observations
                    .get_mut(&(header.hDevice.0 as usize))
                {
                    o.last = Instant::now();
                }
            }
        }
        WM_INPUT_DEVICE_CHANGE => {
            state()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .observations
                .remove(&(lparam.0 as usize));
        }
        WM_TIMER => {
            if state()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .requested
                .is_none_or(|at| at.elapsed() >= LEASE)
            {
                unsafe {
                    PostQuitMessage(0);
                }
            }
        }
        _ => {}
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// Audio endpoints are matched by their Windows physical container. Any active playback or capture
/// session counts as use. Failure to enumerate a matching endpoint leaves the battery query enabled.
fn audio_in_use(collection: &HidCollectionInfo) -> Option<bool> {
    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_PropertyW, CM_Locate_DevNodeW, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
    };
    use windows::Win32::Devices::Properties::{
        DEVPKEY_Device_ContainerId, DEVPROPTYPE, DEVPROP_TYPE_GUID,
    };
    use windows::Win32::Media::Audio::{
        eAll, AudioSessionStateActive, IAudioSessionManager2, IMMDeviceEnumerator,
        MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    let expected = collection.container?;
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let _apartment = Apartment;
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let endpoints = devices.EnumAudioEndpoints(eAll, DEVICE_STATE_ACTIVE).ok()?;
        let mut matched = false;
        for index in 0..endpoints.GetCount().ok()? {
            let endpoint = endpoints.Item(index).ok()?;
            let id = crate::controls::take(endpoint.GetId().ok()?)?;
            let instance: Vec<u16> = format!("SWD\\MMDEVAPI\\{id}")
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let mut node = 0;
            if CM_Locate_DevNodeW(
                &mut node,
                PCWSTR(instance.as_ptr()),
                CM_LOCATE_DEVNODE_NORMAL,
            ) != CR_SUCCESS
            {
                continue;
            }
            let mut container = GUID::zeroed();
            let mut kind = DEVPROPTYPE(0);
            let mut size = std::mem::size_of::<GUID>() as u32;
            if CM_Get_DevNode_PropertyW(
                node,
                &DEVPKEY_Device_ContainerId,
                &mut kind,
                Some((&mut container as *mut GUID).cast()),
                &mut size,
                0,
            ) != CR_SUCCESS
                || kind != DEVPROP_TYPE_GUID
                || size as usize != std::mem::size_of::<GUID>()
                || super::bluetooth::guid_to_bytes(container) != expected
            {
                continue;
            }
            matched = true;
            let manager: IAudioSessionManager2 = endpoint.Activate(CLSCTX_ALL, None).ok()?;
            let sessions = manager.GetSessionEnumerator().ok()?;
            for session in 0..sessions.GetCount().ok()? {
                if sessions.GetSession(session).ok()?.GetState().ok()? == AudioSessionStateActive {
                    return Some(true);
                }
            }
        }
        matched.then_some(false)
    }
}
