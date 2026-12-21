//! Ported from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck), v1.4.2 commit 8a7ba429,
//! src/BrimDeck.Core/BrandFamilies.cs and the named files under src/BrimDeck.Core/Brands/.
//! Copyright the BrimDeck authors; modified for Ridge.

use std::time::Duration;

use super::hid::{
    by_device, receive, strip_zero, DeviceKind, Found, HidChannel, HidCollectionInfo, HidIo, Pass,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reading {
    percent: Option<u8>,
    charging: bool,
    asleep: bool,
}

fn level(percent: u8, charging: bool) -> Option<Reading> {
    (1..=100).contains(&percent).then_some(Reading {
        percent: Some(percent),
        charging,
        asleep: false,
    })
}

fn charging() -> Option<Reading> {
    Some(Reading {
        percent: None,
        charging: true,
        asleep: false,
    })
}

fn asleep() -> Option<Reading> {
    Some(Reading {
        percent: None,
        charging: false,
        asleep: true,
    })
}

#[derive(Clone, Copy)]
enum Transport {
    Output,
    Feature,
    FeatureListen,
    Listen,
    FeatureGet,
    InputGet,
}

type Parser = Box<dyn Fn(&[u8]) -> Option<Reading>>;
type Conversation = Box<dyn Fn(&mut dyn HidChannel, &HidCollectionInfo) -> Option<Reading>>;

struct Way {
    transport: Transport,
    request: Vec<u8>,
    parse: Parser,
    timeout: u64,
    gap: u64,
    attempts: usize,
    feature_len: Option<usize>,
    strip_zero: bool,
    before: Vec<Vec<u8>>,
    after: Vec<Vec<u8>>,
    gate: Option<(Vec<u8>, Box<dyn Fn(&[u8]) -> Option<bool>>)>,
    then: Option<(Vec<u8>, Box<dyn Fn(&[u8]) -> Option<bool>>)>,
    undeclared: bool,
    converse: Option<Conversation>,
}

impl Way {
    fn new(
        transport: Transport,
        request: Vec<u8>,
        parse: impl Fn(&[u8]) -> Option<Reading> + 'static,
    ) -> Self {
        Self {
            transport,
            request,
            parse: Box::new(parse),
            timeout: 600,
            gap: 30,
            attempts: 2,
            feature_len: None,
            strip_zero: false,
            before: Vec::new(),
            after: Vec::new(),
            gate: None,
            then: None,
            undeclared: false,
            converse: None,
        }
    }

    fn timed(mut self, timeout: u64) -> Self {
        self.timeout = timeout;
        self
    }
    fn gap(mut self, gap: u64) -> Self {
        self.gap = gap;
        self
    }
    fn attempts(mut self, attempts: usize) -> Self {
        self.attempts = attempts;
        self
    }
    fn feature_len(mut self, len: usize) -> Self {
        self.feature_len = Some(len);
        self
    }
    fn strip(mut self) -> Self {
        self.strip_zero = true;
        self
    }
    fn before(mut self, frames: Vec<Vec<u8>>) -> Self {
        self.before = frames;
        self
    }
    fn after(mut self, frames: Vec<Vec<u8>>) -> Self {
        self.after = frames;
        self
    }
    fn gate(mut self, request: Vec<u8>, parse: impl Fn(&[u8]) -> Option<bool> + 'static) -> Self {
        self.gate = Some((request, Box::new(parse)));
        self
    }
    fn then(mut self, request: Vec<u8>, parse: impl Fn(&[u8]) -> Option<bool> + 'static) -> Self {
        self.then = Some((request, Box::new(parse)));
        self
    }
    fn undeclared(mut self) -> Self {
        self.undeclared = true;
        self
    }
    fn converse(
        mut self,
        converse: impl Fn(&mut dyn HidChannel, &HidCollectionInfo) -> Option<Reading> + 'static,
    ) -> Self {
        self.converse = Some(Box::new(converse));
        self
    }

    fn declared(&self, col: &HidCollectionInfo) -> bool {
        let id = self.request.first().copied().unwrap_or(0);
        match self.transport {
            Transport::Output => {
                col.output_ids.contains(&id)
                    || (self.undeclared
                        && col.output_ids.is_empty()
                        && col.input_ids.contains(&id)
                        && col.output_len >= self.request.len())
            }
            Transport::Feature | Transport::FeatureListen | Transport::FeatureGet => {
                col.feature_ids.contains(&id)
            }
            Transport::Listen => col.input_len > 0,
            Transport::InputGet => col.input_ids.contains(&id),
        }
    }

    fn send(&self, channel: &mut dyn HidChannel, request: &[u8]) -> bool {
        match self.transport {
            Transport::Feature | Transport::FeatureListen => channel.set_feature(request),
            Transport::Output => channel.write(0, request),
            _ => false,
        }
    }

    fn exchange<T>(
        &self,
        io: &dyn HidIo,
        channel: &mut dyn HidChannel,
        col: &HidCollectionInfo,
        request: &[u8],
        parse: &dyn Fn(&[u8]) -> Option<T>,
    ) -> Option<T> {
        let parse = |r: &[u8]| parse(if self.strip_zero { strip_zero(r) } else { r });
        match self.transport {
            Transport::Feature | Transport::FeatureGet => {
                if matches!(self.transport, Transport::Feature) {
                    if !self.send(channel, request) {
                        return None;
                    }
                    io.sleep(Duration::from_millis(self.gap));
                }
                let report = channel.get_feature(
                    *request.first()?,
                    self.feature_len
                        .unwrap_or(col.feature_len.max(request.len())),
                )?;
                parse(&report)
            }
            Transport::InputGet => {
                parse(&channel.get_input(*request.first()?, col.input_len.max(3))?)
            }
            Transport::Listen => receive(channel, Duration::from_millis(self.timeout), parse),
            Transport::Output | Transport::FeatureListen => {
                channel.flush();
                if !self.send(channel, request) {
                    return None;
                }
                receive(channel, Duration::from_millis(self.timeout), parse)
            }
        }
    }

    fn read(&self, io: &dyn HidIo, col: &HidCollectionInfo) -> Option<Reading> {
        if !self.declared(col) {
            return None;
        }
        let mut channel = match self.transport {
            Transport::Listen => io.open_input(col)?,
            Transport::FeatureGet | Transport::InputGet | Transport::Feature => {
                io.open(&[col], false)?
            }
            _ => io.open(&[col], true)?,
        };
        let result = (|| {
            if let Some(converse) = &self.converse {
                channel.flush();
                return converse(channel.as_mut(), col);
            }
            for frame in &self.before {
                if !self.send(channel.as_mut(), frame) {
                    return None;
                }
                io.sleep(Duration::from_millis(self.gap));
            }
            if let Some((request, parse)) = &self.gate {
                let linked = (0..self.attempts).find_map(|_| {
                    self.exchange(io, channel.as_mut(), col, request, parse.as_ref())
                })?;
                if !linked {
                    return asleep();
                }
            }
            let mut reading = (0..self.attempts).find_map(|_| {
                self.exchange(
                    io,
                    channel.as_mut(),
                    col,
                    &self.request,
                    self.parse.as_ref(),
                )
            })?;
            if !reading.asleep {
                if let Some((request, parse)) = &self.then {
                    if let Some(charging) =
                        self.exchange(io, channel.as_mut(), col, request, parse.as_ref())
                    {
                        reading.charging |= charging;
                    }
                }
            }
            Some(reading)
        })();
        for frame in &self.after {
            let _ = self.send(channel.as_mut(), frame);
        }
        result
    }
}

struct Family {
    name: &'static str,
    kind: DeviceKind,
    ways: Vec<Way>,
}
fn family(name: &'static str, kind: DeviceKind, ways: Vec<Way>) -> Family {
    Family { name, kind, ways }
}
fn mouse(name: &'static str, ways: Vec<Way>) -> Family {
    family(name, DeviceKind::Mouse, ways)
}
fn keyboard(name: &'static str, ways: Vec<Way>) -> Family {
    family(name, DeviceKind::Keyboard, ways)
}
fn headset(name: &'static str, ways: Vec<Way>) -> Family {
    family(name, DeviceKind::Headphones, ways)
}
fn frame(len: usize, head: &[u8]) -> Vec<u8> {
    let mut result = vec![0; len.max(head.len())];
    result[..head.len()].copy_from_slice(head);
    result
}
fn swap_matches(actual: u16, expected: u16) -> bool {
    actual == expected || actual == expected.swap_bytes()
}
fn collection(col: &HidCollectionInfo, page: u16, usage: u16) -> bool {
    swap_matches(col.usage_page, page) && swap_matches(col.usage, usage)
}
fn vendor_page(col: &HidCollectionInfo) -> bool {
    col.usage_page >= 0xFF00 || col.usage_page & 0xFF == 0xFF
}
fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().copied().fold(0, u8::wrapping_add)
}

