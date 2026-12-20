//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`SteelSeriesMice`) and src/BrimDeck/Native/HidBatteries.cs
//! (`SteelSeriesMouse`). Copyright the BrimDeck authors; modified for Ridge.
//!
//! The headsets are in `hid_headset`.

use std::time::Duration;

use super::hid::{by_device, transact, DeviceKind, Found, HidCollectionInfo, HidIo, Pass};

pub const VENDOR_ID: u16 = 0x1038;
const WAIT: Duration = Duration::from_millis(600);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Exchange {
    AeroxReceiver,
    AeroxCable,
    Rival,
}

struct Model {
    product: u16,
    name: &'static str,
    interface: u8,
    exchange: Exchange,
}

/// Use the receiver's model ID for both transports, retaining the actual unit's identity.
fn key(model: &Model, col: &HidCollectionInfo) -> String {
    let receiver = match model.exchange {
        Exchange::Rival => return col.key(),
        Exchange::AeroxReceiver => model.product,
        // Each cable's receiver is the catalog entry before it.
        Exchange::AeroxCable => CATALOG
            .iter()
            .position(|m| m.product == model.product)
            .map_or(model.product, |at| CATALOG[at - 1].product),
    };
    col.key_for_product(receiver)
}

const fn receiver(product: u16, name: &'static str) -> Model {
    Model { product, name, interface: 3, exchange: Exchange::AeroxReceiver }
}

const fn cable(product: u16, name: &'static str) -> Model {
    Model { product, name, interface: 3, exchange: Exchange::AeroxCable }
}

const fn rival(product: u16, name: &'static str, interface: u8) -> Model {
    Model { product, name, interface, exchange: Exchange::Rival }
}

const CATALOG: &[Model] = &[
    receiver(0x1838, "SteelSeries Aerox 3 Wireless"),
    cable(0x183A, "SteelSeries Aerox 3 Wireless"),
    receiver(0x1878, "SteelSeries Aerox 3 Wireless"),
    cable(0x187A, "SteelSeries Aerox 3 Wireless"),
    receiver(0x1852, "SteelSeries Aerox 5 Wireless"),
    cable(0x1854, "SteelSeries Aerox 5 Wireless"),
    receiver(0x185C, "SteelSeries Aerox 5 Wireless"),
    cable(0x185E, "SteelSeries Aerox 5 Wireless"),
    receiver(0x1860, "SteelSeries Aerox 5 Wireless"),
    cable(0x1862, "SteelSeries Aerox 5 Wireless"),
    receiver(0x1858, "SteelSeries Aerox 9 Wireless"),
    cable(0x185A, "SteelSeries Aerox 9 Wireless"),
    receiver(0x1874, "SteelSeries Aerox 9 Wireless"),
    cable(0x1876, "SteelSeries Aerox 9 Wireless"),
    receiver(0x1840, "SteelSeries Prime Wireless"),
    cable(0x1842, "SteelSeries Prime Wireless"),
    receiver(0x1848, "SteelSeries Prime Mini Wireless"),
    cable(0x184A, "SteelSeries Prime Mini Wireless"),
    rival(0x1830, "SteelSeries Rival 3 Wireless", 3),
    rival(0x1872, "SteelSeries Rival 3 Wireless Gen 2", 3),
    rival(0x1726, "SteelSeries Rival 650 Wireless", 0),
    rival(0x172B, "SteelSeries Rival 650 Wireless", 0),
];

/// Report id 0, then the command.
fn request(exchange: Exchange) -> &'static [u8] {
    match exchange {
        Exchange::AeroxReceiver => &[0x00, 0xD2],
        Exchange::AeroxCable => &[0x00, 0x92],
        Exchange::Rival => &[0x00, 0xAA, 0x01],
    }
}

/// The level and charging state in a reply; `Some(None)` for a mouse that is off.
fn parse(exchange: Exchange, r: &[u8]) -> Option<Option<(u8, bool)>> {
    let m = usize::from(r.len() > 1 && r[0] == 0x00);
    if exchange == Exchange::Rival {
        if r.len() >= m + 4 && r[m] == 0xAA {
            return (r[m + 1] <= 100).then(|| Some((r[m + 1], r[m + 3] != 0)));
        }
        return (r.len() >= m + 3 && r[m] <= 100 && r[m + 2] <= 1).then(|| Some((r[m], r[m + 2] == 1)));
    }
    let echo = request(exchange)[1];
    if r.len() < m + 2 || r[m] != echo {
        return None;
    }
    let value = r[m + 1] & 0x7F;
    if value == 0 {
        return Some(None);
    }
    // Up to 21 the value counts steps of five.
    let percent = if value > 21 { value.min(100) } else { (value - 1) * 5 };
    Some(Some((percent, r[m + 1] & 0x80 != 0)))
}

