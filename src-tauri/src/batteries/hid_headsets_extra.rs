//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429).
//! src/BrimDeck.Core/Brands/{HeadsetPages,SteelSeriesHeadsets,CorsairVoid,LogitechCenturion,AstroA50,
//! AstroA50Gen4,Jabra,Epos,SonyInzone,SonyPulse,LenovoHeadsets,AtkHeadsets,Edifier,Fifine,Moondrop,
//! HyperX,Shinetek,Xiberia,Zhuaudio,AirohaRace}. Copyright the BrimDeck authors; modified for Ridge.

use std::time::{Duration, Instant};

use super::hid::{
    by_device, receive, strip_zero, transact, DeviceKind, Found, HidChannel, HidCollectionInfo,
    HidIo, Pass,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Battery {
    Level(Option<u8>, Option<bool>),
    Sleeping,
}

fn level(value: u8, charging: Option<bool>) -> Option<Battery> {
    (value > 0 && value <= 100).then_some(Battery::Level(Some(value), charging))
}

fn page(col: &HidCollectionInfo, expected: u16) -> bool {
    col.usage_page == expected || col.usage_page == expected.swap_bytes()
}

fn vendor_page(col: &HidCollectionInfo) -> bool {
    col.usage_page >= 0xFF00 || col.usage_page & 0xFF == 0xFF
}

fn interface(col: &HidCollectionInfo, expected: u8) -> bool {
    col.interface().is_none_or(|actual| actual == expected)
}

fn output(
    col: &HidCollectionInfo,
    id: u8,
    min_output: usize,
    min_input: usize,
    undeclared: bool,
) -> bool {
    col.output_len >= min_output
        && col.input_len >= min_input
        && (col.output_ids.contains(&id)
            || (undeclared && col.output_ids.is_empty() && col.input_ids.contains(&id)))
}

fn feature(col: &HidCollectionInfo, id: u8, len: usize) -> bool {
    col.feature_len >= len && col.feature_ids.contains(&id)
}

fn frame(length: usize, prefix: &[u8]) -> Vec<u8> {
    let mut bytes = prefix.to_vec();
    bytes.resize(length.max(bytes.len()), 0);
    bytes
}

fn ask<T>(
    channel: &mut dyn HidChannel,
    request: &[u8],
    timeout_ms: u64,
    zero: bool,
    mut parse: impl FnMut(&[u8]) -> Option<T>,
) -> Option<T> {
    transact(channel, request, Duration::from_millis(timeout_ms), |r| {
        parse(if zero { strip_zero(r) } else { r })
    })
}

fn ask_twice<T>(
    channel: &mut dyn HidChannel,
    request: &[u8],
    timeout_ms: u64,
    zero: bool,
    mut parse: impl FnMut(&[u8]) -> Option<T>,
) -> Option<T> {
    ask(channel, request, timeout_ms, zero, &mut parse)
        .or_else(|| ask(channel, request, timeout_ms, zero, parse))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SteelSeries {
    Arctis1,
    Arctis7Plus,
    Nova5,
    GameBuds,
    Elite,
    Omni,
    ProWireless,
}

fn steelseries(col: &HidCollectionInfo) -> Option<SteelSeries> {
    if col.vendor_id != 0x1038 {
        return None;
    }
    use SteelSeries::*;
    let model = match col.product_id {
        0x12B3 | 0x12B6 | 0x12D7 | 0x12D5 => Arctis1,
        0x220E | 0x2212 | 0x2216 | 0x2236 => Arctis7Plus,
        0x2269 | 0x226D | 0x2232 | 0x2253 => Nova5,
        0x230A | 0x2317 => GameBuds,
        0x2244 => Elite,
        0x2290 => Omni,
        0x1290 => ProWireless,
        _ => return None,
    };
    let takes = match model {
        ProWireless => {
            interface(col, 0) && col.usage_page >= 0xFF00 && output(col, 0x40, 31, 1, false)
        }
        Arctis1 => {
            interface(col, 3)
                && page(col, 0xFF43)
                && col.usage == 0x0202
                && output(col, 6, 2, 4, false)
        }
        Elite | Omni => {
            interface(col, 3) && page(col, 0xFFC0) && col.usage == 1 && output(col, 1, 2, 16, false)
        }
        _ => {
            interface(col, 3) && page(col, 0xFFC0) && col.usage == 1 && output(col, 0, 2, 4, false)
        }
    };
    takes.then_some(model)
}

fn parse_steelseries(model: SteelSeries, r: &[u8]) -> Option<Battery> {
    use SteelSeries::*;
    match model {
        Arctis1 if r.len() >= 4 && r.starts_with(&[6, 0x12]) => {
            if r[2] == 1 {
                Some(Battery::Sleeping)
            } else {
                level(r[3], None)
            }
        }
        Arctis7Plus if r.len() >= 4 && r[0] == 0xB0 => {
            if r[1] == 1 {
                Some(Battery::Sleeping)
            } else if (1..=4).contains(&r[2]) {
                level(r[2] * 25, Some(r[3] == 1))
            } else {
                None
            }
        }
        Nova5 if r.len() >= 5 && r[0] == 0xB0 => {
            if r[1] == 2 {
                Some(Battery::Sleeping)
            } else {
                level(r[3], Some(r[4] == 1))
            }
        }
        GameBuds if r.len() >= 7 && r[0] == 0xB0 => {
            let lowest = (0..2)
                .filter_map(|i| {
                    (r[3 + i] == 3 && (1..=100).contains(&r[5 + i])).then_some(r[5 + i])
                })
                .min();
            if let Some(value) = lowest {
                level(value, None)
            } else if matches!(r[3], 2 | 3) && matches!(r[4], 2 | 3) {
                Some(Battery::Sleeping)
            } else {
                None
            }
        }
        Elite if r.len() >= 16 && r.starts_with(&[1, 0xB0]) => {
            if r[14] == 1 || r[6] == 0 && r[14] != 0 {
                Some(Battery::Sleeping)
            } else {
                level(r[6], Some(r[15] == 2 || r[14] == 2))
            }
        }
        Omni if r.len() >= 16 && r.starts_with(&[1, 0xB0]) => {
            if r[15] == 1 {
                Some(Battery::Sleeping)
            } else if matches!(r[15], 2 | 8) {
                level(r[6], Some(r[15] == 2))
            } else {
                None
            }
        }
        ProWireless if r.first().is_some_and(|&v| v <= 4) => {
            Some(Battery::Level(Some(r[0] * 25), None))
        }
        _ => None,
    }
}

fn read_steelseries(channel: &mut dyn HidChannel, model: SteelSeries) -> Option<Battery> {
    use SteelSeries::*;
    let request = match model {
        Arctis1 => vec![6, 0x12],
        Elite | Omni => frame(64, &[1, 0xB0]),
        ProWireless => {
            let linked = ask(
                channel,
                &frame(31, &[0x41, 0xAA]),
                1000,
                true,
                |r| match r.first() {
                    Some(4) => Some(true),
                    Some(2) => Some(false),
                    _ => None,
                },
            )?;
            if !linked {
                return Some(Battery::Sleeping);
            }
            frame(31, &[0x40, 0xAA])
        }
        _ => vec![0, 0xB0],
    };
    ask_twice(
        channel,
        &request,
        1000,
        !matches!(model, Arctis1 | Elite | Omni),
        |r| parse_steelseries(model, r),
    )
}

const CORSAIR_VOID: &[u16] = &[
    0x0A55, 0x0A0C, 0x0A2B, 0x1B23, 0x1B25, 0x1B27, 0x0A14, 0x0A16, 0x0A1A, 0x0A51, 0x0A75, 0x0A38,
    0x0A4F,
];
const ATK_MODELS: &[(u16, &str)] = &[
    (0x1262, "ATK N9 V2 Ultimate"),
    (0x1261, "ATK N9 V2 Ultimate"),
    (0x12D4, "ATK N9 V2 Pro"),
    (0x12D3, "ATK N9 V2 Pro"),
    (0x12D6, "ATK N9 V2 Ultra"),
    (0x12D5, "ATK N9 V2 Ultra"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Model {
    SteelSeries(SteelSeries),
    CorsairVoid,
    Centurion,
    Astro5,
    Astro4,
    Jabra,
    SonyInzone,
    SonyPulse,
    Lenovo,
    Atk,
    Edifier,
    Fifine,
    Moondrop,
    Epos,
    Airoha,
    Xiberia,
    Zhuaudio,
    ZhuaudioCmedia,
    HyperXMouse,
    Shinetek,
}

fn matching_model(col: &HidCollectionInfo) -> Option<Model> {
    let (vid, pid) = (col.vendor_id, col.product_id);
    if let Some(model) = steelseries(col) {
        return Some(Model::SteelSeries(model));
    }
    Some(match (vid, pid) {
        (0x1B1C, _)
            if CORSAIR_VOID.contains(&pid)
                && page(col, 0xFFC5)
                && col.usage == 1
                && output(col, 0xC9, 2, 5, false) =>
        {
            Model::CorsairVoid
        }
        (0x046D, 0x0AF7)
            if col.usage_page == 0xFFA0 && col.usage == 1 && output(col, 0x51, 64, 64, false) =>
        {
            Model::Centurion
        }
        (0x046D, 0x0B1C)
            if col.usage_page == 0xFF32 && col.usage == 0x74 && output(col, 2, 64, 64, false) =>
        {
            Model::Astro5
        }
        (0x9886, 0x002C)
            if page(col, 0xFF32)
                && col.usage == 0x74
                && interface(col, 6)
                && output(col, 2, 64, 64, false) =>
        {
            Model::Astro4
        }
        (0x0B0E, _)
            if page(col, 0xFF00) && matches!(col.usage, 1 | 5) && output(col, 5, 64, 64, false) =>
        {
            Model::Jabra
        }
        (0x054C, 0x0EBF | 0x0FA8 | 0x0EC2)
            if page(col, 0xFF04)
                && output(col, 2, 64, 64, false)
                && (pid == 0x0EBF && matches!(col.usage, 1 | 2)
                    || pid == 0x0FA8 && col.usage == 1 && interface(col, 5)
                    || pid == 0x0EC2 && col.usage == 1) =>
        {
            Model::SonyInzone
        }
        (0x054C, 0x0ECC | 0x0ED0)
            if col.feature_len == 64
                && col.input_len == 64
                && feature(col, 0xB0, 64)
                && (pid == 0x0ECC
                    && col.usage_page == 0xFF01
                    && col.usage == 0x20
                    && col.output_len == 0
                    || pid == 0x0ED0
                        && col.usage_page == 0xFF13
                        && col.usage == 1
                        && col.output_len == 62
                        && col
                            .product_name
                            .trim()
                            .eq_ignore_ascii_case("PULSE Explore")) =>
        {
            Model::SonyPulse
        }
        (0x17EF, 0xA07D)
            if page(col, 0xFF07)
                && col.usage == 0x222
                && interface(col, 3)
                && col.input_len >= 8
                && feature(col, 0x24, 61) =>
        {
            Model::Lenovo
        }
        (0x373B, _)
            if ATK_MODELS.iter().any(|(id, _)| *id == pid)
                && page(col, 0xFF90)
                && col.usage == 1
                && (22..=64).contains(&col.input_len)
                && output(col, 0x55, 64, 22, true) =>
        {
            Model::Atk
        }
        (0x2D99, 0xE049)
            if page(col, 0xFF14) && col.usage == 1 && output(col, 0x2E, 64, 64, false) =>
        {
            Model::Edifier
        }
        (0x3142, _) if page(col, 0xFF90) && col.usage == 1 && output(col, 0x55, 64, 4, true) => {
            Model::Fifine
        }
        (0x35D8, 0x0133)
            if matches!((col.usage_page, col.usage), (0xC, 1) | (0xFF02, 2))
                && output(col, 0x4B, 4, 10, false)
                && col.input_ids.contains(&0x4B) =>
        {
            Model::Moondrop
        }
        (0x1395, 0x0303 | 0x0101 | 0x0089 | 0x0300 | 0x008A | 0x0301 | 0x009E | 0x0102)
            if vendor_page(col)
                && col.usage == 1
                && col.output_len == 107
                && output(col, 1, 107, 19, false) =>
        {
            Model::Epos
        }
        (0x3329, 0x4B19 | 0x4B18 | 0x4B1A | 0x4B29 | 0x4B28)
        | (0x0ECB, 0x20D9)
        | (0x34F0, 0x3210 | 0x5310)
            if col.usage == 1
                && output(col, 6, 62, 62, false)
                && (col.usage_page == 0xFF13
                    || matches!(pid, 0x4B29 | 0x4B28 | 0x5310) && page(col, 0xFF13))
                && (vid != 0x0ECB || interface(col, 3)) =>
        {
            Model::Airoha
        }
        (0x36F9, _)
            if matches!(col.usage_page, 0xFF90 | 0xFF82)
                && col.usage == 1
                && output(col, 0x55, 64, 64, true) =>
        {
            Model::Xiberia
        }
        (0x3654, 0x5055) if vendor_page(col) && output(col, 0xCD, 64, 16, false) => Model::Zhuaudio,
        (0x20F8, 0xA962 | 0xA963 | 0xA964) | (0x046A, 0x01ED) | (0x4C4A, 0x4255)
            if vendor_page(col) && output(col, 0x55, 64, 4, true) =>
        {
            Model::ZhuaudioCmedia
        }
        (0x0951, 0x1727 | 0x16E1 | 0x16E2)
        | (0x03F0, 0x0F8F | 0x048E | 0x028E | 0x0D97 | 0x0F98)
            if col.usage_page == 0xFF00
                && col.usage == 1
                && output(
                    col,
                    if matches!(pid, 0x0D97 | 0x0F98) {
                        0x50
                    } else {
                        0
                    },
                    2,
                    6,
                    false,
                ) =>
        {
            Model::HyperXMouse
        }
        (
            0x1A2C,
            0xA047 | 0xA071 | 0xA036 | 0xA143 | 0xA128 | 0xA206 | 0xA207 | 0xA208 | 0x9015 | 0x9016
            | 0x9018 | 0x8FFF,
        ) if col.usage_page == 0xFF02
            && col.usage == 2
            && col.input_len == 65
            && col.output_len == 65
            && output(col, 0, 65, 65, false) =>
        {
            Model::Shinetek
        }
        _ => return None,
    })
}

fn parse_jabra(r: &[u8], from: u8) -> Option<Battery> {
    if r.len() < 9 || r[..4] != [5, 0, from, 0x20] || r[4] & 0xC0 != 0xC0 {
        return None;
    }
    if r[5] == 0xFE {
        return (from == 4 && r[6] == 0xF3).then_some(Battery::Sleeping);
    }
    let len = usize::from(r[4] & 0x3F);
    if r[5] != 0x12 || r[6] != 2 || len < 8 || len + 1 > r.len() {
        return None;
    }
    level(r[8], Some(r[7] & 1 != 0))
}

fn inzone_request() -> Vec<u8> {
    let mut r = vec![2, 0x0C, 1, 0, 0xFC, 8, 0x96, 0xC3, 0x41, 4, 1, 2, 0];
    r.push(
        r[6..]
            .iter()
            .fold(0u8, |sum, &value| sum.wrapping_add(value)),
    );
    r
}

fn parse_inzone(r: &[u8], buds: bool) -> Option<Battery> {
    if r.len() < 15
        || r[0] != 2
        || r[2] != 4
        || r[3] != 0xFF
        || r[5..8] != [0, 0x96, 0xC3]
        || r[8] >> 4 != 1
    {
        return None;
    }
    let len = usize::from(r[1]);
    if len < if buds { 18 } else { 14 }
        || len > 62
        || len + 1 >= r.len()
        || r[5..=len].iter().fold(0u8, |sum, &v| sum.wrapping_add(v)) != r[len + 1]
        || r[9] != 4
        || !matches!(r[10], 0x10 | 0xA0)
        || r[11] != 2
        || r[12] != 0
    {
        return None;
    }
    if !buds {
        return if r[14] == 0xFF {
            Some(Battery::Sleeping)
        } else {
            level(r[14], Some(r[13] != 0))
        };
    }
    if [r[14], r[16], r[18]].iter().any(|&v| v > 100 && v != 0xFF) {
        return None;
    }
    let live = [(r[14], r[13]), (r[16], r[15])];
    let mut values = live.into_iter().filter(|(v, _)| *v <= 100);
    let Some((first, charge)) = values.next() else {
        return Some(Battery::Sleeping);
    };
    let (lowest, charging) = values.fold((first, charge == 1), |(lowest, charging), (v, c)| {
        (lowest.min(v), charging || c == 1)
    });
    Some(Battery::Level(Some(lowest), Some(charging)))
}

fn parse_pulse(r: &[u8], case: bool) -> Option<Battery> {
    if r.len() < 64 || !r.starts_with(&[0xB0, 0x50, 1]) || r[29] != 0x11 || r[30] != u8::from(case)
    {
        return None;
    }
    let linked = case || r[39] & 1 != 0;
    let left = linked && r[56] & 0x10 != 0;
    let right = linked && r[56] & 0x20 != 0;
    if !left && !right {
        return Some(Battery::Sleeping);
    }
    let pct = |v: u8| ((u16::from(v) * 100 + 7) / 15) as u8;
    let low =
        (if left { pct(r[55] & 0xF) } else { 100 }).min(if right { pct(r[55] >> 4) } else { 100 });
    level(low, case.then_some(low < 100))
}

fn cmedia(r: &[u8], allow_zero: bool, atk: bool) -> Option<Battery> {
    if r.len() < 4 || r[0] != 0x55 || atk && !(22..=64).contains(&r.len()) {
        return None;
    }
    if r[1] == 0x0A && (!atk || r[2] == 1) {
        return Some(Battery::Sleeping);
    }
    if r[1] != 0x65 {
        return None;
    }
    if r[3] == 0x1A {
        return Some(Battery::Sleeping);
    }
    if !matches!(r[3], 2 | 3 | 4) || r[2] > 100 || r[2] == 0 && !allow_zero {
        return None;
    }
    Some(Battery::Level(Some(r[2]), Some(r[3] == 3)))
}

fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0xFFu8, |mut crc, &byte| {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 7
            } else {
                crc << 1
            };
        }
        crc
    })
}