fn extra_family(c: &HidCollectionInfo) -> Option<Family> {
    use Transport::*;
    let v = c.vendor_id;
    let p = c.product_id;
    let (input, output, feature) = (c.input_len, c.output_len, c.feature_len);
    let mi = c.interface();
    let name = c.product_name.trim();
    let lower = name.to_ascii_lowercase();
    if matches!(v, 0x004C | 0x05AC) && c.input_ids.contains(&0x90) && input >= 3 {
        let (name, kind) = match p {
            0x0265 | 0x0324 => ("Magic Trackpad", DeviceKind::Mouse),
            0x0269 | 0x0323 => ("Magic Mouse", DeviceKind::Mouse),
            0x0267 | 0x026C | 0x029C | 0x029A | 0x029F | 0x0320 | 0x0321 | 0x0322 => {
                ("Magic Keyboard", DeviceKind::Keyboard)
            }
            _ => return None,
        };
        return Some(family(
            name,
            kind,
            vec![Way::new(InputGet, vec![0x90], |r| {
                (r.len() >= 3 && r[0] == 0x90 && r[2] <= 100).then(|| Reading {
                    percent: Some(r[2]),
                    charging: r[1] & 2 != 0,
                    asleep: false,
                })
            })],
        ));
    }
    // Alienware.cs
    if (v, p) == (0x413C, 0x211D)
        && swap_matches(c.usage_page, 0xFF00)
        && c.usage == 1
        && mi == Some(1)
        && feature == 65
        && input >= 5
    {
        return Some(keyboard(
            "Alienware Pro Wireless",
            vec![Way::new(FeatureListen, frame(65, &[0, 0x0E, 0xA1]), |r| {
                if r.len() >= 4 && r[..2] == [0x0E, 0xA1] {
                    level(r[2], r[3] == 4)
                } else {
                    None
                }
            })
            .timed(800)
            .strip()],
        ));
    }
    // Glorious.cs and Vancer.cs, using MouseShapes.cs.
    let glorious = match p {
        0x2022 => "Glorious Model O Wireless",
        0x2023 => "Glorious Model D Wireless",
        0x201B | 0x2035 => "Glorious Model O 2 PRO 4K/8K",
        0x201C | 0x2036 => "Glorious Model D 2 PRO 4K/8K",
        _ => "",
    };
    if (v == 0x258A
        && !glorious.is_empty()
        && (collection(c, 0xFFFF, 0) || collection(c, 0xFFFF, 1) || collection(c, 0xFFA0, 1))
        || v == 0x373E && [0x0066, 0x0067].contains(&p) && collection(c, 0xFFFF, 0))
        && feature == 65
    {
        return Some(mouse(
            if v == 0x258A {
                glorious
            } else {
                "Vancer Akitsu"
            },
            vec![
                Way::new(Feature, frame(65, &[0, 0, 0, 2, 2, 0, 0x83]), battery83)
                    .gap(100)
                    .feature_len(65),
            ],
        ));
    }
    // LingbaoM1Pro.cs
    if (v, p) == (0x088D, 0x052F)
        && collection(c, 0xFF00, 1)
        && feature == 33
        && matches!(mi, None | Some(1))
        && lower == "wireless-receiver"
    {
        return Some(mouse(
            "LINGBAO M1 Pro",
            vec![Way::new(FeatureGet, vec![0x0F], |r| {
                if r.len() >= 20
                    && r[0] == 0x0F
                    && &r[7..11] == b"M536"
                    && &r[13..15] == b"LX"
                    && r[19] == 0
                {
                    level(r[18], false)
                } else {
                    None
                }
            })
            .feature_len(33)
            .attempts(1)],
        ));
    }
    // VgnDragonfly3Se.cs
    if (v, p) == (0x391D, 0x1A01) && collection(c, 0xFF01, 0x0010) && input == 65 && output == 65 {
        return Some(mouse(
            "VGN Dragonfly3 SE",
            vec![Way::new(Output, frame(65, &[0, 0x55, 0x30]), |r| {
                if r.len() >= 10 && r[1] == 0x30 && r[9] != 1 {
                    level(r[8], false)
                } else {
                    None
                }
            })
            .timed(700)
            .strip()],
        ));
    }
    // Pulsar.cs
    if v == 0x3710
        && [0x5403, 0x3402].contains(&p)
        && mi == Some(3)
        && collection(c, 0xFFFF, 1)
        && feature == 65
    {
        let mut req = frame(65, &[0, 0, 8, 0x81, 1]);
        req[63] = 0x8A;
        return Some(mouse(
            "Pulsar X2 V3 Mini",
            vec![Way::new(Feature, req, move |r| {
                if r.len() >= 8 && r[..5] == [0, 1, 8, 0x81, 1] {
                    level(r[7], p == 0x3402)
                } else {
                    None
                }
            })
            .gap(50)
            .feature_len(65)],
        ));
    }
    // Urx.cs
    if (v, p) == (0x36B0, 0x3002)
        && lower.contains("urx")
        && swap_matches(c.usage_page, 0xFF60)
        && c.usage == 0x61
        && mi == Some(1)
        && input == 33
        && output == 33
    {
        return Some(keyboard(
            "URX Core75",
            vec![Way::new(Output, frame(33, &[0, 8, 0, 7]), |r| {
                if r.len() >= 4 && r[..3] == [8, 0, 7] {
                    level(r[3], false)
                } else {
                    None
                }
            })
            .timed(800)
            .strip()],
        ));
    }
    // Incott.cs
    if v == 0x093A && [0x522C, 0x622C].contains(&p) && collection(c, 0xFF05, 1) && input >= 3 {
        return Some(mouse(
            "Incott",
            vec![Way::new(Listen, vec![], |r| {
                if r.len() >= 3 && r[0] == 9 && r.iter().skip(8).all(|&b| b == 0) {
                    level(r[1] & 0x7F, r[1] & 0x80 != 0)
                } else {
                    None
                }
            })
            .attempts(1)],
        ));
    }
    if (v, p) == (0x05AC, 0x024F)
        && swap_matches(c.usage_page, 0xFFB5)
        && c.usage == 1
        && input == 8
        && output == 8
    {
        // Gs3104T.cs (one read per poll).
        return Some(keyboard(
            "GS3104T (2.4G)",
            vec![Way::new(Output, frame(8, &[0xB5, 1]), |r| {
                if r.len() >= 8 && r[..2] == [0xB5, 1] {
                    level(r[3], false)
                } else {
                    None
                }
            })
            .timed(1000)
            .attempts(1)],
        ));
    }
    if (v, p) == (0x05AC, 0x024F)
        && swap_matches(c.usage_page, 0xFF02)
        && c.usage == 2
        && mi == Some(1)
        && output == 17
        && input >= 17
        && lower == "2.4g wireless receiver"
    {
        // Lofree.cs
        return Some(keyboard(
            "Lofree Flow Lite84",
            vec![Way::new(Output, lofree_request(4), |r| {
                if lofree_reply(r, 4) {
                    level(r[6], r[7] == 1)
                } else {
                    None
                }
            })
            .gate(lofree_request(3), |r| {
                if !lofree_reply(r, 3) || r[..17] == lofree_request(3) {
                    return None;
                }
                match r[6] {
                    0 => Some(false),
                    1 => Some(true),
                    _ => None,
                }
            })
            .timed(800)],
        ));
    }
    if v == 0x258A
        && [0x01BB, 0x0233].contains(&p)
        && c.usage_page == 0xFF02
        && c.usage == 2
        && input == 20
        && output == 20
    {
        // RkKeyboard.cs
        return Some(keyboard(
            "RK R98Pro V2",
            vec![Way::new(Output, rk_request(0x4A), |r| {
                if rk_valid(r, 0x4A, 2) {
                    level(r[5], false)
                } else {
                    None
                }
            })
            .gate(rk_request(5), |r| {
                (rk_valid(r, 5, 6) && r[5..11] == [0x0A, 0, 0, 0, 0, 0x46]).then_some(true)
            })
            .timed(1000)],
        ));
    }
    if v == 0x361D && p != 0x0102 && collection(c, 0xFF00, 1) && input >= 7 {
        // Finalmouse.cs: status first and voltage as a fallback.
        return Some(mouse(
            if p == 0x0100 {
                "Finalmouse UltralightX"
            } else {
                "Finalmouse"
            },
            vec![
                Way::new(Output, vec![4, 2, 0x80 | 38, 0], |r| {
                    level(*finalmouse_payload(r, 38)?.first()?, false)
                })
                .timed(500)
                .attempts(1),
                Way::new(Output, vec![4, 2, 0x80 | 5, 0], |r| {
                    let b = finalmouse_payload(r, 5)?;
                    let mv = u16::from_le_bytes([*b.first()?, *b.get(1)?]);
                    if !(2500..=4600).contains(&mv) {
                        return None;
                    }
                    level(finalmouse_voltage(mv), false)
                })
                .timed(500),
            ],
        ));
    }
    if v == 0x395A
        && [0x000E, 0x000B, 0x000C, 0x0006].contains(&p)
        && collection(c, 0xFF00, 2)
        && input == 64
        && output == 64
    {
        // Scyrox.cs
        return Some(mouse(
            if p == 6 {
                "Scyrox V12M"
            } else {
                "Scyrox V6S / V8S"
            },
            vec![if p == 6 {
                Way::new(Output, scyrox_request(&[1]), |r| {
                    if r.len() >= 64
                        && r[..2] == [8, 1]
                        && r[3] != 0
                        && r[4] == r[5]
                        && r[4] <= 3
                        && (1..=5).contains(&r[7])
                        && r[62] != 1
                    {
                        level(r[20], false)
                    } else {
                        None
                    }
                })
            } else {
                Way::new(Output, scyrox_request(&[0x2E, 0, 3]), |r| {
                    if r.len() < 64
                        || r[..2] != [8, 0x2E]
                        || sum(&r[..63]) != r[63]
                        || r[5] > 1
                        || r[6] > 1
                        || r[..64] == scyrox_request(&[0x2E, 0, 3])
                    {
                        return None;
                    }
                    if r[6] == 0 {
                        asleep()
                    } else {
                        level(r[4], r[5] == 1)
                    }
                })
            }],
        ));
    }
    if v == 0x093A
        && [0xEB02, 0xE010, 0xEB01, 0xE020, 0xEA01, 0xEB03, 0xE021].contains(&p)
        && collection(c, 0xFF01, 1)
        && feature >= 16
    {
        // Ninjutso.cs
        let mut way = Way::new(Feature, ninjutso_request(0x12), |r| {
            level(ninjutso_value(r, 0x12)?, false)
        })
        .gap(60)
        .attempts(4)
        .then(ninjutso_request(0x11), |r| {
            Some(ninjutso_value(r, 0x11)? != 0)
        });
        if [0xEB02, 0xEB01, 0xEB03].contains(&p) {
            way = way.gate(ninjutso_request(0x13), |r| match ninjutso_value(r, 0x13)? {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            });
        }
        let model = match p {
            0xEB02 | 0xE010 => "Ninjutso Sora V3",
            0xEB01 | 0xE020 | 0xEA01 => "Ninjutso TEN / TEN AIR",
            _ => "Ninjutso",
        };
        return Some(mouse(model, vec![way]));
    }
    if v == 0x258A && [0x002E, 0x002F].contains(&p) && collection(c, 0xFF00, 1) && feature >= 8 {
        // Redragon.cs
        let mut way = Way::new(Feature, frame(8, &[5, 0x90]), |r| {
            if r.len() < 4 || r[..2] != [5, 0x90] {
                return None;
            }
            match (r[2], r[3]) {
                (0x11, x) => level(x, false),
                (0x10, 1) => charging(),
                (0x10, 2) => level(100, false),
                _ => None,
            }
        })
        .gap(60)
        .feature_len(8);
        if p == 0x002F {
            way = way.gate(frame(8, &[5, 0x80]), |r| {
                (r.len() >= 3 && r[..2] == [5, 0x80] && r[2] <= 1).then(|| r[2] == 1)
            });
        }
        return Some(mouse(
            if lower.contains("machenike") {
                "Machenike"
            } else {
                "Redragon M690 PRO"
            },
            vec![way],
        ));
    }
    if v == 0x3869 && swap_matches(c.usage_page, 0xFF90) && c.usage == 1 && input >= 8 {
        // Iqunix.cs
        return Some(headset(
            "IQUNIX",
            vec![Way::new(Output, vec![0x55, 0x65, 1], |r| {
                if r.len() < 8 || r[..2] != [0x55, 0x65] {
                    return None;
                }
                if r[2] == 0xFE || r[3] == 0x1A {
                    return asleep();
                }
                if r[2] == 1 && r[3..].iter().all(|&b| b == 0) {
                    return None;
                }
                level(r[2], r[3] == 3)
            })
            .timed(1000)],
        ));
    }
    if v == 0x3869 && swap_matches(c.usage_page, 0xFF10) && c.usage == 1 && input >= 10 {
        return Some(mouse(
            "IQUNIX",
            vec![Way::new(FeatureListen, frame(9, &[0, 0x82]), |r| {
                if r.len() >= 9 && r[0] == 0x82 {
                    level((r[8] & 0x7F).min(100), r[8] & 0x80 != 0)
                } else {
                    None
                }
            })
            .timed(800)
            .strip()],
        ));
    }
    if (v, p) == (0x291D, 0x385D)
        && input >= 4
        && output >= 64
        && ((swap_matches(c.usage_page, 0xFF90) && c.usage == 1 && lower.contains("v9 pro"))
            || (vendor_page(c) && lower.contains("g9 pro")))
    {
        // MchoseV9Pro.cs
        let original = lower == "mchose v9 pro";
        let g9 = lower.contains("g9 pro");
        let mut way = Way::new(Output, frame(64, &[0x55, 0x65, 1]), move |r| {
            if r.len() < 4 || r[..2] != [0x55, 0x65] {
                return None;
            }
            let (s, l) = (r[3], r[2]);
            if g9 && s == 0 {
                return None;
            }
            if s == 0x1A {
                return asleep();
            }
            if ![0, 2, 3, 4].contains(&s) || l > 100 || (s == 0 && l == 1) || (s == 4 && !original)
            {
                return None;
            }
            if l == 0 {
                return asleep();
            }
            match s {
                3 => charging(),
                4 if l == 100 => level(100, false),
                4 => None,
                _ => level(l, s == 0),
            }
        })
        .timed(500);
        if !g9 {
            way = way.undeclared();
        }
        return Some(headset("MCHOSE", vec![way]));
    }
    if v == 0x04F3
        && [0x026E, 0x026F].contains(&p)
        && (collection(c, 0x000A, 0xC7) || collection(c, 0x000A, 0))
        && input >= 7
    {
        // Ryunix.cs
        if p == 0x026F && name == "X23 Pro Receiver" {
            if input != 32 || c.input_ids.len() != 1 || !matches!(mi, None | Some(1)) {
                return None;
            }
            let id = *c.input_ids.iter().next()?;
            return Some(mouse(
                "Ryunix X23 Pro",
                vec![Way::new(Listen, vec![], move |r| {
                    if r.len() >= 6 && r[0] == id && r[1..].iter().any(|&b| b != 0) && r[4] <= 100 {
                        Some(Reading {
                            percent: Some(r[4]),
                            charging: r[5] == 1,
                            asleep: false,
                        })
                    } else {
                        None
                    }
                })
                .timed(1200)
                .attempts(1)],
            ));
        }
        return Some(mouse(
            "Ryunix",
            vec![Way::new(Listen, vec![], |r| {
                if r.len() < 7
                    || r[0] != 4
                    || r[1] > 1
                    || ![8, 4, 2, 1, 0x11, 0x12, 0x14].contains(&r[3])
                    || r[5] > 2
                    || r[4] > 100
                {
                    return None;
                }
                if r[1] == 0 {
                    asleep()
                } else {
                    level(r[4], r[5] == 1)
                }
            })
            .attempts(1)],
        ));
    }
    other_family(c)
}

fn battery83(r: &[u8]) -> Option<Reading> {
    if r.len() < 9 || r[0] != 0 || r[5] != 0 || r[6] != 0x83 {
        return None;
    }
    match r[1] {
        0xA4 => asleep(),
        0xA1 => level(r[8], r[7] == 1),
        _ => None,
    }
}
fn lofree_request(command: u8) -> Vec<u8> {
    let mut r = frame(17, &[8, command, 0, 0, 0, 0x80]);
    r[16] = 0x55u8.wrapping_sub(sum(&r[..16]));
    r
}
fn lofree_reply(r: &[u8], cmd: u8) -> bool {
    r.len() >= 17 && r[..3] == [8, cmd, 0] && sum(&r[..17]) == 0x55
}
fn rk_request(command: u8) -> Vec<u8> {
    let mut r = frame(20, &[0x13, command, 1]);
    r[19] = sum(&r[..19]);
    r
}
fn rk_valid(r: &[u8], cmd: u8, len: u8) -> bool {
    r.len() == 20 && r[..5] == [0x13, cmd, 1, 0, len] && sum(&r[..19]) == r[19]
}
fn scyrox_request(cmd: &[u8]) -> Vec<u8> {
    let mut v = frame(64, &[8]);
    v[1..1 + cmd.len()].copy_from_slice(cmd);
    v[63] = sum(&v[..63]);
    v
}
fn ninjutso_request(cmd: u8) -> Vec<u8> {
    frame(16, &[6, cmd, 0, 0, 1])
}
fn ninjutso_value(r: &[u8], cmd: u8) -> Option<u8> {
    (r.len() >= 16 && r[..2] == [6, cmd] && r[..16] != ninjutso_request(cmd)).then(|| r[8])
}
fn finalmouse_payload(r: &[u8], cmd: u8) -> Option<&[u8]> {
    if r.len() < 4 || r[0] != 5 || r[2] & 0x7F != cmd || usize::from(r[1]) != usize::from(r[3]) + 2
    {
        return None;
    }
    r.get(4..4 + usize::from(r[3]))
}
fn finalmouse_voltage(mv: u16) -> u8 {
    let curve = [
        (3000, 0.2),
        (3620, 5.0),
        (3660, 10.0),
        (3740, 25.0),
        (3880, 50.0),
        (4170, 75.0),
        (4380, 100.0),
    ];
    if mv <= curve[0].0 {
        return 0;
    }
    for pair in curve.windows(2) {
        let [(a, x), (b, y)] = pair else { continue };
        if mv <= *b {
            return (x + (y - x) * f64::from(mv - a) / f64::from(b - a)).round() as u8;
        }
    }
    100
}

