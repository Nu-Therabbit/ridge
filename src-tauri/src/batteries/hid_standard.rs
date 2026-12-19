//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`HidBattery`) and src/BrimDeck/Native/HidBatteries.cs
//! (`StandardBattery`). Copyright the BrimDeck authors; modified for Ridge.

use std::time::Duration;

use super::hid::{by_device, receive, BatteryReportType, DeviceKind, Found, HidBatteryField, HidChannel, HidCollectionInfo, HidIo, Pass};

pub fn is_battery_usage(page: u16, usage: u16) -> bool {
    matches!((page, usage), (0x06, 0x20) | (0x0D, 0x3B) | (0x85, 0x64) | (0x85, 0x65) | (0x85, 0x66))
}

pub fn scale_percent(value: i32, logical_min: i32, logical_max: i32) -> Option<u8> {
    let max = if logical_max <= logical_min { logical_min + 100 } else { logical_max };
    if value < logical_min || value > max {
        return None;
    }
    if logical_min == 0 && max == 100 {
        return Some(value as u8);
    }
    let pct = ((value - logical_min) as f64 * 100.0 / (max - logical_min) as f64).round() as i32;
    Some(pct.clamp(0, 100) as u8)
}

fn kind_of(col: &HidCollectionInfo) -> DeviceKind {
    let named = DeviceKind::named(&col.product_name);
    if named != DeviceKind::Other {
        return named;
    }
    match (col.usage_page, col.usage) {
        (0x01, 0x06) => DeviceKind::Keyboard,
        (0x01, 0x02) => DeviceKind::Mouse,
        (0x01, 0x04 | 0x05) => DeviceKind::Controller,
        _ => DeviceKind::Other,
    }
}

fn stream_value(io: &dyn HidIo, col: &HidCollectionInfo, field: &HidBatteryField) -> Option<i32> {
    let mut channel = io.open_input(col)?;
    let mut report = receive(channel.as_mut(), Duration::from_millis(150), |report| {
        (report.first() == Some(&field.report_id)).then(|| report.to_vec())
    })?;
    report.resize(col.input_len.max(report.len()), 0);
    channel.usage_value(field, &report)
}

fn report_value(channel: &mut dyn HidChannel, io: &dyn HidIo, col: &HidCollectionInfo, field: &HidBatteryField) -> Option<i32> {
    let report = match field.report_type {
        BatteryReportType::Feature => channel.get_feature(field.report_id, col.feature_len),
        BatteryReportType::Input => channel.get_input(field.report_id, col.input_len),
    };
    let value = report.filter(|r| r.first() == Some(&field.report_id)).and_then(|report| channel.usage_value(field, &report));
    if value.is_none() && field.report_type == BatteryReportType::Input {
        stream_value(io, col, field)
    } else {
        value
    }
}

/// The level and charging state the collection's battery usages give.
fn read_collection(io: &dyn HidIo, col: &HidCollectionInfo) -> (Option<u8>, Option<bool>) {
    let (mut percent, mut charging) = (None, None);
    let Some(mut channel) = io.open(&[col], false) else { return (None, None) };
    for field in &col.battery_fields {
        if (field.is_charging_usage() && charging.is_some()) || (!field.is_charging_usage() && percent.is_some()) {
            continue;
        }
        let Some(value) = report_value(channel.as_mut(), io, col, field) else { continue };
        if field.is_charging_usage() {
            if value == 0 || value == 1 {
                charging = Some(value == 1);
            }
        } else {
            percent = scale_percent(value, field.logical_min, field.logical_max);
        }
    }
    (percent, charging)
}

