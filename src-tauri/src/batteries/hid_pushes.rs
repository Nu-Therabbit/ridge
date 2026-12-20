//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (Pushes), src/BrimDeck/Native/PushEvents.cs.
//! Copyright the BrimDeck authors; modified for Ridge.
//! These devices send their levels unsolicited: nothing is ever written.

use super::hid::{by_device, DeviceKind, Found, HidCollectionInfo, HidIo, Pass};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Beken,
    Delux,
    InphicZhen,
    Rapoo,
    AulaG9,
    Jbl,
    Pulse3D,
    CloudFlight2,
    RapooKeyboard,
    RapooTelink,
    RapooGcome,
}

const RAPOO_PRODUCTS: &[u16] = &[
    0x1412, 0x4612, 0x1B13, 0x4B13, 0x1460, 0x4660, 0x1406, 0x4606, 0x1410, 0x1411, 0x1417, 0x14A1,
    0x14A5, 0x1413, 0x4613, 0x14A9, 0x1453,
];
const RAPOO_KEYBOARDS: &[u16] = &[
    0x1924, 0x4824, 0x1905, 0x4805, 0x1906, 0x4806, 0x1907, 0x4807,
];
const RAPOO_TELINK: &[u16] = &[0x1914, 0x4814, 0x7204, 0x6204];

