//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`SteelSeriesMice`, `Headsets`).
//! Copyright the BrimDeck authors; modified for Ridge.

use super::hid::{hid_device_key, HidCollectionInfo, HidIo};
use super::DeviceReading;

pub const VENDOR_ID: u16 = 0x1038;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SteelSeriesProtocol {
    /// Aerox 3/5/9 & Prime Wireless: `[0x00, cmd]` where `cmd` is `0xD2` (dongle) or `0x92` (wired).
    /// Reply has `[cmd, val]` (optionally prefixed with `0x00` report ID): bit 7 = charging,
    /// lower 7 bits = 1..21 mapped as `((raw - 1) * 5).min(100)`, 0 = asleep/offline.
    MousePacked { cmd: u8 },
    /// Rival 3 Wireless (`0x1830`): `[0x00, 0xAA, 0x01]`, reply `[pct, _, charging]` (optional `0x00` prefix).
    Rival3Wireless,
    /// Arctis / Arctis Nova headsets: `[0x06, 0xBB]`, reply `[0x06, 0xBB, pct, charging]`.
    Headset,
}

pub fn known_model(product_id: u16) -> Option<(&'static str, &'static str, SteelSeriesProtocol)> {
    match product_id {
        0x1260 | 0x12AD => Some(("SteelSeries Arctis 7", "Audio.Headphone", SteelSeriesProtocol::Headset)),
        0x12AA | 0x1294 | 0x1290 => Some(("SteelSeries Arctis Pro Wireless", "Audio.Headphone", SteelSeriesProtocol::Headset)),
        0x12C2 => Some(("SteelSeries Arctis 9", "Audio.Headphone", SteelSeriesProtocol::Headset)),
        0x220E | 0x2212 | 0x2216 | 0x223A => Some(("SteelSeries Arctis 7+", "Audio.Headphone", SteelSeriesProtocol::Headset)),
        0x2202 | 0x2206 => Some(("SteelSeries Arctis Nova Pro Wireless", "Audio.Headphone", SteelSeriesProtocol::Headset)),
        0x220A | 0x221A | 0x2258 => Some(("SteelSeries Arctis Nova 7", "Audio.Headphone", SteelSeriesProtocol::Headset)),
        0x1838 => Some(("SteelSeries Aerox 3 Wireless", "Input.Mouse", SteelSeriesProtocol::MousePacked { cmd: 0xD2 })),
        0x183A => Some(("SteelSeries Aerox 3 Wireless", "Input.Mouse", SteelSeriesProtocol::MousePacked { cmd: 0x92 })),
        0x1840 => Some(("SteelSeries Prime Wireless", "Input.Mouse", SteelSeriesProtocol::MousePacked { cmd: 0xD2 })),
        0x1842 => Some(("SteelSeries Prime Wireless", "Input.Mouse", SteelSeriesProtocol::MousePacked { cmd: 0x92 })),
        0x1848 => Some(("SteelSeries Prime Mini Wireless", "Input.Mouse", SteelSeriesProtocol::MousePacked { cmd: 0xD2 })),
        0x184A => Some(("SteelSeries Prime Mini Wireless", "Input.Mouse", SteelSeriesProtocol::MousePacked { cmd: 0x92 })),
        0x1852 => Some(("SteelSeries Aerox 5 Wireless", "Input.Mouse", SteelSeriesProtocol::MousePacked { cmd: 0xD2 })),
        0x1854 => Some(("SteelSeries Aerox 5 Wireless", "Input.Mouse", SteelSeriesProtocol::MousePacked { cmd: 0x92 })),
        0x1858 => Some(("SteelSeries Aerox 9 Wireless", "Input.Mouse", SteelSeriesProtocol::MousePacked { cmd: 0xD2 })),
        0x185A => Some(("SteelSeries Aerox 9 Wireless", "Input.Mouse", SteelSeriesProtocol::MousePacked { cmd: 0x92 })),
        0x1830 => Some(("SteelSeries Rival 3 Wireless", "Input.Mouse", SteelSeriesProtocol::Rival3Wireless)),
        _ => None,
    }
}

