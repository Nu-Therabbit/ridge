//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`Razer`).
//! Ported from razer-battery-report by Timofey Gelazoniya (MIT License).
//! Copyright the BrimDeck authors; modified for Ridge.

use super::hid::{hid_device_key, HidCollectionInfo, HidIo};
use super::DeviceReading;

pub const VENDOR_ID: u16 = 0x1532;
pub const REPORT_LEN: usize = 90;
pub const SUCCESS: u8 = 0x02;
pub const CMD_BATTERY: (u8, u8, u8) = (0x07, 0x80, 0x02);

pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.get(2..88).unwrap_or(&[]).iter().fold(0u8, |acc, &b| acc ^ b)
}

#[cfg(test)]
pub fn build_request(transaction: u8, cmd: (u8, u8, u8)) -> [u8; REPORT_LEN] {
    let mut bytes = [0u8; REPORT_LEN];
    bytes[1] = transaction;
    bytes[5] = cmd.2;
    bytes[6] = cmd.0;
    bytes[7] = cmd.1;
    bytes[88] = checksum(&bytes);
    bytes
}

pub fn parse_reply(bytes: &[u8], cmd: (u8, u8, u8)) -> Option<(u8, u8)> {
    if bytes.len() != REPORT_LEN || checksum(bytes) != bytes[88] || bytes[6] != cmd.0 || bytes[7] != cmd.1 {
        return None;
    }
    Some((bytes[0], bytes[9]))
}

pub fn scale_percent(raw: u8) -> u8 {
    ((raw as u16) * 100 / 255) as u8
}

pub fn transaction_for(product_id: u16) -> Option<u8> {
    match product_id {
        0x008A | 0x008F | 0x0090 | 0x00A6 | 0x00AB | 0x00B7 | 0x00B9 | 0x00BA | 0x00C0 | 0x00C1 => Some(0x1F),
        0x007C | 0x007D | 0x0084 | 0x0085 | 0x0095 | 0x0096 | 0x009A | 0x009B => Some(0xFF),
        _ => None,
    }
}

pub fn read_collection(col: &HidCollectionInfo, io: &dyn HidIo) -> Option<DeviceReading> {
    if col.feature_len < REPORT_LEN {
        return None;
    }
    let _txn = transaction_for(col.product_id).unwrap_or(0x1F);
    let rep = io.read_feature(&col.path, 0, REPORT_LEN)?;
    let (status, raw_val) = parse_reply(&rep, CMD_BATTERY)?;
    if status != SUCCESS {
        return None;
    }
    let percent = scale_percent(raw_val);
    let name = if col.product_name.is_empty() {
        format!("Razer {:04X}", col.product_id)
    } else {
        col.product_name.clone()
    };
    Some(DeviceReading {
        key: hid_device_key(VENDOR_ID, col.product_id, &col.group_key()),
        id: col.path.clone(),
        name,
        categories: vec!["Input.Mouse".into()],
        address: String::new(),
        macs: Vec::new(),
        container: None,
        connected: true,
        battery: Some(percent),
        charging: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn razer_request_checksum_and_reply_scaling() {
        let req = build_request(0x1F, CMD_BATTERY);
        assert_eq!(req[1], 0x1F);
        assert_eq!(req[6], 0x07);
        assert_eq!(req[7], 0x80);
        assert_eq!(req[88], checksum(&req));

        let mut rep = req;
        rep[0] = SUCCESS;
        rep[9] = 255;
        rep[88] = checksum(&rep);
        let parsed = parse_reply(&rep, CMD_BATTERY).unwrap();
        assert_eq!(parsed, (SUCCESS, 255));
        assert_eq!(scale_percent(parsed.1), 100);
        assert_eq!(scale_percent(128), 50);

        rep[88] ^= 0x01;
        assert!(parse_reply(&rep, CMD_BATTERY).is_none());
    }
}
