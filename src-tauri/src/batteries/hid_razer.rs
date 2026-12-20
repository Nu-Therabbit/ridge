//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`Razer`) and src/BrimDeck/Native/HidBatteries.cs (`ReadRazer`).
//! Ported from razer-battery-report by Timofey Gelazoniya (MIT License).
//! Copyright the BrimDeck authors; modified for Ridge.
//!
//! BrimDeck takes the catalog from razer-battery-report (derived from openrazer), the keyboards from
//! OpenRazer and HaloBattery, and the Viper V4 Pro's exchange from myfinder-device-battery (facts only).

use std::time::{Duration, Instant};

use super::hid::{by_device, DeviceKind, Found, HidChannel, HidCollectionInfo, HidIo, Pass};

pub const VENDOR_ID: u16 = 0x1532;
pub const REPORT_LEN: usize = 90;
pub const SUCCESS: u8 = 0x02;
const BUSY: u8 = 0x01;
const NO_RESPONSE: u8 = 0x04;
const BATTERY: u8 = 0x80;
const CHARGING_STATE: u8 = 0x84;

struct Model {
    product: u16,
    name: &'static str,
    transaction: u8,
    /// The USB interface asked; `None` where it is not documented.
    interface: Option<u8>,
    /// Between the request and the reply.
    wait_ms: u64,
    kind: DeviceKind,
}

const fn mouse(product: u16, name: &'static str, transaction: u8, interface: u8, wait_ms: u64) -> Model {
    Model { product, name, transaction, interface: Some(interface), wait_ms, kind: DeviceKind::Mouse }
}

const fn keyboard(product: u16, name: &'static str, transaction: u8, interface: u8) -> Model {
    Model { product, name, transaction, interface: Some(interface), wait_ms: 31, kind: DeviceKind::Keyboard }
}

const fn any_interface(product: u16, name: &'static str, transaction: u8, kind: DeviceKind) -> Model {
    Model { product, name, transaction, interface: None, wait_ms: 31, kind }
}

