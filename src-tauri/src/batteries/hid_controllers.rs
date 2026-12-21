//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck), v1.4.2 commit 8a7ba429.
//! src/BrimDeck.Core/DeviceProtocols.cs (PlayStation, Pushes), src/BrimDeck/Native/HidBatteries.cs (ReadPlayStation), and
//! src/BrimDeck.Core/Brands/{Betop,EightBitDo,Flydigi,GameSir,NvidiaShield}.cs.
//! Copyright the BrimDeck authors; modified for Ridge.

use std::time::Duration;

use super::hid::{receive, transact, DeviceKind, Found, HidCollectionInfo, HidIo, Pass};

type Level = (Option<u8>, Option<bool>);

const DUALSENSE: &[u16] = &[0x0ce6, 0x0df2];
const DUALSHOCK: &[u16] = &[0x05c4, 0x09cc, 0x0ba0];
const EIGHT_BIT_DO: &[u16] = &[
    0x6000, 0x6100, 0x6001, 0x6101, 0x6003, 0x6006, 0x6009, 0x6012, 0x202f,
];
const SCRAMBLED: &[u16] = &[
    0x5126, 0x5128, 0x5125, 0x5127, 0x5145, 0x5146, 0x5154, 0x5155, 0x515d, 0x515e, 0x5169, 0x516a,
];
const PLAIN: &[u16] = &[
    0x5158, 0x5159, 0x516f, 0x5170, 0x515b, 0x515c, 0x5163, 0x5164, 0x5165, 0x5166, 0x5133, 0x5134,
    0x5149, 0x514a, 0x5150, 0x5151, 0x5152, 0x5153, 0x512f, 0x5130, 0x515f, 0x5160, 0x516d, 0x516e,
];
const ZEUS_RECEIVER: &[u16] = &[0x500b, 0x5073, 0x5074, 0x5085, 0x5106, 0x5107];
const ZEUS_CABLE: &[u16] = &[0x502f, 0x5076, 0x5077, 0x5084, 0x5104, 0x5105];

pub fn playstation(vendor: u16, product: u16) -> bool {
    vendor == 0x054c && (DUALSENSE.contains(&product) || DUALSHOCK.contains(&product))
}

fn percent(percent: u8, charging: Option<bool>) -> Option<Level> {
    (percent <= 100).then_some((Some(percent), charging))
}

fn sony(product: u16, bluetooth: bool, r: &[u8]) -> Option<Level> {
    let sense = DUALSENSE.contains(&product);
    let (id, length, at) = match (sense, bluetooth) {
        (true, false) => (1, 64, 53),
        (true, true) => (0x31, 78, 54),
        (false, false) => (1, 64, 30),
        (false, true) => (0x11, 78, 32),
    };
    if r.len() < length || r[0] != id {
        return None;
    }
    let level = r[at] & 15;
    let step = (level * 10 + 5).min(100);
    if sense {
        match r[at] >> 4 {
            0 => percent(step, Some(false)),
            1 => percent(step, Some(true)),
            2 => percent(100, Some(false)),
            _ => None,
        }
    } else if r[at] & 0x10 != 0 {
        match level {
            0..=10 => percent(step, Some(true)),
            11 => percent(100, Some(false)),
            _ => None,
        }
    } else {
        (level <= 10).then_some((Some(step), Some(false)))
    }
}

fn flydigi(product: u16, r: &[u8]) -> Option<Level> {
    let at = usize::from(r.first() != Some(&0x5a));
    let r = r.get(at..)?;
    if r.len() < 31 || !r.starts_with(&[0x5a, 0xa5, 1]) || r[5] == 0 {
        return None;
    }
    let tens = product == 0x2502 || [149, 150, 152].contains(&r[5]);
    let (state, step) = (r[11] >> 4, r[11] & 15);
    if state > 2 || step > if tens { 10 } else { 5 } {
        return None;
    }
    percent(
        if state == 2 {
            100
        } else {
            step * if tens { 10 } else { 20 }
        },
        Some(state != 0),
    )
}

