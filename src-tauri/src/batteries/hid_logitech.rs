//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`Hidpp`).
//! Ported from device-battery-viewer by CharlesGool (MIT License).
//! Copyright the BrimDeck authors; modified for Ridge.

use super::hid::{hid_device_key, HidCollectionInfo, HidIo};
use super::DeviceReading;

pub const VENDOR_ID: u16 = 0x046D;
pub const SOFTWARE_ID: u8 = 0x0E;
pub const SHORT_REPORT: u8 = 0x10;
pub const LONG_REPORT: u8 = 0x11;
pub const LONG_LEN: usize = 20;

pub const FEAT_UNIFIED_BATTERY: u16 = 0x1004;

pub fn headset_name(product_id: u16) -> Option<&'static str> {
    match product_id {
        0x0A66 => Some("Logitech G533"),
        0x0AC4 => Some("Logitech G535"),
        0x0A5C => Some("Logitech G633"),
        0x0A89 => Some("Logitech G635"),
        0x0A5B => Some("Logitech G933"),
        0x0A87 => Some("Logitech G935"),
        0x0AB5 | 0x0AFE | 0x0B1F => Some("Logitech G733"),
        0x0AA7 => Some("Logitech G PRO"),
        0x0AAA | 0x0ABA => Some("Logitech G PRO X"),
        0x0AFB | 0x0AFC => Some("Logitech G PRO X 2"),
        _ => None,
    }
}

pub fn build_long_request(device: u8, feature_idx: u8, function: u8, params: &[u8]) -> [u8; LONG_LEN] {
    let mut msg = [0u8; LONG_LEN];
    msg[0] = LONG_REPORT;
    msg[1] = device;
    msg[2] = feature_idx;
    msg[3] = ((function & 0x0F) << 4) | SOFTWARE_ID;
    let copy_len = params.len().min(LONG_LEN - 4);
    msg[4..4 + copy_len].copy_from_slice(&params[..copy_len]);
    msg
}

pub fn match_reply<'a>(report: &'a [u8], device: u8, feature_idx: u8, function: u8) -> Result<&'a [u8], Option<u8>> {
    let fsw = ((function & 0x0F) << 4) | SOFTWARE_ID;
    if report.len() < 6 || (report[0] != SHORT_REPORT && report[0] != LONG_REPORT) || report[1] != device {
        return Err(None);
    }
    if report[2] == feature_idx && report[3] == fsw {
        return Ok(&report[4..]);
    }
    if report[0] == LONG_REPORT && report[2] == 0xFF && report[3] == feature_idx && report[4] == fsw {
        return Err(Some(report[5]));
    }
    if report[0] == SHORT_REPORT && report[2] == 0x8F && report[3] == feature_idx && report[4] == fsw {
        return Err(Some(report[5]));
    }
    Err(None)
}

/// Parses `UnifiedBattery` (0x1004) function 1 response params `[soc, level_flags, status, ...]`.
pub fn parse_unified_battery(params: &[u8]) -> Option<(u8, bool)> {
    let soc = *params.first()?;
    if soc > 100 {
        return None;
    }
    let status = *params.get(2).unwrap_or(&0);
    let charging = matches!(status, 1 | 2 | 3);
    Some((soc, charging))
}

/// Converts battery millivolts via Logitech's standard LiPo voltage curve into a percentage.
#[cfg(test)]
pub fn voltage_to_percent(mv: u16) -> u8 {
    const CURVE: [(u16, u8); 11] = [
        (4186, 100),
        (4067, 90),
        (3989, 80),
        (3922, 70),
        (3859, 60),
        (3807, 50),
        (3761, 40),
        (3722, 30),
        (3686, 20),
        (3628, 10),
        (3450, 0),
    ];
    if mv >= CURVE[0].0 {
        return 100;
    }
    if mv <= CURVE[CURVE.len() - 1].0 {
        return 0;
    }
    for w in CURVE.windows(2) {
        let (v_hi, p_hi) = w[0];
        let (v_lo, p_lo) = w[1];
        if mv <= v_hi && mv >= v_lo {
            let span_v = (v_hi - v_lo) as f64;
            let span_p = (p_hi - p_lo) as f64;
            let frac = (mv - v_lo) as f64 / span_v;
            return (p_lo as f64 + frac * span_p).round().clamp(0.0, 100.0) as u8;
        }
    }
    0
}