const CATALOG: &[Model] = &[
    mouse(0x001F, "Razer Naga Epic", 0xFF, 0, 1),
    mouse(0x0024, "Razer Mamba 2012", 0xFF, 0, 1),
    mouse(0x0025, "Razer Mamba 2012", 0xFF, 0, 1),
    mouse(0x0032, "Razer Ouroboros", 0xFF, 0, 1),
    mouse(0x003E, "Razer Naga Epic Chroma", 0xFF, 0, 1),
    mouse(0x003F, "Razer Naga Epic Chroma", 0xFF, 0, 1),
    mouse(0x0044, "Razer Mamba Chroma", 0xFF, 0, 1),
    mouse(0x0045, "Razer Mamba Chroma", 0xFF, 0, 1),
    mouse(0x0059, "Razer Lancehead", 0x3F, 0, 1),
    mouse(0x005A, "Razer Lancehead", 0x3F, 0, 1),
    mouse(0x0062, "Razer Atheris", 0x1F, 0, 400),
    mouse(0x006F, "Razer Lancehead Wireless", 0x1F, 0, 31),
    mouse(0x0070, "Razer Lancehead Wireless", 0x1F, 0, 31),
    mouse(0x0072, "Razer Mamba Wireless", 0x3F, 0, 31),
    mouse(0x0073, "Razer Mamba Wireless", 0x3F, 0, 31),
    mouse(0x0077, "Razer Pro Click", 0x1F, 0, 31),
    mouse(0x007A, "Razer Viper Ultimate", 0xFF, 0, 59),
    mouse(0x007B, "Razer Viper Ultimate", 0xFF, 0, 59),
    mouse(0x007C, "Razer DeathAdder V2 Pro", 0x3F, 0, 59),
    mouse(0x007D, "Razer DeathAdder V2 Pro", 0x3F, 0, 59),
    mouse(0x0080, "Razer Pro Click", 0x1F, 0, 31),
    mouse(0x0083, "Razer Basilisk X HyperSpeed", 0xFF, 0, 31),
    mouse(0x0086, "Razer Basilisk Ultimate", 0x1F, 0, 31),
    mouse(0x0088, "Razer Basilisk Ultimate", 0x1F, 0, 31),
    mouse(0x008F, "Razer Naga Pro", 0x1F, 0, 1),
    mouse(0x0090, "Razer Naga Pro", 0x1F, 0, 31),
    mouse(0x0094, "Razer Orochi V2", 0x1F, 0, 400),
    mouse(0x00E0, "Razer Orochi V2", 0x1F, 0, 400),
    mouse(0x009A, "Razer Pro Click Mini", 0x1F, 0, 31),
    mouse(0x009C, "Razer DeathAdder V2 X HyperSpeed", 0x1F, 0, 31),
    mouse(0x009E, "Razer Viper Mini SE", 0x1F, 0, 59),
    mouse(0x009F, "Razer Viper Mini SE", 0x1F, 0, 59),
    mouse(0x00A5, "Razer Viper V2 Pro", 0x1F, 0, 31),
    mouse(0x00A6, "Razer Viper V2 Pro", 0x1F, 0, 31),
    mouse(0x00A7, "Razer Naga V2 Pro", 0x1F, 0, 31),
    mouse(0x00A8, "Razer Naga V2 Pro", 0x1F, 0, 31),
    mouse(0x00AA, "Razer Basilisk V3 Pro", 0x1F, 0, 31),
    mouse(0x00AB, "Razer Basilisk V3 Pro", 0x1F, 0, 31),
    mouse(0x00AF, "Razer Cobra Pro", 0x1F, 0, 31),
    mouse(0x00B0, "Razer Cobra Pro", 0x1F, 0, 31),
    mouse(0x00B3, "Razer HyperPolling Wireless Dongle", 0x1F, 0, 59),
    mouse(0x00B4, "Razer Naga V2 HyperSpeed", 0x1F, 0, 31),
    mouse(0x00B6, "Razer DeathAdder V3 Pro", 0x1F, 0, 31),
    mouse(0x00B7, "Razer DeathAdder V3 Pro", 0x1F, 0, 31),
    mouse(0x00B8, "Razer Viper V3 HyperSpeed", 0x1F, 0, 59),
    mouse(0x00B9, "Razer Basilisk V3 X HyperSpeed", 0x1F, 0, 31),
    mouse(0x00BE, "Razer DeathAdder V4 Pro", 0x1F, 0, 31),
    mouse(0x00BF, "Razer DeathAdder V4 Pro", 0x1F, 0, 31),
    mouse(0x00C0, "Razer Viper V3 Pro", 0x1F, 0, 31),
    mouse(0x00C1, "Razer Viper V3 Pro", 0x1F, 0, 59),
    mouse(0x00C2, "Razer DeathAdder V3 Pro", 0x1F, 0, 31),
    mouse(0x00C3, "Razer DeathAdder V3 Pro", 0x1F, 0, 31),
    mouse(0x00C4, "Razer DeathAdder V3 HyperSpeed", 0x1F, 0, 31),
    mouse(0x00C5, "Razer DeathAdder V3 HyperSpeed", 0x1F, 0, 31),
    mouse(0x00C7, "Razer Pro Click V2 Vertical Edition", 0x1F, 0, 31),
    mouse(0x00C8, "Razer Pro Click V2 Vertical Edition", 0x1F, 0, 31),
    mouse(0x00CC, "Razer Basilisk V3 Pro 35K", 0x1F, 0, 31),
    mouse(0x00CD, "Razer Basilisk V3 Pro 35K", 0x1F, 0, 31),
    mouse(0x00D0, "Razer Pro Click V2", 0x1F, 0, 31),
    mouse(0x00D1, "Razer Pro Click V2", 0x1F, 0, 31),
    mouse(0x00D3, "Razer Basilisk Mobile", 0x1F, 0, 31),
    mouse(0x00D4, "Razer Basilisk Mobile", 0x1F, 0, 31),
    mouse(0x00D6, "Razer Basilisk V3 Pro 35K Phantom Green Edition", 0x1F, 0, 31),
    mouse(0x00D7, "Razer Basilisk V3 Pro 35K Phantom Green Edition", 0x1F, 0, 31),
    mouse(0x00DA, "Razer Cobra HyperSpeed", 0x1F, 0, 31),
    mouse(0x00DB, "Razer Cobra HyperSpeed", 0x1F, 0, 31),
    mouse(0x00DE, "Razer Viper V3 Pro SE", 0x1F, 0, 31),
    mouse(0x00DF, "Razer Viper V3 Pro SE", 0x1F, 0, 59),
    mouse(0x00E2, "Razer Basilisk V4 Pro", 0x1F, 3, 59),
    mouse(0x00E3, "Razer Basilisk V4 Pro", 0x1F, 3, 59),
    mouse(0x00E5, "Razer Viper V4 Pro", 0x1F, 3, 65),
    mouse(0x00E6, "Razer Viper V4 Pro", 0x1F, 3, 65),
    keyboard(0x0296, "Razer DeathStalker V2 Pro TKL", 0x9F, 2),
    keyboard(0x0298, "Razer DeathStalker V2 Pro TKL", 0x1F, 3),
    keyboard(0x0290, "Razer DeathStalker V2 Pro", 0x9F, 2),
    keyboard(0x0292, "Razer DeathStalker V2 Pro", 0x1F, 3),
    keyboard(0x025C, "Razer BlackWidow V3 Pro", 0x9F, 2),
    keyboard(0x025A, "Razer BlackWidow V3 Pro", 0x3F, 2),
    keyboard(0x0271, "Razer BlackWidow V3 Mini HyperSpeed", 0x9F, 3),
    keyboard(0x0258, "Razer BlackWidow V3 Mini HyperSpeed", 0x1F, 3),
    keyboard(0x02BA, "Razer BlackWidow V4 Mini HyperSpeed", 0x9F, 3),
    keyboard(0x02B9, "Razer BlackWidow V4 Mini HyperSpeed", 0x1F, 3),
    keyboard(0x02D5, "Razer BlackWidow V4 Tenkeyless HyperSpeed", 0x9F, 2),
    keyboard(0x02D7, "Razer BlackWidow V4 Tenkeyless HyperSpeed", 0x1F, 3),
    keyboard(0x02CD, "Razer Joro", 0x1F, 3),
    any_interface(0x00A4, "Razer Mouse Dock Pro", 0x1F, DeviceKind::Mouse),
    any_interface(0x027B, "Razer Pro Type Ultra", 0x9F, DeviceKind::Keyboard),
    any_interface(0x0557, "Razer BlackShark V2 Pro", 0x3F, DeviceKind::Headphones),
];

