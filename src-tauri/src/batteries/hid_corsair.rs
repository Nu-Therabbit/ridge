//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`Corsair`) and src/BrimDeck/Native/CorsairReader.cs.
//! Copyright the BrimDeck authors; modified for Ridge.
//!
//! BrimDeck credits HaloBattery's corsair.py (MIT), HeadsetControl, OpenLinkHub and ckb-next (protocol facts
//! only) for the models and frames. Only get-property requests are sent.

use std::time::{Duration, Instant};

use super::hid::{by_device, receive, strip_zero, DeviceKind, Found, HidChannel, HidCollectionInfo, HidIo, Pass};

pub const VENDOR_ID: u16 = 0x1B1C;

const ROUTE_RECEIVER: u8 = 0x08;
const ROUTE_DEVICE: u8 = 0x09;
const LEVEL: u8 = 0x0F;
const CHARGE_STATE: u8 = 0x10;
const HEARTBEAT: u8 = 0x12;
const FIRMWARE: u8 = 0x13;
/// How long the first answer may take, the confirming one, and the whole reading of one receiver.
const ASK: Duration = Duration::from_secs(6);
const CONFIRM: Duration = Duration::from_secs(3);
const BUDGET: Duration = Duration::from_secs(7);
const DRAIN: Duration = Duration::from_millis(800);

struct Model {
    product: u16,
    name: &'static str,
    kind: DeviceKind,
    /// The frame starts at byte 0 (report id 0x02) rather than after a report id of 0.
    bare: bool,
    /// Wants a firmware get and heartbeats first.
    session: bool,
    /// A headset on its cable, and the receiver's product it shares its identity with.
    cable_of: Option<u16>,
}

const fn model(product: u16, name: &'static str, kind: DeviceKind, bare: bool, session: bool, cable_of: Option<u16>) -> Model {
    Model { product, name, kind, bare, session, cable_of }
}

const fn framed(product: u16, name: &'static str, kind: DeviceKind) -> Model {
    model(product, name, kind, false, false, None)
}

const fn headset(product: u16, name: &'static str) -> Model {
    model(product, name, DeviceKind::Headphones, true, false, None)
}

const fn session(product: u16, name: &'static str) -> Model {
    model(product, name, DeviceKind::Headphones, true, true, None)
}

const fn cable(product: u16, name: &'static str, receiver: u16) -> Model {
    model(product, name, DeviceKind::Headphones, true, false, Some(receiver))
}

const CATALOG: &[Model] = &[
    framed(0x1B7F, "Corsair Dark Core RGB Pro SE", DeviceKind::Mouse),
    session(0x0A40, "Corsair Virtuoso RGB Wireless SE"),
    headset(0x0A3E, "Corsair Virtuoso RGB Wireless SE"),
    cable(0x0A3D, "Corsair Virtuoso RGB Wireless SE", 0x0A3E),
    headset(0x0A64, "Corsair Virtuoso RGB Wireless XT"),
    cable(0x0A62, "Corsair Virtuoso RGB Wireless XT", 0x0A64),
    framed(0x2B07, "Corsair K65 PLUS Wireless", DeviceKind::Keyboard),
    framed(0x1BDC, "Corsair M75 Wireless", DeviceKind::Mouse),
    session(0x2A08, "Corsair Void v2 Wireless"),
    session(0x2A02, "Corsair Virtuoso Max Wireless"),
    session(0x0A97, "Corsair HS80 Max Wireless"),
    framed(0x1BA6, "Corsair Slipstream Wireless", DeviceKind::Other),
    framed(0x2B00, "Corsair Slipstream Wireless", DeviceKind::Other),
    framed(0x1B65, "Corsair Harpoon RGB Wireless", DeviceKind::Mouse),
    framed(0x1B81, "Corsair Dark Core RGB Pro", DeviceKind::Mouse),
    framed(0x1B66, "Corsair Ironclaw RGB Wireless", DeviceKind::Mouse),
    framed(0x1B62, "Corsair K57 RGB Wireless", DeviceKind::Keyboard),
    headset(0x0A42, "Corsair Virtuoso RGB Wireless"),
    headset(0x0A44, "Corsair Virtuoso RGB Wireless"),
    headset(0x0A73, "Corsair Wireless Headset"),
    headset(0x0A6B, "Corsair HS80 RGB Wireless"),
    cable(0x0A69, "Corsair HS80 RGB Wireless", 0x0A6B),
    session(0x2A03, "Corsair Wireless Headset"),
    session(0x2A0F, "Corsair Wireless Headset"),
    session(0x2A0C, "Corsair Wireless Headset"),
    session(0x2A05, "Corsair Wireless Headset"),
    session(0x2A12, "Corsair Wireless Headset"),
];

