//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck), v1.4.2 commit 8a7ba429.
//! src/BrimDeck/Native/GamingBatteries.cs and src/BrimDeck.Core/XInputBattery.cs.
//! Copyright the BrimDeck authors; modified for Ridge.

use super::DeviceReading;

fn capacity(remaining: Option<i32>, full: Option<i32>) -> Option<u8> {
    let (remaining, full) = (remaining?, full?);
    if remaining < 0 || full <= 0 {
        return None;
    }
    Some(
        (remaining as f64 * 100. / full as f64)
            .round()
            .clamp(0., 100.) as u8,
    )
}

/// Windows' report for a Flydigi pad is a constant 1000 of 1000 mWh. On Flydigi's own ids that is always the placeholder; on the
/// Xbox 360 id (045E:028E), where Windows names the pad "Xbox 360 Controller for Windows", only the HID collection's product
/// string tells a Flydigi pad (the Vader 4 Pro) from a real full battery (BrimDeck's Flydigi.WindowsPlaceholder).
fn flydigi_placeholder(vendor: u16, product: u16, left: Option<i32>, full: Option<i32>, hid_name: impl FnOnce() -> String) -> bool {
    if left != Some(1000) || full != Some(1000) {
        return false;
    }
    if vendor == 0x37d7 {
        return true;
    }
    if vendor != 0x045e || product != 0x028e {
        return false;
    }
    let name = hid_name().to_ascii_lowercase();
    name.contains("flydigi") || name.contains("vader")
}

fn xinput_level(kind: u8, level: u8) -> Option<(Option<u8>, Option<bool>)> {
    match kind {
        0 => None,
        1 => Some((None, Some(true))),
        2 | 3 if level <= 3 => Some((Some([10, 40, 70, 100][level as usize]), Some(false))),
        _ => Some((None, None)),
    }
}

#[cfg(windows)]
pub fn read(hid: &[DeviceReading]) -> Vec<DeviceReading> {
    use windows::Gaming::Input::RawGameController;
    use windows::System::Power::BatteryStatus;
    let mut out = Vec::new();
    let mut legacy_receiver_reported = false;
    let mut any = false;
    if let Ok(controllers) = RawGameController::RawGameControllers() {
        let count = controllers.Size().unwrap_or(0);
        any = count > 0;
        for i in 0..count {
            let Ok(controller) = controllers.GetAt(i) else {
                continue;
            };
            if !controller.IsWireless().unwrap_or(false) {
                continue;
            }
            let (Ok(vendor), Ok(product)) = (
                controller.HardwareVendorId(),
                controller.HardwareProductId(),
            ) else {
                continue;
            };
            // Flydigi's WinRT report is a fixed placeholder; its actual level comes from HID.
            if vendor == 0x37d7 && product != 0x6001 {
                continue;
            }
            let Ok(report) = controller.TryGetBatteryReport() else {
                continue;
            };
            let Ok(status) = report.Status() else {
                continue;
            };
            if status == BatteryStatus::NotPresent {
                continue;
            }
            let left = report
                .RemainingCapacityInMilliwattHours()
                .ok()
                .and_then(|r| r.Value().ok());
            let full = report
                .FullChargeCapacityInMilliwattHours()
                .ok()
                .and_then(|r| r.Value().ok());
            let name = controller
                .DisplayName()
                .ok()
                .map(|n| n.to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "Game controller".into());
            let Some(id) = controller
                .NonRoamableId()
                .ok()
                .map(|id| id.to_string())
                .filter(|id| !id.is_empty())
            else {
                continue;
            };
            // A VID/PID or display name is not a per-unit identity. Keep readings separate unless the ID matches.
            if hid.iter().any(|d| d.id.eq_ignore_ascii_case(&id)) {
                continue;
            }
            let placeholder = flydigi_placeholder(vendor, product, left, full, || {
                super::hid_win::product_names(vendor, product).join(" | ")
            });
            let battery = if placeholder {
                None
            } else {
                capacity(left, full)
            };
            // The receiver is listed here, with or without a level: XInput would list its pads a second time.
            legacy_receiver_reported |= vendor == 0x045e && product == 0x0719;
            out.push(DeviceReading {
                key: format!("gip:{id}"),
                id: format!("gip:{id}"),
                name,
                categories: vec!["Input.Gamepad".into()],
                connected: true,
                battery,
                charging: Some(status == BatteryStatus::Charging),
                hardware: Some((vendor, product)),
                ..Default::default()
            });
        }
    }
    // Wired charge cables and legacy Xbox 360 receiver slots expose no battery on RawGameController. Asked only while some
    // controller is there: XInput on empty slots is slow.
    if any && !legacy_receiver_reported {
        out.extend(receiver360());
    }
    out
}