/// The wireless mice on AA batteries: they have no charging state and are not asked for one.
const NO_CHARGING: &[u16] = &[0x0062, 0x0083, 0x0094, 0x0095, 0x00E0, 0x009C, 0x00B4, 0x00B8, 0x00B9, 0x00D3, 0x00D4];

fn checksum(report: &[u8]) -> u8 {
    report[2..88].iter().fold(0, |crc, b| crc ^ b)
}

/// The request with the report id's place in front.
fn request(transaction: u8, command: u8) -> [u8; REPORT_LEN + 1] {
    let mut bytes = [0u8; REPORT_LEN + 1];
    let report = &mut bytes[1..];
    report[1] = transaction;
    report[5] = 0x02;
    report[6] = 0x07;
    report[7] = command;
    report[88] = checksum(report);
    bytes
}

/// A reply to the command: its status and argument 1; `None` for another report or a wrong checksum.
fn reply(report: &[u8], command: u8) -> Option<(u8, u8)> {
    if report.len() != REPORT_LEN || checksum(report) != report[88] || report[6] != 0x07 || report[7] != command {
        return None;
    }
    Some((report[0], report[9]))
}

/// Scaled as Razer's own web configurator scales a level.
fn percent(raw: u8) -> u8 {
    (u32::from(raw) * 100 / 255) as u8
}

fn query(io: &dyn HidIo, channel: &mut dyn HidChannel, col: &HidCollectionInfo, model: &Model, command: u8) -> Option<u8> {
    let request = request(model.transaction, command);
    for attempt in 0..5 {
        if attempt > 0 {
            io.sleep(Duration::from_millis(10));
        }
        if !channel.set_feature(&request) {
            return None;
        }
        io.sleep(Duration::from_millis(model.wait_ms));
        let bytes = channel.get_feature(0, col.feature_len.max(REPORT_LEN + 1))?;
        let Some((status, value)) = reply(bytes.get(1..REPORT_LEN + 1)?, command) else { continue };
        match status {
            SUCCESS => return Some(value),
            BUSY | NO_RESPONSE => {}
            _ => return None,
        }
    }
    None
}