fn asks_charging(model: &Model) -> bool {
    model.bare && matches!(model.product, 0x0A40 | 0x0A3E | 0x0A3D | 0x0A64 | 0x0A62 | 0x0A42 | 0x0A44)
}

fn routes(model: &Model) -> &'static [u8] {
    if model.cable_of.is_some() {
        &[ROUTE_RECEIVER, ROUTE_DEVICE]
    } else if matches!(model.product, 0x0A3E | 0x0A64) {
        &[ROUTE_DEVICE, ROUTE_RECEIVER]
    } else {
        &[ROUTE_DEVICE]
    }
}

fn frame(model: &Model, property: u8, route: u8) -> Vec<u8> {
    let mut frame = vec![0u8; if model.bare { 64 } else { 65 }];
    frame[0] = if model.bare { 0x02 } else { 0x00 };
    frame[1..4].copy_from_slice(&[route, 0x02, property]);
    frame
}

/// The value of a get answer; `None` for anything else (device lists, notices, other answers).
fn value(reply: &[u8], route: u8) -> Option<u32> {
    let r = strip_zero(reply);
    if r.len() < 5 || r[0] != 0x01 {
        return None;
    }
    let le = |low: u8, high: u8| u32::from(low) | u32::from(high) << 8;
    if r[1] == 0x02 && r[2] == 0x00 {
        return Some(le(r[3], r[4]));
    }
    if r.len() >= 6 && r[1..4] == [0x01, 0x02, 0x00] {
        return Some(le(r[4], r[5]));
    }
    // Through the receiver's own route (a headset on its cable), taken only for a question asked there.
    if route == ROUTE_RECEIVER && r.len() >= 6 && r[1..4] == [0x00, 0x02, 0x00] {
        return Some(le(r[4], r[5]));
    }
    None
}

/// Tenths of a percent.
fn percent(reply: &[u8], route: u8) -> Option<u8> {
    value(reply, route).filter(|&v| v > 0 && v <= 1000).map(|v| (v / 10) as u8)
}

fn charging(reply: &[u8], route: u8) -> Option<bool> {
    match value(reply, route) {
        Some(1) => Some(true),
        Some(2) => Some(false),
        _ => None,
    }
}

/// The level (asked, then asked again to confirm) and the charging state through one collection.
fn read_collection(channel: &mut dyn HidChannel, model: &Model, deadline: Instant) -> Result<(u8, bool), bool> {
    let left = |most: Duration| most.min(deadline.saturating_duration_since(Instant::now()));
    channel.flush();
    if model.session {
        for (property, route) in [(FIRMWARE, ROUTE_RECEIVER), (HEARTBEAT, ROUTE_RECEIVER), (HEARTBEAT, ROUTE_DEVICE)] {
            if !channel.write(0, &frame(model, property, route)) {
                break;
            }
            receive(channel, left(DRAIN), |_| None::<()>);
        }
    }
    let mut first = None;
    for &route in routes(model) {
        if !channel.write(0, &frame(model, LEVEL, route)) {
            break;
        }
        if let Some(level) = receive(channel, left(ASK), |r| percent(r, route)) {
            first = Some((level, route));
            break;
        }
    }
    let Some((level, route)) = first else { return Err(false) };
    // Two different answers are no reading: one of them was another program's.
    if channel.write(0, &frame(model, LEVEL, route)) {
        if receive(channel, left(CONFIRM), |r| percent(r, route)).is_some_and(|second| second != level) {
            return Err(true);
        }
    }
    // A cable model not asked is charging while its level is read: the protocol carries no flag.
    let on_charger = if asks_charging(model) {
        channel.write(0, &frame(model, CHARGE_STATE, route))
            && receive(channel, left(CONFIRM), |r| charging(r, route)) == Some(true)
    } else {
        model.cable_of.is_some()
    };
    Ok((level, on_charger))
}