#[cfg(windows)]
fn receiver360() -> Vec<DeviceReading> {
    use windows::core::{s, w, PCSTR};
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    #[repr(C)]
    #[derive(Default)]
    struct Capabilities {
        kind: u8,
        subtype: u8,
        flags: u16,
        buttons: u16,
        lt: u8,
        rt: u8,
        lx: i16,
        ly: i16,
        rx: i16,
        ry: i16,
        lm: u16,
        rm: u16,
        vendor: u16,
        product: u16,
        version: u16,
        unknown: u16,
        trailing: u32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Battery {
        kind: u8,
        level: u8,
    }
    type CapFn = unsafe extern "system" fn(u32, u32, u32, *mut Capabilities) -> u32;
    type BatFn = unsafe extern "system" fn(u32, u8, *mut Battery) -> u32;
    static API: std::sync::OnceLock<Option<(CapFn, BatFn)>> = std::sync::OnceLock::new();
    let api = API.get_or_init(|| unsafe {
        let library =
            LoadLibraryExW(w!("xinput1_4.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let capabilities = GetProcAddress(library, PCSTR(108 as *const u8))?;
        let battery = GetProcAddress(library, s!("XInputGetBatteryInformation"))?;
        Some((
            std::mem::transmute::<_, CapFn>(capabilities),
            std::mem::transmute::<_, BatFn>(battery),
        ))
    });
    let Some((capabilities, battery)) = *api else {
        return Vec::new();
    };
    (0..4)
        .filter_map(|slot| {
            let mut caps = Capabilities::default();
            let mut report = Battery::default();
            if unsafe { capabilities(1, slot, 0, &mut caps) } != 0
                || caps.product != 0
                || caps.flags & 2 == 0
            {
                return None;
            }
            if unsafe { battery(slot, 0, &mut report) } != 0 {
                return None;
            }
            let (battery, charging) = xinput_level(report.kind, report.level)?;
            let key = format!("xinput:045e:0719:{slot}");
            Some(DeviceReading {
                key: key.clone(),
                id: key,
                name: format!("Xbox 360 Wireless Controller {}", slot + 1),
                categories: vec!["Input.Gamepad".into()],
                connected: true,
                battery,
                charging,
                ..Default::default()
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn controller_capacity_and_xbox_steps() {
        assert_eq!(capacity(Some(72), Some(100)), Some(72));
        assert_eq!(capacity(Some(0), Some(100)), Some(0));
        assert_eq!(capacity(Some(20), Some(0)), None);
        assert_eq!(xinput_level(2, 1), Some((Some(40), Some(false))));
        assert_eq!(xinput_level(1, 0), Some((None, Some(true))));
        assert_eq!(xinput_level(0, 0), None);
    }

    #[test]
    fn flydigi_placeholder_is_told_by_ids_or_hid_name() {
        let no_name = || -> String { panic!("asked for a HID name it does not need") };
        assert!(flydigi_placeholder(0x37d7, 0x2401, Some(1000), Some(1000), no_name));
        assert!(!flydigi_placeholder(0x37d7, 0x2401, Some(900), Some(1000), no_name));
        assert!(!flydigi_placeholder(0x045e, 0x0b13, Some(1000), Some(1000), no_name));
        // Windows names it "Xbox 360 Controller for Windows"; the HID collection names its maker.
        assert!(flydigi_placeholder(0x045e, 0x028e, Some(1000), Some(1000), || "Flydigi VADER4 Pro".into()));
        assert!(!flydigi_placeholder(0x045e, 0x028e, Some(1000), Some(1000), || "Controller (XBOX 360 For Windows)".into()));
        assert!(!flydigi_placeholder(0x045e, 0x028e, Some(1000), Some(1000), String::new));
    }
}