pub fn poll(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    // Usage pages 0x84 and 0x85 are a UPS's own collections.
    let standard = by_device(collections, |c| !c.battery_fields.is_empty() && c.usage_page != 0x84 && c.usage_page != 0x85);
    for (device_id, device) in standard {
        if pass.claimed(&device_id) {
            continue;
        }
        let source = format!("standard:{device_id}");
        let col = device[0];
        let (mut percent, mut charging) = (None, None);
        for collection in &device {
            let (level, on_charger) = read_collection(io, collection);
            percent = percent.or(level);
            charging = charging.or(on_charger);
            if percent.is_some() && charging.is_some() {
                break;
            }
        }
        if percent.is_none() && charging != Some(true) {
            pass.silent(source, col, None);
            continue;
        }
        let kind = device.iter().map(|c| kind_of(c)).find(|&kind| kind != DeviceKind::Other).unwrap_or_default();
        let name = col.name_or(&format!("HID Device ({:04X}:{:04X})", col.vendor_id, col.product_id));
        pass.answered(source, col, Found { key: col.key(), name, kind, container: col.container, percent, charging });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batteries::hid::fake::{collection, FakeHid, Sent};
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

    fn field(report_type: BatteryReportType, report_id: u8, usage_page: u16, usage: u16, max: i32) -> HidBatteryField {
        HidBatteryField { report_type, report_id, usage_page, usage, logical_min: 0, logical_max: max, button: max == 1 }
    }

    fn mouse(input: Vec<u8>) -> FakeHid {
        let mut col = collection(0x1234, 0x5678, 0, 0x01, 0x02, 1);
        col.battery_fields = vec![
            field(BatteryReportType::Input, 0x05, 0x06, 0x20, 100),
            field(BatteryReportType::Feature, 0x06, 0x85, 0x44, 1),
        ];
        let mut io = FakeHid::new(vec![col], move |_, sent| match sent {
            Sent::GetInput(0x05) => vec![input.clone()],
            Sent::GetFeature { id: 0x06, .. } => vec![vec![0x06, 0, 1]],
            _ => Vec::new(),
        });
        io.usage_offsets = [(0x20, 4), (0x44, 2)].into();
        io
    }

    #[test]
    fn reads_input_and_feature_reports_on_request() {
        let list = mouse(vec![0x05, 0, 0, 0, 83]).read();
        assert_eq!((list[0].battery, list[0].charging), (Some(83), Some(true)));
        assert_eq!(list[0].categories, vec!["Input.Mouse".to_string()]);
    }

    #[test]
    fn a_report_of_another_id_is_not_read() {
        let list = mouse(vec![0x02, 0, 0, 0, 11]).read();
        // Only the charging state came through.
        assert_eq!((list[0].battery, list[0].charging), (None, Some(true)));
    }

    #[test]
    fn battery_and_charging_fields_on_separate_collections_are_combined() {
        let mut charge = collection(0x1234, 0x5678, 0, 1, 2, 1);
        charge.battery_fields = vec![field(BatteryReportType::Feature, 6, 0x85, 0x44, 1)];
        let mut battery = collection(0x1234, 0x5678, 1, 1, 2, 1);
        battery.battery_fields = vec![field(BatteryReportType::Input, 5, 0x06, 0x20, 100)];
        for cols in [vec![charge.clone(), battery.clone()], vec![battery, charge]] {
            let mut io = FakeHid::new(cols, |_, sent| match sent {
                Sent::GetInput(5) => vec![vec![5, 70]],
                Sent::GetFeature { id: 6, .. } => vec![vec![6, 1]],
                _ => Vec::new(),
            });
            io.usage_offsets = [(0x20, 1), (0x44, 1)].into();
            let readings = io.read();
            assert_eq!(readings.len(), 1);
            assert_eq!((readings[0].battery, readings[0].charging), (Some(70), Some(true)));
        }
    }

    #[test]
    fn input_stream_is_used_when_the_on_demand_report_is_unavailable() {
        let mut col = collection(0x1234, 0x5678, 0, 1, 2, 1);
        col.battery_fields = vec![field(BatteryReportType::Input, 5, 0x06, 0x20, 100)];
        let mut io = FakeHid::new(vec![col], |_, sent| match sent {
            Sent::ReadInput => vec![vec![7, 20], vec![5, 81]],
            _ => Vec::new(),
        });
        io.usage_offsets = [(0x20, 1)].into();
        let list = io.read();
        assert_eq!(list[0].battery, Some(81));
    }

    #[test]
    fn a_device_a_brand_reader_lists_is_not_read_again() {
        let mut vendor = collection(0x1038, 0x1838, 3, 0xFFC0, 1, 1);
        vendor.output_len = 65;
        let mut standard = collection(0x1038, 0x1838, 0, 0x01, 0x02, 1);
        standard.battery_fields = vec![field(BatteryReportType::Input, 0x05, 0x06, 0x20, 100)];
        let io = FakeHid::new(vec![standard, vendor], |_, sent| match sent {
            Sent::Write(_) => vec![vec![0, 0xD2, 40]],
            _ => Vec::new(),
        });
        let list = io.read();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].battery, Some(40));
        assert!(!io.sent.borrow().iter().any(|(_, s)| matches!(s, Sent::GetInput(_))));
    }
}
