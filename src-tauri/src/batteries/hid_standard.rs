//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`HidBattery`).
//! Copyright the BrimDeck authors; modified for Ridge.

use super::hid::{hid_device_key, BatteryReportType, HidCollectionInfo, HidIo};
use super::DeviceReading;

pub fn is_battery_usage(page: u16, usage: u16) -> bool {
    matches!(
        (page, usage),
        (0x06, 0x20) | (0x0D, 0x3B) | (0x85, 0x64) | (0x85, 0x65) | (0x85, 0x66)
    )
}

pub fn scale_percent(value: i32, logical_min: i32, logical_max: i32) -> Option<u8> {
    let max = if logical_max <= logical_min {
        logical_min + 100
    } else {
        logical_max
    };
    if value < logical_min || value > max {
        return None;
    }
    if logical_min == 0 && max == 100 {
        return Some(value as u8);
    }
    let pct = ((value - logical_min) as f64 * 100.0 / (max - logical_min) as f64).round() as i32;
    Some(pct.clamp(0, 100) as u8)
}

pub fn read_collection(col: &HidCollectionInfo, io: &dyn HidIo) -> Option<DeviceReading> {
    let mut level = None;
    let mut charging = None;

    for field in &col.battery_fields {
        let report = match field.report_type {
            BatteryReportType::Feature => io.read_feature(&col.path, field.report_id, col.feature_len),
            BatteryReportType::Input => io
                .read_input_report(&col.path, field.report_id, col.input_len, 150)
                .or_else(|| io.read_input_for_report(&col.path, col.input_len, field.report_id, 150)),
        };
        let Some(bytes) = report else { continue };
        let Some(val) = io.extract_usage_value(&col.path, field, &bytes) else {
            continue;
        };
        if field.is_charging_usage() {
            charging = Some(val != 0);
        } else if is_battery_usage(field.usage_page, field.usage) && level.is_none() {
            level = scale_percent(val, field.logical_min, field.logical_max);
        }
    }

    let battery = level?;
    let name = if col.product_name.is_empty() {
        format!("HID Device ({:04X}:{:04X})", col.vendor_id, col.product_id)
    } else {
        col.product_name.clone()
    };
    let slot = if col.serial.is_empty() { col.group_key() } else { col.serial.clone() };
    Some(DeviceReading {
        key: hid_device_key(col.vendor_id, col.product_id, &slot),
        id: col.path.clone(),
        name,
        categories: vec!["Input".into()],
        container: col.container,
        connected: true,
        battery: Some(battery),
        charging,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batteries::hid::HidBatteryField;

    #[test]
    fn battery_usages_and_scaling_match_brimdeck() {
        assert!(is_battery_usage(0x85, 0x64));
        assert!(is_battery_usage(0x06, 0x20));
        assert!(is_battery_usage(0x0D, 0x3B));
        assert!(!is_battery_usage(0x01, 0x02));

        assert_eq!(scale_percent(75, 0, 100), Some(75));
        assert_eq!(scale_percent(128, 0, 255), Some(50));
        assert_eq!(scale_percent(101, 0, 100), None);
    }

    struct StandardFakeIo {
        input: Vec<u8>,
        feature: Vec<u8>,
    }

    impl HidIo for StandardFakeIo {
        fn list_collections(&self) -> Vec<HidCollectionInfo> {
            Vec::new()
        }

        fn read_feature(&self, _path: &str, _report_id: u8, _len: usize) -> Option<Vec<u8>> {
            Some(self.feature.clone())
        }

        fn read_input(&self, _path: &str, _len: usize, _timeout_ms: u32) -> Option<Vec<u8>> {
            Some(self.input.clone())
        }

        fn exchange_report(&self, _path: &str, _request: &[u8], _expected_len: usize, _timeout_ms: u32) -> Option<Vec<u8>> {
            None
        }
    }

    #[test]
    fn reads_input_and_feature_reports_at_field_byte_offset() {
        let mut col = HidCollectionInfo {
            path: "\\\\?\\hid#vid_1234&pid_5678#7&1111&0&0000#{4d1e55b2}".into(),
            vendor_id: 0x1234,
            product_id: 0x5678,
            input_len: 8,
            feature_len: 8,
            product_name: "Standard HID Mouse".into(),
            ..Default::default()
        };
        col.battery_fields.push(HidBatteryField {
            report_type: BatteryReportType::Input,
            report_id: 0x05,
            usage_page: 0x06,
            usage: 0x20,
            logical_min: 0,
            logical_max: 100,
            byte_offset: 4,
        });
        col.battery_fields.push(HidBatteryField {
            report_type: BatteryReportType::Feature,
            report_id: 0x06,
            usage_page: 0x85,
            usage: 0x44,
            logical_min: 0,
            logical_max: 1,
            byte_offset: 2,
        });
        let io = StandardFakeIo {
            input: vec![0x05, 0, 0, 0, 83, 0, 0, 0],
            feature: vec![0x06, 0, 1, 0, 0, 0, 0, 0],
        };
        let reading = read_collection(&col, &io).unwrap();
        assert_eq!(reading.battery, Some(83));
        assert_eq!(reading.charging, Some(true));
    }

    struct MultiReportIo {
        queue: std::cell::RefCell<std::collections::VecDeque<Vec<u8>>>,
    }

    impl HidIo for MultiReportIo {
        fn list_collections(&self) -> Vec<HidCollectionInfo> {
            Vec::new()
        }
        fn read_feature(&self, _path: &str, _report_id: u8, _len: usize) -> Option<Vec<u8>> {
            None
        }
        fn read_input(&self, _path: &str, _len: usize, _timeout_ms: u32) -> Option<Vec<u8>> {
            self.queue.borrow_mut().pop_front()
        }
        fn exchange_report(&self, _path: &str, _request: &[u8], _expected_len: usize, _timeout_ms: u32) -> Option<Vec<u8>> {
            None
        }
    }

    #[test]
    fn skips_non_matching_input_report_ids() {
        let mut col = HidCollectionInfo {
            path: "\\\\?\\hid#vid_1234&pid_5678#7&1111&0&0000#{4d1e55b2}".into(),
            vendor_id: 0x1234,
            product_id: 0x5678,
            input_len: 8,
            product_name: "Multi-Report HID".into(),
            ..Default::default()
        };
        col.battery_fields.push(HidBatteryField {
            report_type: BatteryReportType::Input,
            report_id: 0x05,
            usage_page: 0x06,
            usage: 0x20,
            logical_min: 0,
            logical_max: 100,
            byte_offset: 3,
        });
        let io = MultiReportIo {
            queue: std::cell::RefCell::new(std::collections::VecDeque::from([
                vec![0x02, 0, 0, 11, 0, 0, 0, 0], // wrong report ID
                vec![0x05, 0, 0, 67, 0, 0, 0, 0], // matching report ID
            ])),
        };
        let reading = read_collection(&col, &io).unwrap();
        assert_eq!(reading.battery, Some(67));
    }

    struct IdleInputReportIo;

    impl HidIo for IdleInputReportIo {
        fn list_collections(&self) -> Vec<HidCollectionInfo> {
            Vec::new()
        }
        fn read_feature(&self, _path: &str, _report_id: u8, _len: usize) -> Option<Vec<u8>> {
            None
        }
        fn read_input(&self, _path: &str, _len: usize, _timeout_ms: u32) -> Option<Vec<u8>> {
            None // Device is idle; ReadFile stream times out
        }
        fn read_input_report(&self, _path: &str, report_id: u8, _len: usize, _timeout_ms: u32) -> Option<Vec<u8>> {
            (report_id == 0x05).then(|| vec![0x05, 0, 0, 0, 72, 0, 0, 0])
        }
        fn exchange_report(&self, _path: &str, _request: &[u8], _expected_len: usize, _timeout_ms: u32) -> Option<Vec<u8>> {
            None
        }
    }

    #[test]
    fn reads_idle_input_report_via_get_input_report() {
        let mut col = HidCollectionInfo {
            path: "\\\\?\\hid#vid_1234&pid_5678#7&1111&0&0000#{4d1e55b2}".into(),
            vendor_id: 0x1234,
            product_id: 0x5678,
            input_len: 8,
            product_name: "Idle HID Keyboard".into(),
            ..Default::default()
        };
        col.battery_fields.push(HidBatteryField {
            report_type: BatteryReportType::Input,
            report_id: 0x05,
            usage_page: 0x06,
            usage: 0x20,
            logical_min: 0,
            logical_max: 100,
            byte_offset: 4,
        });
        let reading = read_collection(&col, &IdleInputReportIo).unwrap();
        assert_eq!(reading.battery, Some(72));
    }
}