fn gamesir_status(r: &[u8]) -> Option<Level> {
    if r.len() < 20 || r[0] != 0 || r[1..7].iter().all(|&b| b == 0) || r[19] == 0 {
        return None;
    }
    if r[19] == 0xff {
        return Some((None, Some(true)));
    }
    percent(r[19], None)
}

fn shield(product: u16, r: &[u8]) -> Option<Level> {
    if !r.starts_with(&[3, 7, 0]) {
        return None;
    }
    if product == 0x7210 {
        return (r.get(5).copied()? <= 5).then(|| (Some(r[5] * 20), None));
    }
    if r.len() < 15 || r[3..15].iter().all(|&b| b == 0) {
        return None;
    }
    percent(r[14], None)
}

const NIBBLES: [u8; 16] = [0, 10, 6, 15, 1, 12, 2, 9, 14, 3, 7, 13, 4, 11, 5, 8];

fn unscramble(b: u8) -> u8 {
    (NIBBLES.iter().position(|&n| n == b >> 4).unwrap_or(0) as u8) << 4 | ((b & 15) ^ 8)
}

fn betop_status(r: &[u8], scrambled: bool) -> Option<Level> {
    if r.len() < 5 || r[0] != 2 {
        return None;
    }
    let decode = |b| if scrambled { unscramble(b) } else { b };
    let state = decode(r[4]);
    let level = decode(r[2]);
    if decode(r[1]) != 0x15 || decode(r[3]) != 0 || level == 0 || (!scrambled && state >> 4 != 5) {
        return None;
    }
    percent(level, Some(state & 15 != 0))
}

fn base_info(r: &[u8], request: &[u8], at: usize) -> Option<Level> {
    if r.len() < 9 || !r.starts_with(request) {
        return None;
    }
    let level = match at {
        0 if r[6] == r[7] || r[7] > 100 => r[6],
        0 if r[6] > 100 => r[7],
        0 => return None,
        at => r[at],
    };
    if level == 0 {
        return None;
    }
    percent(level, None)
}

fn page_is(page: u16, expected: u16) -> bool {
    page == expected || page.swap_bytes() == expected
}

fn betop(c: &HidCollectionInfo, io: &dyn HidIo) -> Option<Level> {
    let p = c.product_id;
    let primary = c.vendor_id == 0x20bc;
    let wait = Duration::from_millis(800);
    if page_is(c.usage_page, 0xff80) && c.usage == 1 && c.input_len >= 5 && (primary || p == 0x5162)
    {
        return ask(io, c, &[2, 0x15], wait, |r| {
            if r.len() < 5 || !r.starts_with(&[2, 0x15]) || r[2] == 0 {
                return None;
            }
            percent(r[2], Some(r[4] & 15 != 0))
        });
    }
    if primary && page_is(c.usage_page, 0xff7a) && c.usage == 1 && c.input_len >= 6 {
        return ask(io, c, &[2, 0x15], wait, |r| {
            if r.len() < 6 || !r.starts_with(&[2, 0x15]) || r[5] == 0 {
                return None;
            }
            percent(r[5], None)
        });
    }
    if !page_is(c.usage_page, 0xff00) {
        return None;
    }
    if primary && (ZEUS_RECEIVER.contains(&p) || ZEUS_CABLE.contains(&p)) {
        if c.usage != 2 || c.input_len != 24 || !c.input_ids.contains(&4) {
            return None;
        }
        return listen(io, c, wait, |r| {
            if r.len() != 24
                || r[0] != 4
                || (![0x500b, 0x502f, 0x5084, 0x5085].contains(&p) && r[23] & 0x80 != 0)
                || (ZEUS_RECEIVER.contains(&p) && r[23] & 0x48 != 0x48)
            {
                return None;
            }
            let v = r[1] & 7;
            if v > 4 || (v == 0 && r[1..].iter().all(|&b| b == 0)) {
                return None;
            }
            percent([0, 50, 80, 100, 100][v as usize], None)
        });
    }
    let name = c.product_name.to_lowercase();
    if c.usage != 3
        || c.input_len < 5
        || p == 0x5191
        || (!primary
            && !SCRAMBLED.contains(&p)
            && !PLAIN.contains(&p)
            && !name.contains("betop")
            && !name.contains("beitong")
            && !name.contains("北通"))
    {
        return None;
    }
    let base = match p {
        0x501b | 0x503b | 0x504c | 0x505b | 0x5064 | 0x5066 | 0x506c => Some(7),
        0x505c | 0x5063 | 0x507e | 0x511b | 0x511c | 0x0719 => Some(6),
        _ => None,
    };
    if p == 0x507f {
        let req = [2, 0x90, 0, 0, 0x10];
        return ask(io, c, &req, wait, |r| base_info(r, &req, 7));
    }
    if let Some(at) = base {
        let req = [2, 0, 0, 0x10];
        if let Some(level) = ask(io, c, &req, wait, |r| base_info(r, &req, at)) {
            return Some(level);
        }
    }
    let modes: &[bool] = if [0x5125, 0x5127].contains(&p) {
        &[true, false]
    } else if SCRAMBLED.contains(&p) {
        &[true]
    } else if PLAIN.contains(&p) {
        &[false]
    } else {
        &[false, true]
    };
    for &scrambled in modes {
        if let Some(level) = ask(
            io,
            c,
            &[2, if scrambled { 0xad } else { 0x15 }],
            wait,
            |r| betop_status(r, scrambled),
        ) {
            return Some(level);
        }
    }
    if base.is_none()
        && !SCRAMBLED.contains(&p)
        && !PLAIN.contains(&p)
        && c.input_len >= 9
        && c.output_len >= 4
    {
        let req = [2, 0, 0, 0x10];
        return ask(io, c, &req, wait, |r| base_info(r, &req, 0));
    }
    None
}