fn other_family(c: &HidCollectionInfo) -> Option<Family> {
    use Transport::*;
    let (v, p) = (c.vendor_id, c.product_id);
    let (input, output, feature) = (c.input_len, c.output_len, c.feature_len);
    let mi = c.interface();
    let lower = c.product_name.trim().to_ascii_lowercase();

    // AtkOfficial.cs: HFD, Bytech, Nearlink, Yogo and HECHI.
    if v == 0x373B
        && [0x111F, 0x114E, 0x1152, 0x111E, 0x114D, 0x1151, 0x1231].contains(&p)
        && collection(c, 0xFF60, 0x61)
        && output >= 6
    {
        return Some(keyboard(
            "ATK keyboard",
            vec![Way::new(Output, frame(33, &[0, 2, 0x96, 0x24]), |r| {
                if r.len() >= 6 && r[..4] == [0, 2, 0x96, 0x24] {
                    level(r[4], r[5] != 0)
                } else {
                    None
                }
            })],
        ));
    }
    const BYTECH_RECEIVERS_373B: &[u16] = &[0x1242, 0x1244, 0x124B, 0x1255];
    const BYTECH_RECEIVERS_391D: &[u16] = &[
        0x2A03, 0x2A04, 0x2A0A, 0x2A06, 0x2A08, 0x200B, 0x200C, 0x201C, 0x2015, 0x2018,
    ];
    const BEIYIN: &[u16] = &[
        0x1026, 0x1027, 0x1029, 0x103D, 0x105E, 0x106E, 0x107B, 0x107C, 0x108A, 0x108D, 0x101F,
        0x1020, 0x104F,
    ];
    if ((v == 0x373B && BYTECH_RECEIVERS_373B.contains(&p))
        || (v == 0x391D && BYTECH_RECEIVERS_391D.contains(&p))
        || (v == 0x372E
            && p != 0x106C
            && ![0x10E5, 0x10FE].contains(&p)
            && !BEIYIN.contains(&p)
            && input >= 9))
        && collection(c, 0xFF60, 0x61)
        && output >= 64
    {
        let id = c.output_ids.iter().copied().filter(|&i| i != 0).min()?;
        return Some(keyboard(
            "Bytech keyboard",
            vec![Way::new(Output, bytech_request(id), |r| {
                if r.len() >= 9 && r[1] == 0x87 {
                    level(r[7], r[8] & 0xF0 != 0)
                } else {
                    None
                }
            })],
        ));
    }
    if v == 0x373B
        && [0x108B, 0x108C, 0x1156, 0x1179, 0x11B5].contains(&p)
        && collection(c, 0xFFB2, 1)
        && output >= 10
    {
        let id = if c.output_ids.contains(&5) { 5 } else { 4 };
        return Some(mouse(
            "ATK Nearlink mouse",
            vec![Way::new(Output, frame(64, &[id, 0, 0, 0x1A]), |r| {
                if r.len() >= 10 && [4, 5].contains(&r[0]) && r[3] == 0x1A {
                    level(r[8], r[9] != 0)
                } else {
                    None
                }
            })],
        ));
    }
    if v == 0x373B
        && [0x1200, 0x11FF, 0x119C, 0x119B].contains(&p)
        && collection(c, 0xFF60, 0x61)
        && [33, 65].contains(&output)
        && input >= 11
    {
        return Some(keyboard(
            "ATK keyboard",
            vec![Way::new(
                Output,
                frame(output, &[0, 0xAA, 0x30, 0, 0, 0, 2, 0]),
                |r| {
                    if r.len() >= 10 && r[0] == 0xAA && r[2] != 0xFF && r[5] == 2 && r[6] == 0 {
                        level(r[8], r[9] == 2)
                    } else {
                        None
                    }
                },
            )
            .before(vec![frame(output, &[0, 0xAA, 0x10, 0, 0, 0, 1, 0])])
            .gap(50)
            .timed(1500)
            .strip()],
        ));
    }
    if v == 0x373B
        && [0x1147, 0x1148, 0x1196].contains(&p)
        && collection(c, 0xFFA0, 2)
        && output >= 21
    {
        return Some(mouse(
            "ATK mouse",
            vec![Way::new(Output, frame(64, &[0x0B, 0x13]), move |r| {
                if r.len() < 21 || r[..2] != [0x0B, 0x13] || r[2] == 0 || r[3] == 0xFF {
                    return None;
                }
                if p != 0x1147 && r[20] != 1 {
                    asleep()
                } else {
                    level(r[18], r[17] == 1)
                }
            })
            .timed(800)],
        ));
    }

    // Eweadn.cs and MchoseG7Max.cs.
    if ((v == 0x372E && BEIYIN.contains(&p))
        || (v == 0x41E4 && [0x1204, 0x1001, 0x1003].contains(&p)))
        && collection(c, 0xFF00, 1)
        && feature >= 64
    {
        let mut req = frame(64, &[3, 0, 0x50, 0, 2, 0x4F, 0x81]);
        req[1] = sum(&req[2..]);
        let mut way = Way::new(Feature, req, |r| {
            if r.len() >= 7 && r[..4] == [3, 0x50, 0, 0x0B] && [0, 2].contains(&r[4]) && r[5] == 1 {
                level(r[6] & 0x7F, r[6] & 0x80 != 0)
            } else {
                None
            }
        })
        .feature_len(64);
        if v == 0x41E4 {
            way = way.gap(60).attempts(3);
        } else {
            way = way.gap(100);
        }
        return Some(mouse(
            if v == 0x41E4 {
                "MCHOSE G7 MAX"
            } else {
                "EWEADN mouse"
            },
            vec![way],
        ));
    }
    if [(0x089D, 0x062F), (0x088D, 0x062E)].contains(&(v, p)) {
        let cable = v == 0x088D;
        if collection(c, 0xFF01, 0x10) && output >= 33 && input >= 16 {
            return Some(mouse(
                "EWEADN mouse",
                vec![
                    Way::new(Output, frame(33, &[0, 0x30]), move |r| {
                        eweadn_info(r, 0x30, cable)
                    })
                    .strip(),
                    Way::new(Output, frame(33, &[0, 0x10]), move |r| {
                        eweadn_info(r, 0x10, cable)
                    })
                    .strip(),
                ],
            ));
        }
        if collection(c, 0xFF02, 0) && output == 33 && input == 33 {
            return Some(mouse(
                "EWEADN mouse",
                vec![Way::new(Output, frame(33, &[0, 0x30, 0, 1]), move |r| {
                    eweadn_info(r, 0x30, cable)
                })
                .strip()],
            ));
        }
    }

    // Darmoshark.cs and Machenike.cs, sharing the Telink query.
    if v == 0x248A && feature >= 21 {
        let (name, receiver, page) = match p {
            0xFF30 => ("Darmoshark", true, 0x008C),
            0xFF12 => ("Darmoshark M3", false, 0x008C),
            0xFF10 => ("Darmoshark N3", false, 0x008C),
            0xFF4C => ("Machenike L7 Mix", true, 0x008C),
            0xFF4E => ("Machenike L7 Mix", false, 0x008C),
            0xFFE2 => ("Machenike L8 Pro", true, 0xFF01),
            0xFFE1 => ("Machenike L8 Pro", false, 0xFF01),
            _ => ("", false, 0),
        };
        if !name.is_empty() && collection(c, page, 1) {
            let mut way = Way::new(Feature, frame(21, &[0x51, 6]), move |r| {
                if receiver && r.len() >= 8 && r[..2] == [0x51, 3] && r[7] == 0 {
                    return asleep();
                }
                if r.len() >= 13 && r[..2] == [0x51, 6] && r[4..6] == [0x8A, 0x24] {
                    level(r[11], r[12] & 3 == 1)
                } else {
                    None
                }
            })
            .gap(120)
            .feature_len(21);
            if receiver || [0xFF30, 0xFF12, 0xFF10].contains(&p) {
                way = way.before(vec![frame(21, &[0x51, 3])]);
            }
            return Some(mouse(name, vec![way]));
        }
    }
    if v == 0x1915
        && [0x0723, 0x073C].contains(&p)
        && collection(c, 0xFF0A, 1)
        && input >= 13
        && output >= 65
    {
        let mut req = frame(65, &[0, if p == 0x0723 { 0x41 } else { 1 }, 0, 0x81, 1]);
        req[64] = 0xA1u8.wrapping_sub(sum(&req[1..64]));
        return Some(mouse(
            "Darmoshark M3S Pro",
            vec![Way::new(Output, req, |r| {
                if r.len() < 12 || r[0] & 0x3F != 1 || r[3] != 1 {
                    return None;
                }
                level(if r[6..8] == [0x15, 0x19] { r[11] } else { r[6] }, false)
            })
            .timed(800)
            .strip()],
        ));
    }
    if (v, p) == (0x320F, 0x22A4) && collection(c, 0xFF1C, 0x92) && output >= 64 {
        return Some(mouse(
            "Machenike G7",
            vec![Way::new(Output, frame(64, &[4, 0, 0, 0x1A, 6]), |r| {
                if r.len() >= 10 && r[0] == 4 && r[3] == 0x1A {
                    level(r[8], false)
                } else {
                    None
                }
            })
            .timed(500)],
        ));
    }

    // Bytech916.cs and VgnV108.cs.
    let vgn_report = match (v, p) {
        (0x258A, 0x024E | 0x027E | 0x026A) | (0x391D, 0x2003 | 0x2004 | 0x2005 | 0x2006) => Some(9),
        (0x258A, 0x010C) => Some(6),
        _ => None,
    };
    let one_khub = (v == 0x258A
        && [
            0x019D, 0x0293, 0x0294, 0x0295, 0x0296, 0x0297, 0x02A5, 0x02DD, 0x02E9, 0x01B9,
        ]
        .contains(&p))
        || (v == 0x379A && [0xA000, 0xA001, 0xA004, 0xA005, 0xA008].contains(&p));
    if vendor_page(c) && feature >= 520 && !c.feature_ids.is_empty() {
        if let Some(id) = vgn_report
            .filter(|id| c.feature_ids.contains(id))
            .or_else(|| {
                (one_khub && c.feature_ids.len() == 1 && input > 0)
                    .then(|| *c.feature_ids.iter().next().unwrap())
            })
        {
            return Some(keyboard(
                if vgn_report.is_some() {
                    "VGN keyboard"
                } else {
                    "Bytech keyboard"
                },
                vec![
                    Way::new(Feature, frame(520, &[id, 0x87, 0, 0, 1, 0, 2]), move |r| {
                        if r.len() >= 10 && r[..7] == [id, 0x87, 0, 0, 1, 0, 2] {
                            level(r[8], r[9] >> 4 & 0xF == 1)
                        } else {
                            None
                        }
                    })
                    .gap(25)
                    .feature_len(520),
                ],
            ));
        }
    }
    let one_receiver =
        (v, p) == (0x258A, 0x0150) || (v == 0x379A && [0xA002, 0xA006, 0xA009].contains(&p));
    if one_receiver && vendor_page(c) && input >= 20 && output >= 20 && c.output_ids.contains(&0x13)
    {
        return Some(keyboard(
            "Bytech keyboard",
            vec![Way::new(Output, rk_request(0x4A), |r| {
                if r.len() >= 7 && r[..5] == [0x13, 0x4A, 1, 0, 2] {
                    level(r[5], r[6] & 0xF0 != 0)
                } else {
                    None
                }
            })],
        ));
    }
    let vgn_receiver = matches!(
        (v, p),
        (0x258A, 0x024F | 0x027F | 0x027B) | (0x391D, 0x2A01)
    );
    let v108 = (v, p) == (0x391D, 0x2A02)
        && mi == Some(1)
        && !(c.usage_page == 1 && c.usage != 0 || c.usage_page == 0xC);
    if (v108 || vgn_receiver && collection(c, 0xFF02, 2))
        && input >= 20
        && output >= 20
        && c.output_ids.contains(&0x13)
    {
        let mut way = Way::new(Output, rk_request(0x4A), move |r| {
            if r.len() < 20
                || r[..4] != [0x13, 0x4A, 1, 0]
                || r[5] > 100
                || sum(&r[..19]) != r[19]
                || r[..20] == rk_request(0x4A)
            {
                return None;
            }
            Some(Reading {
                percent: Some(r[5]),
                charging: r[6]
                    & (if (v, p) == (0x258A, 0x024F) {
                        0x10
                    } else {
                        0xF0
                    })
                    != 0,
                asleep: false,
            })
        });
        if !v108 {
            way = way.timed(1000).attempts(1);
        }
        return Some(keyboard(
            if v108 { "VGN V108" } else { "VGN keyboard" },
            vec![way],
        ));
    }

    // Keychron.cs, with partners using the same battery report.
    let keychron =
        v == 0x3434 && ![0xD077, 0x2801, 0xD05B, 0xD078].contains(&p) && collection(c, 0xFFC1, 1);
    let partner = match (v, p) {
        (0x362D, 0xD107) if collection(c, 0x008C, 1) => Some("JD Jingzao JZM5"),
        (0x362D, 0xFF09) if collection(c, 0xFFC1, 1) => Some("RIDLAG Owl X 8K"),
        (0x0BDA, 0xFFE0) if collection(c, 0xFFC1, 1) => Some("Motospeed X6"),
        (0x0BDA, 0xFFE6) if collection(c, 0xFFC1, 1) => Some("Machenike L7 Mix 8K"),
        (0x0BDA, 0xFFD4) if collection(c, 0xFFC1, 1) && mi == Some(2) => {
            Some("Machenike L7 Mix 8K")
        }
        (
            0x391D,
            0x1A20 | 0x1A21 | 0x1A22 | 0x1A23 | 0x1A35 | 0x1A36 | 0x1A3B | 0x1A3C | 0x1A3E,
        ) if collection(c, 0xFFC1, 1) => Some("VGN mouse"),
        (
            0x391D,
            0x1023 | 0x1024 | 0x1025 | 0x1026 | 0x103C | 0x103D | 0x1042 | 0x1043 | 0x1045,
        ) if collection(c, 0xFFC1, 1) && mi == Some(2) => Some("VGN mouse"),
        _ => None,
    };
    if input >= 21 && (keychron || partner.is_some()) {
        let parser = |r: &[u8]| {
            if r.len() >= 21 && r[..2] == [0xB4, 6] {
                level(r[20] & 0x7F, r[20] & 0x80 != 0)
            } else {
                None
            }
        };
        let mut ways = vec![Way::new(Output, vec![0xB3, 6], parser).timed(500)];
        if keychron {
            ways.push(Way::new(FeatureListen, vec![0xB3, 6], parser).timed(500));
        }
        return Some(mouse(partner.unwrap_or("Keychron mouse"), ways));
    }

    // Thunderobot.cs and Metapanda.cs.
    if v == 0x369B && collection(c, 0xFFA0, 2) {
        let nearlink = Way::new(Output, vec![0xA0, 0x50], move |r| metapanda(r, p == 0x00B3));
        let thunderobot = Way::new(Output, vec![0xA0, 2], thunderobot).timed(800);
        if p == 0x00B3 && input >= 9 {
            return Some(mouse("Metapanda NearLink Mouse", vec![nearlink]));
        }
        if p == 0x0234 && input >= 25 {
            return Some(mouse("Thunderobot ML903", vec![thunderobot]));
        }
        if input >= 25 && c.output_ids.contains(&0xA0) {
            return Some(mouse(
                "NearLink receiver",
                vec![nearlink.attempts(1), thunderobot],
            ));
        }
    }

    // Report04Status.cs
    if c.usage_page == 0xFF1C && c.usage == 0x92 && input == 64 && output == 64 {
        if (v, p) == (0x320F, 0x22BA) && matches!(mi, None | Some(1)) && lower == "aula-v9pro+" {
            return Some(mouse(
                "AULA V9Pro+",
                vec![Way::new(Output, frame(64, &[4, 0, 0, 0x1A, 0]), |r| {
                    if r.len() >= 10 && r[..4] == [4, 0, 0, 0x1A] && r[9] <= 1 {
                        level(r[8], r[9] == 1)
                    } else {
                        None
                    }
                })
                .timed(700)],
            ));
        }
        if v == 0x320F
            && [0x22BA, 0x22A0, 0x22B6, 0x22B7, 0x22B8].contains(&p)
            && lower.starts_with("aula")
        {
            return Some(mouse(
                "AULA",
                vec![Way::new(
                    Output,
                    frame(
                        64,
                        &[
                            4,
                            0,
                            0,
                            0x1A,
                            if [0x22B6, 0x22B7, 0x22B8].contains(&p) {
                                0x38
                            } else {
                                0x18
                            },
                        ],
                    ),
                    |r| {
                        if r.len() >= 10 && r[..4] == [4, 0, 0, 0x1A] {
                            level(r[8], r[9] == 1)
                        } else {
                            None
                        }
                    },
                )
                .timed(700)],
            ));
        }
        if (v, p) == (0x320F, 0x706E) {
            return Some(mouse(
                "HECATE G3M PRO",
                vec![Way::new(Output, frame(64, &[4, 0x20, 0, 0x1A, 6]), |r| {
                    if r.len() >= 10 && r[0] == 4 && r[3] == 0x1A && ![0xFE, 0xFF].contains(&r[7]) {
                        level(r[8], false)
                    } else {
                        None
                    }
                })
                .timed(700)],
            ));
        }
        if v == 0x046A
            && matches!(mi, None | Some(1))
            && ((p == 0x01E0 && lower == "mx 2.0s pro dongle")
                || (p == 0x01DE && lower == "mx 2.0s wl pro"))
        {
            return Some(keyboard(
                "CHERRY MX 2.0S WL Pro",
                vec![Way::new(Output, frame(64, &[4, 0x20, 0, 0x1A, 6]), |r| {
                    if r.len() >= 10 && r[..5] == [4, 0x20, 0, 0x1A, 6] && r[7] == 0 && r[9] <= 1 {
                        level(r[8], r[9] == 1)
                    } else {
                        None
                    }
                })
                .timed(1000)],
            ));
        }
    }
    special_family(c)
        .or_else(|| sonix_family(c))
        .or_else(|| rongyuan_family(c))
}

