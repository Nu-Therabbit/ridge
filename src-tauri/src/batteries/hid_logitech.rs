//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`Hidpp`) and src/BrimDeck/Native/HidBatteries.cs (`LogitechReader`).
//! Ported from device-battery-viewer by CharlesGool (MIT License).
//! Copyright the BrimDeck authors; modified for Ridge.
//!
//! BrimDeck credits myfinder-device-battery's logitech.py and Solaar for the battery replies and the HID++ 1.0
//! registers (protocol facts only).

use std::time::Duration;

use super::hid::{hid_device_key, transact, DeviceKind, Found, HidChannel, HidCollectionInfo, HidIo, Pass};

pub const VENDOR_ID: u16 = 0x046D;
pub const SOFTWARE_ID: u8 = 0x0E;
pub const SHORT_REPORT: u8 = 0x10;
pub const LONG_REPORT: u8 = 0x11;
pub const LONG_LEN: usize = 20;

const DEVICE_INFO: u16 = 0x0003;
const DEVICE_NAME: u16 = 0x0005;
const BATTERY_STATUS: u16 = 0x1000;
const BATTERY_VOLTAGE: u16 = 0x1001;
const UNIFIED_BATTERY: u16 = 0x1004;
const ADC_MEASUREMENT: u16 = 0x1F20;
/// HID++ 1.0's error for a request it does not know.
const INVALID_SUB_ID: u8 = 0x01;
const G535: u16 = 0x0AC4;
const REQUEST: Duration = Duration::from_millis(600);
/// A dozing radio takes up to about half a second to answer its first request.
const PING: Duration = Duration::from_secs(2);
/// A device that sleeps between readings keeps its last level this long.
const KEEP_ASLEEP: Duration = Duration::from_secs(10 * 60);

pub fn headset_name(product_id: u16) -> Option<&'static str> {
    Some(match product_id {
        0x0A66 => "Logitech G533",
        0x0AC4 => "Logitech G535",
        0x0A5C => "Logitech G633",
        0x0A89 => "Logitech G635",
        0x0A5B => "Logitech G933",
        0x0A87 => "Logitech G935",
        0x0AB5 | 0x0AFE | 0x0B1F => "Logitech G733",
        0x0AA7 => "Logitech G PRO",
        0x0AAA | 0x0ABA => "Logitech G PRO X",
        0x0AFB | 0x0AFC => "Logitech G PRO X 2",
        _ => return None,
    })
}

/// A G headset's dongle carries HID++ on one collection: usage page 0xFF43 (either byte order) usage 0x0202,
/// except on the G535, which puts it on its consumer collection.
fn is_headset_collection(col: &HidCollectionInfo) -> bool {
    let page = if col.product_id == G535 {
        col.usage_page == 0x000C && col.usage == 0x0001
    } else {
        matches!(col.usage_page, 0xFF43 | 0x43FF) && col.usage == 0x0202
    };
    page && col.input_len >= LONG_LEN && col.output_ids.contains(&LONG_REPORT)
}

/// The collection requests go to: a receiver's or cabled device's long one, or a headset's.
fn is_long_collection(col: &HidCollectionInfo) -> bool {
    col.vendor_id == VENDOR_ID && if col.usage_page == 0xFF00 { col.usage == 0x0002 } else { is_headset_collection(col) }
}