fn epos_request(target: u16) -> Vec<u8> {
    let payload = [0x12, 0, 3, 0];
    let [lo, hi] = target.to_le_bytes();
    frame(
        107,
        &[
            1,
            0xEB,
            0xFE,
            1,
            0,
            4,
            0,
            lo,
            hi,
            4,
            0,
            crc8(&payload),
            0,
            0x12,
            0,
            3,
            0,
        ],
    )
}

fn parse_epos(r: &[u8], target: u16) -> Option<Battery> {
    if r.len() < 17 || !r.starts_with(&[1, 0xEB, 0xFE]) {
        return None;
    }
    let word = |at: usize| u16::from_le_bytes([r[at], r[at + 1]]);
    let len = usize::from(word(9));
    if len < 4
        || len % 2 != 0
        || 13 + len > r.len()
        || word(11) != u16::from(crc8(&r[13..13 + len]))
        || word(13) != 0x12
        || word(15) != 3
    {
        return None;
    }
    if target == 5 && word(7) == 1 {
        return Some(Battery::Sleeping);
    }
    if word(7) != target - 1 || len != 6 || word(17) > 100 {
        return None;
    }
    Some(Battery::Level(Some(word(17) as u8), None))
}

fn parse_race(r: &[u8], cable: bool) -> Option<Battery> {
    const RESULT: &[u8] = &[5, 0x5D, 5, 0, 0xD6, 0x0C, 0, 0];
    const ACK: &[u8] = &[5, 0x5B, 3, 0, 0xD6, 0x0C];
    if r.len() < 3 || r[0] != 7 || r[2] != 0x80 {
        return None;
    }
    let len = usize::from(r[1]);
    if len < 9 || len > 59 || 3 + len > r.len() {
        return None;
    }
    let mut valid = &r[3..3 + len];
    if let Some(at) = valid.windows(ACK.len()).rposition(|v| v == ACK) {
        let end = at + ACK.len();
        if valid.get(end).is_some_and(|&b| b != 0) {
            return None;
        }
        valid = &valid[end..];
    }
    let pos = valid.windows(RESULT.len()).rposition(|v| v == RESULT)? + RESULT.len();
    level(*valid.get(pos)?, cable.then_some(true))
}