fn bytech_request(id: u8) -> Vec<u8> {
    let mut r = frame(64, &[id, 0x87, 0, 0, 1, 0, 0]);
    r[63] = 0xFFu8.wrapping_sub(sum(&r[..63]));
    r
}
fn eweadn_info(r: &[u8], cmd: u8, cable: bool) -> Option<Reading> {
    if r.len() < 15 || r[0] != cmd {
        return None;
    }
    if cmd == 0x30 && r[1] == 2 {
        return asleep();
    }
    if cmd == 0x30 && r[1..4] != [0, 1, 0x0B] {
        return None;
    }
    if r[12] > 1
        || (!cable || cmd == 0x30) && r[14] > 1
        || !r[4..8].iter().all(|&b| (0x20..=0x7E).contains(&b))
    {
        return None;
    }
    if (!cable || cmd == 0x30) && r[14] == 0 {
        return asleep();
    }
    level(r[13], cable || r[12] == 1)
}
fn thunderobot(r: &[u8]) -> Option<Reading> {
    if r.len() < 5 || r[..2] != [0xA1, 2] {
        return None;
    }
    let mut at = 1;
    let mut battery = None;
    while at < r.len() {
        if r[at] == 0 {
            if r[at..].iter().any(|&b| b != 0) {
                return None;
            }
            break;
        }
        let tag = u16::from_be_bytes([r[at], *r.get(at + 1)?]);
        let len = match tag {
            0x0204 => 2,
            0x0211 => 4,
            0x0213 => 6,
            0x0225 | 0x0226 => 1,
            _ => return None,
        };
        let field = r.get(at + 2..at + 2 + len)?;
        if tag == 0x0225 {
            if battery.replace(field[0]).is_some() {
                return None;
            }
        }
        at += 2 + len;
    }
    level(battery?, false)
}
fn metapanda(r: &[u8], known: bool) -> Option<Reading> {
    if r.len() < 9 || r[..2] != [0xA1, 0x50] {
        return None;
    }
    if known && r[2..].iter().all(|&b| b == 0) {
        return asleep();
    }
    let end = 5 + usize::from(r[4]);
    if r[4] == 0 || end > r.len() {
        return None;
    }
    let mut at = 5;
    let mut battery = None;
    while at < end {
        let ty = r[at];
        let len = usize::from(*r.get(at + 1)?);
        if at + 2 + len > end {
            return None;
        }
        let value = r.get(at + 2..at + 2 + len)?;
        if ty == 2 {
            if battery.is_some() || value.len() < 2 || value[0] != 0x25 {
                return None;
            }
            battery = Some(value[1]);
        }
        at += 2 + len;
    }
    match battery? {
        188 => charging(),
        189 => level(100, false),
        x => level(x, false),
    }
}
fn sonix_family(c: &HidCollectionInfo) -> Option<Family> {
    use Transport::*;
    let (v, p) = (c.vendor_id, c.product_id);
    let (i, o) = (c.input_len, c.output_len);
    let mi = c.interface();
    let lower = c.product_name.to_ascii_lowercase();
    let borrowed = (v, p) == (0x05AC, 0x024F)
        && swap_matches(c.usage_page, 0xFF60)
        && c.usage == 0x61
        && i == 33
        && o == 33
        && (mi == Some(3)
            || lower.contains("f108")
            || lower.contains("ganss")
            || lower.contains("gs3104"));
    let eweadn = (v, p) == (0x0C45, 0xFEFE)
        && swap_matches(c.usage_page, 0xFF60)
        && c.usage == 0x61
        && i == 33
        && o == 33
        && mi == Some(3);
    const HUAFENDA: &[u16] = &[
        0xFEF9, 0xFEFA, 0xFEFC, 0xFEFD, 0x8006, 0x800A, 0x8009, 0x8010, 0x8100, 0x8007, 0x800B,
        0x8011, 0x8012, 0x8092, 0xFEFE, 0x8008, 0x8076, 0x8077, 0x8078, 0x8079, 0x8080, 0x8081,
        0x8083, 0x8088, 0x8089, 0x808A, 0x8094, 0x8095, 0x80A1, 0x80A7, 0x80A8, 0x80AA, 0x80AB,
        0x80B2, 0x80B5, 0x80B7, 0x80BB, 0x80D3, 0x80E1, 0x8501, 0x880C, 0x8032, 0x80A2, 0x8039,
        0x8047, 0x80C1, 0x8016, 0x8019,
    ];
    let nut = v == 0x0C45 && p == 0xFEF9 && c.product_name == "NUT75 2.4G";
    let shape = [33, 65].contains(&i) && [33, 65].contains(&o) && c.usage == 0x61;
    let page = if nut {
        swap_matches(c.usage_page, 0xFF60) && i == 65 && o == 65 && mi != Some(4)
    } else if v == 0x0C45 && [0xFEF9, 0xFEFA, 0xFEFC, 0xFEFD, 0x8012].contains(&p) {
        swap_matches(c.usage_page, 0xFF60) && mi == Some(3)
    } else {
        swap_matches(c.usage_page, 0xFF68)
    };
    let generic =
        (v == 0x0C45 && HUAFENDA.contains(&p) || (v, p) == (0x05AC, 0x0250)) && shape && page;
    if !(borrowed || eweadn || generic) {
        return None;
    }
    let mut ways = Vec::new();
    if borrowed || eweadn {
        let mut req = frame(33, &[0, 0x20, 1]);
        req[32] = sum(&req[..32]);
        ways.push(
            Way::new(Output, req, |r| {
                if r.len() >= 32 && r[..3] == [0x20, 1, 0] && sum(&r[..31]) == r[31] {
                    level(r[3], false)
                } else {
                    None
                }
            })
            .timed(800)
            .strip(),
        );
    }
    let request = if nut {
        frame(65, &[0, 0xAA, 0x10, 0x30, 0, 0, 0, 1, 0])
    } else if o >= 65 {
        frame(65, &[0, 0xAA, 0x10, 0x38, 0, 0, 0, 1, 0])
    } else {
        frame(33, &[0, 0xAA, 0x10, 0x18, 0, 0, 0, 0, 0])
    };
    ways.push(
        Way::new(Output, request, |r| {
            if r.len() >= 27 && r[..2] == [0x55, 0x10] && r[2] >= 19 && r[3] == 0 && r[4] == 0 {
                level(r[25], [1, 2].contains(&r[26]))
            } else {
                None
            }
        })
        .strip()
        .attempts(if nut { 1 } else { 2 }),
    );
    Some(keyboard(
        if eweadn {
            "EWEADN"
        } else {
            "Wireless Keyboard"
        },
        ways,
    ))
}

/// RongyuanStatus.cs: the vendor and product pairs of the 2.4 GHz receivers shared by many makers.
const RONGYUAN_SHARED: &[(u16, &[u16])] = &[
    (
        0x3151,
        &[
            0x4014, 0x4017, 0x4021, 0x4027, 0x4038, 0x5006, 0x5007, 0x5008, 0x5020, 0x5037, 0x503D,
            0x503F, 0x5040, 0x5042, 0x5045, 0x504B, 0x504E, 0x5050, 0x5052, 0x505A, 0x5072,
        ],
    ),
    (0x391D, &[0x1A0E, 0x1A34, 0x2017]),
    (
        0x39AB,
        &[
            0x7000, 0x7003, 0x7004, 0x7005, 0x7006, 0x7007, 0x7008, 0x7009, 0x9019,
        ],
    ),
    (
        0x342D,
        &[
            0xE3E0, 0xE3E1, 0xE3E2, 0xE3E6, 0xE3E7, 0xE3E8, 0xE3F5, 0xE3F6, 0xE3F7, 0xE3FB, 0xE3FC,
            0xE3FD,
        ],
    ),
    (
        0x374A,
        &[
            0xA205, 0xA217, 0xA220, 0xA223, 0xA226, 0xA229, 0xA234, 0xA237, 0xA251, 0xA263, 0xA268,
            0xA311, 0xA314, 0xA319, 0xA322, 0xA329, 0xA355, 0xA364,
        ],
    ),
    (0x38EE, &[0x0000, 0x0002, 0x0004, 0x0039]),
    (0x347A, &[0xA302, 0xA305]),
    (0x379A, &[0x1804, 0x1807]),
    (0x25AA, &[0x2008, 0x4008, 0x4018]),
    (0x0DB0, &[0x197E, 0x8E9A]),
    (0x145F, &[0x0376, 0x038D, 0x03B5, 0x03B6]),
    (0x14A5, &[0xC045]),
    (0x046A, &[0x012F]),
];