fn ask(
    io: &dyn HidIo,
    c: &HidCollectionInfo,
    request: &[u8],
    wait: Duration,
    parse: impl FnMut(&[u8]) -> Option<Level>,
) -> Option<Level> {
    if c.output_len < request.len() || !c.output_ids.contains(request.first()?) {
        return None;
    }
    let mut channel = io.open(&[c], true)?;
    transact(channel.as_mut(), request, wait, parse)
}

fn listen(
    io: &dyn HidIo,
    c: &HidCollectionInfo,
    wait: Duration,
    parse: impl FnMut(&[u8]) -> Option<Level>,
) -> Option<Level> {
    let mut channel = io.open_input(c)?;
    receive(channel.as_mut(), wait, parse)
}

fn candidate(c: &HidCollectionInfo) -> bool {
    let gamepad = c.usage_page == 1 && [4, 5].contains(&c.usage);
    match c.vendor_id {
        0x054c => playstation(c.vendor_id, c.product_id) && gamepad,
        _ if c.is_bluetooth() => false,
        0x2dc8 => EIGHT_BIT_DO.contains(&c.product_id) && gamepad && c.input_len >= 15,
        0x37d7 => {
            c.product_id != 0x6001
                && [0xffa0, 0xa0ff].contains(&c.usage_page)
                && c.usage == 1
                && c.input_len >= 32
        }
        0x3537 => {
            ([0xff7a, 0x7aff].contains(&c.usage_page)
                && c.usage == 1
                && c.input_len >= 65
                && c.output_len >= 65)
                || ([0xfff0, 0xf0ff].contains(&c.usage_page)
                    && c.usage == 0x40
                    && c.input_len >= if c.product_id == 0x103d { 29 } else { 37 })
        }
        0x0955 => {
            [0x7210, 0x7214].contains(&c.product_id)
                && c.output_ids.contains(&4)
                && c.output_len >= 33
                && !(c.usage_page == 1 && [2, 6].contains(&c.usage))
                && c.usage_page != 0xc
        }
        0x20bc | 0x20dd => [0xff00, 0xff80, 0xff7a]
            .iter()
            .any(|&page| page_is(c.usage_page, page)),
        0x28de => {
            [0x1304, 0x1305].contains(&c.product_id)
                && c.interface().is_some_and(|i| (2..=5).contains(&i))
                && c.usage_page >= 0xff00
        }
        _ => false,
    }
}