fn race_exchange(
    io: &dyn HidIo,
    channel: &mut dyn HidChannel,
    col: &HidCollectionInfo,
) -> Option<Battery> {
    if col.vendor_id == 0x3329
        && col.product_id != 0x4B1A
        && col
            .product_name
            .trim()
            .to_ascii_lowercase()
            .ends_with("dongle")
    {
        return Some(Battery::Sleeping);
    }
    let mut stale = None;
    for _ in 0..16 {
        let Some(old) = channel.get_input(7, col.input_len) else {
            break;
        };
        if stale.as_ref() == Some(&old) {
            break;
        }
        stale = Some(old);
    }
    if !channel.write(0, &frame(62, &[6, 7, 0x80, 5, 0x5A, 3, 0, 0xD6, 0x0C, 0])) {
        return None;
    }
    let deadline = Instant::now() + Duration::from_secs(1);
    // At most twenty fetches; the real device needs a 50 ms gap, and the fake seam need not sleep.
    for attempt in 0..20 {
        io.sleep(Duration::from_millis(50));
        let last = attempt == 19 || Instant::now() + Duration::from_millis(50) >= deadline;
        if let Some(reply) = channel.get_input(7, col.input_len) {
            if (last || stale.as_ref() != Some(&reply))
                && parse_race(&reply, col.product_id == 0x4B1A).is_some()
            {
                return parse_race(&reply, col.product_id == 0x4B1A);
            }
        }
        if last {
            break;
        }
    }
    None
}

fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0u16, |mut crc, &byte| {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xA001
            } else {
                crc >> 1
            };
        }
        crc
    })
}

fn zhu_dongle(command: u8) -> Vec<u8> {
    let [lo, hi] = crc16(&[1, command]).to_le_bytes();
    frame(64, &[0xCD, 7, 0xAA, 0x5A, 0xCC, lo, hi, 1, command])
}

fn zhu_link(r: &[u8]) -> Option<bool> {
    for at in 1..=3 {
        if at + 7 > r.len() || r[at..at + 2] != [0xAA, 0xCC] {
            continue;
        }
        let len = usize::from(r[at + 3]);
        if !(2..=57).contains(&len) || at + 6 + len > r.len() || r[at + 6] != 2 {
            continue;
        }
        let crc = u16::from_le_bytes([r[at + 4], r[at + 5]]);
        if crc16(&r[at + 6..at + 6 + len]) == crc
            || at + 7 + len <= r.len() && crc16(&r[at + 6..at + 7 + len]) == crc
        {
            return Some(r[at + 7] == 1);
        }
    }
    None
}

fn zhu_battery(r: &[u8]) -> Option<Battery> {
    for at in 1..=3 {
        if at + 5 > r.len() || !matches!(r[at], 0xEE | 0xEA) || r[at + 1] != 0x80 {
            continue;
        }
        let len = usize::from(u16::from_le_bytes([r[at + 3], r[at + 4]]));
        let start = at + 5;
        let end = start + len;
        if !(5..=58).contains(&len) || end > r.len() {
            continue;
        }
        let mut f = start;
        while f + 4 < end {
            if r[f] != 0xFF {
                f += 1;
                continue;
            }
            let n = usize::from(r[f + 2]);
            let close = f + 3 + n;
            if n < 1 || close >= end || r[close] != 0xAA {
                f += 1;
                continue;
            }
            let value = if r[f + 3] == 0xFE && n >= 5 && r[f + 4] == 7 {
                Some(r[f + 5])
            } else if r[f + 3] == 7 && n >= 4 {
                Some(r[f + 4])
            } else {
                None
            };
            if let Some(value) = value {
                return level(value & 0x7F, Some(value & 0x80 != 0));
            }
            f = close + 1;
        }
    }
    None
}