/// Keyboards and mice on Rongyuan's receivers, asked with the status query 0xF7 on their configuration collection alone.
/// The ids are the chip maker's, shared with other products, so only the listed pairs are asked.
fn rongyuan_family(c: &HidCollectionInfo) -> Option<Family> {
    use Transport::*;
    let id = (c.vendor_id, c.product_id);
    if (c.usage_page, c.usage, c.feature_len) != (0xFFFF, 2, 65) {
        return None;
    }
    // The flags: asked with Rongyuan's checksum, and with it again after the bare query.
    let (name, summed, fallback) = match id {
        (0x3151, 0x4011) => ("AJAZZ 2.4G keyboard receiver", true, false),
        (0x3151, 0x502B) => ("CAROTMAS Mars68", true, false),
        (0x38A9, 0x0002) => ("FL·ESPORTS 2.4G receiver", false, true),
        (0x3151, 0x5026) => ("MonsGeek FUN60 Pro", false, false),
        (0x3151, 0x5038) => ("MonsGeek M2 V5 HE", false, false),
        (0x391D, 0x2A05) => ("VGN Neon75 Air", true, false),
        (0x391D, 0x2A07) => ("VGN Neon75 Turbo", true, false),
        (0x3151, 0x5055) => ("VGN Neon75 Extreme", true, false),
        (0x391D, 0x1A04) => ("VGN Dragonfly3 Pro Max", true, false),
        (0x391D, 0x1A08) => ("VGN Dragonfly Y2 V2 Pro Max", true, false),
        (0x391D, 0x1A13) => ("VGN Dragonfly F1 V2 Pro Max", true, false),
        (0x391D, 0x1A25) => ("VGN Dragonfly 3 Ultra", true, false),
        (0x391D, 0x1A2B) => ("VGN Dragonfly F1 V5 Ultra", true, false),
        (0x391D, 0x1A41) => ("VGN Dragonfly F2 V2 Ultra", true, false),
        _ if RONGYUAN_SHARED
            .iter()
            .any(|(vendor, products)| *vendor == id.0 && products.contains(&id.1)) =>
        {
            ("2.4G receiver", false, id != (0x3151, 0x5007))
        }
        _ => return None,
    };
    // VGN HUB's "ryMs" receivers: one read, 60 ms after the query, and all but 1A04 on interface 1 alone.
    if id.0 == 0x391D && [0x1A04, 0x1A08, 0x1A13, 0x1A25, 0x1A2B, 0x1A41].contains(&id.1) {
        if id.1 != 0x1A04 && c.interface() != Some(1) {
            return None;
        }
        return Some(mouse(
            name,
            vec![Way::new(Feature, rongyuan_request(summed), vgn_ryms)
                .gap(60)
                .feature_len(65)
                .attempts(1)],
        ));
    }
    let of_mouse = matches!(
        id,
        (0x391D, 0x1A0E) | (0x3151, 0x5007 | 0x5020 | 0x504B) | (0x374A, 0xA329)
    );
    let status = |summed| {
        Way::new(Feature, rongyuan_request(summed), move |r| {
            rongyuan_status(r, of_mouse)
        })
        .gap(100)
        .feature_len(65)
    };
    let mut ways = vec![status(summed)];
    if fallback {
        ways.push(status(true));
    }
    match id {
        // Shared by AJAZZ's AK870 (checksummed) and FL·ESPORTS keyboards (bare).
        (0x3151, 0x4011) => ways.push(status(false)),
        // The Veekos Shine 60's collection lists report 0x83 and not 0: its status page is got, nothing is set.
        (0x3151, 0x5026) => ways.push(
            Way::new(FeatureGet, vec![0x83], |r| {
                if r.len() >= 8 && r[..2] == [0x83, 0] && r[3] == 100 && matches!(r[7], 1 | 3) {
                    level(r[2], false)
                } else {
                    None
                }
            })
            .feature_len(65),
        ),
        _ => {}
    }
    Some(if of_mouse {
        mouse(name, ways)
    } else {
        keyboard(name, ways)
    })
}
fn rongyuan_request(summed: bool) -> Vec<u8> {
    frame(65, &[0, 0xF7, 0, 0, 0, 0, 0, 0, if summed { 8 } else { 0 }])
}
/// `[2]` the keyboard's percent, `[3]` the mouse's, `[4]` and `[5]` 1 while each is away, `[7]` what is paired
/// (1 keyboard, 2 mouse, 3 both), `[9]` 1 in the radio's update state.
fn rongyuan_status(r: &[u8], of_mouse: bool) -> Option<Reading> {
    if r.len() < 10
        || r[0] != 0
        || r[1] > 1
        || !(1..=3).contains(&r[7])
        || r[9] == 1
        || of_mouse && r[7] == 1
    {
        return None;
    }
    let (percent, offline) = if of_mouse || r[7] == 2 {
        (r[3], r[5])
    } else {
        (r[2], r[4])
    };
    match offline {
        0 => level(percent, false),
        1 => asleep(),
        _ => None,
    }
}
fn vgn_ryms(r: &[u8]) -> Option<Reading> {
    if r.len() < 10 || r[..2] != [0, 0] || r.iter().all(|&b| b == 0) || r[3] > 100 || r[5] > 1 {
        return None;
    }
    if r[5] == 1 {
        return asleep();
    }
    Some(Reading {
        percent: Some(r[3]),
        charging: false,
        asleep: false,
    })
}

pub fn takes_bluetooth_product(vendor: u16, product: u16) -> bool {
    matches!(vendor, 0x004C | 0x05AC)
        && [
            0x0265, 0x0324, 0x0269, 0x0323, 0x0267, 0x026C, 0x029C, 0x029A, 0x029F, 0x0320, 0x0321,
            0x0322,
        ]
        .contains(&product)
}

pub fn takes_bluetooth(col: &HidCollectionInfo) -> bool {
    takes_bluetooth_product(col.vendor_id, col.product_id)
        && col.input_ids.contains(&0x90)
        && col.input_len >= 3
}

pub fn poll(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    poll_xiberia_mice(collections, io, pass);
    for (device, cols) in by_device(collections, |col| extra_family(col).is_some()) {
        if pass.claimed(&device) {
            continue;
        }
        let source = format!("mouse-extra:{device}");
        let first = cols[0];
        if cols
            .iter()
            .filter_map(|col| extra_family(col))
            .all(|family| {
                family
                    .ways
                    .iter()
                    .all(|way| !matches!(way.transport, Transport::Listen))
            })
            && pass.reuse_if_idle(io, &source, first)
        {
            continue;
        }
        let mut answered = None;
        let mut skipped = false;
        let mut passive_only = true;
        let mut reported_asleep = false;
        'device: for col in cols {
            let Some(family) = extra_family(col) else {
                continue;
            };
            if (family.name.starts_with("WOBKEY") || family.name.starts_with("PMO"))
                && io.process_running("WOBHub.exe")
                || family.name == "DARKRIM SHADOW" && io.process_running("DARKRIM.exe")
            {
                skipped = true;
                continue;
            }
            let interval = if takes_bluetooth(col) {
                60
            } else if family.name == "GS3104T (2.4G)" {
                30
            } else {
                0
            };
            if interval > 0 && pass.asked_within(&source, Duration::from_secs(interval)) {
                skipped = true;
                continue;
            }
            for way in &family.ways {
                passive_only &= matches!(way.transport, Transport::Listen);
                if let Some(reading) = way.read(io, col) {
                    // The receiver says its device is asleep: nothing else is asked of it.
                    if reading.asleep {
                        reported_asleep = true;
                        break 'device;
                    }
                    answered = Some((col, family.name, family.kind, reading));
                    break;
                }
            }
            if answered.is_some() {
                break;
            }
        }
        if let Some((col, name, kind, reading)) = answered {
            pass.answered(
                source,
                col,
                Found {
                    key: col.key(),
                    name: col.name_or(name),
                    kind,
                    container: col.container,
                    percent: reading.percent,
                    charging: Some(reading.charging),
                },
            );
        } else if skipped || passive_only && !reported_asleep {
            pass.keep(source, first);
        } else {
            pass.silent(source, first, None);
        }
    }
}