const RAPOO_KEYBOARD_NAMES: &[(u16, &str)] = &[
    (0x1905, "Rapoo V700DIY-98"),
    (0x4805, "Rapoo V700DIY-98"),
    (0x1906, "Rapoo V700DIY-87"),
    (0x4806, "Rapoo V700DIY-87"),
    (0x1907, "Rapoo V700DIY-75"),
    (0x4807, "Rapoo V700DIY-75"),
    (0x1924, "Rapoo V700DIY-98 Long Battery Edition"),
    (0x4824, "Rapoo V700DIY-98 Long Battery Edition"),
    (0x7204, "Rapoo V700DIY-75 Long Battery Edition"),
    (0x6204, "Rapoo V700DIY-75 Long Battery Edition"),
    (0x1914, "Rapoo A83 Air"),
    (0x4814, "Rapoo A83 Air"),
    (0x4832, "Rapoo VT68"),
];
pub(super) const RAPOO_MICE: &[(u16, u16, &str)] = &[
    (0x1410, 0x4610, "Rapoo VT0"),
    (0x1411, 0x4611, "Rapoo VT3S"),
    (0x1412, 0x4612, "Rapoo VT3"),
    (0x1413, 0x4613, "Rapoo VT7"),
    (0x1414, 0x4614, "Rapoo VT9"),
    (0x1415, 0x4615, "Rapoo VT1"),
    (0x1416, 0x4616, "Rapoo VT7 MAX"),
    (0x1417, 0x4617, "Rapoo VT3 MAX"),
    (0x1418, 0x4618, "Rapoo VT9 MAX"),
    (0x1420, 0x4620, "Rapoo VT0 MAX"),
    (0x1421, 0x4621, "Rapoo VT3S MAX"),
    (0x1422, 0x4622, "Rapoo VT2"),
    (0x1423, 0x4623, "Rapoo VT2 MAX"),
    (0x1444, 0x4644, "Rapoo VT1 MAX"),
    (0x144A, 0x464A, "Rapoo VT0 MAX MASTER"),
    (0x144B, 0x464B, "Rapoo VT3S MAX MASTER"),
    (0x1451, 0x4651, "Rapoo VT6"),
    (0x1452, 0x4652, "Rapoo VT6 MAX"),
    (0x1453, 0x4653, "Rapoo VT9S V2"),
    (0x1459, 0x4659, "Rapoo VT7S V2"),
    (0x145B, 0x465B, "Rapoo VT4 V2"),
    (0x145D, 0x465D, "Rapoo VT2S V2"),
    (0x1460, 0x4660, "Rapoo VT7 V2"),
    (0x1462, 0x4662, "Rapoo VT3 V2"),
    (0x1464, 0x4664, "Rapoo VT3S V2"),
    (0x1466, 0x4666, "Rapoo VT9 V2"),
    (0x1468, 0x4668, "Rapoo VT2 V2"),
    (0x146A, 0x466A, "Rapoo VT1S V2"),
    (0x146C, 0x466C, "Rapoo VT8 V2"),
    (0x146D, 0x466D, "Rapoo VT3 MAX MASTER V2"),
    (0x146E, 0x466E, "Rapoo VT3S MAX MASTER V2"),
    (0x1470, 0x4670, "Rapoo VT7 MAX MASTER V2"),
    (0x1471, 0x4671, "Rapoo VT7S MAX MASTER V2"),
    (0x1472, 0x4672, "Rapoo VT2 ULTRA V2"),
    (0x1473, 0x4673, "Rapoo VT9 MAX MASTER V2"),
    (0x1474, 0x4674, "Rapoo VT9S MAX MASTER V2"),
    (0x1475, 0x4675, "Rapoo VT2 MAX MASTER V2"),
    (0x1476, 0x4676, "Rapoo VT2S MAX MASTER V2"),
    (0x1477, 0x4677, "Rapoo VT4 MAX MASTER V2"),
    (0x1478, 0x4678, "Rapoo VT8 MAX MASTER V2"),
    (0x14A1, 0x46A1, "Rapoo VT0 Air MAX"),
    (0x14A2, 0x46A2, "Rapoo VT3S Air MAX"),
    (0x14A4, 0x46A4, "Rapoo VT2K MAX"),
    (0x14A5, 0x46A5, "Rapoo VT3 PRO V2"),
    (0x14A6, 0x46A6, "Rapoo VT3S PRO V2"),
    (0x14A7, 0x46A7, "Rapoo VT7 PRO V2"),
    (0x14A8, 0x46A8, "Rapoo VT7S PRO V2"),
    (0x14A9, 0x46A9, "Rapoo VT9 PRO V2"),
    (0x14AA, 0x46AA, "Rapoo VT9S PRO V2"),
    (0x1A00, 0x4A00, "Rapoo VT7 SE"),
    (0x1A11, 0x4A11, "Rapoo VT1 SE"),
    (0x1B01, 0x4B01, "Rapoo VT9S MAX V2"),
    (0x1B02, 0x4B02, "Rapoo VT7S MAX V2"),
    (0x1B03, 0x4B03, "Rapoo VT4 MAX V2"),
    (0x1B04, 0x4B04, "Rapoo VT2S MAX V2"),
    (0x1B05, 0x4B05, "Rapoo VT7 MAX V2"),
    (0x1B06, 0x4B06, "Rapoo VT3 MAX V2"),
    (0x1B07, 0x4B07, "Rapoo VT3S MAX V2"),
    (0x1B08, 0x4B08, "Rapoo VT9 MAX V2"),
    (0x1B09, 0x4B09, "Rapoo VT2 MAX V2"),
    (0x1B0A, 0x4B0A, "Rapoo VT1S MAX V2"),
    (0x1B0B, 0x4B0B, "Rapoo VT8 MAX V2"),
    (0x1B0C, 0x4B0C, "Rapoo VT3 Air MAX V2"),
    (0x1B0D, 0x4B0D, "Rapoo VT3S Air MAX V2"),
    (0x1B0E, 0x4B0E, "Rapoo VT7 Air MAX V2"),
    (0x1B0F, 0x4B0F, "Rapoo VT7S Air MAX V2"),
    (0x1B10, 0x4B10, "Rapoo VT9 Air MAX V2"),
    (0x1B11, 0x4B11, "Rapoo VT9S Air MAX V2"),
    (0x1B12, 0x4B12, "Rapoo VT2 Air MAX V2"),
    (0x1B13, 0x4B13, "Rapoo VT2S Air MAX V2"),
    (0x1B14, 0x4B14, "Rapoo VT4 Air MAX V2"),
    (0x1B15, 0x4B15, "Rapoo VT8 Air MAX V2"),
    (0x1B20, 0x4B20, "Rapoo VT2 RT V2"),
    (0x1B21, 0x4B21, "Rapoo VT2 RT MASTER V2"),
];
const BEKEN_NAMES: &[(u16, &str)] = &[
    (0x01, "ATTACK SHARK X3 Pro"),
    (0x02, "ATTACK SHARK X8 SE"),
    (0x04, "ATTACK SHARK G3"),
    (0x06, "ATTACK SHARK X8 Plus"),
    (0x07, "ATTACK SHARK X11 SE"),
    (0x08, "ATTACK SHARK X8 Pro"),
    (0x0E, "ATTACK SHARK G3 Pro"),
    (0x10, "ATTACK SHARK X3 / R1"),
    (0x24, "ATTACK SHARK V6"),
    (0x4D, "ATTACK SHARK X3"),
    (0x4E, "ATTACK SHARK X3 Max"),
    (0x55, "ATTACK SHARK X11"),
    (0x85, "ATTACK SHARK X6"),
    (0xB1, "ATTACK SHARK X1"),
    (0xBE, "ATTACK SHARK X11 Pro"),
    (0xE5, "ATTACK SHARK V3 Pro"),
    (0xEA, "ATTACK SHARK V3"),
    (0x30, "DELUX M900 Pro"),
    (0x41, "Inphic IN6"),
    (0x42, "Inphic IN9"),
    (0x90, "Inphic IN9 Ultra"),
    (0x92, "Inphic IN6 SE"),
    (0x93, "Inphic IN10"),
    (0x99, "Inphic INX"),
    (0x76, "Inphic ZHEN"),
    (0x79, "Inphic ZHEN"),
    (0x78, "Inphic IN10"),
    (0x77, "Inphic IN9 PRO V2"),
    (0xE8, "ATTACK SHARK X11 SE"),
    (0x8E, "AULA SC650"),
];
const INPHIC_NAMES: &[(u16, &str)] = &[
    (0x71, "Inphic IN10 Pro"),
    (0x90, "Inphic IN9 Ultra"),
    (0x76, "Inphic ZHEN"),
    (0x79, "Inphic ZHEN"),
    (0x78, "Inphic IN10"),
    (0x77, "Inphic IN9 PRO V2"),
];