fn parse_shinetek(r: &[u8], receiver: bool, mouse: bool) -> Option<Battery> {
    if r.len() < 7
        || !r.starts_with(&[0xAA, 0x55, 0xCC, 0x33])
        || (!mouse && r[4] != 0x0E)
        || (mouse && receiver && r[4] == 0x0E)
    {
        return None;
    }
    if r[6] == 0 {
        return receiver.then_some(Battery::Sleeping);
    }
    (r[6] <= 3)
        .then(|| level(r[5], Some(matches!(r[6], 1 | 3))))
        .flatten()
}

fn read_shinetek(
    channel: &mut dyn HidChannel,
    col: &HidCollectionInfo,
) -> Option<(Battery, DeviceKind)> {
    let receiver = col.product_id == 0x8FFF;
    let mouse = matches!(col.product_id, 0x9015 | 0x9016 | 0x9018);
    let first = if !mouse {
        ask_twice(
            channel,
            &frame(65, &[0, 0xAA, 0x55, 0xCC, 0x33, 0x0E]),
            800,
            true,
            |r| parse_shinetek(r, receiver, false),
        )
    } else {
        None
    };
    if !receiver && !mouse || matches!(first, Some(Battery::Level(..))) {
        return first.map(|value| (value, DeviceKind::Keyboard));
    }
    let request = if receiver {
        frame(65, &[0, 0xBB, 0xAA, 0x99, 0x88, 9, 0xFD])
    } else {
        frame(65, &[0, 8, 0xFD])
    };
    ask_twice(channel, &request, 800, true, |r| {
        parse_shinetek(r, receiver, true)
    })
    .map(|value| (value, DeviceKind::Mouse))
    .or_else(|| first.map(|value| (value, DeviceKind::Keyboard)))
}