fn is_viper_v4(model: &Model) -> bool {
    matches!(model.product, 0x00E5 | 0x00E6)
}

/// The Viper V4 Pro: the request set once, the reply got after the wait and at most twice more.
fn viper_query(io: &dyn HidIo, channel: &mut dyn HidChannel, model: &Model, command: u8) -> Option<u8> {
    if !channel.set_feature(&request(model.transaction, command)) {
        return None;
    }
    for get in 0..3 {
        io.sleep(Duration::from_millis(if get == 0 { model.wait_ms } else { 10 }));
        let Some(r) = channel.get_feature(0, REPORT_LEN + 1) else { continue };
        if r.len() == REPORT_LEN + 1
            && r[..3] == [0, SUCCESS, model.transaction]
            && r[6..9] == [0x02, 0x07, command]
        {
            return Some(r[10]);
        }
    }
    None
}

/// The collections asked, in order: on the model's interface, its own collection first, then the vendor one.
fn candidates<'a>(model: &Model, device: &[&'a HidCollectionInfo]) -> Vec<&'a HidCollectionInfo> {
    if is_viper_v4(model) {
        return device
            .iter()
            .copied()
            .filter(|c| {
                c.interface() == Some(3)
                    && (c.usage_page, c.usage) == (0x000C, 0x0001)
                    && c.feature_len == REPORT_LEN + 1
                    && c.feature_ids.len() == 1
                    && c.feature_ids.contains(&0)
            })
            .collect();
    }
    let usage = if model.kind == DeviceKind::Keyboard { 0x06 } else { 0x02 };
    let own = |c: &HidCollectionInfo| c.usage_page == 0x01 && c.usage == usage;
    let mut list: Vec<&HidCollectionInfo> = device
        .iter()
        .copied()
        .filter(|c| match model.interface {
            Some(wanted) => c.interface().is_none_or(|i| i == wanted),
            None => own(c) || c.usage_page >= 0xFF00,
        })
        .collect();
    list.sort_by_key(|c| if own(c) { 0 } else if c.usage_page >= 0xFF00 { 1 } else { 2 });
    list
}

/// The level and charging state through one collection.
fn read_collection(io: &dyn HidIo, col: &HidCollectionInfo, model: &Model) -> Option<(u8, bool)> {
    let mut channel = io.open(&[col], false)?;
    let channel = channel.as_mut();
    let asks_charging = !NO_CHARGING.contains(&model.product);
    let (raw, state) = if is_viper_v4(model) {
        let raw = viper_query(io, channel, model, BATTERY).filter(|&raw| raw != 0)?;
        (raw, asks_charging.then(|| viper_query(io, channel, model, CHARGING_STATE)).flatten())
    } else {
        let raw = query(io, channel, col, model, BATTERY)?;
        (raw, asks_charging.then(|| query(io, channel, col, model, CHARGING_STATE)).flatten())
    };
    Some((percent(raw), state.is_some_and(|s| s != 0)))
}

pub fn poll(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    for (device_id, device) in by_device(collections, |c| c.vendor_id == VENDOR_ID) {
        let Some(model) = CATALOG.iter().find(|m| m.product == device[0].product_id) else {
            poll_unlisted(&device_id, &device, io, pass);
            continue;
        };
        let candidates = candidates(model, &device);
        let Some(&first) = candidates.first() else { continue };
        let source = format!("razer:{device_id}");
        if pass.reuse_if_idle(io, &source, first) { continue; }
        match candidates.iter().find_map(|col| Some((*col, read_collection(io, col, model)?))) {
            Some((col, (level, charging))) => pass.answered(
                source,
                col,
                Found {
                    key: col.key(),
                    container: col.container,
                    name: model.name.to_owned(),
                    kind: model.kind,
                    percent: Some(level),
                    charging: Some(charging),
                },
            ),
            None => pass.silent(source, first, None),
        }
    }
}

