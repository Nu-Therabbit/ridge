//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`Corsair`).
//! Copyright the BrimDeck authors; modified for Ridge.

use super::hid::{hid_device_key, HidCollectionInfo, HidIo};
use super::DeviceReading;

pub const VENDOR_ID: u16 = 0x1B1C;
pub const REPORT_LEN: usize = 64;

pub fn model_name(product_id: u16) -> Option<(&'static str, &'static str)> {
    match product_id {
        0x1B7F => Some(("Corsair Receiver", "Input.Mouse")),
        0x1BDC => Some(("Corsair M75 Wireless", "Input.Mouse")),
        0x2A08 => Some(("Corsair Void v2 Wireless", "Audio.Headphone")),
        0x2A02 => Some(("Corsair Virtuoso Max Wireless", "Audio.Headphone")),
        0x0A97 => Some(("Corsair HS80 Max Wireless", "Audio.Headphone")),
        0x0A6B | 0x0A69 => Some(("Corsair HS80 RGB Wireless", "Audio.Headphone")),
        0x0A42 | 0x0A44 => Some(("Corsair Virtuoso RGB Wireless", "Audio.Headphone")),
        0x1B65 => Some(("Corsair Harpoon RGB Wireless", "Input.Mouse")),
        0x1B81 => Some(("Corsair Dark Core RGB Pro", "Input.Mouse")),
        0x1B66 => Some(("Corsair Ironclaw RGB Wireless", "Input.Mouse")),
        0x1B62 => Some(("Corsair K57 RGB Wireless", "Input.Keyboard")),
        0x1BA6 | 0x2B00 => Some(("Corsair Slipstream Wireless", "Input.Mouse")),
        _ => None,
    }
}

pub fn build_get_property_request(route: u8, property_id: u16) -> [u8; REPORT_LEN] {
    let mut req = [0u8; REPORT_LEN];
    req[0] = 0x00;
    req[1] = route;
    req[2] = 0x02; // get property
    req[3] = (property_id & 0xFF) as u8;
    req[4] = (property_id >> 8) as u8;
    req
}

pub fn parse_battery_reply(bytes: &[u8]) -> Option<u8> {
    if bytes.len() < 6 || bytes[2] != 0x02 {
        return None;
    }
    let raw = u16::from_le_bytes([bytes[4], bytes[5]]);
    let pct = (raw / 10).min(100) as u8;
    Some(pct)
}

pub fn read_collection(col: &HidCollectionInfo, io: &dyn HidIo) -> Option<DeviceReading> {
    if col.usage_page < 0xFF00 || col.output_len == 0 || col.input_len == 0 {
        return None;
    }
    let (default_name, cat) = model_name(col.product_id)?;
    let req = build_get_property_request(0x09, 0x000F);
    let rep = io.exchange_report(&col.path, &req, REPORT_LEN, 600)?;
    let battery = parse_battery_reply(&rep)?;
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
        container: col.container,
        connected: true,
        battery: Some(battery),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corsair_parses_tenths_of_percent_battery_reply() {
        let req = build_get_property_request(0x09, 0x000F);
        assert_eq!(req[1], 0x09);
        assert_eq!(req[2], 0x02);
        let mut rep = [0u8; 64];
        rep[2] = 0x02;
        rep[4..6].copy_from_slice(&850u16.to_le_bytes()); // 85.0%
        assert_eq!(parse_battery_reply(&rep), Some(85));
    }
}