fn read_model(io: &dyn HidIo, col: &HidCollectionInfo, model: Model) -> Option<Battery> {
    let mut channel = io.open(&[col], !matches!(model, Model::SonyPulse))?;
    let ch = channel.as_mut();
    match model {
        Model::SteelSeries(model) => read_steelseries(ch, model),
        Model::CorsairVoid => ask_twice(ch, &[0xC9, 0x64], 500, false, |r| {
            if r.len() < 5 || r[0] != 0x64 || r[3] != 0xB1 {
                return None;
            }
            match r[4] {
                0 => Some(Battery::Sleeping),
                1 | 2 | 4 | 5 => {
                    let p = r[2] & 0x7F;
                    (p <= 100).then_some(Battery::Level(Some(p), Some(matches!(r[4], 4 | 5))))
                }
                _ => None,
            }
        }),
        Model::Centurion => ask_twice(
            ch,
            &frame(64, &[0x51, 8, 0, 3, 0x1A, 0, 3, 0, 4, 0x0A]),
            800,
            false,
            |r| {
                if r.len() >= 7 && r.starts_with(&[0x51, 5]) && r[6] == 0 {
                    return Some(Battery::Sleeping);
                }
                if r.len() >= 13 && r.starts_with(&[0x51, 0x0B]) && r[8] == 4 && r[10] <= 100 {
                    Some(Battery::Level(Some(r[10]), Some(r[12] == 2)))
                } else {
                    None
                }
            },
        ),
        Model::Astro5 => ask_twice(ch, &[2, 0x0C, 3, 0, 6, 0x0C], 1000, false, |r| {
            if r.len() >= 9 && r.starts_with(&[2, 0x0C]) && r[2] > 3 && r[3..5] == [0, 6] {
                level(r[6], Some(r[8] != 0))
            } else {
                None
            }
        }),
        Model::Astro4 => {
            let linked = ask(ch, &frame(64, &[2, 0x54]), 1000, false, |r| {
                (r.len() >= 4 && r.starts_with(&[2, 2])).then(|| r[3] & 2 != 0)
            })?;
            if !linked {
                return Some(Battery::Sleeping);
            }
            ask_twice(ch, &frame(64, &[2, 0x7C]), 1000, false, |r| {
                if r.len() >= 4 && r.starts_with(&[2, 2]) {
                    level(r[3] & 0x7F, Some(r[3] & 0x80 != 0))
                } else {
                    None
                }
            })
        }
        Model::Jabra => {
            let routes = if col.product_id == 0x2519 {
                [8, 4]
            } else {
                [4, 8]
            };
            routes.into_iter().find_map(|from| {
                ask_twice(ch, &[5, from, 0, 0x20, 0x46, 0x12, 2], 800, false, |r| {
                    parse_jabra(r, from)
                })
            })
        }
        Model::SonyInzone => ask_twice(ch, &inzone_request(), 1000, false, |r| {
            parse_inzone(r, col.product_id == 0x0EC2)
        }),
        Model::SonyPulse => parse_pulse(&ch.get_feature(0xB0, 64)?, col.product_id == 0x0ED0),
        Model::Lenovo => {
            ch.flush();
            if !ch.set_feature(&frame(61, &[0x24, 1])) {
                return None;
            }
            receive(ch, Duration::from_secs(1), |r| {
                if r.len() < 8 || !r.starts_with(&[0x27, 1]) {
                    None
                } else if r[2] != 0 {
                    Some(Battery::Sleeping)
                } else {
                    level(r[7], None)
                }
            })
        }
        Model::Atk => ask_twice(ch, &[0x55, 0x65, 1, 0], 1000, false, |r| {
            cmedia(r, true, true)
        }),
        Model::Edifier => ask_twice(ch, &[0x2E, 0xAA, 0xEC, 0xD0, 0, 0, 0x66], 800, false, |r| {
            if r.len() < 8
                || !r.starts_with(&[0x2F, 0xBB, 0xEC, 0xD0, 0, 1])
                || r[1..=6].iter().fold(0u8, |sum, &v| sum.wrapping_add(v)) != r[7]
            {
                return None;
            }
            level(r[6] ^ 0xA5, None)
        }),
        Model::Fifine => ask_twice(ch, &[0x55, 0x65, 1, 0], 1000, false, |r| {
            if r.len() < 4 || r[0] != 0x55 {
                return None;
            }
            if r[1] == 0x0A || r[1] == 0x65 && r[3] == 0x1A {
                return Some(Battery::Sleeping);
            }
            if r[1] != 0x65 || r[3] == 0 {
                return None;
            }
            if r[3] == 4 && r[2] <= 100 {
                level(100, Some(false))
            } else {
                level(r[2], Some(r[3] == 3))
            }
        }),
        Model::Moondrop => ask(
            ch,
            &frame(col.output_len, &[0x4B, 0x80, 0x27, 0]),
            1000,
            false,
            |r| {
                if r.len() < 10
                    || r[0] != 0x4B
                    || r[2] != 0x27
                    || r[3] < 6
                    || usize::from(r[3]) > r.len() - 4
                    || r[8] == 0
                {
                    return None;
                }
                level(r[9], None)
            },
        ),
        Model::Epos => {
            let targets: &[u16] = match col.product_id {
                0x0303 | 0x0089 | 0x0300 | 0x0301 => &[5],
                0x0101 | 0x008A => &[1],
                _ => &[5, 1],
            };
            let mut sleeping = None;
            for &target in targets {
                match ask_twice(ch, &epos_request(target), 1000, false, |r| {
                    parse_epos(r, target)
                }) {
                    Some(Battery::Sleeping) => sleeping = Some(Battery::Sleeping),
                    Some(value) => return Some(value),
                    None => {}
                }
            }
            sleeping
        }
        Model::Airoha => race_exchange(io, ch, col),
        Model::Xiberia => ask_twice(ch, &[0x55, 0x65, 1, 0], 800, false, |r| {
            if r.len() >= 4 && r.starts_with(&[0x55, 0x65, 1]) {
                level(r[3], None)
            } else {
                None
            }
        }),
        Model::Zhuaudio => {
            let linked = ask(ch, &zhu_dongle(2), 1000, false, zhu_link)?;
            if !linked {
                return Some(Battery::Sleeping);
            }
            ask_twice(
                ch,
                &frame(64, &[0xCD, 0xEE, 0x80, 0, 6, 0, 0xFF, 1, 2, 0xFE, 7, 0xAA]),
                1000,
                false,
                zhu_battery,
            )
        }
        Model::ZhuaudioCmedia => ask_twice(ch, &frame(64, &[0x55, 0x65, 1]), 800, false, |r| {
            cmedia(r, false, false)
        }),
        Model::HyperXMouse => {
            let battery2 = matches!(col.product_id, 0x0D97 | 0x0F98);
            if battery2 {
                if col.output_ids.contains(&0x52) {
                    let linked = ask(ch, &[0x52, 1], 500, false, |r| {
                        (r.len() >= 3 && r.starts_with(&[0x53, 1])).then(|| r[2] != 0)
                    })?;
                    if !linked {
                        return Some(Battery::Sleeping);
                    }
                }
                ask_twice(ch, &[0x50, 2], 500, false, |r| {
                    if r.len() >= 4 && r.starts_with(&[0x51, 2]) && (r[3] <= 3 || r[3] == 0xFF) {
                        level(r[2], Some(r[3] == 1))
                    } else {
                        None
                    }
                })
            } else {
                let linked = ask(ch, &frame(65, &[0, 0x46]), 600, true, |r| {
                    if r.len() < 5 || r[0] != 0x46 {
                        None
                    } else {
                        match r[3] {
                            2 => Some(true),
                            1 => Some(r[4] == 1),
                            _ => None,
                        }
                    }
                })?;
                if !linked {
                    return Some(Battery::Sleeping);
                }
                ask_twice(ch, &frame(65, &[0, 0x51]), 600, true, |r| {
                    if r.len() >= 6 && r[0] == 0x51 && r[5] <= 2 {
                        level(r[4], Some(r[5] == 1))
                    } else {
                        None
                    }
                })
            }
        }
        Model::Shinetek => read_shinetek(ch, col).map(|(value, _)| value),
    }
}

