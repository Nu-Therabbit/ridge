//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`SteelSeriesMice`, `Headsets`).
//! Copyright the BrimDeck authors; modified for Ridge.

use super::hid::{hid_device_key, HidCollectionInfo, HidIo};
use super::DeviceReading;

pub const VENDOR_ID: u16 = 0x1038;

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
    let mut req = [0u8; 32];
    req[0] = 0x06;
    req[1] = 0xBB;
    let rep = io.exchange_report(&col.path, &req, 32, 400)?;
    let (battery, charging, cat) = if let Some((lvl, ch)) = parse_headset_battery(&rep) {
        (lvl, ch, "Audio.Headphone")
    } else if let Some((lvl, ch)) = parse_mouse_battery(&rep) {
        (lvl, ch, "Input.Mouse")
    } else {
        return None;
    };
    let name = if col.product_name.is_empty() {
        format!("SteelSeries {:04X}", col.product_id)
    } else {
        col.product_name.clone()
    };
    Some(DeviceReading {
        key: hid_device_key(VENDOR_ID, col.product_id, &col.group_key()),
        id: col.path.clone(),
        name,
        categories: vec![cat.into()],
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
    fn steelseries_parses_mouse_and_headset_reports() {
        assert_eq!(parse_mouse_battery(&[0xD2, 64, 1, 0]), Some((64, true)));
        assert_eq!(parse_headset_battery(&[0x06, 0xBB, 88, 0]), Some((88, false)));
        assert_eq!(parse_headset_battery(&[0x01, 0x02, 50, 0]), None);
    }
}