/// A receiver holds devices 1 to 6; a device on a cable or its own dongle is 0xFF.
fn is_receiver(col: &HidCollectionInfo) -> bool {
    col.usage_page == 0xFF00
        && ((0xC500..=0xC5FF).contains(&col.product_id) || col.product_name.to_ascii_lowercase().contains("receiver"))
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

/// What a report says to a request: its parameters, an error code (HID++ 2.0's 0xFF or 1.0's 0x8F), or
/// `Err(None)` for another report.
pub fn match_reply(report: &[u8], device: u8, feature_idx: u8, function: u8) -> Result<&[u8], Option<u8>> {
    let fsw = ((function & 0x0F) << 4) | SOFTWARE_ID;
    if report.len() < 6 || (report[0] != SHORT_REPORT && report[0] != LONG_REPORT) || report[1] != device {
        return Err(None);
    }
    if report[2] == feature_idx && report[3] == fsw {
        return Ok(&report[4..]);
    }
    let error = (report[0] == LONG_REPORT && report[2] == 0xFF) || (report[0] == SHORT_REPORT && report[2] == 0x8F);
    if error && report[3] == feature_idx && report[4] == fsw {
        return Err(Some(report[5]));
    }
    Err(None)
}

/// The voltage curve of the Lightspeed mice's 0x1001: millivolts to percent between its points.
const CURVE: [(u32, u32); 13] = [
    (4186, 100), (4067, 90), (3989, 80), (3922, 70), (3859, 60), (3811, 50), (3778, 40), (3751, 30), (3717, 20),
    (3671, 10), (3646, 5), (3579, 2), (3500, 0),
];
/// The G535's own cell (measured by HeadsetControl on the headset).
const G535_CURVE: [(u32, u32); 6] = [(4175, 100), (3817, 50), (3766, 30), (3730, 20), (3664, 5), (3310, 0)];

fn curve_percent(curve: &[(u32, u32)], millivolts: u32) -> u8 {
    if millivolts >= curve[0].0 {
        return curve[0].1 as u8;
    }
    for pair in curve.windows(2) {
        let ((high, high_pct), (low, low_pct)) = (pair[0], pair[1]);
        if millivolts >= low {
            let between = f64::from(high_pct - low_pct) * f64::from(millivolts - low) / f64::from(high - low);
            return (f64::from(low_pct) + between).round() as u8;
        }
    }
    0
}

/// A level and whether the device is on its charger.
type Level = (u8, bool);

/// A status of 1 to 4 (charging, almost full, full, charging slowly) is on the charger.
fn on_charger(status: u8) -> bool {
    (1..=4).contains(&status)
}

/// 0x1004: the state of charge; at 0, the level flags give an approximate step.
fn unified(r: &[u8]) -> Option<Level> {
    let percent = match (r[0], r[1]) {
        (1..=100, _) => r[0],
        (0, 8) => 90,
        (0, 4) => 50,
        (0, 2) => 20,
        (0, 1) => 5,
        _ => return None,
    };
    Some((percent, on_charger(r[2])))
}

/// 0x1000: at status 3 (charge complete) the device reports 0 and is full.
fn level_status(r: &[u8]) -> Option<Level> {
    if r[2] == 3 {
        return Some((100, true));
    }
    (1..=100).contains(&r[0]).then(|| (r[0], on_charger(r[2])))
}

/// Millivolts big endian, then the flags. Below 2500 mV the figure is not a battery's voltage.
fn voltage(r: &[u8], charging: bool, curve: &[(u32, u32)]) -> Option<Level> {
    let millivolts = u32::from(r[0]) << 8 | u32::from(r[1]);
    (millivolts >= 2500).then(|| (curve_percent(curve, millivolts), charging))
}

/// HID++ 1.0 register 0x0D: the percentage, and the charge state in byte 2's top nibble.
fn mileage(r: &[u8]) -> Option<Level> {
    (1..=100).contains(&r[0]).then(|| (r[0], matches!(r[2] & 0xF0, 0x50 | 0x90)))
}

/// HID++ 1.0 register 0x07: a level in steps, and the charging byte.
fn status_register(r: &[u8]) -> Option<Level> {
    let percent = match r[0] {
        7 => 90,
        5 | 6 => 50,
        3 | 4 => 20,
        1 | 2 => 5,
        _ => return None,
    };
    Some((percent, matches!(r[1], 0x21 | 0x22 | 0x24 | 0x25 | 0x26)))
}

fn kind_of(device_type: u8) -> DeviceKind {
    match device_type {
        0 | 2 => DeviceKind::Keyboard,
        3..=5 => DeviceKind::Mouse,
        8 => DeviceKind::Headphones,
        11 | 12 => DeviceKind::Controller,
        _ => DeviceKind::Other,
    }
}

enum Failure {
    Timeout,
    Error(u8),
}

/// One device slot behind an opened channel (the long collection first, then the short one).
struct Slot<'a, 'c> {
    channel: &'a mut (dyn HidChannel + 'c),
    index: u8,
}