fn name_and_kind(model: Model, col: &HidCollectionInfo) -> (String, DeviceKind) {
    use Model::*;
    let fallback = match model {
        SteelSeries(_) => "SteelSeries Headset",
        CorsairVoid => "Corsair Void",
        Centurion => "Logitech PRO X 2 LIGHTSPEED",
        Astro5 => "ASTRO A50 Gen 5",
        Astro4 => "ASTRO A50 Gen 4",
        Jabra => "Jabra",
        SonyInzone => {
            if col.product_id == 0x0EC2 {
                "INZONE Buds"
            } else {
                "Sony INZONE"
            }
        }
        SonyPulse => "PULSE Explore",
        Lenovo => "Lenovo Headset",
        Atk => ATK_MODELS
            .iter()
            .find(|(id, _)| *id == col.product_id)
            .map_or("ATK Headset", |(_, name)| *name),
        Edifier => "EDIFIER",
        Fifine => "FIFINE",
        Moondrop => "MOONDROP GM01 Pro",
        Epos => match col.product_id {
            0x0303 | 0x0101 => "EPOS H3PRO Hybrid",
            0x0089 => "Sennheiser GSP 670",
            0x0300 | 0x008A => "EPOS GSP 670",
            0x009E => "EPOS GTW 270 Hybrid",
            0x0102 => "EPOS H3 Hybrid",
            _ => "EPOS",
        },
        Airoha => match (col.vendor_id, col.product_id) {
            (0x3329, 0x4B29 | 0x4B28) => "Audeze Maxwell 2",
            (0x3329, _) => "Audeze Maxwell",
            (0x0ECB, _) => "AKG N9 Hybrid",
            (0x34F0, 0x5310) => "Skullcandy Crusher PLYR 720",
            _ => "Skullcandy PLYR",
        },
        Xiberia => "XIBERIA",
        Zhuaudio | ZhuaudioCmedia => "ZhuAudio",
        HyperXMouse => match col.product_id {
            0x0D97 | 0x0F98 => "HyperX Pulsefire Haste 2 Wireless",
            0x16E1 | 0x16E2 => "HyperX Pulsefire Dart",
            _ => "HyperX Pulsefire Haste",
        },
        Shinetek => "Shinetek",
    };
    let kind = if model == HyperXMouse {
        DeviceKind::Mouse
    } else if model == Shinetek {
        DeviceKind::Keyboard
    } else {
        DeviceKind::Headphones
    };
    (col.name_or(fallback), kind)
}