pub fn parse_mouse_packed_battery(report: &[u8], expected_cmd: u8) -> Option<(u8, bool)> {
    let payload = if report.first() == Some(&0x00) && report.get(1) == Some(&expected_cmd) {
        &report[1..]
    } else {
        report
    };
    if payload.len() < 2 || payload[0] != expected_cmd {
        return None;
    }
    let val = payload[1];
    let charging = (val & 0x80) != 0;
    let raw = val & 0x7F;
    if raw == 0 {
        return None;
    }
    let level = ((raw - 1).saturating_mul(5)).min(100);
    Some((level, charging))
}

pub fn parse_rival3_battery(report: &[u8]) -> Option<(u8, bool)> {
    let payload = if report.len() >= 4 && report[0] == 0x00 {
        &report[1..]
    } else {
        report
    };
    if payload.len() < 3 || payload[0] > 100 || (payload[0] == 0 && payload[1] == 0 && payload[2] == 0) {
        return None;
    }
    Some((payload[0], payload[2] != 0))
}

pub fn parse_headset_battery(report: &[u8]) -> Option<(u8, bool)> {
    let payload = if report.first() == Some(&0x00) && report.get(1) == Some(&0x06) {
        &report[1..]
    } else {
        report
    };
    if payload.len() < 4 || payload[0] != 0x06 || payload[1] != 0xBB || payload[2] > 100 {
        return None;
    }
    Some((payload[2], payload[3] == 1))
}