impl Slot<'_, '_> {
    fn request(&mut self, feature_idx: u8, function: u8, params: &[u8], timeout: Duration) -> Result<Vec<u8>, Failure> {
        let index = self.index;
        let message = build_long_request(index, feature_idx, function, params);
        transact(self.channel, &message, timeout, |report| match match_reply(report, index, feature_idx, function) {
            Ok(params) => Some(Ok(params.to_vec())),
            Err(Some(code)) => Some(Err(Failure::Error(code))),
            Err(None) => None,
        })
        .unwrap_or(Err(Failure::Timeout))
    }

    /// A feature's function; `None` when the device lacks the feature.
    fn call(&mut self, feature: u16, function: u8, params: &[u8]) -> Result<Option<Vec<u8>>, Failure> {
        let index = self.request(0x00, 0, &feature.to_be_bytes(), REQUEST)?[0];
        if index == 0 {
            return Ok(None);
        }
        let reply = self.request(index, function, params, REQUEST)?;
        Ok((reply.len() >= 3).then_some(reply))
    }

    fn name(&mut self) -> Result<String, Failure> {
        let Some(count) = self.call(DEVICE_NAME, 0, &[])? else { return Ok(String::new()) };
        let total = usize::from(count[0]);
        let mut name = Vec::new();
        while name.len() < total {
            let Some(chunk) = self.call(DEVICE_NAME, 1, &[name.len() as u8])? else { break };
            let part: Vec<u8> = chunk.into_iter().take(total - name.len()).take_while(|&b| b != 0).collect();
            if part.is_empty() {
                break;
            }
            name.extend(part);
        }
        Ok(String::from_utf8_lossy(&name).trim().to_owned())
    }

    /// The working battery feature and its index. A cached index is used only for the same identified unit.
    fn battery(&mut self, product_id: u16, hint: Option<(u16, u8)>) -> Result<Option<(Level, (u16, u8))>, Failure> {
        if let Some((feature, index)) = hint {
            let function = u8::from(feature == UNIFIED_BATTERY);
            if let Ok(params) = self.request(index, function, &[], REQUEST) {
                if let Some(value) = decode_battery(feature, product_id, &params) { return Ok(Some((value, (feature, index)))); }
            }
        }
        for feature in [UNIFIED_BATTERY, BATTERY_STATUS, BATTERY_VOLTAGE, ADC_MEASUREMENT] {
            let index = self.request(0, 0, &feature.to_be_bytes(), REQUEST)?[0];
            if index == 0 { continue; }
            let function = u8::from(feature == UNIFIED_BATTERY);
            let params = self.request(index, function, &[], REQUEST)?;
            if let Some(value) = decode_battery(feature, product_id, &params) { return Ok(Some((value, (feature, index)))); }
        }
        Ok(None)
    }

    /// A HID++ 1.0 register, read with a short report on the short collection.
    fn register(&mut self, register: u8) -> Option<Vec<u8>> {
        let index = self.index;
        self.channel.flush();
        if !self.channel.write(1, &[SHORT_REPORT, index, 0x81, register, 0, 0, 0]) {
            return None;
        }
        super::hid::receive(self.channel, REQUEST, |r| {
            if r.len() < 6 || r[1] != index {
                return None;
            }
            if r[2] == 0x81 && r[3] == register {
                return Some(Some(r[4..].to_vec()));
            }
            (r[2] == 0x8F && r[3] == 0x81 && r[4] == register).then_some(None)
        })
        .flatten()
    }