pub fn poll(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    for (device_id, device) in by_device(collections, |c| matching_model(c).is_some()) {
        if pass.claimed(&device_id) {
            continue;
        }
        let Some(&first) = device.first() else {
            continue;
        };
        let source = format!("extra-headset:{device_id}");
        if matching_model(first) == Some(Model::Xiberia) && io.process_running("XIBERIA HUB.exe") {
            pass.keep(source, first);
            continue;
        }
        if pass.reuse_if_idle(io, &source, first) { continue; }
        let found = device.iter().find_map(|&col| {
            let model = matching_model(col)?;
            let (name, kind) = name_and_kind(model, col);
            let (answer, kind) = if model == Model::Shinetek {
                let mut ch = io.open(&[col], true)?;
                read_shinetek(ch.as_mut(), col)?
            } else {
                (read_model(io, col, model)?, kind)
            };
            Some((col, name, kind, answer))
        });
        match found {
            Some((col, name, kind, Battery::Level(percent, charging))) => pass.answered(
                source,
                col,
                Found {
                    key: col.key(),
                    name,
                    kind,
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
    use super::*;
    use crate::batteries::hid::fake::{collection, FakeHid, Sent};

    fn device(vid: u16, pid: u16, mi: u8, page: u16, usage: u16, report: u8) -> HidCollectionInfo {
        let mut col = collection(vid, pid, mi, page, usage, 1);
        col.output_ids.insert(report);
        col
    }

    fn answer(
        col: HidCollectionInfo,
        request: Vec<u8>,
        reply: Vec<u8>,
        expected: (u8, Option<bool>),
    ) {
        let io = FakeHid::new(vec![col], move |_, sent| match sent {
            Sent::Write(bytes) if bytes.starts_with(&request) => vec![reply.clone()],
            _ => vec![],
        });
        let list = io.read();
        assert_eq!(list.len(), 1, "{list:?}");
        assert_eq!(
            (list[0].battery, list[0].charging),
            (Some(expected.0), expected.1)
        );
    }

    #[test]
    fn simple_headsets_use_their_own_wire_protocols() {
        answer(
            device(0x1B1C, 0x0A55, 1, 0xFFC5, 1, 0xC9),
            vec![0xC9, 0x64],
            vec![0x64, 0, 62, 0xB1, 4],
            (62, Some(true)),
        );
        let centurion = vec![0x51, 0x0B, 0, 0, 0, 0, 0, 0, 4, 0, 81, 0, 2];
        answer(
            device(0x046D, 0x0AF7, 1, 0xFFA0, 1, 0x51),
            vec![0x51, 8, 0, 3, 0x1A],
            centurion,
            (81, Some(true)),
        );
        answer(
            device(0x046D, 0x0B1C, 1, 0xFF32, 0x74, 2),
            vec![2, 0x0C, 3, 0, 6, 0x0C],
            vec![2, 0x0C, 5, 0, 6, 0, 77, 0, 1],
            (77, Some(true)),
        );
        answer(
            device(0x0B0E, 0x24C7, 1, 0xFF00, 1, 5),
            vec![5, 4, 0, 0x20, 0x46, 0x12, 2],
            vec![5, 0, 4, 0x20, 0xC8, 0x12, 2, 1, 21],
            (21, Some(true)),
        );
        answer(
            device(0x2D99, 0xE049, 1, 0xFF14, 1, 0x2E),
            vec![0x2E, 0xAA, 0xEC, 0xD0, 0, 0, 0x66],
            vec![0x2F, 0xBB, 0xEC, 0xD0, 0, 1, 0x86, 0xFE],
            (35, None),
        );
        answer(
            device(0x3142, 1, 1, 0xFF90, 1, 0x55),
            vec![0x55, 0x65, 1, 0],
            vec![0x55, 0x65, 48, 3],
            (48, Some(true)),
        );
        answer(
            device(0x36F9, 1, 1, 0xFF82, 1, 0x55),
            vec![0x55, 0x65, 1, 0],
            vec![0x55, 0x65, 1, 83],
            (83, None),
        );
        answer(
            device(0x20F8, 0xA962, 1, 0xFF90, 1, 0x55),
            vec![0x55, 0x65, 1],
            vec![0x55, 0x65, 63, 2],
            (63, Some(false)),
        );
        let mut moondrop = device(0x35D8, 0x0133, 1, 0xFF02, 2, 0x4B);
        moondrop.input_ids.insert(0x4B);
        answer(
            moondrop,
            vec![0x4B, 0x80, 0x27, 0],
            vec![0x4B, 0, 0x27, 6, 0, 0, 0, 0, 1, 74],
            (74, None),
        );
        let mut atk = vec![0x55, 0x65, 55, 3];
        atk.resize(64, 0);
        answer(
            device(0x373B, 0x1262, 1, 0xFF90, 1, 0x55),
            vec![0x55, 0x65, 1, 0],
            atk,
            (55, Some(true)),
        );
    }

    #[test]
    fn arctis_and_nova_select_the_correct_vendor_interface() {
        answer(
            device(0x1038, 0x12B3, 3, 0xFF43, 0x0202, 6),
            vec![6, 0x12],
            vec![6, 0x12, 0, 87],
            (87, None),
        );
        answer(
            device(0x1038, 0x220E, 3, 0xFFC0, 1, 0),
            vec![0, 0xB0],
            vec![0, 0xB0, 0, 3, 1],
            (75, Some(true)),
        );
        answer(
            device(0x1038, 0x2269, 3, 0xFFC0, 1, 0),
            vec![0, 0xB0],
            vec![0, 0xB0, 0, 0, 64, 1],
            (64, Some(true)),
        );
        answer(
            device(0x1038, 0x230A, 3, 0xFFC0, 1, 0),
            vec![0, 0xB0],
            vec![0, 0xB0, 0, 0, 3, 3, 78, 65],
            (65, None),
        );
        let mut omni = vec![1, 0xB0];
        omni.resize(16, 0);
        omni[6] = 93;
        omni[15] = 8;
        answer(
            device(0x1038, 0x2290, 3, 0xFFC0, 1, 1),
            vec![1, 0xB0],
            omni,
            (93, Some(false)),
        );
        let wrong = device(0x1038, 0x2269, 0, 0xFF00, 1, 0);
        let io = FakeHid::new(vec![wrong], |_, _| panic!("unsupported interface was read"));
        assert!(io.read().is_empty());
    }

    #[test]
    fn astro_gen4_checks_link_before_asking_battery() {
        let col = device(0x9886, 0x002C, 6, 0xFF32, 0x74, 2);
        let io = FakeHid::new(vec![col.clone()], |_, sent| match sent {
            Sent::Write(r) if r.starts_with(&[2, 0x54]) => vec![vec![2, 2, 0, 2]],
            Sent::Write(r) if r.starts_with(&[2, 0x7C]) => vec![vec![2, 2, 0, 0x80 | 70]],
            _ => vec![],
        });
        assert_eq!(io.read()[0].battery, Some(70));
        let io = FakeHid::new(vec![col], |_, sent| match sent {
            Sent::Write(r) if r.starts_with(&[2, 0x54]) => vec![vec![2, 2, 0, 0]],
            _ => panic!("battery was asked while unlinked"),
        });
        assert!(io.read().is_empty());
    }

    #[test]
    fn sony_and_lenovo_use_the_declared_transport() {
        let mut inzone = vec![
            2, 14, 4, 0xFF, 0, 0, 0x96, 0xC3, 0x10, 4, 0x10, 2, 0, 1, 65, 0,
        ];
        inzone[15] = inzone[5..15]
            .iter()
            .fold(0u8, |sum, &v| sum.wrapping_add(v));
        answer(
            device(0x054C, 0x0EBF, 1, 0xFF04, 2, 2),
            vec![2, 0x0C, 1, 0, 0xFC],
            inzone,
            (65, Some(true)),
        );
        let mut pulse = collection(0x054C, 0x0ECC, 1, 0xFF01, 0x20, 1);
        pulse.output_len = 0;
        pulse.feature_len = 64;
        pulse.feature_ids.insert(0xB0);
        let io = FakeHid::new(vec![pulse], |_, sent| match sent {
            Sent::GetFeature { id: 0xB0, .. } => {
                let mut r = vec![0; 64];
                r[..3].copy_from_slice(&[0xB0, 0x50, 1]);
                r[29] = 0x11;
                r[39] = 1;
                r[55] = 0xDD;
                r[56] = 0x30;
                vec![r]
            }
            _ => panic!("unexpected output"),
        });
        assert_eq!(io.read()[0].battery, Some(87));
        assert!(io.writes().is_empty());
        let mut lenovo = collection(0x17EF, 0xA07D, 3, 0xFF07, 0x222, 1);
        lenovo.feature_ids.insert(0x24);
        let io = FakeHid::new(vec![lenovo], |_, sent| match sent {
            Sent::SetFeature(bytes) if bytes.starts_with(&[0x24, 1]) => {
                vec![vec![0x27, 1, 0, 0, 0, 0, 0, 79]]
            }
            _ => vec![],
        });
        assert_eq!(io.read()[0].battery, Some(79));
    }

    #[test]
    fn epos_and_airoha_validate_their_framed_replies() {
        let mut epos = device(0x1395, 0x0303, 1, 0xFFFF, 1, 1);
        epos.output_len = 107;
        epos.input_len = 107;
        let payload = [0x12, 0, 3, 0, 80, 0];
        let mut reply = vec![1, 0xEB, 0xFE, 1, 0, 0, 0, 4, 0, 6, 0, crc8(&payload), 0];
        reply.extend_from_slice(&payload);
        answer(
            epos,
            vec![1, 0xEB, 0xFE, 1, 0, 4, 0, 5, 0],
            reply,
            (80, None),
        );
        let mut airoha = device(0x3329, 0x4B1A, 1, 0xFF13, 1, 6);
        airoha.input_len = 62;
        airoha.output_len = 62;
        let mut asked = false;
        let io = FakeHid::new(vec![airoha], move |_, sent| match sent {
            Sent::Write(r) if r.starts_with(&[6, 7, 0x80, 5, 0x5A]) => {
                asked = true;
                vec![]
            }
            Sent::GetInput(7) if asked => {
                vec![vec![7, 9, 0x80, 5, 0x5D, 5, 0, 0xD6, 0x0C, 0, 0, 87]]
            }
            _ => vec![],
        });
        assert_eq!(
            (io.read()[0].battery, io.read()[0].charging),
            (Some(87), Some(true))
        );
    }
}