pub(super) fn rapoo_listened_keyboard(pid: u16) -> bool {
    RAPOO_KEYBOARDS.contains(&pid) || RAPOO_TELINK.contains(&pid) || pid == 0x4832
}

pub(super) fn rapoo_name(pid: u16) -> &'static str {
    RAPOO_MICE
        .iter()
        .find(|(receiver, cable, _)| *receiver == pid || *cable == pid)
        .map(|(_, _, name)| *name)
        .unwrap_or("Rapoo Mouse")
}

fn rapoo_status(c: &HidCollectionInfo) -> bool {
    if matches!(c.product_id, 0x1231 | 0x4431) {
        return false;
    }
    let page = matches!(c.usage_page, 0xff00 | 0x00ff) || c.usage == 0xff00;
    (RAPOO_PRODUCTS.contains(&c.product_id)
        && c.usage_page == 0xff00
        && c.usage == 2
        && c.input_len >= 19)
        || (RAPOO_MICE
            .iter()
            .any(|(a, b, _)| *a == c.product_id || *b == c.product_id)
            && page
            && c.input_len >= 9)
        || (page && c.input_len == 19)
}

fn vendor_page(c: &HidCollectionInfo) -> bool {
    (c.usage_page >= 0xff00 || c.usage_page & 0xff == 0xff) || c.usage == 0xff00
}

fn find(c: &HidCollectionInfo) -> Option<Kind> {
    match (c.vendor_id, c.product_id) {
        (0x1d57, 0xfa60 | 0xfa62) if c.interface() == Some(2) && c.usage_page == 0x000a => {
            Some(Kind::Beken)
        }
        (0x1d57, 0xfa65) if c.usage_page == 0x000a => Some(Kind::Delux),
        (0x1d57, 0xfa65) if c.usage_page == 0xff00 && c.usage == 1 => Some(Kind::InphicZhen),
        (0x24ae, pid) if RAPOO_KEYBOARDS.contains(&pid) && vendor_page(c) && c.input_len >= 9 => {
            Some(Kind::RapooKeyboard)
        }
        (0x24ae, pid) if RAPOO_TELINK.contains(&pid) && vendor_page(c) && c.input_len >= 17 => {
            Some(Kind::RapooTelink)
        }
        (0x24ae, 0x4832) if c.usage_page == 1 && c.usage == 0 && c.input_len >= 65 => {
            Some(Kind::RapooGcome)
        }
        (0x24ae, _) if rapoo_status(c) => Some(Kind::Rapoo),
        (0x38a6, 0x0030) if c.usage_page == 0xffab => Some(Kind::AulaG9),
        (0x0ecb, 0x2088) if c.usage_page == 0xff13 && c.usage == 1 => Some(Kind::Jbl),
        (0x054c, 0x0d5e) if c.usage_page == 0xff01 && c.usage == 0x0020 => Some(Kind::Pulse3D),
        (0x03f0, 0x0ac1) if c.usage_page == 0xff90 => Some(Kind::CloudFlight2),
        _ => None,
    }
}

