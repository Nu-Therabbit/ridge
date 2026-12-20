//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429).
//! src/BrimDeck.Core/Brands/RazerHeadsets.cs and RazerBlackSharkV3.cs.
//! Copyright the BrimDeck authors; modified for Ridge.

use std::time::Duration;

use super::hid::{
    by_device, transact, DeviceKind, Found, HidChannel, HidCollectionInfo, HidIo, Pass,
};

const VID: u16 = 0x1532;
const BATTERY: u8 = 0x21;
const CHARGE: u8 = 0x2A;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protocol {
    Status2020,
    Pa,
    Barracuda,
    Mtk {
        domain: u8,
        both_pages: bool,
        charging: bool,
    },
    V3x,
    V3 {
        wired: bool,
    },
}

fn model(pid: u16) -> Option<(Protocol, &'static str)> {
    use Protocol::*;
    Some(match pid {
        0x0528 => (Status2020, "Razer BlackShark V2 Pro"),
        0x051C => (Status2020, "Razer Nari"),
        0x0555 | 0x0556 | 0x0583 => (Pa, "Razer BlackShark V2 Pro 2023"),
        0x053A => (Barracuda, "Razer Barracuda Pro"),
        0x056C => (
            Mtk {
                domain: 0x80,
                both_pages: false,
                charging: false,
            },
            "Razer Kraken V4",
        ),
        0x0565 | 0x056E => (
            Mtk {
                domain: if pid == 0x0565 { 0x80 } else { 0 },
                both_pages: false,
                charging: true,
            },
            "Razer BlackShark V2 HyperSpeed",
        ),
        0x0568 | 0x0567 => (
            Mtk {
                domain: if pid == 0x0568 { 0x80 } else { 0 },
                both_pages: true,
                charging: true,
            },
            "Razer Kraken V4 Pro",
        ),
        0x0588 | 0x0587 => (
            Mtk {
                domain: if pid == 0x0588 { 0x80 } else { 0 },
                both_pages: true,
                charging: true,
            },
            "Razer Kraken Kitty V3 Pro",
        ),
        0x057D | 0x0A5B | 0x1021 => (V3x, "Razer BlackShark V3 X HyperSpeed"),
        0x057A | 0x0579 => (
            V3 {
                wired: pid == 0x0579,
            },
            "Razer BlackShark V3",
        ),
        0x0577 | 0x0576 => (
            V3 {
                wired: pid == 0x0576,
            },
            "Razer BlackShark V3 Pro",
        ),
        0x101B | 0x101C => (
            V3 {
                wired: pid == 0x101C,
            },
            "Razer BlackShark V3 Pro for PlayStation",
        ),
        0x0A55 | 0x0A4E => (
            V3 {
                wired: pid == 0x0A4E,
            },
            "Razer BlackShark V3 Pro for Xbox",
        ),
        0x101E | 0x101F => (
            V3 {
                wired: pid == 0x101F,
            },
            "Razer BlackShark V3 for PlayStation",
        ),
        0x0A58 | 0x0A51 => (
            V3 {
                wired: pid == 0x0A51,
            },
            "Razer BlackShark V3 for Xbox",
        ),
        _ => return None,
    })
}

pub fn supported(product: u16) -> bool {
    model(product).is_some()
}

