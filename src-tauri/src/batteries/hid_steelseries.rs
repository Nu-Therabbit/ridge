//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`SteelSeriesMice`, `Headsets`).
//! Copyright the BrimDeck authors; modified for Ridge.

use super::hid::{hid_device_key, HidCollectionInfo, HidIo};
use super::DeviceReading;

pub const VENDOR_ID: u16 = 0x1038;

pub fn known_model(product_id: u16) -> Option<(&'static str, &'static str)> {
    match product_id {
        0x1260 | 0x12AD => Some(("SteelSeries Arctis 7", "Audio.Headphone")),
        0x12AA | 0x1294 | 0x1290 => Some(("SteelSeries Arctis Pro Wireless", "Audio.Headphone")),
        0x12C2 => Some(("SteelSeries Arctis 9", "Audio.Headphone")),
        0x220E | 0x2212 | 0x2216 | 0x223A => Some(("SteelSeries Arctis 7+", "Audio.Headphone")),
        0x2202 | 0x2206 => Some(("SteelSeries Arctis Nova Pro Wireless", "Audio.Headphone")),
        0x220A | 0x221A | 0x2258 => Some(("SteelSeries Arctis Nova 7", "Audio.Headphone")),
        0x1838 | 0x183A => Some(("SteelSeries Aerox 3 Wireless", "Input.Mouse")),
        0x1852 | 0x1854 => Some(("SteelSeries Aerox 5 Wireless", "Input.Mouse")),
        0x1856 | 0x1858 => Some(("SteelSeries Aerox 9 Wireless", "Input.Mouse")),
        0x1842 | 0x1844 => Some(("SteelSeries Prime Wireless", "Input.Mouse")),
        0x1830 => Some(("SteelSeries Rival 3 Wireless", "Input.Mouse")),
        _ => None,
    }
}

pub fn parse_mouse_battery(report: &[u8]) -> Option<(u8, bool)> {
    if report.len() < 4 || (report[0] != 0xD2 && report[0] != 0x92) {
        return None;
    }
    let level = report[1].min(100);
    let charging = report[2] == 1;
    Some((level, charging))
}

pub fn parse_headset_battery(report: &[u8]) -> Option<(u8, bool)> {
    if report.len() < 4 || report[0] != 0x06 || report[1] != 0xBB {
        return None;
    }
    let level = report[2].min(100);
    let charging = report[3] == 1;
    Some((level, charging))
}

pub fn read_collection(col: &HidCollectionInfo, io: &dyn HidIo) -> Option<DeviceReading> {
    let (default_name, default_cat) = known_model(col.product_id)?;
    if col.usage_page < 0xFF00 || col.output_len == 0 || col.input_len == 0 {
        return None;
    }
    let (battery, charging, cat) = if default_cat == "Input.Mouse" {
        let mut req = [0u8; 32];
        let cmd = if col.product_id == 0x1830 { 0x92 } else { 0xD2 };
        req[0] = 0x00;
        req[1] = cmd;
        let rep = io.exchange_report(&col.path, &req, 32, 400)?;
        let (lvl, ch) = parse_mouse_battery(&rep)?;
        (lvl, ch, "Input.Mouse")
    } else {
        let mut req = [0u8; 32];
        req[0] = 0x06;
        req[1] = 0xBB;
        let rep = io.exchange_report(&col.path, &req, 32, 400)?;
        let (lvl, ch) = parse_headset_battery(&rep)?;
        (lvl, ch, "Audio.Headphone")
    };
    let name = if col.product_name.is_empty() {
        default_name.to_owned()
    } else {
        col.product_name.clone()
    };
    let slot = if col.serial.is_empty() { col.group_key() } else { col.serial.clone() };
    Some(DeviceReading {
        key: hid_device_key(VENDOR_ID, col.product_id, &slot),
        id: col.path.clone(),
        name,
        categories: vec![cat.into()],
        connected: true,
        battery: Some(battery),
        charging: Some(charging),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steelseries_parses_mouse_and_headset_reports() {
        assert_eq!(parse_mouse_battery(&[0xD2, 64, 1, 0]), Some((64, true)));
        assert_eq!(parse_headset_battery(&[0x06, 0xBB, 88, 0]), Some((88, false)));
        assert_eq!(parse_headset_battery(&[0x01, 0x02, 50, 0]), None);
    }

    struct RejectIo;
    impl HidIo for RejectIo {
        fn list_collections(&self) -> Vec<HidCollectionInfo> {
            Vec::new()
        }
        fn read_feature(&self, _path: &str, _report_id: u8, _len: usize) -> Option<Vec<u8>> {
            None
        }
        fn exchange_report(&self, _path: &str, _request: &[u8], _expected_len: usize, _timeout_ms: u32) -> Option<Vec<u8>> {
            panic!("must not send HID report to unknown PID or non-vendor interface");
        }
    }

    #[test]
    fn rejects_unknown_steelseries_pid_and_non_vendor_interface() {
        let unknown = HidCollectionInfo {
            vendor_id: VENDOR_ID,
            product_id: 0x9999,
            usage_page: 0xFF00,
            input_len: 32,
            output_len: 32,
            ..Default::default()
        };
        assert!(read_collection(&unknown, &RejectIo).is_none());

        let non_vendor = HidCollectionInfo {
            vendor_id: VENDOR_ID,
            product_id: 0x220A,
            usage_page: 0x0001,
            input_len: 32,
            output_len: 32,
            ..Default::default()
        };
        assert!(read_collection(&non_vendor, &RejectIo).is_none());
    }
}