#[derive(Clone, Default)]
struct State {
    percent: Option<u8>,
    charging: Option<bool>,
    asleep: bool,
}

fn reading(percent: u8, charging: Option<bool>) -> State {
    State {
        percent: Some(percent),
        charging,
        asleep: false,
    }
}

fn named(table: &[(u16, &'static str)], value: u16) -> Option<&'static str> {
    table
        .iter()
        .find(|(key, _)| *key == value)
        .map(|(_, name)| *name)
}

fn name(kind: Kind, r: &[u8], product: u16) -> &'static str {
    match kind {
        Kind::Beken => named(BEKEN_NAMES, r.get(1).copied().unwrap_or_default().into())
            .unwrap_or("ATTACK SHARK"),
        Kind::Delux if r.get(1) == Some(&0x93) => "Inphic IN10",
        Kind::Delux => "DELUX M900 Pro",
        Kind::InphicZhen => named(INPHIC_NAMES, r.get(1).copied().unwrap_or_default().into())
            .unwrap_or("Inphic ZHEN"),
        Kind::Rapoo => rapoo_name(product),
        Kind::RapooKeyboard | Kind::RapooTelink | Kind::RapooGcome => {
            named(RAPOO_KEYBOARD_NAMES, product).unwrap_or("Rapoo Keyboard")
        }
        Kind::AulaG9 => "AULA G9",
        Kind::Jbl => "JBL Quantum 910 Wireless",
        Kind::Pulse3D => "PULSE 3D Wireless Headset",
        Kind::CloudFlight2 => "HyperX Cloud Flight 2",
    }
}

fn device_kind(kind: Kind) -> DeviceKind {
    match kind {
        Kind::AulaG9 | Kind::Jbl | Kind::Pulse3D | Kind::CloudFlight2 => DeviceKind::Headphones,
        Kind::RapooKeyboard | Kind::RapooTelink | Kind::RapooGcome => DeviceKind::Keyboard,
        _ => DeviceKind::Mouse,
    }
}

fn gcome_data(r: &[u8]) -> Option<Vec<u8>> {
    let r = if r.len() == 65 && r[0] == 0 {
        &r[1..]
    } else {
        r
    };
    if r.len() != 64 {
        return None;
    }
    let mut data = r.to_vec();
    let mask = data[2];
    if mask != 0 {
        for b in &mut data[3..] {
            *b ^= mask;
        }
    }
    let len = data[4] as usize;
    if data[0] != 0xaa || len > 56 {
        return Some(r.to_vec());
    }
    let sum = data[4..8 + len]
        .iter()
        .fold(0u8, |sum, &b| sum.wrapping_add(b));
    if sum == data[3] {
        Some(data[8..8 + len].to_vec())
    } else {
        Some(r.to_vec())
    }
}

fn apply(kind: Kind, mut last: State, r: &[u8]) -> Option<State> {
    match kind {
        Kind::Beken if r.len() >= 5 && r[0] == 3 && matches!(r[2], 0x40 | 0x41) => {
            let level = if matches!(r[1], 0x10 | 0x85) && (1..=10).contains(&r[4]) {
                r[4] * 10
            } else {
                r[4]
            };
            (1..=100)
                .contains(&level)
                .then(|| reading(level, Some(matches!(r[3], 2 | 3 | 0x80))))
        }
        Kind::Delux if r.len() >= 5 && r[..3] == [3, 0x30, 0x40] && r[4] <= 100 => {
            Some(reading(if r[3] == 2 { 100 } else { r[4] }, Some(r[3] == 3)))
        }
        Kind::Delux
            if r.len() >= 5
                && r[..3] == [3, 0x93, 0x40]
                && !matches!(r[3], 2 | 3)
                && (1..=100).contains(&r[4]) =>
        {
            Some(reading(r[4], None))
        }
        Kind::InphicZhen
            if r.len() >= 5
                && r[0] == 3
                && named(INPHIC_NAMES, r[1].into()).is_some()
                && matches!(r[2], 0x40 | 0x41)
                && (1..=100).contains(&r[4]) =>
        {
            Some(reading(r[4], Some(r[3] == 3)))
        }
        Kind::Rapoo | Kind::RapooKeyboard
            if r.len() >= if kind == Kind::Rapoo { 9 } else { 19 } && r[0] == 7 =>
        {
            if r.len() >= 19 && r[1] & 15 == 0 && r[18] & 0x80 == 0 {
                last.charging = Some(false);
                last.asleep = true;
                return Some(last);
            }
            if kind == Kind::Rapoo && !(1..=3).contains(&r[7]) {
                return None;
            }
            (2..=100)
                .contains(&r[8])
                .then(|| reading(r[8], Some(matches!(r[7], 2 | 3))))
        }
        Kind::RapooKeyboard
            if r.len() >= 9 && r[..2] == [0xbd, 1] && matches!(r[7], 1 | 2) && r[8] <= 100 =>
        {
            Some(reading(r[8], Some(r[7] == 2)))
        }
        Kind::RapooTelink
            if r.len() >= 17
                && r[..2] == [0xbd, 1]
                && (1..=3).contains(&(r[11] >> 6))
                && r[9] <= 100 =>
        {
            Some(reading(r[9], Some(r[11] >> 6 >= 2)))
        }
        Kind::RapooGcome => {
            let data = gcome_data(r)?;
            if data.len() < 4 || data[..2] != [0xfa, 0xfb] {
                return None;
            }
            if data[2] == 7 && data.len() >= 6 && data[4] <= 4 && data[5] <= 100 {
                return Some(reading(data[5], Some(data[4] > 0)));
            }
            if data[2] == 6 && matches!(data[3], 0 | 1) && last.percent.is_some() {
                last.asleep = data[3] == 0;
                return Some(last);
            }
            None
        }
        Kind::AulaG9
            if r.len() >= 8
                && r[..4] == [0xab, 0x47, 0x4d, 0x86]
                && r[6] <= 100
                && (r[6] != 0 || r[7] != 0) =>
        {
            Some(reading(r[6], Some(r[7] == 2)))
        }
        Kind::Jbl if r.len() >= 2 && r[0] == 8 && r[1] <= 100 => Some(reading(r[1], None)),
        Kind::Jbl if r.len() >= 2 && r[0] == 9 && r[1] <= 1 && last.percent.is_some() => {
            last.asleep = r[1] == 0;
            Some(last)
        }
        Kind::Pulse3D if r.len() >= 5 && r[0] == 0xb0 => {
            if r[4] & 8 == 0 {
                last.asleep = true;
                last.charging = Some(false);
                Some(last)
            } else if r[3] == 0x80 {
                last.charging = Some(true);
                last.asleep = false;
                Some(last)
            } else {
                (r[3] <= 100).then(|| reading(r[3], None))
            }
        }
        Kind::CloudFlight2 if r.len() >= 4 && r[..3] == [0xfb, 0x13, 0] && r[3] <= 100 => {
            last.percent = Some(r[3]);
            last.asleep = false;
            Some(last)
        }
        Kind::CloudFlight2 if r.len() >= 3 && r[..2] == [0xfb, 9] && r[2] <= 1 => {
            last.charging = Some(r[2] == 1);
            Some(last)
        }
        Kind::CloudFlight2
            if r.len() >= 3 && r[..2] == [0xfb, 0x0a] && r[2] <= 1 && last.percent.is_some() =>
        {
            last.asleep = r[2] == 0;
            Some(last)
        }
        Kind::CloudFlight2 if r.len() >= 3 && r[..2] == [0x51, 2] && r[2] <= 100 => {
            last.percent = Some(r[2]);
            last.asleep = false;
            Some(last)
        }
        _ => None,
    }
}

pub fn poll(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    for (device, cols) in by_device(collections, |col| find(col).is_some()) {
        if pass.claimed(&device) {
            continue;
        }
        // One passive collection per physical unit; try alternatives until a valid report.
        let source = format!("push:{device}");
        let previous = pass.previous(&source);
        let old = previous
            .map(|r| State {
                percent: r.battery,
                charging: r.charging,
                asleep: false,
            })
            .unwrap_or_default();
        let mut state = old.clone();
        let mut model = previous.map(|r| r.name.clone());
        let mut heard = None;
        for col in &cols {
            let Some(variant) = find(col) else {
                continue;
            };
            for report in io.input_events(col) {
                if let Some(next) = apply(variant, state.clone(), &report) {
                    state = next;
                    if model.is_none()
                        || matches!(variant, Kind::Beken | Kind::Delux | Kind::InphicZhen)
                    {
                        model = Some(name(variant, &report, col.product_id).into());
                    }
                    heard = Some((*col, variant));
                }
            }
            if heard.is_some() {
                break;
            }
        }
        if let Some((col, variant)) = heard {
            if state.percent.is_none() && state.charging != Some(true) {
                pass.keep(source, col);
                continue;
            }
            let pid = if variant == Kind::Rapoo {
                RAPOO_MICE
                    .iter()
                    .find(|(_, c, _)| *c == col.product_id)
                    .map_or(col.product_id, |(r, _, _)| *r)
            } else {
                col.product_id
            };
            pass.answered(
                source,
                col,
                Found {
                    key: col.key_for_product(pid),
                    name: model.unwrap_or_else(|| name(variant, &[], col.product_id).into()),
                    kind: device_kind(variant),
                    container: col.container,
                    percent: state.percent,
                    charging: if state.asleep {
                        Some(false)
                    } else {
                        state.charging
                    },
                },
            );
        } else if let Some(col) = cols.first() {
            pass.keep(source, col);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::hid::fake::{collection, FakeHid, Sent};
    #[test]
    fn push_receivers_are_passive_and_use_their_specific_reports() {
        let cols = vec![
            collection(0x1d57, 0xfa60, 2, 0x000a, 1, 1),
            collection(0x1d57, 0xfa65, 0, 0xff00, 1, 2),
            collection(0x38a6, 0x0030, 0, 0xffab, 1, 3),
            collection(0x054c, 0x0d5e, 0, 0xff01, 0x20, 4),
            collection(0x03f0, 0x0ac1, 0, 0xff90, 1, 5),
        ];
        let io = FakeHid::new(cols, |p, s| {
            if *s != Sent::ReadInput {
                return vec![];
            }
            if p.contains("fa60") {
                vec![vec![3, 0x10, 0x40, 2, 7]]
            } else if p.contains("fa65") {
                vec![vec![3, 0x76, 0x41, 3, 68]]
            } else if p.contains("38a6") {
                vec![vec![0xab, 0x47, 0x4d, 0x86, 0, 0, 59, 2]]
            } else if p.contains("054c") {
                vec![vec![0xb0, 0, 0, 71, 8], vec![0xb0, 0, 0, 0x80, 8]]
            } else {
                vec![vec![0xfb, 0x13, 0, 89], vec![0xfb, 9, 1]]
            }
        });
        let r = io.read();
        assert_eq!(r.len(), 5);
        for value in [70, 68, 59, 71, 89] {
            assert!(r
                .iter()
                .any(|r| r.battery == Some(value) && r.charging == Some(true)));
        }
        assert!(io.writes().is_empty());
    }
    #[test]
    fn rejects_wrong_interface_and_unrelated_reports() {
        let cols = vec![
            collection(0x1d57, 0xfa60, 1, 0x000a, 1, 1),
            collection(0x0ecb, 0x2088, 0, 0xff13, 1, 2),
        ];
        let io = FakeHid::new(cols, |_, _| vec![vec![7, 99]]);
        assert!(io.read().is_empty());
        assert_eq!(io.sent.borrow().len(), 1);
    }
}