pub fn read_collection(col: &HidCollectionInfo, io: &dyn HidIo) -> Vec<DeviceReading> {
    let is_g535 = col.product_id == 0x0AC4;
    let is_headset = if is_g535 {
        col.usage_page == 0x000C && col.usage == 0x0001
    } else {
        col.usage_page == 0xFF43 && col.usage == 0x0202
    };
    let is_hidpp = (col.usage_page == 0xFF00 && (col.output_ids.contains(&LONG_REPORT) || col.output_ids.contains(&SHORT_REPORT)))
        || (is_headset && col.output_ids.contains(&LONG_REPORT));
    if !is_hidpp {
        return Vec::new();
    }

    let is_receiver = (0xC500..=0xC5FF).contains(&col.product_id) || col.product_name.to_ascii_lowercase().contains("receiver");
    let slots: &[u8] = if is_receiver { &[1, 2, 3, 4, 5, 6] } else { &[0xFF] };
    let mut out = Vec::new();

    for &slot in slots {
        let req = build_long_request(slot, 0, 0, &[(FEAT_UNIFIED_BATTERY >> 8) as u8, FEAT_UNIFIED_BATTERY as u8]);
        let Some(rep) = io.exchange_report(&col.path, &req, LONG_LEN, 600) else {
            continue;
        };
        let Ok(params) = match_reply(&rep, slot, 0, 0) else {
            continue;
        };
        let feat_idx = params.first().copied().unwrap_or(0);
        if feat_idx == 0 {
            continue;
        }
        let bat_req = build_long_request(slot, feat_idx, 1, &[]);
        let Some(bat_rep) = io.exchange_report(&col.path, &bat_req, LONG_LEN, 600) else {
            continue;
        };
        let Ok(bat_params) = match_reply(&bat_rep, slot, feat_idx, 1) else {
            continue;
        };
        if let Some((level, charging)) = parse_unified_battery(bat_params) {
            let name = headset_name(col.product_id)
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    if col.product_name.is_empty() {
                        format!("Logitech {:04X}", col.product_id)
                    } else {
                        col.product_name.clone()
                    }
                });
            let categories = if is_headset {
                vec!["Audio.Headphone".into()]
            } else {
                vec!["Input.Mouse".into()]
            };
            let recv = if !col.serial.is_empty() { col.serial.clone() } else { col.group_key() };
            out.push(DeviceReading {
                key: hid_device_key(VENDOR_ID, col.product_id, &format!("{recv}:slot:{slot}")),
                id: format!("{}#{slot}", col.path),
                name,
                categories,
                container: if is_receiver { None } else { col.container },
                connected: true,
                battery: Some(level),
                charging: Some(charging),
                ..Default::default()
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidpp_builds_requests_matches_replies_and_parses_battery() {
        let req = build_long_request(1, 0x05, 1, &[0x10, 0x04]);
        assert_eq!(req[0], LONG_REPORT);
        assert_eq!(req[1], 1);
        assert_eq!(req[2], 0x05);
        assert_eq!(req[3], 0x10 | SOFTWARE_ID);

        let mut reply = [0u8; 20];
        reply[0] = LONG_REPORT;
        reply[1] = 1;
        reply[2] = 0x05;
        reply[3] = 0x10 | SOFTWARE_ID;
        reply[4] = 72;
        reply[5] = 0;
        reply[6] = 1; // charging
        let params = match_reply(&reply, 1, 0x05, 1).unwrap();
        assert_eq!(parse_unified_battery(params), Some((72, true)));

        assert_eq!(voltage_to_percent(4200), 100);
        assert_eq!(voltage_to_percent(3807), 50);
        assert_eq!(voltage_to_percent(3300), 0);
    }

    #[test]
    fn receiver_slots_omit_dongle_container_while_direct_devices_keep_it() {
        struct FakeLogiIo;
        impl HidIo for FakeLogiIo {
            fn list_collections(&self) -> Vec<HidCollectionInfo> {
                Vec::new()
            }
            fn read_feature(&self, _path: &str, _report_id: u8, _len: usize) -> Option<Vec<u8>> {
                None
            }
            fn exchange_report(&self, _path: &str, request: &[u8], _expected_len: usize, _timeout_ms: u32) -> Option<Vec<u8>> {
                let slot = request[1];
                if slot != 1 && slot != 0xFF {
                    return None;
                }
                let mut rep = vec![0u8; LONG_LEN];
                rep[0] = LONG_REPORT;
                rep[1] = slot;
                if request[2] == 0 {
                    rep[2] = 0;
                    rep[3] = SOFTWARE_ID;
                    rep[4] = 5;
                } else {
                    rep[2] = 5;
                    rep[3] = 0x10 | SOFTWARE_ID;
                    rep[4] = 80;
                    rep[6] = 0;
                }
                Some(rep)
            }
        }

        let mut recv_col = HidCollectionInfo {
            path: "\\\\?\\hid#vid_046d&pid_c547#7&1&0&0000#{4d1e55b2}".into(),
            vendor_id: VENDOR_ID,
            product_id: 0xC547,
            usage_page: 0xFF00,
            container: Some(99u128.to_be_bytes()),
            ..Default::default()
        };
        recv_col.output_ids.insert(LONG_REPORT);
        let recv_readings = read_collection(&recv_col, &FakeLogiIo);
        assert_eq!(recv_readings.len(), 1);
        assert_eq!(recv_readings[0].container, None);

        let mut direct_col = HidCollectionInfo {
            path: "\\\\?\\hid#vid_046d&pid_c094#7&2&0&0000#{4d1e55b2}".into(),
            vendor_id: VENDOR_ID,
            product_id: 0xC094,
            usage_page: 0xFF00,
            container: Some(99u128.to_be_bytes()),
            ..Default::default()
        };
        direct_col.output_ids.insert(LONG_REPORT);
        let direct_readings = read_collection(&direct_col, &FakeLogiIo);
        assert_eq!(direct_readings.len(), 1);
        assert_eq!(direct_readings[0].container, Some(99u128.to_be_bytes()));
    }
}