fn takes(col: &HidCollectionInfo) -> Option<(Protocol, &'static str)> {
    if col.vendor_id != VID {
        return None;
    }
    let (protocol, name) = model(col.product_id)?;
    let output = |id| col.output_len >= 64 && col.input_len >= 64 && col.output_ids.contains(&id);
    let feature = |id| col.feature_len >= 64 && col.feature_ids.contains(&id);
    let takes = match protocol {
        Protocol::Status2020 => {
            (col.usage_page == 0xFF00 || col.product_id == 0x051C && col.usage_page == 0x00FF)
                && col.usage == 1
                && feature(0xFF)
        }
        Protocol::Pa => matches!(col.usage_page, 0xFF00 | 0xFF14) && col.usage == 1 && output(2),
        Protocol::Barracuda => col.usage_page == 0xFF00 && col.usage == 0 && output(1),
        Protocol::Mtk { both_pages, .. } => {
            (col.usage_page == 0xFF14 || both_pages && col.usage_page == 0xFF00)
                && col.usage == 1
                && output(2)
        }
        Protocol::V3x => (col.usage_page >= 0xFF00 || col.usage_page & 0xFF == 0xFF) && feature(7),
        Protocol::V3 { .. } => {
            col.usage_page == 0xFF14
                && col.usage == 1
                && col.interface().is_none_or(|i| i == 5)
                && output(2)
        }
    };
    takes.then_some((protocol, name))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Battery {
    Level(Option<u8>, Option<bool>),
    Sleeping,
}

fn level(pct: u8, charging: Option<bool>) -> Option<Battery> {
    (pct > 0 && pct <= 100).then_some(Battery::Level(Some(pct), charging))
}

fn frame(prefix: &[u8]) -> Vec<u8> {
    let mut frame = prefix.to_vec();
    frame.resize(64, 0);
    frame
}
fn xor(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |x, b| x ^ b)
}

fn status_report(r: &[u8]) -> Option<Battery> {
    if r.len() < 15 || !r.starts_with(&[0xFF, 0x0F, 5, 0xFE, 0x12, 4, 0x1F, 8, 5]) {
        return None;
    }
    if r[12] == 0 && r[13] == 0 {
        return Some(Battery::Sleeping);
    }
    if r[11] == 9 {
        return Some(Battery::Level(None, Some(true)));
    }
    level(r[14], None)
}

fn mtk_request(command: u8, domain: u8) -> Vec<u8> {
    let mut bytes = frame(&[2, 0, 0x60, 0, 0, 0, 4, 0, 0, domain, command]);
    bytes[62] = xor(&bytes[..62]);
    bytes
}

fn mtk_answer(r: &[u8], command: u8, domain: u8) -> Option<u8> {
    if r.len() != 64
        || !r.starts_with(&[2, 2])
        || r[2] & 0xE0 != 0x60
        || r[8] != 0x80
        || r[9] != domain && !(domain == 0 && r[9] == 0x80)
        || r[10] != command
        || !matches!(r[11], 1 | 2)
        || !(1..=48).contains(&r[12])
    {
        return None;
    }
    let check = xor(&r[1..62]);
    if check != r[62] && check ^ r[0] != r[62] {
        return None;
    }
    Some(r[13])
}

fn v3_answer(r: &[u8]) -> Option<Battery> {
    if r.len() < 63
        || !r.starts_with(&[2, 2, 0x60])
        || r[10] != BATTERY
        || !matches!(r[11], 1 | 2)
        || r[12] < 1
    {
        return None;
    }
    let check = xor(&r[1..62]);
    if check != r[62] && check ^ r[0] != r[62] {
        return None;
    }
    level(r[13], None)
}

fn pa_frame(barracuda: bool, command: u8) -> Vec<u8> {
    if barracuda {
        frame(&[1, 0x80, 8, 0x50, 0x41, 8, 8, 3, command])
    } else {
        frame(&[2, 0x80, 8, 0, 0, 0x50, 0x41, 8, 0, 3, command])
    }
}
fn remote(barracuda: bool, on: bool) -> Vec<u8> {
    if barracuda {
        frame(&[1, 0x80, 7, 0x50, 0x41, 0x0E, 8, 2, 0xE1, u8::from(on)])
    } else {
        frame(&[2, 0x80, 7, 0, 0, 0x50, 0x41, 0x0E, 0, 2, 0xE1, u8::from(on)])
    }
}
fn pa_answer(r: &[u8], barracuda: bool, command: u8) -> Option<u8> {
    if barracuda {
        (r.len() >= 17
            && r[0] == 1
            && r[3..5] == [0x50, 0x49]
            && r[13] == command
            && matches!(r[14], 1 | 2)
            && (1..=32).contains(&r[15]))
        .then(|| r[16])
    } else {
        (r.len() >= 16
            && r[0] == 2
            && r[2..4] == [0x50, 0x49]
            && r[12] == command
            && r[13] == 1
            && r[14] >= 1)
            .then(|| r[15])
    }
}