pub fn poll(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    for (device_id, device) in by_device(collections, |c| c.vendor_id == VENDOR_ID) {
        let Some(model) = CATALOG.iter().find(|m| m.product == device[0].product_id) else { continue };
        // The mouse's own collections are not written to.
        let Some(col) = device
            .iter()
            .find(|c| c.interface() == Some(model.interface) && c.usage_page >= 0xFF00 && c.output_len > 0)
        else {
            continue;
        };
        let source = format!("steelseries:{device_id}");
        if pass.reuse_if_idle(io, &source, col) { continue; }
        let read = io.open(&[col], true).and_then(|mut channel| {
            transact(channel.as_mut(), request(model.exchange), WAIT, |r| parse(model.exchange, r))
        });
        match read.flatten() {
            Some((percent, charging)) => pass.answered(
                source,
                col,
                Found {
                    key: key(model, col),
                    name: model.name.to_owned(),
                    kind: DeviceKind::Mouse,
                    container: col.container,
                    percent: Some(percent),
                    charging: Some(charging),
                },
            ),
            None => pass.silent(source, col, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batteries::hid::fake::{collection, FakeHid, Sent};

    #[test]
    fn each_exchange_reads_its_replies() {
        assert_eq!(parse(Exchange::AeroxReceiver, &[0, 0xD2, 0x80 | 75]), Some(Some((75, true))));
        assert_eq!(parse(Exchange::AeroxCable, &[0, 0x92, 11]), Some(Some((50, false))));
        assert_eq!(parse(Exchange::AeroxReceiver, &[0, 0xD2, 0]), Some(None));
        assert_eq!(parse(Exchange::AeroxReceiver, &[0, 0x92, 50]), None);
        assert_eq!(parse(Exchange::Rival, &[0, 0xAA, 64, 0, 1]), Some(Some((64, true))));
        assert_eq!(parse(Exchange::Rival, &[0, 30, 0, 0]), Some(Some((30, false))));
        assert_eq!(parse(Exchange::Rival, &[0, 101, 0, 0]), None);
    }

    #[test]
    fn a_mouse_on_its_cable_and_receiver_is_one_entry_charging() {
        let mut cols = vec![
            collection(VENDOR_ID, 0x1852, 3, 0xFFC0, 0x01, 1),
            collection(VENDOR_ID, 0x1854, 3, 0xFFC0, 0x01, 2),
        ];
        for col in &mut cols {
            col.serial = "mouse-unit-1".into();
        }
        let io = FakeHid::new(cols, |_, sent| match sent {
            Sent::Write(m) if m[1] == 0xD2 => vec![vec![0, 0xD2, 40]],
            Sent::Write(_) => vec![vec![0, 0x92, 0x80 | 45]],
            _ => Vec::new(),
        });
        let list = io.read();
        assert_eq!(list.len(), 1, "{list:?}");
        assert_eq!((list[0].battery, list[0].charging), (Some(45), Some(true)));
    }

    #[test]
    fn separate_receivers_of_one_model_keep_separate_readings() {
        let cols = vec![
            collection(VENDOR_ID, 0x1838, 3, 0xFFC0, 1, 1),
            collection(VENDOR_ID, 0x1838, 3, 0xFFC0, 1, 2),
        ];
        let first = cols[0].path.clone();
        let io = FakeHid::new(cols, move |path, sent| match sent {
            Sent::Write(_) => vec![vec![0, 0xD2, if path == first { 40 } else { 80 }]],
            _ => Vec::new(),
        });
        let list = io.read();
        assert_eq!(list.len(), 2);
        assert_ne!(list[0].key, list[1].key);
        assert!(list.iter().any(|r| r.battery == Some(40)));
        assert!(list.iter().any(|r| r.battery == Some(80)));
    }

    #[test]
    fn a_mouse_is_asked_on_its_vendor_collection_past_other_reports() {
        let cols = vec![
            collection(VENDOR_ID, 0x1852, 3, 0x0001, 0x02, 1),
            collection(VENDOR_ID, 0x1852, 3, 0xFFC0, 0x01, 1),
        ];
        let vendor = cols[1].path.clone();
        let io = FakeHid::new(cols, |_, sent| match sent {
            Sent::Write(_) => vec![vec![0x01, 1, 2], vec![0, 0xD2, 90]],
            _ => Vec::new(),
        });
        let list = io.read();
        assert_eq!((list[0].name.as_str(), list[0].battery), ("SteelSeries Aerox 5 Wireless", Some(90)));
        assert_eq!(*io.sent.borrow(), vec![(vendor, Sent::Write(vec![0x00, 0xD2]))]);
    }
}