fn special_family(c: &HidCollectionInfo) -> Option<Family> {
    use Transport::*;
    let (v, p) = (c.vendor_id, c.product_id);
    let (i, o, f) = (c.input_len, c.output_len, c.feature_len);
    let mi = c.interface();
    let lower = c.product_name.trim().to_ascii_lowercase();
    // AjazzDevices.cs: mouse protocol C, AHUB, AF82, and AHM10 MAX.
    if (([0xA8A4, 0xA8A5].contains(&v) && p == 0x2255)
        || ([0xA8A7, 0xA8A9].contains(&v) && [0x2213, 0x2214, 0x2218, 0x2222, 0x2224].contains(&p)))
        && collection(c, 0xFF01, 0x10)
        && o >= 64
        && i >= 10
        && c.output_ids.contains(&0xF0)
    {
        let parse = move |r: &[u8]| {
            if [0x2213, 0x2214].contains(&p) && r.len() >= 10 && r[..2] == [0xF0, 0xFA] {
                return r[8..].windows(2).find_map(|b| {
                    if b[0] == 0xD0 {
                        level(b[1], false)
                    } else {
                        None
                    }
                });
            }
            if r.len() >= 10 && r[..2] == [0xF0, 0x30] && r[2] != 2 && r[9] <= 1 {
                level(r[8], r[9] == 1)
            } else {
                None
            }
        };
        let mut ways = vec![Way::new(Output, frame(64, &[0xF0, 0x30, 1]), parse).strip()];
        if [0x2213, 0x2214].contains(&p) {
            ways[0].attempts = 1;
            ways.push(Way::new(Output, frame(64, &[0xF0, 0x30, 1, 0x31]), parse).strip());
        }
        return Some(mouse("AJAZZ mouse", ways));
    }
    const AHUB: &[(&str, &[u16])] = &[
        ("AJAZZ T520", &[0xED01, 0xED02]),
        ("AJAZZ T520", &[0xED50, 0xED51]),
        ("AJAZZ AJ200 / AJ200P", &[0xED03, 0xED05]),
        ("AJAZZ AJ200P NL AI MC", &[0xED06, 0xED00]),
        ("AJAZZ AJ200 / AJ200P", &[0xED07, 0xED08, 0xFC08]),
        ("AJAZZ AJ200 / AJ200P", &[0xED09, 0xED0A, 0xFC0A]),
        ("AJAZZ AJ200 / AJ200P", &[0xED0B, 0xED0C, 0xFC0C]),
        ("AJAZZ AJ200 / AJ200P", &[0xED1B, 0xED1C, 0xFC1C]),
        ("AJAZZ AJ200 / AJ200P", &[0xED1D, 0xED1E, 0xFC1E]),
        ("AJAZZ AJ200 / AJ200P", &[0xED25, 0xED26, 0xFC26]),
        ("AJAZZ AJ139 V4", &[0xED52, 0xED53]),
        ("AJAZZ AJ139 V4", &[0xED54, 0xED55]),
        ("AJAZZ AJ139 V4", &[0xED56, 0xED57]),
        ("AJAZZ AJ139 V4", &[0xED58, 0xED59]),
        ("AJAZZ AJ139 V4", &[0xED5A, 0xED5B]),
        ("AJAZZ AJ139 V4", &[0xED5C, 0xED5D]),
        ("AJAZZ AJ139 V4", &[0xED5E, 0xED5F]),
        ("AJAZZ AJ139P", &[0xED0E, 0xED0F]),
        ("AJAZZ AJ139P", &[0xED10, 0xED11]),
        ("AJAZZ AJ139P", &[0xED27, 0xED28]),
        ("AJAZZ AJ139P", &[0xED29, 0xED2A]),
        ("AJAZZ AJ159 V3", &[0xED21, 0xED22]),
        ("AJAZZ AJ159 V3", &[0xED12, 0xED13]),
        ("AJAZZ AJ159 V3", &[0xED15, 0xED16]),
        ("AJAZZ AJ159 V3", &[0xED17, 0xED18]),
        ("AJAZZ AJ135 V2 Ultra", &[0xED2B, 0xED2C]),
        ("BOW MB163P", &[0xEF01, 0xEF02]),
    ];
    if v == 0x363C && collection(c, 0xFFA0, 2) && i >= 21 && o >= 64 {
        if let Some((name, ids)) = AHUB.iter().find(|(_, ids)| ids.contains(&p)) {
            let receiver = p != ids[0];
            let mut way = Way::new(Output, frame(64, &[0x0B, 0x13]), move |r| {
                if r.len() < 21 || r[..2] != [0x0A, 0x13] || r[2] == 0 || r[3] != 0 {
                    return None;
                }
                if receiver && r[20] != 1 {
                    asleep()
                } else {
                    level(r[18], r[17] == 1)
                }
            })
            .timed(800);
            if receiver {
                way = way.gate(frame(64, &[0x0B, 0x14]), |r| {
                    (r.len() >= 5 && r[..2] == [0x0A, 0x14] && r[2] != 0 && r[3] == 0)
                        .then(|| r[4] != 0)
                });
            }
            return Some(mouse(name, vec![way]));
        }
    }
    if (lower.contains("af82") || (v, p) == (0x05AC, 0x024F))
        && (collection(c, 0x00C0, 1) || collection(c, 0xFF00, 0x0E))
        && c.output_ids.len() == 1
        && (4..=65).contains(&o)
        && i >= 41
    {
        let id = *c.output_ids.iter().next()?;
        let request = frame(o, &[id, 0x55, 0xAA, 0x80]);
        return Some(keyboard(
            "AJAZZ AF82",
            vec![
                Way::new(Output, request.clone(), |_| None).converse(move |channel, _| {
                    let info =
                        super::hid::transact(channel, &request, Duration::from_millis(600), |r| {
                            (r.len() >= 41 && r[3] == 0x80 && r[4] == 0x20 && r[25..27] == [1, 4])
                                .then(|| r.to_vec())
                        })?;
                    if info[2] != 0xAA {
                        let linked = super::hid::transact(
                            channel,
                            &frame(o, &[id, 0x55, 0xBB, 0]),
                            Duration::from_millis(600),
                            |r| {
                                (r.len() >= 11 && r[2] == 0xBB && !(r[4..7] == [0x80, 0xFF, 0xFF]))
                                    .then(|| r[5] & 0x80 != 0)
                            },
                        )?;
                        if !linked {
                            return asleep();
                        }
                    }
                    if info[5] & 0xC0 == 0xC0 {
                        return level(100, false);
                    }
                    (info[6] <= 100).then_some(Reading {
                        percent: Some(info[6]),
                        charging: info[5] & 0x80 != 0,
                        asleep: false,
                    })
                }),
            ],
        ));
    }
    if lower.replace(' ', "").contains("ahm10max")
        && vendor_page(c)
        && c.input_ids.contains(&0x55)
        && i >= 4
        && o >= 64
    {
        return Some(headset(
            "AJAZZ AHM10 MAX",
            vec![Way::new(Output, frame(64, &[0x55, 0x65, 1]), |r| {
                if r.len() < 4 || r[..2] != [0x55, 0x65] {
                    return None;
                }
                if r[3] == 0x1A {
                    return asleep();
                }
                ([2, 3, 4].contains(&r[3]) && r[2] <= 100).then(|| Reading {
                    percent: Some(r[2]),
                    charging: r[3] == 3,
                    asleep: false,
                })
            })
            .undeclared()],
        ));
    }

    // Aula.cs: exact SC380, Neos75, L9 family and A9 headset.
    if v == 0x258A && (p == 0x0138 || p == 0x0136 && f == 520) && collection(c, 0xFF02, 2) && f >= 9
    {
        let mut req = vec![9, 0, 9, 1, 1, 0, 1, 0];
        req[1] = sum(&req[2..]);
        return Some(mouse(
            "AULA SC380 Pro",
            vec![Way::new(Feature, req, |r| {
                if r.len() >= 9 && r[0] == 9 && r[2..8] == [9, 1, 1, 0, 1, 0] {
                    level(r[8], false)
                } else {
                    None
                }
            })],
        ));
    }
    const AULA_BOOTS: &[u16] = &[
        0x28EB, 0x28EC, 0x28ED, 0x28EE, 0x28F8, 0x28FA, 0x28FC, 0x28FE, 0x2900, 0x2EE1, 0x2EE3,
        0x2EE5, 0x2EE7, 0x2EE9, 0x2EEB, 0x2EED, 0x2EEF, 0x2EF1, 0x2EF3, 0x2EF5, 0x2EF7, 0x2EF9,
        0x2EFB, 0x2EFD, 0x2EFF, 0x2F01, 0x2F03, 0x2F05, 0x2F07, 0x2F09, 0x2F0B, 0x2F0D, 0x2F0F,
        0x2F11, 0x2F13, 0x2F15, 0x2F17, 0x2F19, 0x2F1B, 0x2F1D, 0x2F1F, 0x2F21, 0x2F23,
    ];
    let kin = matches!(
        (v, p, lower.as_str()),
        (0x384C, 0x1258 | 0x2262, "v3 ultra b")
            | (0x1A86, 0x00BB, "6011 receiver")
            | (0x1A86, 0x00BA, "6011 mouse")
    );
    if ((v == 0x38A6 && !AULA_BOOTS.contains(&p) && !lower.contains("boot")) || kin)
        && collection(c, 0xFFA8, 2)
        && i >= 19
        && o >= 3
    {
        return Some(mouse(
            match p {
                0x28E9 => "AULA SC800 Max",
                0x28FD => "AULA L9 Ultra",
                _ => "AULA Mouse",
            },
            vec![Way::new(Output, vec![0x0B, 0x81], |r| {
                if r.len() >= 19 && r[..2] == [0x0A, 0x81] && r[17] <= 1 {
                    level(r[18], r[17] == 1)
                } else {
                    None
                }
            })],
        ));
    }
    if collection(c, 0xFF60, 0x61)
        && o >= 33
        && i >= 33
        && (c.output_ids.is_empty() || c.output_ids.contains(&0))
        && ((v, p) == (0x6D66, 0x8572) && lower.contains("neos75")
            || (v, p) == (0x1EA7, 0x4884) && lower == "aula-neos75")
    {
        let mut req = frame(33, &[0, 0x51, 0x16]);
        let crc = crc16(&req[1..]).to_le_bytes();
        req[7..9].copy_from_slice(&crc);
        return Some(keyboard(
            "AULA Neos75",
            vec![Way::new(Output, req, |r| {
                if r.len() >= 32 && r[..3] == [0x51, 0x16, 0] && r[5] >= 1 && r[9] <= 2 {
                    level(r[8], [1, 2].contains(&r[9]))
                } else {
                    None
                }
            })
            .timed(800)
            .strip()],
        ));
    }
    if (v, p) == (0x38A6, 0x001D)
        && swap_matches(c.usage_page, 0xFF90)
        && c.usage == 1
        && i >= 4
        && o >= 64
        && ["aula-a9", "aula-a9 pc"].contains(&lower.as_str())
    {
        return Some(headset(
            "AULA A9",
            vec![Way::new(Output, frame(64, &[0x55, 0x65, 0]), |r| {
                if r.len() < 4 || r[..2] != [0x55, 0x65] || r[3] == 0 {
                    return None;
                }
                if r[3] == 0x1A {
                    asleep()
                } else {
                    level(r[2], [3, 4].contains(&r[3]))
                }
            })
            .timed(1000)
            .undeclared()],
        ));
    }

    // NuPhy.cs and GravaStar.cs. Gcome vendor is shared; exclude other known devices.
    let gravastar_v75 = v == 0x19F5 && [0xFB8E, 0xFB96, 0xFB97, 0xFB98].contains(&p);
    let excluded = [
        0x1021, 0x1022, 0x1023, 0x1024, 0x1025, 0x103D, 0x103E, 0x1041, 0x1045, 0x32F5, 0x6100,
        0x6112, 0x6113, 0x6120, 0x6130, 0x6131, 0x6132, 0x6135, 0x6136, 0x6138, 0xFE70, 0xFE71,
        0xFEE0, 0xB016, 0xAF78, 0x1020, 0x8A04, 0xAF0F, 0xFE00, 0xFF02, 0xFF20, 0xFF5A,
    ]
    .contains(&p)
        || (0x0700..=0x07FF).contains(&p)
        || (0x6F00..=0x6FFF).contains(&p)
        || ["upgrader", "boot", "dfu"]
            .iter()
            .any(|part| lower.contains(part));
    if v == 0x19F5
        && c.usage_page == 1
        && c.usage == 0
        && i == 65
        && o == 65
        && (gravastar_v75 || !excluded)
    {
        let way = |offset| {
            Way::new(Output, nuphy_request(offset), move |r| {
                nuphy_battery(r, offset)
            })
            .timed(400)
            .attempts(1)
            .strip()
        };
        if gravastar_v75 {
            return Some(keyboard("GravaStar Mercury V75 Ultra", vec![way(0x20)]));
        }
        let wh80 = [0x8F01, 0xA011, 0x6139].contains(&p);
        let mut ways = Vec::new();
        if wh80 {
            ways.push(Way::new(Output, vec![0], |_| None).converse(|channel, _| {
                if !channel.write(0, &frame(65, &[0, 0x55, 4, 0, 0x10, 0x10, 0, 0, 0])) {
                    return None;
                }
                let mode = receive(channel, Duration::from_millis(400), |r| {
                    if let Some(read) = nuphy_push(r) {
                        return Some(Err(read));
                    }
                    let r = strip_zero(r);
                    (r.len() >= 9
                        && r[..3] == [0xAA, 4, 0]
                        && r[4] >= 1
                        && r[5..8] == [0, 0, 0]
                        && r[3] == sum(&r[4..r.len().min(64)])
                        && r[8] <= 7)
                        .then(|| Ok(r[8]))
                })?;
                let mode = match mode {
                    Ok(mode) => mode,
                    Err(read) => return Some(read),
                };
                let offset = u16::from(mode) * 0x40 + 0x20;
                super::hid::transact(
                    channel,
                    &nuphy_request(offset),
                    Duration::from_millis(400),
                    |r| nuphy_battery(r, offset),
                )
            }));
        }
        ways.push(way(0x60));
        ways.push(way(0x20));
        if wh80 {
            ways.push(way(0xA0));
        }
        return Some(keyboard(
            if wh80 { "NuPhy WH80" } else { "NuPhy keyboard" },
            ways,
        ));
    }
    if v == 0x372E && [0x10E5, 0x10FE].contains(&p) && collection(c, 0xFF60, 0x61) && o >= 64 {
        let id = c.output_ids.iter().copied().filter(|&x| x != 0).min()?;
        return Some(keyboard(
            "GravaStar Mercury K98 Pro",
            vec![Way::new(Output, bytech_request(id), |r| {
                if r.len() >= 9 && r[1] == 0x87 {
                    level(r[7], r[8] & 0xF0 != 0)
                } else {
                    None
                }
            })],
        ));
    }
    if (v, p) == (0x372E, 0x106C) && collection(c, 0xFF60, 0x61) && o == 20 && i >= 20 {
        let id = c.output_ids.iter().copied().filter(|&x| x != 0).min()?;
        return Some(keyboard(
            "8K Wireless Keyboard",
            vec![Way::new(Output, vec![id], |_| None)
                .converse(move |channel, col| gravastar_read(channel, col, id))],
        ));
    }
    if v == 0x362D
        && [0xFF1E, 0xFF08, 0xFF1A, 0xFF1C, 0xFF1B, 0xFF1D].contains(&p)
        && !(c.usage_page == 1 && c.usage != 0 || c.usage_page == 0xC)
        && c.output_ids.contains(&0xB3)
        && i >= 21
    {
        let mut way = Way::new(Output, vec![0xB3, 6], |r| {
            if r.len() >= 21 && r[..2] == [0xB4, 6] {
                level(r[20] & 0x7F, r[20] & 0x80 != 0)
            } else {
                None
            }
        })
        .timed(500);
        if [0xFF1C, 0xFF1D].contains(&p) && c.output_ids.contains(&0xB5) {
            way = way.gate(frame(21, &[0xB5, 3]), |r| {
                (r.len() >= 18 && r[..2] == [0xB6, 3]).then(|| r[7] | r[12] | r[17] != 0)
            });
        }
        return Some(mouse(
            match p {
                0xFF1E => "GravaStar S1",
                0xFF1B | 0xFF1D => "GravaStar R1",
                _ => "GravaStar S1 Pro",
            },
            vec![way],
        ));
    }
    // Darkrim.cs: open only the documented Jieli receiver's vendor collection; check the reply CRC and TLV.
    if (v, p) == (0x3654, 0x6901)
        && swap_matches(c.usage_page, 0xFF02)
        && c.usage == 2
        && matches!(mi, None | Some(3))
        && i >= 65
        && o >= 65
    {
        return Some(headset(
            "DARKRIM SHADOW",
            vec![Way::new(
                Output,
                frame(
                    65,
                    &[0, 0xFE, 0, 0x10, 0, 2, 0, 0, 3, 0, 9, 1, 0, 0xE2, 0x3C],
                ),
                darkrim,
            )
            .timed(1000)
            .strip()],
        ));
    }
    wobrainy(c)
}

fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0xFFFFu16;
    for &b in data {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}