pub fn poll(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    for (device_id, device) in by_device(collections, |c| c.vendor_id == VENDOR_ID) {
        let Some(model) = CATALOG.iter().find(|m| m.product == device[0].product_id) else { continue };
        // Usage page 0xFF42 where the receiver has it, else its other vendor collections.
        let bragi = device.iter().any(|c| c.usage_page == 0xFF42);
        let mut candidates: Vec<&HidCollectionInfo> = device
            .iter()
            .copied()
            .filter(|c| c.usage_page == 0xFF42 || (!bragi && c.usage_page >= 0xFF00))
            .collect();
        candidates.sort_by_key(|c| !(c.usage_page == 0xFF42 && c.usage == 0x0001));
        let Some(&first) = candidates.first() else { continue };
        let source = format!("corsair:{device_id}");
        if pass.reuse_if_idle(io, &source, first) { continue; }

        let deadline = Instant::now() + BUDGET;
        let mut answer = None;
        for col in candidates {
            if Instant::now() >= deadline {
                break;
            }
            let Some(mut channel) = io.open(&[col], true) else { continue };
            match read_collection(channel.as_mut(), model, deadline) {
                Ok(read) => answer = Some((col, read)),
                Err(false) => continue,
                Err(true) => {}
            }
            break;
        }

        match answer {
            Some((col, (level, on_charger))) => pass.answered(
                source,
                col,
                Found {
                    key: col.key_for_product(model.cable_of.unwrap_or(model.product)),
                    name: col.name_or(model.name),
                    kind: model.kind,
                    container: col.container,
                    percent: Some(level),
                    charging: Some(on_charger),
                },
            ),
            None => pass.silent(source, first, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batteries::hid::fake::{collection, FakeHid, Sent};

    /// `00 01 <route> 00 <value>` as Windows hands an unnumbered report over.
    fn get_answer(value: u16) -> Vec<u8> {
        let mut r = vec![0u8; 65];
        r[1..4].copy_from_slice(&[0x01, 0x02, 0x00]);
        r[4..6].copy_from_slice(&value.to_le_bytes());
        r
    }

    fn corsair(product: u16, respond: impl Fn(u8, u8) -> Vec<Vec<u8>> + 'static) -> FakeHid {
        FakeHid::new(vec![collection(VENDOR_ID, product, 3, 0xFF42, 1, 1)], move |_, sent| match sent {
            Sent::Write(m) => respond(m[1], m[3]),
            _ => Vec::new(),
        })
    }

    #[test]
    fn a_mouse_is_asked_with_the_65_byte_frame_and_read_in_tenths() {
        let io = corsair(0x1B7F, |_, property| if property == LEVEL { vec![get_answer(875)] } else { Vec::new() });
        let list = io.read();
        assert_eq!((list[0].battery, list[0].charging), (Some(87), Some(false)));
        let sent = io.writes();
        assert_eq!(sent[0].len(), 65);
        assert_eq!(sent[0][..4], [0x00, ROUTE_DEVICE, 0x02, LEVEL]);
        assert_eq!(sent.len(), 2, "asked, then confirmed");
    }

    #[test]
    fn two_mice_of_one_model_are_distinct() {
        let cols = vec![collection(VENDOR_ID, 0x1B7F, 3, 0xFF42, 1, 1), collection(VENDOR_ID, 0x1B7F, 3, 0xFF42, 1, 2)];
        let first = cols[0].path.clone();
        let io = FakeHid::new(cols, move |path, sent| match sent {
            Sent::Write(m) if m[3] == LEVEL => vec![get_answer(if path == first { 450 } else { 870 })],
            _ => Vec::new(),
        });
        let list = io.read();
        assert_eq!(list.len(), 2);
        assert_ne!(list[0].key, list[1].key);
        assert!(list.iter().any(|d| d.battery == Some(45)));
        assert!(list.iter().any(|d| d.battery == Some(87)));
    }

    #[test]
    fn a_session_headset_is_greeted_first_and_its_error_and_zero_answers_are_refused() {
        let io = corsair(0x2A08, |_, property| match property {
            LEVEL => {
                let mut error = get_answer(500);
                error[1] = 0x00;
                vec![error, get_answer(0), get_answer(420)]
            }
            _ => Vec::new(),
        });
        assert_eq!(io.read()[0].battery, Some(42));
        let properties: Vec<(u8, u8)> = io.writes().iter().take(3).map(|m| (m[1], m[3])).collect();
        assert_eq!(properties, [(ROUTE_RECEIVER, FIRMWARE), (ROUTE_RECEIVER, HEARTBEAT), (ROUTE_DEVICE, HEARTBEAT)]);
    }

    #[test]
    fn a_virtuoso_is_asked_its_charge_state() {
        let io = corsair(0x0A3E, |_, property| match property {
            LEVEL => vec![get_answer(600)],
            CHARGE_STATE => vec![get_answer(1)],
            _ => Vec::new(),
        });
        assert_eq!(io.read()[0].charging, Some(true));
    }

    #[test]
    fn answers_that_disagree_give_no_reading() {
        let calls = std::cell::Cell::new(0u16);
        let io = corsair(0x1BDC, move |_, _| {
            calls.set(calls.get() + 1);
            vec![get_answer(500 + calls.get() * 10)]
        });
        assert!(io.read().is_empty());
    }

    #[test]
    fn a_receiver_route_answer_counts_only_when_asked_there() {
        let reply = [0x00, 0x01, 0x00, 0x02, 0x00, 0x20, 0x03];
        assert_eq!(percent(&reply, ROUTE_RECEIVER), Some(80));
        assert_eq!(percent(&reply, ROUTE_DEVICE), None);
    }
}