const UNLISTED_TRANSACTIONS: &[u8] = &[0x1F, 0x3F, 0xFF, 0x9F, 0x08];

fn unlisted_ask(io: &dyn HidIo, channel: &mut dyn HidChannel, col: &HidCollectionInfo, transaction: u8, command: u8) -> Result<Option<(u8, u8)>, ()> {
    let frame = request(transaction, command);
    if !channel.set_feature(&frame) { return Err(()); }
    let deadline = Instant::now() + Duration::from_secs(1);
    io.sleep(Duration::from_millis(60));
    let mut other = 0;
    let mut sends = 1;
    for _ in 0..14 {
        let response = channel.get_feature(0, col.feature_len.max(REPORT_LEN + 1)).ok_or(())?;
        let data = response.get(1..REPORT_LEN + 1).ok_or(())?;
        if let Some(answer @ (SUCCESS, _)) = reply(data, command) { return Ok(Some(answer)); }
        if data[0] != BUSY && data[0] != SUCCESS { return Ok(Some((data[0], 0))); }
        if Instant::now() >= deadline { break; }
        if data[0] == SUCCESS {
            other += 1;
            if other % 4 == 0 && sends < 3 {
                if !channel.set_feature(&frame) { return Err(()); }
                sends += 1;
            }
        }
        io.sleep(Duration::from_millis(80));
    }
    Ok(None)
}