fn ask<T>(
    ch: &mut dyn HidChannel,
    request: &[u8],
    timeout: u64,
    mut parse: impl FnMut(&[u8]) -> Option<T>,
) -> Option<T> {
    transact(ch, request, Duration::from_millis(timeout), &mut parse)
        .or_else(|| transact(ch, request, Duration::from_millis(timeout), parse))
}

fn read(io: &dyn HidIo, col: &HidCollectionInfo, protocol: Protocol) -> Option<Battery> {
    let mut channel = io.open(
        &[col],
        !matches!(protocol, Protocol::Status2020 | Protocol::V3x),
    )?;
    let ch = channel.as_mut();
    match protocol {
        Protocol::Status2020 => {
            let request = frame(&[0xFF, 0x0A, 0, 0xFD, 4, 0x12, 0xF1, 2, 5]);
            let mut stale = 0;
            for _ in 0..2 {
                if !ch.set_feature(&request) {
                    return None;
                }
                io.sleep(Duration::from_millis(150));
                if let Some(r) = ch.get_feature(0xFF, col.feature_len.max(64)) {
                    if let Some(value) = status_report(&r) {
                        return Some(value);
                    }
                    if r.len() >= 15 && r.starts_with(&[0xFF, 1, 0, 0xFE, 0x12, 4, 0x1F, 8, 5]) {
                        stale += 1;
                    }
                }
            }
            (stale == 2).then_some(Battery::Sleeping)
        }
        Protocol::Pa | Protocol::Barracuda => {
            let barracuda = protocol == Protocol::Barracuda;
            let gap = Duration::from_millis(if barracuda { 50 } else { 35 });
            let timeout = if barracuda { 900 } else { 700 };
            // Restore the headset's remote-mode switch even when the battery answer is unavailable.
            let result = (|| {
                for _ in 0..if barracuda { 1 } else { 2 } {
                    if !ch.write(0, &remote(barracuda, true)) {
                        return None;
                    }
                    io.sleep(gap);
                }
                let p = ask(ch, &pa_frame(barracuda, BATTERY), timeout, |r| {
                    pa_answer(r, barracuda, BATTERY).filter(|p| (1..=100).contains(p))
                })?;
                let charging = ask(ch, &pa_frame(barracuda, CHARGE), timeout, |r| {
                    pa_answer(r, barracuda, CHARGE).map(|v| v != 0)
                });
                level(p, charging)
            })();
            let _ = ch.write(0, &remote(barracuda, false));
            io.sleep(gap);
            result
        }
        Protocol::Mtk {
            domain, charging, ..
        } => {
            let p = ask(ch, &mtk_request(BATTERY, domain), 1000, |r| {
                mtk_answer(r, BATTERY, domain).filter(|p| (1..=100).contains(p))
            })?;
            let charging = charging
                .then(|| {
                    ask(ch, &mtk_request(CHARGE, domain), 1000, |r| {
                        mtk_answer(r, CHARGE, domain).map(|v| v != 0)
                    })
                })
                .flatten();
            level(p, charging)
        }
        Protocol::V3x => {
            let mut request = frame(&[7, 0, 3, 0, 0, 0, 2, 7, 0x80, 0]);
            request[62] = xor(&request[3..61]);
            for _ in 0..2 {
                if !ch.set_feature(&request) {
                    return None;
                }
                io.sleep(Duration::from_millis(50));
                if let Some(r) = ch.get_feature(7, 64) {
                    if r.len() >= 63
                        && r[0] == 7
                        && r[6..9] == [2, 7, 0x80]
                        && xor(&r[3..61]) == r[62]
                    {
                        if let Some(value) = level(r[10], None) {
                            return Some(value);
                        }
                    }
                }
            }
            None
        }
        Protocol::V3 { wired } => {
            if wired {
                if let Some(value) = transact(
                    ch,
                    &mtk_request(BATTERY, 0),
                    Duration::from_secs(1),
                    v3_answer,
                ) {
                    return Some(value);
                }
            }
            for (command, domain) in [(2, 0), (CHARGE, 0), (CHARGE, 0x80)] {
                if !ch.write(0, &mtk_request(command, domain)) {
                    return None;
                }
                io.sleep(Duration::from_millis(50));
            }
            transact(
                ch,
                &mtk_request(BATTERY, 0x80),
                Duration::from_secs(1),
                v3_answer,
            )
        }
    }
}