    /// A HID++ 1.0 device, read through its registers.
    fn legacy(&mut self, col: &HidCollectionInfo) -> Option<Found> {
        let (percent, charging) =
            self.register(0x0D).and_then(|r| mileage(&r)).or_else(|| self.register(0x07).and_then(|r| status_register(&r)))?;
        let name = match self.index {
            0xFF if !col.product_name.is_empty() => col.product_name.clone(),
            index => format!("Logitech #{index}"),
        };
        Some(Found {
            key: hid_device_key(VENDOR_ID, col.product_id, &format!("{}:{}", col.device_id(), self.index)),
            kind: DeviceKind::named(&name),
            container: if self.index == 0xFF { col.container } else { None },
            name,
            percent: Some(percent),
            charging: Some(charging),
        })
    }

    /// A HID++ 2.0 device that answered its ping; `None` when it gives no level.
    fn read(&mut self, col: &HidCollectionInfo, previous_key: Option<&str>, hint: Option<(u16, u8)>) -> Result<Option<(Found, (u16, u8))>, Failure> {
        let unit: String = self
            .call(DEVICE_INFO, 0, &[])?
            .filter(|r| r.len() >= 5)
            .map(|r| r[1..5].iter().map(|b| format!("{b:02X}")).collect())
            .unwrap_or_default();
        // The unit id follows the device from receiver to cable.
        let key = if !unit.is_empty() && unit != "00000000" && col.product_id != G535 {
            hid_device_key(VENDOR_ID, 0, &unit)
        } else {
            hid_device_key(VENDOR_ID, col.product_id, &format!("{}:{}", col.device_id(), self.index))
        };
        let same_unit = previous_key == Some(key.as_str()) && (self.index == 0xFF || (!unit.is_empty() && unit != "00000000"));
        let Some(((percent, charging), battery_hint)) = self.battery(col.product_id, same_unit.then_some(hint).flatten())? else { return Ok(None) };
        let mut name = self.name()?;
        if name.is_empty() {
            name = if self.index == 0xFF && !col.product_name.is_empty() {
                col.product_name.clone()
            } else {
                headset_name(col.product_id).map_or_else(|| format!("Logitech #{}", self.index), str::to_owned)
            };
        }
        let mut kind = match self.call(DEVICE_NAME, 2, &[])? {
            Some(r) => kind_of(r[0]),
            None => DeviceKind::Other,
        };
        if kind == DeviceKind::Other {
            kind = if headset_name(col.product_id).is_some() { DeviceKind::Headphones } else { DeviceKind::named(&name) };
        }
        Ok(Some((Found {
            key,
            name,
            kind,
            container: if self.index == 0xFF { col.container } else { None },
            percent: Some(percent),
            charging: Some(charging),
        }, battery_hint)))
    }
}

fn decode_battery(feature: u16, product: u16, params: &[u8]) -> Option<Level> {
    if params.len() < 3 { return None; }
    match feature {
        UNIFIED_BATTERY => unified(params),
        BATTERY_STATUS => level_status(params),
        BATTERY_VOLTAGE => voltage(params, params[2] & 0x80 != 0, &CURVE),
        ADC_MEASUREMENT if params[2] & 1 != 0 => voltage(params, params[2] & 2 != 0, if product == G535 { &G535_CURVE } else { &CURVE }),
        _ => None,
    }
}

/// A long HID++ 2.0 battery event with software ID and event number zero.
fn battery_event(report: &[u8], index: u8, feature: u16, feature_index: u8) -> Option<Level> {
    if !matches!(feature, UNIFIED_BATTERY | BATTERY_STATUS) || report.len() < LONG_LEN
        || report[..4] != [LONG_REPORT, index, feature_index, 0] || !(1..0x40).contains(&feature_index) { return None; }
    decode_battery(feature, 0, &report[4..LONG_LEN])
}

