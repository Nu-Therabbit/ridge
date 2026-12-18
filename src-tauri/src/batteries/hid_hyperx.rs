//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`Headsets`).
//! Copyright the BrimDeck authors; modified for Ridge.

use super::hid::{hid_device_key, HidCollectionInfo, HidIo};
use super::DeviceReading;

pub const VENDOR_ID_KINGSTON: u16 = 0x0951;
pub const VENDOR_ID_HP: u16 = 0x03F0;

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
    let mut req = [0u8; 64];
    req[0] = 0x21;
    req[1] = 0xBB;
    let rep = io.exchange_report(&col.path, &req, 64, 400)?;
    let (battery, charging) = parse_cloud_battery(&rep)?;
    let name = if col.product_name.is_empty() {
        format!("HyperX {:04X}", col.product_id)
    } else {
        col.product_name.clone()
    };
    Some(DeviceReading {
        key: hid_device_key(col.vendor_id, col.product_id, &col.group_key()),
        id: col.path.clone(),
        name,
        categories: vec!["Audio.Headphone".into()],
        address: String::new(),
        macs: Vec::new(),
        container: None,
        connected: true,
        battery: Some(battery),
        charging: Some(charging),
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
}
