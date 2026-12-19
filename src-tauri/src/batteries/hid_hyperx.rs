//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`Headsets`).
//! Copyright the BrimDeck authors; modified for Ridge.

use super::hid::{hid_device_key, HidCollectionInfo, HidIo};
use super::DeviceReading;

pub const VENDOR_ID_KINGSTON: u16 = 0x0951;
pub const VENDOR_ID_HP: u16 = 0x03F0;

pub fn known_model(vendor_id: u16, product_id: u16) -> Option<&'static str> {
    match (vendor_id, product_id) {
        (VENDOR_ID_KINGSTON, 0x16C4) => Some("HyperX Cloud Flight"),
        (VENDOR_ID_KINGSTON, 0x16EA) => Some("HyperX Cloud Flight S"),
        (VENDOR_ID_KINGSTON, 0x1718) | (VENDOR_ID_HP, 0x018B) => Some("HyperX Cloud II Wireless"),
        (VENDOR_ID_KINGSTON, 0x171A) => Some("HyperX Cloud Stinger Core Wireless"),
        (VENDOR_ID_HP, 0x098D) => Some("HyperX Cloud Alpha Wireless"),
        (VENDOR_ID_HP, 0x05B6 | 0x05B7) => Some("HyperX Cloud III Wireless"),
        (VENDOR_ID_HP, 0x0995) => Some("HyperX Cloud II Core Wireless"),
        _ => None,
    }
}

pub fn parse_cloud_battery(report: &[u8]) -> Option<(u8, bool)> {
    // Cloud III / Alpha Wireless / Cloud II Wireless short status frames.
    if report.len() >= 8 && report[0] == 0x21 && report[1] == 0xBB {
        let level = report[7].min(100);
        let charging = report[3] == 0x01;
        return Some((level, charging));
    }
    if report.len() >= 6 && report[0] == 0x06 && report[2] == 0x02 {
        let level = report[4].min(100);
        let charging = report[5] == 0x01;
        return Some((level, charging));
    }
    None
}

pub fn read_collection(col: &HidCollectionInfo, io: &dyn HidIo) -> Option<DeviceReading> {
    let default_name = known_model(col.vendor_id, col.product_id)?;
    if col.usage_page < 0xFF00 || col.output_len == 0 || col.input_len == 0 {
        return None;
    }
    let mut req = [0u8; 64];
    req[0] = 0x21;
    req[1] = 0xBB;
    let rep = io.exchange_report(&col.path, &req, 64, 400)?;
    let (battery, charging) = parse_cloud_battery(&rep)?;
    let name = if col.product_name.is_empty() {
        default_name.to_owned()
    } else {
        col.product_name.clone()
    };
    let slot = if col.serial.is_empty() { col.group_key() } else { col.serial.clone() };
    Some(DeviceReading {
        key: hid_device_key(col.vendor_id, col.product_id, &slot),
        id: col.path.clone(),
        name,
        categories: vec!["Audio.Headphone".into()],
        container: col.container,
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
    fn hyperx_parses_cloud_wireless_battery_frames() {
        let rep = [0x21, 0xBB, 0x03, 0x01, 0, 0, 0, 74];
        assert_eq!(parse_cloud_battery(&rep), Some((74, true)));
        let rep2 = [0x06, 0x00, 0x02, 0x00, 42, 0x00];
        assert_eq!(parse_cloud_battery(&rep2), Some((42, false)));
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
    fn rejects_unknown_hp_pid_and_non_vendor_interface() {
        let unknown = HidCollectionInfo {
            vendor_id: VENDOR_ID_HP,
            product_id: 0x9999,
            usage_page: 0xFF00,
            input_len: 64,
            output_len: 64,
            ..Default::default()
        };
        assert!(read_collection(&unknown, &RejectIo).is_none());

        let non_vendor = HidCollectionInfo {
            vendor_id: VENDOR_ID_HP,
            product_id: 0x098D,
            usage_page: 0x0001,
            input_len: 64,
            output_len: 64,
            ..Default::default()
        };
        assert!(read_collection(&non_vendor, &RejectIo).is_none());
    }
}