fn read(c: &HidCollectionInfo, io: &dyn HidIo) -> Option<Level> {
    let wait = Duration::from_millis(600);
    match c.vendor_id {
        0x054c => listen(io, c, wait, |r| sony(c.product_id, c.is_bluetooth(), r)),
        0x2dc8 => listen(io, c, Duration::from_millis(500), |r| {
            if r.len() < 15 || r[0] != 4 || r[14] & 0x7f == 0 {
                return None;
            }
            percent(r[14] & 0x7f, Some(r[14] & 0x80 != 0))
        }),
        0x37d7 => ask(
            io,
            c,
            &[
                if c.output_ids.contains(&3) { 3 } else { 0 },
                0x5a,
                0xa5,
                1,
                2,
                0,
            ],
            wait,
            |r| flydigi(c.product_id, r),
        ),
        0x3537 if c.usage == 1 => ask(
            io,
            c,
            &[0, 1, 1, 0],
            Duration::from_millis(800),
            gamesir_status,
        ),
        0x3537 => ask(io, c, &[0x0f, 0xf2, 0], wait, |r| {
            let at = if c.product_id == 0x103d { 28 } else { 36 };
            if r.len() <= at || r[0] != 0x12 || r[at] == 0 {
                return None;
            }
            percent(r[at], Some(r[at - 1] & 1 != 0))
        }),
        0x0955 => ask(io, c, &[4, 7, 0], Duration::from_millis(800), |r| {
            shield(c.product_id, r)
        }),
        0x20bc | 0x20dd => betop(c, io),
        0x28de => listen(io, c, wait, |r| {
            if r.len() >= 2 && matches!(r[0], 0x79 | 0x46) && r[1] == 1 {
                return Some((None, None));
            }
            if r.len() < 15 || r[0] != 0x43 || ![1, 2, 4].contains(&r[1]) {
                return None;
            }
            percent(r[2], Some(r[1] == 2))
        }),
        _ => None,
    }
}

/// How long a controller that stops answering keeps its last level: longer than the two minutes between the notice worker's
/// reads (sysevents.rs `BT_POLL_MS`), so one missed answer (its maker's app asking on the same channel, the Steam puck's report
/// falling outside the listening window) neither hides it nor announces a disconnect and a connect.
pub const KEEP_SILENT: Duration = Duration::from_secs(300);