pub fn read_collection(col: &HidCollectionInfo, io: &dyn HidIo) -> Option<DeviceReading> {
    let (default_name, default_cat, protocol) = known_model(col.product_id)?;
    if col.usage_page < 0xFF00 || col.output_len == 0 || col.input_len == 0 {
        return None;
    }
    let out_len = col.output_len.max(32);
    let in_len = col.input_len.max(32);
    let (battery, charging) = match protocol {
        SteelSeriesProtocol::MousePacked { cmd } => {
            let mut req = vec![0u8; out_len];
            req[0] = 0x00;
            req[1] = cmd;
            let rep = io.exchange_report(&col.path, &req, in_len, 400)?;
            parse_mouse_packed_battery(&rep, cmd)?
        }
        SteelSeriesProtocol::Rival3Wireless => {
            let mut req = vec![0u8; out_len];
            req[0] = 0x00;
            req[1] = 0xAA;
            req[2] = 0x01;
            let rep = io.exchange_report(&col.path, &req, in_len, 400)?;
            parse_rival3_battery(&rep)?
        }
        SteelSeriesProtocol::Headset => {
            let mut req = vec![0u8; out_len];
            req[0] = 0x06;
            req[1] = 0xBB;
            let rep = io.exchange_report(&col.path, &req, in_len, 400)?;
            parse_headset_battery(&rep)?
        }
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
        categories: vec![default_cat.into()],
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
    fn steelseries_parses_packed_mouse_rival3_and_headset_reports() {
        // Aerox/Prime packed: ((raw - 1) * 5), bit 7 = charging, 0 = asleep
        assert_eq!(parse_mouse_packed_battery(&[0xD2, 0x15, 0, 0], 0xD2), Some((100, false)));
        assert_eq!(parse_mouse_packed_battery(&[0x00, 0xD2, 0x8F, 0], 0xD2), Some((70, true)));
        assert_eq!(parse_mouse_packed_battery(&[0x92, 0x85, 0, 0], 0x92), Some((20, true)));
        assert_eq!(parse_mouse_packed_battery(&[0xD2, 0x00, 0, 0], 0xD2), None);
        assert_eq!(parse_mouse_packed_battery(&[0x92, 0x15, 0, 0], 0xD2), None);

        // Rival 3 Wireless: raw percentage in byte 0, charging in byte 2
        assert_eq!(parse_rival3_battery(&[65, 0, 0]), Some((65, false)));
        assert_eq!(parse_rival3_battery(&[0x00, 80, 0, 1]), Some((80, true)));
        assert_eq!(parse_rival3_battery(&[0, 0, 0]), None);

        // Headsets
        assert_eq!(parse_headset_battery(&[0x06, 0xBB, 88, 0]), Some((88, false)));
        assert_eq!(parse_headset_battery(&[0x00, 0x06, 0xBB, 42, 1]), Some((42, true)));
        assert_eq!(parse_headset_battery(&[0x01, 0x02, 50, 0]), None);
    }

    struct CaptureSteelSeriesIo {
        reply: Vec<u8>,
        sent: std::cell::RefCell<Vec<Vec<u8>>>,
    }

    impl HidIo for CaptureSteelSeriesIo {
        fn list_collections(&self) -> Vec<HidCollectionInfo> {
            Vec::new()
        }
        fn read_feature(&self, _path: &str, _report_id: u8, _len: usize) -> Option<Vec<u8>> {
            None
        }
        fn exchange_report(&self, _path: &str, request: &[u8], _expected_len: usize, _timeout_ms: u32) -> Option<Vec<u8>> {
            self.sent.borrow_mut().push(request.to_vec());
            Some(self.reply.clone())
        }
    }

    #[test]
    fn steelseries_mice_send_exact_protocol_commands_per_model() {
        let make_col = |pid: u16| HidCollectionInfo {
            path: format!("\\\\?\\hid#vid_1038&pid_{pid:04x}#7&1&0&0000#{{4d1e55b2}}"),
            vendor_id: VENDOR_ID,
            product_id: pid,
            usage_page: 0xFFC0,
            input_len: 65,
            output_len: 65,
            ..Default::default()
        };

        // Aerox 3 dongle -> 0xD2
        let io_dongle = CaptureSteelSeriesIo {
            reply: vec![0xD2, 0x0D, 0, 0], // (13 - 1) * 5 = 60%, not charging
            sent: Default::default(),
        };
        let r1 = read_collection(&make_col(0x1838), &io_dongle).unwrap();
        assert_eq!(io_dongle.sent.borrow()[0][..2], [0x00, 0xD2]);
        assert_eq!(r1.battery, Some(60));
        assert_eq!(r1.charging, Some(false));

        // Aerox 3 wired / Prime wired / Aerox 5 wired / Aerox 9 wired -> 0x92
        for pid in [0x183A, 0x1842, 0x1854, 0x185A] {
            let io_wired = CaptureSteelSeriesIo {
                reply: vec![0x92, 0x89, 0, 0], // (9 - 1) * 5 = 40%, charging
                sent: Default::default(),
            };
            let r = read_collection(&make_col(pid), &io_wired).unwrap();
            assert_eq!(io_wired.sent.borrow()[0][..2], [0x00, 0x92]);
            assert_eq!(r.battery, Some(40));
            assert_eq!(r.charging, Some(true));
        }

        // Prime dongle / Aerox 5 dongle / Aerox 9 dongle -> 0xD2
        for pid in [0x1840, 0x1852, 0x1858] {
            let io_w = CaptureSteelSeriesIo {
                reply: vec![0xD2, 0x13, 0, 0], // (19 - 1) * 5 = 90%
                sent: Default::default(),
            };
            let r = read_collection(&make_col(pid), &io_w).unwrap();
            assert_eq!(io_w.sent.borrow()[0][..2], [0x00, 0xD2]);
            assert_eq!(r.battery, Some(90));
        }

        // Rival 3 Wireless (0x1830) -> [0x00, 0xAA, 0x01]
        let io_r3 = CaptureSteelSeriesIo {
            reply: vec![75, 0, 0],
            sent: Default::default(),
        };
        let r3 = read_collection(&make_col(0x1830), &io_r3).unwrap();
        assert_eq!(io_r3.sent.borrow()[0][..3], [0x00, 0xAA, 0x01]);
        assert_eq!(r3.battery, Some(75));
        assert_eq!(r3.charging, Some(false));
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