fn poll_unlisted(device_id: &str, device: &[&HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    let product = device[0].product_id;
    if [0x052E, 0x053A, 0x0095, 0x00CB, 0x0552].contains(&product) || super::hid_razer_headsets::supported(product) { return; }
    let Some(name) = device.iter().map(|c| c.product_name.as_str()).find(|n| !n.is_empty()) else {return};
    let lower = name.to_ascii_lowercase();
    if !["hyperspeed", "wireless", "receiver", "dongle", "dock", "blackshark", "barracuda", "nari"].iter().any(|word| lower.contains(word)) {return;}
    let mut candidates: Vec<_> = device.iter().copied().filter(|col| col.feature_len >= REPORT_LEN+1 && col.feature_ids.contains(&0)).collect();
    candidates.sort_by_key(|c| (c.usage_page != 1 && c.usage_page != 0xFF00, c.interface().unwrap_or(u8::MAX)));
    let Some(&first) = candidates.first() else {return};
    let source = format!("razer-unlisted:{device_id}");
    if pass.reuse_if_idle(io, &source, first) { return; }
    let hint = pass.razer_hint(&source).map(|(path, transaction)| (path.to_owned(), transaction));
    if let Some((path, _)) = &hint { candidates.sort_by_key(|col| col.path != *path); }
    // Avoid repeating an unsuccessful five-transaction probe at each foreground refresh.
    if hint.is_none() && pass.asked_within(&source, Duration::from_secs(60)) { pass.keep(source, first); return; }
    for col in candidates {
        let Some(mut channel) = io.open(&[col], false) else {continue};
        let known = hint.as_ref().filter(|(path,_)| *path == col.path).map(|(_,id)| *id);
        let mut transactions = UNLISTED_TRANSACTIONS.to_vec();
        if let Some(id) = known { transactions.sort_by_key(|&candidate| candidate != id); }
        for transaction in transactions {
            let status = match unlisted_ask(io, channel.as_mut(), col, transaction, BATTERY) {
                Ok(status) => status,
                Err(()) => break,
            };
            if let Some((SUCCESS, raw)) = status {
                let charging = unlisted_ask(io, channel.as_mut(), col, transaction, CHARGING_STATE).ok().flatten().and_then(|(status,value)| (status==SUCCESS).then_some(value!=0));
                pass.answered(source.clone(), col, Found { key: col.key(), name: name.to_owned(), kind: DeviceKind::named(name), container: col.container, percent: Some(percent(raw)), charging });
                pass.remember_razer_hint(&source, &col.path, transaction);
                return;
            }
            if known == Some(transaction) && status.is_some_and(|(status,_)| status==NO_RESPONSE) { pass.silent(source, col, None); return; }
        }
    }
    pass.silent(source, first, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batteries::hid::fake::{collection, FakeHid, Sent};

    /// A feature reply to `command`, with the report id's place in front.
    fn answer(status: u8, transaction: u8, command: u8, value: u8) -> Vec<u8> {
        let mut r = vec![0u8; REPORT_LEN + 1];
        r[1] = status;
        r[2] = transaction;
        r[6] = 0x02;
        r[7] = 0x07;
        r[8] = command;
        r[10] = value;
        r[89] = checksum(&r[1..]);
        r
    }

    /// A device answering each command with `values`, after `busy` busy replies.
    fn razer(cols: Vec<HidCollectionInfo>, busy: u8, raw: u8, charging: u8) -> FakeHid {
        let mut left = busy;
        FakeHid::new(cols, move |_, sent| match sent {
            Sent::GetFeature { after, .. } => {
                let (transaction, command) = (after[2], after[8]);
                if left > 0 {
                    left -= 1;
                    return vec![answer(BUSY, transaction, command, 0)];
                }
                vec![answer(SUCCESS, transaction, command, if command == BATTERY { raw } else { charging })]
            }
            _ => Vec::new(),
        })
    }

    #[test]
    fn requests_carry_the_models_transaction_and_checksum() {
        let io = razer(vec![collection(VENDOR_ID, 0x007C, 0, 0x01, 0x02, 1)], 0, 128, 1);
        let list = io.read();
        assert_eq!((list[0].battery, list[0].charging), (Some(50), Some(true)));
        assert_eq!(list[0].name, "Razer DeathAdder V2 Pro");
        let sent = io.writes();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].len(), 91);
        assert_eq!([sent[0][2], sent[0][6], sent[0][7], sent[0][8]], [0x3F, 0x02, 0x07, 0x80]);
        assert_eq!(sent[0][89], 0x02 ^ 0x07 ^ 0x80);
        assert_eq!(sent[1][8], 0x84);
    }

    #[test]
    fn a_busy_reply_is_asked_again_and_an_aa_mouse_is_not_asked_its_charging_state() {
        let io = razer(vec![collection(VENDOR_ID, 0x00B9, 0, 0x01, 0x02, 1)], 2, 255, 1);
        let list = io.read();
        assert_eq!((list[0].battery, list[0].charging), (Some(100), Some(false)));
        assert_eq!(io.writes().len(), 3);
    }

    #[test]
    fn only_the_models_interface_is_asked_its_own_collection_first() {
        let cols = vec![
            collection(VENDOR_ID, 0x00E2, 0, 0x01, 0x02, 1),
            collection(VENDOR_ID, 0x00E2, 3, 0xFF00, 0x01, 1),
            collection(VENDOR_ID, 0x00E2, 3, 0x01, 0x02, 1),
        ];
        let io = razer(cols.clone(), 0, 51, 0);
        assert_eq!(io.read()[0].battery, Some(20));
        assert!(io.sent.borrow().iter().all(|(path, _)| *path == cols[2].path));
    }

    #[test]
    fn two_devices_of_one_model_stay_distinct() {
        let cols = vec![collection(VENDOR_ID, 0x00C0, 0, 1, 2, 1), collection(VENDOR_ID, 0x00C0, 0, 1, 2, 2)];
        let list = razer(cols, 0, 255, 0).read();
        assert_eq!(list.len(), 2);
        assert_ne!(list[0].key, list[1].key);
    }

    #[test]
    fn viper_v4_pro_is_read_from_its_consumer_collection_only() {
        let mut col = collection(VENDOR_ID, 0x00E6, 3, 0x000C, 0x0001, 1);
        col.feature_ids.insert(0);
        let io = FakeHid::new(vec![col], |_, sent| match sent {
            Sent::GetFeature { after, .. } => {
                let command = after[8];
                let mut r = vec![0u8; 91];
                r[1..3].copy_from_slice(&[SUCCESS, 0x1F]);
                r[6..9].copy_from_slice(&[0x02, 0x07, command]);
                r[10] = if command == BATTERY { 184 } else { 0 };
                vec![r]
            }
            _ => Vec::new(),
        });
        let list = io.read();
        assert_eq!((list[0].battery, list[0].charging), (Some(72), Some(false)));
    }
}