fn nuphy_request(offset: u16) -> Vec<u8> {
    let [lo, hi] = offset.to_le_bytes();
    frame(
        65,
        &[
            0,
            0x55,
            5,
            0,
            1u8.wrapping_add(lo).wrapping_add(hi),
            1,
            lo,
            hi,
            0,
        ],
    )
}
fn nuphy_push(r: &[u8]) -> Option<Reading> {
    let r = strip_zero(r);
    if r.len() < 4 || r[..2] != [0xFA, 0xFB] {
        return None;
    }
    if r[2] == 7 && r.len() >= 6 && r[4] <= 4 {
        return level(r[5], [1, 2, 3].contains(&r[4]));
    }
    if r[2] == 6 && r[3] == 0 {
        asleep()
    } else {
        None
    }
}
fn nuphy_battery(r: &[u8], offset: u16) -> Option<Reading> {
    let r = strip_zero(r);
    let [lo, hi] = offset.to_le_bytes();
    if r.len() >= 9 && r[..3] == [0xAA, 5, 0] && r[4..8] == [1, lo, hi, 0] {
        if r[3] != sum(&r[4..r.len().min(64)]) {
            return None;
        }
        return level(r[8] & 0x7F, r[8] & 0x80 != 0);
    }
    nuphy_push(r)
}

// GravaStar.cs: the 8K receiver's 14-byte pieces and acknowledgements.
#[derive(Clone, Copy)]
struct Piece<'a> {
    count: u8,
    number: u8,
    sync: u8,
    data: &'a [u8],
}
fn piece(r: &[u8], id: u8) -> Option<Piece<'_>> {
    if r.len() < 6 || r[0] != id || r[1] != 0x66 {
        return None;
    }
    let (count, number, len) = (r[2] & 0x7F, r[3] & 0x7F, usize::from(r[4] & 0x7F));
    let sync = (r[2] & 0x80) >> 5 | (r[3] & 0x80) >> 6 | (r[4] & 0x80) >> 7;
    if len > 14
        || r.len() <= 5 + len
        || r[5 + len] != sum(&r[1..5 + len])
        || len > 0 && (number == 0 || number > count)
    {
        return None;
    }
    Some(Piece {
        count,
        number,
        sync,
        data: &r[5..5 + len],
    })
}
fn gravastar_read(
    channel: &mut dyn HidChannel,
    col: &HidCollectionInfo,
    id: u8,
) -> Option<Reading> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;
    static SYNCS: OnceLock<Mutex<HashMap<String, u8>>> = OnceLock::new();
    let request = bytech_request(id);
    let mut frames = Vec::new();
    {
        let mut states = SYNCS
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .ok()?;
        let sync = states.entry(col.path.clone()).or_insert(0);
        let count = request.len().div_ceil(14) as u8;
        for (n, data) in request.chunks(14).enumerate() {
            *sync = (*sync + 1) & 7;
            let mut r = frame(
                20,
                &[
                    id,
                    0x66,
                    count | (*sync & 4) << 5,
                    (n as u8 + 1) | (*sync & 2) << 6,
                    data.len() as u8 | (*sync & 1) << 7,
                ],
            );
            r[5..5 + data.len()].copy_from_slice(data);
            r[5 + data.len()] = sum(&r[1..5 + data.len()]);
            frames.push(r);
        }
    }
    let deadline = Instant::now() + Duration::from_millis(2500);
    let mut pieces: Vec<Vec<u8>> = Vec::new();
    let mut expected = 0;
    let mut last = None;
    let mut answer = None;
    let mut linked = true;
    let mut consume = |channel: &mut dyn HidChannel, r: &[u8], awaited: Option<Piece<'_>>| {
        if r.len() >= 7 && r[1] == 0x0A && r[5] == 2 {
            linked = r[6] != 0;
            return false;
        }
        let Some(p) = piece(r, id) else {
            return false;
        };
        if p.data.is_empty() {
            return awaited
                .is_some_and(|a| (a.count, a.number, a.sync) == (p.count, p.number, p.sync));
        }
        let mut ack = frame(20, &[id, r[1], r[2], r[3], r[4] & 0x80]);
        ack[5] = sum(&ack[1..5]);
        if !channel.write(0, &ack) {
            return false;
        }
        if last == Some((p.sync, p.number)) && p.number != 1 {
            return false;
        }
        last = Some((p.sync, p.number));
        if p.number == 1 {
            pieces.clear();
            expected = p.count;
        }
        if p.count != expected || usize::from(p.number) != pieces.len() + 1 {
            return false;
        }
        pieces.push(p.data.to_vec());
        if pieces.len() == usize::from(expected) {
            let mut msg: Vec<u8> = pieces.drain(..).flatten().collect();
            if msg.first() == Some(&request[1]) {
                msg.insert(0, id);
            }
            if msg.len() >= 9 && msg[0] == id && msg[1] == 0x87 {
                answer = level(msg[7], msg[8] & 0xF0 != 0);
            }
        }
        false
    };
    for request in frames {
        let awaited = piece(&request, id)?;
        let mut acked = false;
        for _ in 0..3 {
            if Instant::now() >= deadline || !channel.write(0, &request) {
                return None;
            }
            let ack_by = deadline.min(Instant::now() + Duration::from_millis(150));
            while Instant::now() < ack_by {
                let Some(r) = channel.read(ack_by.saturating_duration_since(Instant::now())) else {
                    break;
                };
                if consume(channel, &r, Some(awaited)) {
                    acked = true;
                    break;
                }
            }
            if acked {
                break;
            }
        }
        if !acked {
            return None;
        }
    }
    let reply_by = deadline.min(Instant::now() + Duration::from_millis(1200));
    while Instant::now() < reply_by {
        let Some(r) = channel.read(reply_by.saturating_duration_since(Instant::now())) else {
            break;
        };
        consume(channel, &r, None);
    }
    drop(consume);
    if !linked {
        return asleep();
    }
    answer
}

fn wobrainy(c: &HidCollectionInfo) -> Option<Family> {
    use Transport::*;
    let p = c.product_id;
    let i = c.input_len;
    let o = c.output_len;
    let lower = c.product_name.to_ascii_lowercase();
    if c.vendor_id != 0x36B0 || !swap_matches(c.usage_page, 0xFF60) || c.usage != 0x61 {
        return None;
    }
    if [0x3071, 0x3075, 0x3091, 0x3098].contains(&p) && i == 257 && o == 257 {
        let receiver = [0x3071, 0x3091].contains(&p);
        let mut way = Way::new(Output, frame(257, &[0, 0xBE, 0xBB, 4, 0xED]), wob_battery)
            .timed(1000)
            .strip();
        if receiver {
            way = way
                .gap(300)
                .before(vec![frame(257, &[0, 0xBE, 0x93, 5, 1, 0xED])])
                .after(vec![frame(257, &[0, 0xBE, 0x93, 5, 0, 0xED])])
                .gate(frame(257, &[0, 0xBE, 0x65, 4, 0xED]), |r| {
                    if r.len() < 5 || r[..3] != [0xBE, 0x65, 5] || r[4] != 0xED {
                        return None;
                    }
                    match r[3] {
                        0 => Some(false),
                        1 => Some(true),
                        _ => None,
                    }
                });
        }
        let mut ways = vec![way];
        if receiver {
            ways.push(
                Way::new(Listen, vec![], wob_battery)
                    .timed(5500)
                    .attempts(1)
                    .strip(),
            );
        }
        return Some(keyboard(
            if [0x3071, 0x3075].contains(&p) {
                "WOBKEY Rainy75 V2"
            } else {
                "WOBKEY Rainy98"
            },
            ways,
        ));
    }
    let receiver = p == 0x3002
        && !lower.contains("urx")
        && ["pmo", "wob", "aurora", "wave", "zen"]
            .iter()
            .any(|part| lower.contains(part))
        && [33, 65].contains(&i)
        && o == i;
    if receiver || [0x3004, 0x3009, 0x3025].contains(&p) && i == 65 && o == 65 {
        let chunk = if o >= 65 { 0x38 } else { 0x18 };
        let request = |cmd, size| frame(o, &[0, 0xAA, cmd, 0, 0, size]);
        let mut way = Way::new(Output, request(0x30, 0x18), |r| {
            if r.len() >= 10 && r[..5] == [0xAA, 0x30, 0, 0, 0x18] && r[7] == 0x55 && r[9] <= 2 {
                level(r[8], r[9] == 1)
            } else {
                None
            }
        })
        .timed(800)
        .strip()
        .before(vec![request(0x10, chunk)])
        .after(vec![request(0x11, chunk)]);
        if receiver {
            way = way.gate(request(0xD0, 0x18), |r| {
                if r.len() < 14 || r[..2] != [0xAA, 0xD0] {
                    return None;
                }
                match r[13] {
                    4 => Some(true),
                    0..=3 => Some(false),
                    _ => None,
                }
            });
        }
        return Some(keyboard(
            match p {
                0x3004 => "PMO Aurora80",
                0x3009 => "PMO Wave75",
                0x3025 => "WOBKEY Zen 65",
                _ => "PMO / WOBKEY",
            },
            vec![way],
        ));
    }
    None
}
fn wob_battery(r: &[u8]) -> Option<Reading> {
    if r.len() < 6 || r[..2] != [0xBE, 0xBB] {
        return None;
    }
    let valid = match r[2] {
        6 => r[5] == 0xED,
        0 => r[5] == 0xED && r[6..].iter().all(|&b| b == 0),
        10 => r.get(9) == Some(&0xED),
        14 => r.get(13) == Some(&0xED),
        _ => false,
    };
    if valid && r[4] <= 2 {
        level(r[3], r[4] == 2)
    } else {
        None
    }
}