fn previous_kind(reading: &super::DeviceReading) -> DeviceKind {
    [DeviceKind::Mouse, DeviceKind::Keyboard, DeviceKind::Headphones, DeviceKind::Controller]
        .into_iter().find(|kind| reading.categories.iter().any(|value| value == kind.category())).unwrap_or_default()
}

/// Turn on only the receiver's wireless-notification flag; preserve every other flag byte.
fn enable_wireless_notifications(channel: &mut dyn HidChannel) {
    channel.flush();
    if !channel.write(1, &[SHORT_REPORT, 0xFF, 0x81, 0, 0, 0, 0]) { return; }
    let Some(flags) = super::hid::receive(channel, Duration::from_millis(500), |r| {
        (r.len() >= 7 && r[..4] == [SHORT_REPORT, 0xFF, 0x81, 0]).then(|| [r[4], r[5], r[6]])
    }) else { return };
    if flags[1] & 1 != 0 { return; }
    if channel.write(1, &[SHORT_REPORT, 0xFF, 0x80, 0, flags[0], flags[1] | 1, flags[2]]) {
        let _ = super::hid::receive(channel, Duration::from_millis(500), |r| (r.len() >= 4 && r[1] == 0xFF && matches!(r[2], 0x80 | 0x8F)).then_some(()));
    }
}