pub fn poll(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    let mut done = std::collections::HashSet::new();
    // Collections that share a key are one device: the first silent one keeps its reading, the others must not replace it.
    let mut silenced = std::collections::HashSet::new();
    for c in collections.iter().filter(|c| candidate(c)) {
        let steam = c.vendor_id == 0x28de;
        let key = if steam {
            format!("{}:slot:{}", c.key(), c.interface().unwrap_or(0))
        } else {
            c.key()
        };
        if done.contains(&key) {
            continue;
        }
        let source = format!("controller:{key}");
        let Some((level, charging)) = read(c, io) else {
            if silenced.insert(key) {
                pass.silent(source, c, Some(KEEP_SILENT));
            }
            continue;
        };
        done.insert(key.clone());
        if level.is_none() && charging.is_none() {
            continue;
        }
        let name = if steam {
            format!("Steam Controller {}", c.interface().unwrap_or(2) - 1)
        } else {
            c.name_or(match c.vendor_id {
                0x054c if DUALSENSE.contains(&c.product_id) => "DualSense Wireless Controller",
                0x054c => "DUALSHOCK 4 Wireless Controller",
                0x2dc8 => "8BitDo Controller",
                0x37d7 => "Flydigi Controller",
                0x3537 => "GameSir Controller",
                0x0955 => "NVIDIA SHIELD Controller",
                _ => "BETOP Controller",
            })
        };
        pass.answered(
            source,
            c,
            Found {
                key,
                name,
                kind: DeviceKind::Controller,
                container: if steam { None } else { c.container },
                percent: level,
                charging,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::hid::fake::{collection, FakeHid, Sent};
    use super::*;

    fn report(id: u8, len: usize, at: usize, value: u8) -> Vec<u8> {
        let mut r = vec![0; len];
        r[0] = id;
        r[at] = value;
        r
    }

    #[test]
    fn sony_and_eightbitdo_listen_without_writes() {
        let sony = collection(0x054c, 0x0ce6, 0, 1, 5, 1);
        let pad = collection(0x2dc8, 0x6009, 0, 1, 5, 2);
        let io = FakeHid::new(vec![sony, pad], |path, sent| {
            match (path.contains("054c"), sent) {
                (true, Sent::ReadInput) => vec![report(1, 64, 53, 0x16)],
                (false, Sent::ReadInput) => vec![report(4, 34, 14, 0x80 | 84)],
                _ => Vec::new(),
            }
        });
        let readings = io.read();
        assert_eq!(readings.len(), 2);
        assert!(readings
            .iter()
            .any(|r| r.battery == Some(65) && r.charging == Some(true)));
        assert!(readings
            .iter()
            .any(|r| r.battery == Some(84) && r.charging == Some(true)));
        assert!(io.writes().is_empty());
    }

    #[test]
    fn controllers_use_their_safe_protocol_requests() {
        let mut f = collection(0x37d7, 0x2502, 0, 0xffa0, 1, 1);
        f.output_ids.insert(3);
        let mut n = collection(0x0955, 0x7214, 0, 0xff00, 1, 2);
        n.output_ids.insert(4);
        let mut g = collection(0x3537, 0x1098, 0, 0xff7a, 1, 3);
        g.input_len = 65;
        g.output_len = 65;
        g.output_ids.insert(0);
        let mut b = collection(0x20bc, 0x5158, 0, 0xff00, 3, 4);
        b.output_ids.insert(2);
        let io = FakeHid::new(vec![f, n, g, b], |_, sent| match sent {
            Sent::Write(r) if r.starts_with(&[3, 0x5a, 0xa5]) => {
                let mut p = vec![0; 32];
                p[..3].copy_from_slice(&[0x5a, 0xa5, 1]);
                p[5] = 149;
                p[11] = 0x18;
                vec![p]
            }
            Sent::Write(r) if r == &[4, 7, 0] => {
                let mut p = report(3, 15, 14, 70);
                p[1] = 7;
                vec![p]
            }
            Sent::Write(r) if r == &[0, 1, 1, 0] => {
                let mut p = report(0, 65, 19, 60);
                p[1] = 5;
                vec![p]
            }
            Sent::Write(r) if r == &[2, 0x15] => vec![vec![2, 0x15, 50, 0, 0x51]],
            _ => Vec::new(),
        });
        let mut levels: Vec<_> = io.read().iter().filter_map(|r| r.battery).collect();
        levels.sort();
        assert_eq!(levels, vec![50, 60, 70, 80]);
    }

    #[test]
    fn steam_receiver_slots_are_separate_and_listen_only() {
        let a = collection(0x28de, 0x1304, 2, 0xff00, 1, 1);
        let b = collection(0x28de, 0x1304, 3, 0xff00, 1, 1);
        let io = FakeHid::new(vec![a, b], |path, sent| {
            if matches!(sent, Sent::ReadInput) {
                let mut r = report(0x43, 15, 2, if path.contains("mi_02") { 40 } else { 80 });
                r[1] = 1;
                vec![r]
            } else {
                Vec::new()
            }
        });
        let readings = io.read();
        assert_eq!(readings.len(), 2);
        assert_ne!(readings[0].key, readings[1].key);
        assert!(readings.iter().all(|r| r.container.is_none()));
        assert!(io.writes().is_empty());
    }

    #[test]
    fn padded_bluetooth_short_reports_are_ignored() {
        assert_eq!(sony(0x0ce6, true, &report(1, 78, 53, 0x15)), None);
        assert_eq!(
            sony(0x0ce6, true, &report(0x31, 78, 54, 0x15)),
            Some((Some(55), Some(true)))
        );
    }
}