fn darkrim(r: &[u8]) -> Option<Reading> {
    if r.len() < 11 || r[0] != 0xFE || r[2] != 0x11 {
        return None;
    }
    let len = usize::from(r[7]);
    let end = 9 + len;
    if len < 3
        || end + 2 > r.len()
        || crc16(&r[..end]) != u16::from_be_bytes([r[end], r[end + 1]])
        || r[9] != 1
    {
        return None;
    }
    let values = usize::from(r[10]).min(len - 2);
    if values == 0 {
        return None;
    }
    let values = &r[11..11 + values];
    let valid: Vec<u8> = values
        .iter()
        .take(2)
        .copied()
        .filter(|b| (1..=100).contains(&(b & 0x7F)))
        .collect();
    if !valid.is_empty() {
        return level(
            valid.iter().map(|b| b & 0x7F).min()?,
            valid.iter().any(|b| b & 0x80 != 0),
        );
    }
    if values.len() > 1 && values.iter().take(3).all(|&b| b == 0) {
        asleep()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::HidCollectionInfo;
    use crate::batteries::hid::fake::{collection, FakeHid, Sent};

    fn output_case(
        mut col: HidCollectionInfo,
        request: Vec<u8>,
        reply: Vec<u8>,
        percent: u8,
        charging: bool,
    ) {
        col.output_ids.insert(request[0]);
        let io = FakeHid::new(vec![col], move |_, sent| match sent {
            Sent::Write(bytes) if bytes.starts_with(&request) => vec![reply.clone()],
            _ => vec![],
        });
        let readings = io.read();
        assert_eq!(readings.len(), 1, "{:?}", io.writes());
        assert_eq!(
            (readings[0].battery, readings[0].charging),
            (Some(percent), Some(charging)),
            "{:?}",
            readings
        );
    }

    fn feature_case(
        mut col: HidCollectionInfo,
        request: Vec<u8>,
        reply: Vec<u8>,
        percent: u8,
        charging: bool,
    ) {
        col.feature_ids.insert(request[0]);
        let io = FakeHid::new(vec![col], move |_, sent| match sent {
            Sent::GetFeature { id, after } if *id == request[0] && after.starts_with(&request) => {
                vec![reply.clone()]
            }
            _ => vec![],
        });
        let readings = io.read();
        assert_eq!(readings.len(), 1, "{:?}", io.writes());
        assert_eq!(
            (readings[0].battery, readings[0].charging),
            (Some(percent), Some(charging)),
            "{:?}",
            readings
        );
    }

    #[test]
    fn additional_mice_and_keyboards_use_their_documented_reports() {
        let mut gs = collection(0x05AC, 0x024F, 0, 0xFFB5, 1, 1);
        gs.input_len = 8;
        gs.output_len = 8;
        output_case(
            gs,
            vec![0xB5, 1],
            vec![0xB5, 1, 0, 43, 0, 0, 0, 0],
            43,
            false,
        );
        output_case(
            collection(0x373B, 0x111F, 1, 0xFF60, 0x61, 1),
            vec![0, 2, 0x96, 0x24],
            vec![0, 2, 0x96, 0x24, 44, 1],
            44,
            true,
        );
        output_case(
            collection(0x372E, 0x106D, 1, 0xFF60, 0x61, 1),
            vec![9, 0x87],
            vec![9, 0x87, 0, 0, 0, 0, 0, 45, 0x10],
            45,
            true,
        );
        output_case(
            collection(0x320F, 0x22A4, 1, 0xFF1C, 0x92, 1),
            vec![4, 0, 0, 0x1A, 6],
            vec![4, 0, 0, 0x1A, 6, 0, 0, 0, 46, 0],
            46,
            false,
        );
        let mut keychron = vec![0; 21];
        keychron[..2].copy_from_slice(&[0xB4, 6]);
        keychron[20] = 0x80 | 47;
        output_case(
            collection(0x3434, 0x1234, 1, 0xFFC1, 1, 1),
            vec![0xB3, 6],
            keychron,
            47,
            true,
        );
        output_case(
            collection(0x369B, 0x00B3, 1, 0xFFA0, 2, 1),
            vec![0xA0, 0x50],
            vec![0xA1, 0x50, 0, 0, 4, 2, 2, 0x25, 48],
            48,
            false,
        );
        output_case(
            collection(0x369B, 0x0234, 1, 0xFFA0, 2, 1),
            vec![0xA0, 2],
            vec![0xA1, 2, 0x25, 49, 0],
            49,
            false,
        );
        let mut aula = collection(0x320F, 0x22BA, 1, 0xFF1C, 0x92, 1);
        aula.product_name = "AULA-V9Pro+".into();
        output_case(
            aula,
            vec![4, 0, 0, 0x1A, 0],
            vec![4, 0, 0, 0x1A, 0, 0, 0, 0, 50, 1],
            50,
            true,
        );
        let mut vancer = collection(0x373E, 0x0066, 1, 0xFFFF, 0, 1);
        vancer.feature_len = 65;
        feature_case(
            vancer,
            vec![0, 0, 0, 2, 2, 0, 0x83],
            vec![0, 0xA1, 0, 0, 0, 0, 0x83, 0, 51],
            51,
            false,
        );
        let mut lingbao = collection(0x088D, 0x052F, 1, 0xFF00, 1, 1);
        lingbao.product_name = "wireless-receiver".into();
        lingbao.feature_len = 33;
        lingbao.feature_ids.insert(0x0F);
        let io = FakeHid::new(vec![lingbao], |_, sent| match sent {
            Sent::GetFeature { id: 0x0F, .. } => {
                let mut reply = vec![0; 33];
                reply[0] = 0x0F;
                reply[7..11].copy_from_slice(b"M536");
                reply[13..15].copy_from_slice(b"LX");
                reply[18] = 52;
                vec![reply]
            }
            _ => vec![],
        });
        assert_eq!(io.read()[0].battery, Some(52));
    }

    #[test]
    fn xiberia_dongle_identifies_the_paired_mouse_and_iton_reads_tlv() {
        let mut ds = collection(0x36F9, 0xAA20, 1, 0xFF0A, 1, 1);
        ds.input_len = 65;
        ds.output_len = 65;
        ds.output_ids.insert(0);
        let mut iton = collection(0x36F9, 0xAA05, 1, 0xFFA0, 2, 2);
        iton.output_ids.insert(0xA0);
        let io = FakeHid::new(vec![ds, iton], |_, sent| match sent {
            Sent::Write(data) if data.starts_with(&[0, 0xAA, 0x12]) => {
                vec![vec![0, 0x55, 0x12, 5, 0, 1, 59, 0, 1, 1]]
            }
            Sent::Write(data) if data.starts_with(&[0, 0xAA, 0x14]) => {
                vec![vec![0, 0x55, 0x14, 5, 0, 1, 0xF9, 0x36, 0x23, 0xAA]]
            }
            Sent::Write(data) if data.starts_with(&[0xA0, 2, 0x25]) => {
                vec![vec![0xA1, 2, 0xFF, 2, 0x25, 1, 62]]
            }
            _ => vec![],
        });
        let readings = io.read();
        assert_eq!(readings.len(), 2);
        assert!(readings
            .iter()
            .any(|r| r.name == "XIBERIA X7 Pro Max" && r.battery == Some(59)));
        assert!(readings
            .iter()
            .any(|r| r.name == "XIBERIA EX02" && r.battery == Some(62)));
    }

    #[test]
    fn magic_mouse_and_incott_read_input_without_writing() {
        let mut magic = collection(0x05AC, 0x0269, 0, 0xFF00, 1, 1);
        magic.input_ids.insert(0x90);
        let incott = collection(0x093A, 0x522C, 0, 0xFF05, 1, 2);
        let io = FakeHid::new(vec![magic, incott], |_, sent| match sent {
            Sent::GetInput(0x90) => vec![vec![0x90, 2, 71]],
            Sent::ReadInput => vec![vec![9, 0x80 | 62, 0]],
            _ => vec![],
        });
        let readings = io.read();
        assert_eq!(readings.len(), 2);
        assert!(readings
            .iter()
            .any(|r| r.battery == Some(71) && r.charging == Some(true)));
        assert!(readings
            .iter()
            .any(|r| r.battery == Some(62) && r.charging == Some(true)));
        assert!(io.writes().is_empty());
    }

    #[test]
    fn feature_receivers_accept_only_the_declared_report() {
        let mut glorious = collection(0x258A, 0x2022, 0, 0xFFFF, 1, 1);
        glorious.feature_len = 65;
        glorious.feature_ids.insert(0);
        let mut pulsar = collection(0x3710, 0x5403, 3, 0xFFFF, 1, 2);
        pulsar.feature_len = 65;
        pulsar.feature_ids.insert(0);
        let mut wrong = glorious.clone();
        wrong.path.push_str("wrong");
        wrong.container = Some([3; 16]);
        wrong.feature_ids.clear();
        let io = FakeHid::new(vec![glorious, pulsar, wrong], |path, sent| match sent {
            Sent::GetFeature { id: 0, after }
                if path.contains("vid_258a") && after.get(6) == Some(&0x83) =>
            {
                vec![vec![0, 0xA1, 0, 0, 0, 0, 0x83, 1, 81]]
            }
            Sent::GetFeature { id: 0, after }
                if path.contains("vid_3710") && after.get(3) == Some(&0x81) =>
            {
                vec![vec![0, 1, 8, 0x81, 1, 0, 0, 73]]
            }
            _ => vec![],
        });
        let readings = io.read();
        assert_eq!(readings.len(), 2);
        assert!(readings
            .iter()
            .any(|r| r.battery == Some(81) && r.charging == Some(true)));
        assert!(readings
            .iter()
            .any(|r| r.battery == Some(73) && r.charging == Some(false)));
        assert!(io
            .sent
            .borrow()
            .iter()
            .all(|(path, _)| !path.ends_with("wrong")));
    }

    #[test]
    fn wired_protocol_replies_are_checked_before_accepting_a_level() {
        let mut vgn = collection(0x391D, 0x1A01, 0, 0xFF01, 0x0010, 1);
        vgn.input_len = 65;
        vgn.output_len = 65;
        vgn.output_ids.insert(0);
        let mut urx = collection(0x36B0, 0x3002, 1, 0xFF60, 0x61, 2);
        urx.product_name = "URX Core75".into();
        urx.input_len = 33;
        urx.output_len = 33;
        urx.output_ids.insert(0);
        let io = FakeHid::new(vec![vgn, urx], |path, sent| match sent {
            Sent::Write(data) if path.contains("vid_391d") && data[..3] == [0, 0x55, 0x30] => vec![
                vec![0, 0x55, 0x30, 0, 0, 0, 0, 0, 0, 99, 1],
                vec![0, 0x55, 0x30, 0, 0, 0, 0, 0, 0, 67, 0],
            ],
            Sent::Write(data) if path.contains("vid_36b0") && data[..4] == [0, 8, 0, 7] => {
                vec![vec![0, 8, 0, 6, 99], vec![0, 8, 0, 7, 54]]
            }
            _ => vec![],
        });
        let readings = io.read();
        assert_eq!(readings.len(), 2);
        assert!(readings.iter().any(|r| r.battery == Some(67)));
        assert!(readings.iter().any(|r| r.battery == Some(54)));
    }
}

// Xiberia's mouse firmware uses two unrelated descriptor shapes, separate from its headsets.
fn xiberia_mouse(col: &HidCollectionInfo) -> Option<bool> {
    if (col.vendor_id == 0x36F9
        || col.vendor_id == 0x3554 && [0x1111, 0x1112].contains(&col.product_id))
        && collection(col, 0xFF0A, 1)
        && col.input_len >= 65
        && col.output_len >= 65
        && (col.output_ids.contains(&0) || col.output_ids.is_empty() && col.input_ids.contains(&0))
    {
        return Some(true);
    }
    (col.vendor_id == 0x36F9
        && collection(col, 0xFFA0, 2)
        && col.input_len >= 33
        && col.output_len >= 33
        && col.output_ids.contains(&0xA0))
    .then_some(false)
}

fn xiberia_model(vid: u16, pid: u16) -> Option<&'static str> {
    Some(match (vid, pid) {
        (0x36F9, 0xAA10) => "XIBERIA X7",
        (0x36F9, 0xAA23) => "XIBERIA X7 Pro Max",
        (0x36F9, 0xAA25) => "XIBERIA X7 Ultra Max",
        (0x36F9, 0xAA21) => "XIBERIA X7S Ultra Max",
        (0x36F9, 0xAA27) => "XIBERIA Z7 Pro Max",
        (0x36F9, 0xAA28) => "XIBERIA Z7 Ultra Max",
        (0x3554, 0x1111 | 0x1112) => "XIBERIA M7",
        (0x36F9, 0xAA02 | 0xAA03 | 0xAA04) => "XIBERIA EX02 PRO",
        (0x36F9, 0xAA05) => "XIBERIA EX02",
        _ => return None,
    })
}

fn xiberia_ds(r: &[u8]) -> Option<Reading> {
    if r.len() < 7 || r[..3] != [0, 0x55, 0x12] || r[3] == 1 {
        return None;
    }
    let len = usize::from(r[3]);
    if len >= 5 && len <= r.len() - 5 && r.len() >= 10 && r[8] & 0xF == 1 && r[9] == 0 {
        return asleep();
    }
    if r[6] == 0 && (len == 0 || len >= 3) && r.get(7) == Some(&1) {
        return level(100, r[5] == 1);
    }
    level(r[6], r[5] == 1)
}

fn xiberia_iton(r: &[u8]) -> Option<u8> {
    if r.len() < 4 || r[..2] != [0xA1, 2] {
        return None;
    }
    if r[2] == 0x25 {
        return (1..=100).contains(&r[3]).then_some(r[3]);
    }
    let mut at = if r[2] == 0xFF { 3 } else { 2 };
    let mut value = None;
    while at < r.len() {
        if r[at] == 0 {
            return r[at..].iter().all(|&b| b == 0).then_some(value).flatten();
        }
        if at + 3 > r.len() || r[at] != 2 {
            return None;
        }
        let len = usize::from(r[at + 2]);
        if len == 0 || at + 3 + len > r.len() {
            return None;
        }
        if r[at + 1] == 0x25 {
            if value.is_some() || !(1..=100).contains(&r[at + 3]) {
                return None;
            }
            value = Some(r[at + 3]);
        }
        at += 3 + len;
    }
    value
}

fn poll_xiberia_mice(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    for (device, cols) in by_device(collections, |col| xiberia_mouse(col).is_some()) {
        if pass.claimed(&device) {
            continue;
        }
        let first = cols[0];
        let source = format!("xiberia-mouse:{device}");
        if io.process_running("XIBERIA HUB.exe") {
            pass.keep(source, first);
            continue;
        }
        if pass.reuse_if_idle(io, &source, first) {
            continue;
        }
        let previous = pass.previous(&source).map(|reading| reading.name.clone());
        let answer = cols.iter().find_map(|&col| {
            let ds = xiberia_mouse(col)?;
            let mut channel = io.open(&[col], true)?;
            let mut name = xiberia_model(col.vendor_id, col.product_id)
                .map(str::to_owned)
                .or_else(|| previous.clone());
            let (reading, charging) = if ds {
                channel.flush();
                let request = frame(65, &[0, 0xAA, 0x12, 0, 0]);
                let reading = (0..5).find_map(|_| {
                    if !channel.write(0, &request) {
                        return None;
                    }
                    receive(channel.as_mut(), Duration::from_millis(350), xiberia_ds)
                })?;
                if reading.asleep {
                    return None;
                }
                if col.vendor_id == 0x36F9
                    && [0xAA20, 0xAA22].contains(&col.product_id)
                    && name
                        .as_deref()
                        .is_none_or(|n| n == col.product_name || n == "XIBERIA mouse")
                {
                    if channel.write(0, &frame(65, &[0, 0xAA, 0x14, 0, 0])) {
                        name = receive(channel.as_mut(), Duration::from_millis(350), |r| {
                            if r.len() < 10
                                || r[..3] != [0, 0x55, 0x14]
                                || r[3] < 5
                                || usize::from(r[3]) > r.len() - 5
                                || r[4] != 0
                                || r[5] != 1
                            {
                                return None;
                            }
                            xiberia_model(
                                u16::from_le_bytes([r[6], r[7]]),
                                u16::from_le_bytes([r[8], r[9]]),
                            )
                            .map(str::to_owned)
                        })
                        .or(name);
                    }
                }
                (reading.percent?, Some(reading.charging))
            } else {
                let value = [frame(33, &[0xA0, 2, 0x25]), frame(33, &[0xA0, 2])]
                    .into_iter()
                    .find_map(|request| {
                        super::hid::transact(
                            channel.as_mut(),
                            &request,
                            Duration::from_millis(500),
                            xiberia_iton,
                        )
                    })?;
                (value, None)
            };
            Some((
                col,
                name.unwrap_or_else(|| col.name_or("XIBERIA mouse")),
                reading,
                charging,
            ))
        });
        if let Some((col, name, percent, charging)) = answer {
            pass.answered(
                source,
                col,
                Found {
                    key: col.key(),
                    name,
                    kind: DeviceKind::Mouse,
                    container: col.container,
                    percent: Some(percent),
                    charging,
                },
            );
        } else {
            pass.silent(source, first, None);
        }
    }
}