pub fn poll(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    for long in collections.iter().filter(|c| is_long_collection(c)) {
        let device_id = long.device_id();
        let short = collections
            .iter()
            .find(|c| c.vendor_id == VENDOR_ID && c.usage_page == 0xFF00 && c.usage == 0x0001 && c.device_id() == device_id);
        let opened: Vec<&HidCollectionInfo> = std::iter::once(long).chain(short).collect();
        let events: Vec<Vec<u8>> = opened.iter().flat_map(|col| io.input_events(col)).collect();
        let mut channel = io.open(&opened, true);
        if is_receiver(long) && short.is_some() {
            let source = format!("logitech-notices:{device_id}");
            if pass.was_silent(&source) { pass.keep(source, long); }
            else if let Some(channel) = channel.as_deref_mut() {
                enable_wireless_notifications(channel);
                pass.silent(source, long, None);
            }
        }
        let indices: &[u8] = if is_receiver(long) { &[1, 2, 3, 4, 5, 6] } else { &[0xFF] };
        for &index in indices {
            let source = format!("logitech:{device_id}:{index}");
            let previous = pass.previous(&source).cloned();
            let changed = events.iter().any(|r| r.len() >= 5 && matches!(r[0], SHORT_REPORT | LONG_REPORT) && r[1] == index && r[2] == 0x41);
            let hint = if changed { None } else { pass.logitech_hint(&source) };
            if let (Some(previous), Some((feature, feature_index))) = (&previous, hint) {
                if let Some((percent, charging)) = events.iter().rev().find_map(|r| battery_event(r, index, feature, feature_index)) {
                    pass.answered(source.clone(), long, Found { key: previous.key.clone(), name: previous.name.clone(), kind: previous_kind(previous), container: previous.container, percent: Some(percent), charging: Some(charging) });
                    pass.remember_logitech_hint(&source, hint);
                    continue;
                }
            }
            if !changed && previous.is_some() && pass.asked_within(&source, Duration::from_secs(30)) {
                pass.keep(source, long);
                continue;
            }
            if !changed && !is_receiver(long) && pass.reuse_if_idle(io, &source, long) {
                continue;
            }
            let Some(channel) = channel.as_deref_mut() else {
                pass.silent(source, long, Some(KEEP_ASLEEP));
                continue;
            };
            let mut slot = Slot { channel, index };
            // The root feature's protocol version is the ping. A slot that was silent is pinged with the short wait.
            let wait = if pass.was_silent(&source) { REQUEST } else { PING };
            let found = match slot.request(0x00, 1, &[0, 0, 0x5A], wait) {
                Ok(version) if version[0] < 2 => continue,
                Ok(_) => slot.read(long, previous.as_ref().map(|r| r.key.as_str()), hint).ok().flatten().map(|(found,hint)|(found,Some(hint))),
                Err(Failure::Error(INVALID_SUB_ID)) => slot.legacy(long).map(|found|(found,None)),
                // Asleep, switched off, or nothing paired: what was there keeps its last reading a while.
                Err(_) => None,
            };
            match found {
                Some((found, hint)) => {
                    pass.answered(source.clone(), long, found);
                    pass.remember_logitech_hint(&source, hint);
                }
                None => {
                    pass.silent(source.clone(), long, Some(KEEP_ASLEEP));
                    if changed { pass.remember_logitech_hint(&source, None); }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batteries::hid::fake::{collection, FakeHid, Sent};

    fn long_reply(device: u8, feature: u8, fsw: u8, params: &[u8]) -> Vec<u8> {
        let mut r = vec![0u8; LONG_LEN];
        r[..4].copy_from_slice(&[LONG_REPORT, device, feature, fsw]);
        r[4..4 + params.len()].copy_from_slice(params);
        r
    }

    fn receiver() -> Vec<HidCollectionInfo> {
        vec![collection(VENDOR_ID, 0xC547, 2, 0xFF00, 0x0002, 1), collection(VENDOR_ID, 0xC547, 2, 0xFF00, 0x0001, 1)]
    }

    /// A receiver with one device in slot 1, whose feature table is `features` (id, reply to its functions).
    fn device(features: Vec<(u16, Vec<u8>)>) -> FakeHid {
        FakeHid::new(receiver(), move |_, sent| {
            let Sent::Write(m) = sent else { return Vec::new() };
            let (index, feature_idx, fsw) = (m[1], m[2], m[3]);
            if index != 1 {
                return vec![vec![SHORT_REPORT, index, 0x8F, feature_idx, fsw, 0x08, 0]];
            }
            let function = fsw >> 4;
            let params: Vec<u8> = match (feature_idx, function) {
                (0, 1) => vec![4, 2, 0x5A],
                (0, 0) => {
                    let id = u16::from_be_bytes([m[4], m[5]]);
                    let at = features.iter().position(|(f, _)| *f == id);
                    vec![match id {
                        DEVICE_INFO => 20,
                        DEVICE_NAME => 21,
                        _ => at.map_or(0, |i| i as u8 + 1),
                    }]
                }
                (20, _) => vec![0, 0xA1, 0xB2, 0xC3, 0xD4],
                (21, 0) => vec![8],
                (21, 1) => b"G502 X  "[usize::from(m[4])..].to_vec(),
                (21, 2) => vec![3],
                (i, _) => features[usize::from(i) - 1].1.clone(),
            };
            vec![long_reply(index, feature_idx, fsw, &params)]
        })
    }

    fn read_one(features: Vec<(u16, Vec<u8>)>) -> (u8, bool) {
        let list = device(features).read();
        assert_eq!(list.len(), 1, "{list:?}");
        (list[0].battery.unwrap(), list[0].charging.unwrap())
    }

    #[test]
    fn reads_a_device_behind_a_receiver_with_its_name_and_kind() {
        let list = device(vec![(UNIFIED_BATTERY, vec![73, 8, 0])]).read();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "G502 X");
        assert_eq!(list[0].categories, vec!["Input.Mouse".to_string()]);
        assert_eq!(list[0].key, "hid:046d:0000:A1B2C3D4");
        assert_eq!(list[0].container, None);
        assert_eq!((list[0].battery, list[0].charging), (Some(73), Some(false)));
    }

    #[test]
    fn an_unsolicited_battery_event_updates_the_identified_slot() {
        use super::super::hid::{read_all_hid, HidMemory};
        let mut memory = HidMemory::default();
        let initial = device(vec![(UNIFIED_BATTERY, vec![73, 8, 0])]);
        let readings = read_all_hid(&initial, &mut memory);
        assert_eq!(readings[0].battery, Some(73));
        let expected_key = readings[0].key.clone();
        let events = FakeHid::new(receiver(), |path, sent| match sent {
            Sent::ReadInput if path.contains("ff000002") => vec![long_reply(1, 1, 0, &[45, 4, 1])],
            _ => Vec::new(),
        });
        let readings = read_all_hid(&events, &mut memory);
        assert_eq!(readings.len(), 1);
        assert_eq!(readings[0].key, expected_key);
        assert_eq!((readings[0].battery, readings[0].charging), (Some(45), Some(true)));
        assert!(!events.writes().iter().any(|request| request.get(1) == Some(&1)));
    }

    #[test]
    fn each_battery_feature_gives_its_level() {
        assert_eq!(read_one(vec![(UNIFIED_BATTERY, vec![0, 4, 2])]), (50, true));
        assert_eq!(read_one(vec![(BATTERY_STATUS, vec![55, 0, 0])]), (55, false));
        assert_eq!(read_one(vec![(BATTERY_STATUS, vec![0, 0, 3])]), (100, true));
        assert_eq!(read_one(vec![(BATTERY_STATUS, vec![40, 0, 4])]), (40, true));
        // 3811 mV is the curve's 50 %; bit 7 of the flags is charging.
        assert_eq!(read_one(vec![(BATTERY_VOLTAGE, vec![0x0E, 0xE3, 0x80])]), (50, true));
        assert_eq!(read_one(vec![(ADC_MEASUREMENT, vec![0x0E, 0xE3, 0x01])]), (50, false));
        // A level that is none moves on to the next feature.
        assert_eq!(read_one(vec![(UNIFIED_BATTERY, vec![0, 0, 0]), (BATTERY_STATUS, vec![30, 0, 0])]), (30, false));
    }

    #[test]
    fn voltage_curves_interpolate_between_their_points() {
        assert_eq!(curve_percent(&CURVE, 4200), 100);
        assert_eq!(curve_percent(&CURVE, 3400), 0);
        assert_eq!(curve_percent(&CURVE, 3795), 45);
        assert_eq!(curve_percent(&G535_CURVE, 3817), 50);
        assert_eq!(voltage(&[0x09, 0x00, 0], false, &CURVE), None);
    }

    #[test]
    fn a_hidpp_1_device_is_read_through_its_registers() {
        let io = FakeHid::new(receiver(), |path, sent| {
            let Sent::Write(m) = sent else { return Vec::new() };
            let index = m[1];
            if index != 2 {
                return Vec::new();
            }
            if m[0] == LONG_REPORT {
                return vec![vec![SHORT_REPORT, index, 0x8F, 0x00, m[3], INVALID_SUB_ID, 0]];
            }
            // Registers are asked on the short collection only; 0x0D is refused, 0x07 answers.
            assert!(path.contains("ff000001"));
            match m[3] {
                0x0D => vec![vec![SHORT_REPORT, index, 0x8F, 0x81, 0x0D, 0x02, 0]],
                0x07 => vec![vec![SHORT_REPORT, index, 0x81, 0x07, 5, 0x21, 0]],
                _ => Vec::new(),
            }
        });
        let list = io.read();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].name.as_str(), list[0].battery, list[0].charging), ("Logitech #2", Some(50), Some(true)));
        assert_eq!(list[0].container, None);
    }

    #[test]
    fn a_g_headset_is_asked_on_its_one_collection_as_device_ff() {
        let mut col = collection(VENDOR_ID, 0x0AB5, 3, 0xFF43, 0x0202, 1);
        col.output_ids.insert(LONG_REPORT);
        let io = FakeHid::new(vec![col], |_, _| Vec::new());
        assert!(io.read().is_empty());
        assert_eq!(io.writes().len(), 1);
        assert_eq!(&io.writes()[0][..4], &[LONG_REPORT, 0xFF, 0x00, 0x1E]);
    }
}