pub fn poll(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    for (device_id, device) in by_device(collections, |c| takes(c).is_some()) {
        if pass.claimed(&device_id) {
            continue;
        }
        let Some(&first) = device.first() else {
            continue;
        };
        let source = format!("razer-headset:{device_id}");
        if pass.reuse_if_idle(io, &source, first) { continue; }
        if takes(first).is_some_and(|(protocol, _)| matches!(protocol, Protocol::V3 { .. }))
            && pass.asked_within(&source, Duration::from_secs(300))
        {
            pass.keep(source, first);
            continue;
        }
        let value = device.iter().find_map(|&col| {
            let (protocol, name) = takes(col)?;
            Some((col, name, read(io, col, protocol)?))
        });
        match value {
            Some((col, name, Battery::Level(percent, charging))) => pass.answered(
                source,
                col,
                Found {
                    key: col.key(),
                    name: col.name_or(name),
                    kind: DeviceKind::Headphones,
                    container: col.container,
                    percent,
                    charging,
                },
            ),
            _ => pass.silent(source, first, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::hid::fake::{collection, FakeHid, Sent};
    use super::*;

    #[test]
    fn blackshark_status_feature_is_read_without_sending_output_reports() {
        let mut col = collection(VID, 0x0528, 0, 0xFF00, 1, 1);
        col.feature_len = 64;
        col.feature_ids.insert(0xFF);
        let io = FakeHid::new(vec![col], |_, sent| match sent {
            Sent::GetFeature { id: 0xFF, .. } => vec![frame(&[
                0xFF, 0x0F, 5, 0xFE, 0x12, 4, 0x1F, 8, 5, 0, 0, 0, 0x0E, 0x10, 73,
            ])],
            _ => vec![],
        });
        let list = io.read();
        assert_eq!(list[0].battery, Some(73));
        assert!(io
            .sent
            .borrow()
            .iter()
            .any(|(_, sent)| matches!(sent,Sent::SetFeature(v)if v.starts_with(&[0xFF,0x0A]))));
        assert!(!io
            .sent
            .borrow()
            .iter()
            .any(|(_, sent)| matches!(sent, Sent::Write(_))));
    }

    #[test]
    fn mtk_headset_checks_checksum_and_reports_charging() {
        let mut col = collection(VID, 0x0565, 1, 0xFF14, 1, 1);
        col.output_ids.insert(2);
        let io = FakeHid::new(vec![col], |_, sent| match sent {
            Sent::Write(m) if m[10] == BATTERY || m[10] == CHARGE => {
                assert_eq!(m[62], xor(&m[..62]));
                let mut r = frame(&[2, 2, 0x60, 0, 0, 0, 0, 0, 0x80, 0x80, m[10], 1, 1]);
                r[13] = if m[10] == BATTERY { 85 } else { 1 };
                r[62] = xor(&r[1..62]);
                vec![r]
            }
            _ => vec![],
        });
        let list = io.read();
        assert_eq!((list[0].battery, list[0].charging), (Some(85), Some(true)));
    }
}
