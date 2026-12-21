//! Every added HID brand's request and reply, read through [`FakeHid`] as the poll reads the real device.
//!
//! The replies are mostly the measured or documented frames of BrimDeck's own tests (Apache-2.0,
//! github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429, tests/BrimDeck.Tests/).
//! Copyright the BrimDeck authors; modified for Ridge.

use super::hid::fake::{collection, FakeHid, Sent};
use super::hid::{DeviceKind, HidCollectionInfo};
use DeviceKind::{Headphones, Keyboard, Mouse};

fn hex(text: &str) -> Vec<u8> {
    let digits: String = text.split_whitespace().collect();
    (0..digits.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&digits[at..at + 2], 16).unwrap())
        .collect()
}

/// `head` and zeros up to `len` bytes.
fn pad(len: usize, head: &str) -> Vec<u8> {
    let mut bytes = hex(head);
    bytes.resize(len.max(bytes.len()), 0);
    bytes
}

fn with(mut bytes: Vec<u8>, at: usize, value: u8) -> Vec<u8> {
    bytes[at] = value;
    bytes
}

fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, &b| sum.wrapping_add(b))
}

/// `len` bytes, the last the sum of the ones before it.
fn summed(len: usize, head: &str) -> Vec<u8> {
    let bytes = pad(len, head);
    let check = sum(&bytes[..len - 1]);
    with(bytes, len - 1, check)
}

/// A Compx frame: 17 bytes that sum to 0x55.
fn compx(head: &str) -> Vec<u8> {
    let bytes = pad(17, head);
    let check = 0x55u8.wrapping_sub(sum(&bytes[..16]));
    with(bytes, 16, check)
}

fn xor(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |x, b| x ^ b)
}

/// 64 bytes, byte 62 the XOR of those from `from`.
fn xored(from: usize, head: &str) -> Vec<u8> {
    let bytes = pad(64, head);
    let check = xor(&bytes[from..62]);
    with(bytes, 62, check)
}

trait Shape: Sized {
    fn sizes(self, input: usize, output: usize, feature: usize) -> Self;
    fn out(self, ids: &[u8]) -> Self;
    fn feat(self, ids: &[u8]) -> Self;
    fn inp(self, ids: &[u8]) -> Self;
    fn named(self, name: &str) -> Self;
}

impl Shape for HidCollectionInfo {
    fn sizes(mut self, input: usize, output: usize, feature: usize) -> Self {
        (self.input_len, self.output_len, self.feature_len) = (input, output, feature);
        self
    }
    fn out(mut self, ids: &[u8]) -> Self {
        self.output_ids.extend(ids);
        self
    }
    fn feat(mut self, ids: &[u8]) -> Self {
        self.feature_ids.extend(ids);
        self
    }
    fn inp(mut self, ids: &[u8]) -> Self {
        self.input_ids.extend(ids);
        self
    }
    fn named(mut self, name: &str) -> Self {
        self.product_name = name.into();
        self
    }
}

fn dev(vendor: u16, product: u16, mi: u8, page: u16, usage: u16) -> HidCollectionInfo {
    collection(vendor, product, mi, page, usage, 1).sizes(64, 64, 0)
}

/// What the device is told and answers: `> 08 04` a report sent (or a feature got after it was set) that starts so,
/// `? 83` a report got by its id alone, `<` a report sent unasked.
type Script = Vec<(&'static str, Vec<u8>)>;

fn answers(script: &[(&str, Vec<u8>)], sent: &Sent) -> Option<Vec<u8>> {
    script.iter().find_map(|(key, reply)| {
        let (kind, head) = key.split_at(1);
        let head = hex(head);
        let hit = match (kind, sent) {
            (">", Sent::Write(data) | Sent::SetFeature(data)) => data.starts_with(&head),
            (">", Sent::GetFeature { after, .. }) => after.starts_with(&head),
            ("?", Sent::GetFeature { id, .. } | Sent::GetInput(id)) => [*id] == head[..],
            ("<", Sent::ReadInput) => true,
            _ => false,
        };
        hit.then(|| reply.clone())
    })
}

fn fake(
    col: &HidCollectionInfo,
    script: Script,
    change: impl Fn(&Sent, Vec<u8>) -> Vec<u8> + 'static,
) -> FakeHid {
    FakeHid::new(vec![col.clone()], move |_, sent| {
        answers(&script, sent)
            .map(|reply| change(sent, reply))
            .into_iter()
            .collect()
    })
}

fn read_one(
    col: &HidCollectionInfo,
    script: &Script,
) -> (Option<u8>, Option<bool>, String, String) {
    let io = fake(col, script.clone(), |_, reply| reply);
    let list = io.read();
    assert_eq!(
        list.len(),
        1,
        "{:04X}:{:04X} sent {:02X?}",
        col.vendor_id,
        col.product_id,
        io.writes()
    );
    (
        list[0].battery,
        list[0].charging,
        list[0].categories[0].clone(),
        list[0].name.clone(),
    )
}

const ECHO_IS_ZERO: &[(u16, u16)] = &[
    (0x373B, 0x1119),
    (0x3057, 0x0001),
    (0x3710, 0x9604),
    (0x046A, 0x01E4),
    (0x35BB, 0xD00B),
    (0x0B05, 0x1AFA),
    (0x0B05, 0x1AD3),
];

/// The device answers `script`, and is listed with `want`. The same device answering nothing readable gives no level.
fn reads(col: HidCollectionInfo, script: Script, want: (impl Into<Option<u8>>, bool, DeviceKind)) {
    let id = format!("{:04X}:{:04X}", col.vendor_id, col.product_id);
    let (battery, charging, category, name) = read_one(&col, &script);
    assert_eq!(
        (battery, charging.unwrap_or(false), category.as_str()),
        (want.0.into(), want.1, want.2.category()),
        "{id} {name}"
    );
    assert!(!name.is_empty(), "{id}");

    // Its own request read back, or an empty report, is not a level.
    let echoed = |sent: &Sent, _| match sent {
        Sent::Write(data) | Sent::SetFeature(data) | Sent::GetFeature { after: data, .. } => {
            data.clone()
        }
        _ => Vec::new(),
    };
    for (what, list) in [
        ("echo", fake(&col, script.clone(), echoed).read()),
        (
            "empty",
            fake(&col, script.clone(), |_, _| Vec::new()).read(),
        ),
    ] {
        // BrimDeck reads these families' own request as 0 too: nothing in the frame tells the two apart.
        let zero = what == "echo" && ECHO_IS_ZERO.contains(&(col.vendor_id, col.product_id));
        assert!(
            list.iter()
                .all(|r| r.battery.is_none() || zero && r.battery == Some(0)),
            "{id} {what} read as {:?}",
            list[0].battery
        );
    }
    // A report cut short never panics.
    for len in [1, 2, 3, 5, 8, 13] {
        fake(&col, script.clone(), move |_, mut reply| {
            reply.truncate(len);
            reply
        })
        .read();
    }
}

/// The device's answers are understood as asleep, unlinked or not its own: nothing is listed.
fn silent(col: HidCollectionInfo, script: Script) {
    let list = fake(&col, script, |_, reply| reply).read();
    assert!(
        list.is_empty(),
        "{:04X}:{:04X} listed {:?}",
        col.vendor_id,
        col.product_id,
        list
    );
}

/// The collection is not one of the brand's: nothing is sent to it.
fn unasked(col: HidCollectionInfo) {
    let io = fake(&col, vec![(">", vec![0xFF; 64])], |_, reply| reply);
    assert!(io.read().is_empty());
    assert!(
        io.sent.borrow().is_empty(),
        "{:04X}:{:04X} sent {:02X?}",
        col.vendor_id,
        col.product_id,
        io.writes()
    );
}

fn fallback_name(col: HidCollectionInfo, script: Script) -> String {
    read_one(&col, &script).3
}

#[test]
fn rongyuan_receivers() {
    let config = |v, p| dev(v, p, 2, 0xFFFF, 2).sizes(0, 0, 65).feat(&[0]);
    let f7 = |tail: &str| pad(65, &format!("00 00 {tail}"));
    // MonsGeek's receiver takes the bare query; AJAZZ's the one with Rongyuan's checksum, FL·ESPORTS either.
    reads(
        config(0x3151, 0x5026),
        vec![("> 00 F7 00 00 00 00 00 00 00", f7("36 00 00 01 01 01"))],
        (54, false, Keyboard),
    );
    reads(
        config(0x3151, 0x4011),
        vec![("> 00 F7 00 00 00 00 00 00 08", f7("29 00 00 01 01 01"))],
        (41, false, Keyboard),
    );
    reads(
        config(0x3151, 0x4011),
        vec![("> 00 F7 00 00 00 00 00 00 00", f7("29 00 00 01 01 01"))],
        (41, false, Keyboard),
    );
    reads(
        config(0x38A9, 0x0002),
        vec![("> 00 F7 00 00 00 00 00 00 08", f7("37 00 00 01 01 01"))],
        (55, false, Keyboard),
    );
    reads(
        config(0x39AB, 0x9019),
        vec![("> 00 F7", f7("37 00 00 01 01 01"))],
        (55, false, Keyboard),
    );
    // The mouse's level where a mouse alone is paired, or the receiver is a mouse's.
    reads(
        config(0x3151, 0x4017),
        vec![("> 00 F7", f7("00 4D 01 00 01 02"))],
        (77, false, Keyboard),
    );
    reads(
        config(0x3151, 0x5020),
        vec![("> 00 F7", f7("70 37 01 00 01 03"))],
        (55, false, Mouse),
    );
    // The AJ159's receiver is asked with the bare query alone.
    let aj159 = config(0x3151, 0x5007);
    reads(
        aj159.clone(),
        vec![("> 00 F7", f7("00 40 01 00 01 02"))],
        (64, false, Mouse),
    );
    silent(
        aj159.clone(),
        vec![("> 00 F7 00 00 00 00 00 00 08", f7("00 40 01 00 01 02"))],
    );
    silent(aj159, vec![("> 00 F7", f7("00 64 01 01 01 02"))]);
    // The Veekos Shine 60 lists report 0x83 and not 0.
    let veekos = dev(0x3151, 0x5026, 2, 0xFFFF, 2)
        .sizes(0, 0, 65)
        .feat(&[0x83]);
    reads(
        veekos.clone(),
        vec![("? 83", pad(65, "83 00 30 64 01 01 01 01"))],
        (48, false, Keyboard),
    );
    silent(veekos, vec![("? 83", pad(65, "83 00 30 64 01 01 01 02"))]);
    // VGN's Dragonfly receivers, all but 1A04 on interface 1 alone.
    let ryms = |p, mi| dev(0x391D, p, mi, 0xFFFF, 2).sizes(0, 0, 65).feat(&[0]);
    let level = || {
        vec![(
            "> 00 F7 00 00 00 00 00 00 08",
            pad(65, "00 00 00 5C 00 00 00 00"),
        )]
    };
    reads(ryms(0x1A08, 1), level(), (92, false, Mouse));
    reads(ryms(0x1A04, 2), level(), (92, false, Mouse));
    unasked(ryms(0x1A08, 2));
    silent(
        ryms(0x1A08, 1),
        vec![("> 00 F7", pad(65, "00 00 00 5C 00 01 00 02"))],
    );
    silent(
        ryms(0x1A08, 1),
        vec![("> 00 F7", pad(65, "00 01 00 5C 00 00 00 02"))],
    );
    reads(
        config(0x391D, 0x2A05),
        vec![("> 00 F7", f7("52 00 00 01 01 01"))],
        (82, false, Keyboard),
    );
    // Away, updating its radio, or a cable's id.
    silent(
        config(0x3151, 0x5026),
        vec![("> 00 F7", f7("36 00 01 01 01 01"))],
    );
    silent(
        config(0x3151, 0x5026),
        vec![("> 00 F7", f7("36 00 00 01 01 01 00 01"))],
    );
    unasked(config(0x3151, 0x4015));
    unasked(config(0x38A9, 0x0006));
    unasked(config(0x391D, 0x1004));
    assert_eq!(
        fallback_name(
            config(0x3151, 0x5038),
            vec![("> 00 F7", f7("36 00 00 01 01 01"))]
        ),
        "MonsGeek M2 V5 HE"
    );
}

#[test]
fn keyboards_with_a_link_or_identity_gate() {
    let alienware = dev(0x413C, 0x211D, 1, 0xFF00, 1)
        .sizes(65, 0, 65)
        .feat(&[0]);
    reads(
        alienware,
        vec![("> 00 0E A1", pad(64, "0E A1 13 04"))],
        (19, true, Keyboard),
    );

    let lofree = dev(0x05AC, 0x024F, 1, 0xFF02, 2)
        .sizes(17, 17, 0)
        .out(&[8])
        .named("2.4G Wireless Receiver");
    let online = compx("08 03 00 00 00 00 01 00 0E CE");
    reads(
        lofree.clone(),
        vec![
            ("> 08 03", online),
            ("> 08 04", compx("08 04 00 00 00 00 39 01 0E CE")),
        ],
        (57, true, Keyboard),
    );
    silent(
        lofree.clone(),
        vec![
            ("> 08 03", compx("08 03 00 00 00 00 00 00 0E CE")),
            ("> 08 04", compx("08 04 00 00 00 00 39 01 0E CE")),
        ],
    );
    unasked(lofree.named("Apple Keyboard"));

    let rk = dev(0x258A, 0x01BB, 1, 0xFF02, 2)
        .sizes(20, 20, 0)
        .out(&[0x13]);
    let level = summed(20, "13 4A 01 00 02 55");
    reads(
        rk.clone(),
        vec![
            ("> 13 05", summed(20, "13 05 01 00 06 0A 00 00 00 00 46")),
            ("> 13 4A", level.clone()),
        ],
        (85, false, Keyboard),
    );
    silent(
        rk,
        vec![
            ("> 13 05", summed(20, "13 05 01 00 06 0B 00 00 00 00 46")),
            ("> 13 4A", level),
        ],
    );

    let yogo = dev(0x373B, 0x1200, 3, 0xFF60, 0x61)
        .sizes(33, 33, 0)
        .out(&[0]);
    let script: Script = vec![("> 00 AA 30", pad(32, "AA 30 00 00 00 02 00 00 4E 02"))];
    reads(yogo.clone(), script.clone(), (78, true, Keyboard));
    let io = fake(&yogo, script, |_, r| r);
    io.read();
    assert!(io.writes()[0].starts_with(&hex("00 AA 10 00 00 00 01")));
    silent(
        yogo,
        vec![("> 00 AA 30", pad(32, "AA 30 FF 00 00 02 00 00 4E 02"))],
    );
}

#[test]
fn wobkey_and_pmo_open_and_close_their_session() {
    let rx = dev(0x36B0, 0x3071, 1, 0xFF60, 0x61)
        .sizes(257, 257, 0)
        .out(&[0])
        .named("Rainy75 V2 Receiver");
    let script: Script = vec![
        ("> 00 BE 65", pad(256, "BE 65 05 01 ED")),
        ("> 00 BE BB", pad(256, "BE BB 06 4E 00 ED")),
    ];
    reads(rx.clone(), script.clone(), (78, false, Keyboard));
    let io = fake(&rx, script.clone(), |_, r| r);
    io.read();
    let sent = io.writes();
    assert!(
        sent[0].starts_with(&hex("00 BE 93 05 01 ED"))
            && sent.last().unwrap().starts_with(&hex("00 BE 93 05 00 ED"))
    );
    silent(
        rx.clone(),
        vec![
            ("> 00 BE 65", pad(256, "BE 65 05 00 ED")),
            ("> 00 BE BB", pad(256, "BE BB 06 4E 00 ED")),
        ],
    );
    // What it sends unasked, and WOBHub left alone while it runs.
    reads(
        rx.clone(),
        vec![("<", pad(256, "BE BB 0E 2D 02 00 00 00 00 00 00 00 00 ED"))],
        (45, true, Keyboard),
    );
    let mut io = fake(&rx, script, |_, r| r);
    io.running_processes.insert("WOBHub.exe".into());
    assert!(io.read().is_empty() && io.sent.borrow().is_empty());

    let cable = dev(0x36B0, 0x3075, 1, 0xFF60, 0x61)
        .sizes(257, 257, 0)
        .out(&[0]);
    reads(
        cable.clone(),
        vec![("> 00 BE BB", pad(257, "00 BE BB 00 50 02 ED"))],
        (80, true, Keyboard),
    );
    silent(
        cable,
        vec![("> 00 BE BB", with(pad(257, "00 BE BB 00 50 02 ED"), 20, 1))],
    );

    let rdr = dev(0x36B0, 0x3002, 1, 0xFF60, 0x61)
        .sizes(33, 33, 0)
        .out(&[0])
        .named("PMO Wave75 2.4G Receiver");
    let level = pad(33, "00 AA 30 00 00 18 00 00 55 50 01");
    let linked = pad(32, "AA D0 00 00 18 00 00 55 00 00 00 00 00 04");
    let script: Script = vec![("> 00 AA D0", linked), ("> 00 AA 30", level.clone())];
    reads(rdr.clone(), script.clone(), (80, true, Keyboard));
    let io = fake(&rdr, script, |_, r| r);
    io.read();
    let sent = io.writes();
    assert!(
        sent[0].starts_with(&hex("00 AA 10")) && sent.last().unwrap().starts_with(&hex("00 AA 11"))
    );
    silent(
        rdr.clone(),
        vec![
            (
                "> 00 AA D0",
                pad(32, "AA D0 00 00 18 00 00 55 00 00 00 00 00 01"),
            ),
            ("> 00 AA 30", level.clone()),
        ],
    );
    unasked(rdr.named("2.4G Wireless Receiver"));
    let aurora = dev(0x36B0, 0x3004, 1, 0xFF60, 0x61)
        .sizes(65, 65, 0)
        .out(&[0]);
    reads(aurora, vec![("> 00 AA 30", level)], (80, true, Keyboard));
}

#[test]
fn finalmouse_scyrox_and_ninjutso_mice() {
    let fm = dev(0x361D, 0x0100, 1, 0xFF00, 1).out(&[4]);
    reads(
        fm.clone(),
        vec![("> 04 02 A6 00", pad(64, "05 05 26 03 50 2C 10"))],
        (80, false, Mouse),
    );
    // The voltage where the status is not answered.
    reads(
        fm.clone(),
        vec![("> 04 02 85 00", pad(64, "05 04 05 02 64 10"))],
        (78, false, Mouse),
    );
    silent(fm, vec![("> 04 02 85 00", pad(64, "05 04 05 02 5C 12"))]);
    unasked(dev(0x361D, 0x0102, 1, 0xFF00, 1).out(&[4]));

    let scyrox = |p| dev(0x395A, p, 2, 0xFF00, 2).out(&[8]);
    let measured = with(
        pad(64, "08 2E 00 03 32 01 01 03 00 03 00 08 00 00 0B"),
        63,
        0x86,
    );
    reads(
        scyrox(0x000E),
        vec![("> 08 2E 00 03", measured.clone())],
        (50, true, Mouse),
    );
    silent(
        scyrox(0x000E),
        vec![("> 08 2E 00 03", with(measured, 63, 0x87))],
    );
    silent(
        scyrox(0x000E),
        vec![(
            "> 08 2E",
            summed(64, "08 2E 00 03 00 00 00 03 00 03 00 08 00 00 0B"),
        )],
    );
    let profile = with(pad(64, "08 01 00 01 02 02 00 03"), 20, 0x3C);
    let mut v12 = scyrox(0x0006);
    (v12.usage_page, v12.usage) = (0x00FF, 0x0200);
    reads(v12, vec![("> 08 01", profile)], (60, false, Mouse));

    let ninjutso = |p| dev(0x093A, p, 1, 0xFF01, 1).sizes(0, 0, 16).feat(&[6]);
    let value = |command: u8, value: u8| with(with(pad(16, "06"), 1, command), 8, value);
    let script = |online| {
        vec![
            ("> 06 13 00 00 01", value(0x13, online)),
            ("> 06 12 00 00 01", value(0x12, 66)),
            ("> 06 11 00 00 01", value(0x11, 1)),
        ]
    };
    reads(ninjutso(0xEB02), script(1), (66, true, Mouse));
    silent(ninjutso(0xEB02), script(0));
    // The cable is not asked whether the mouse is online.
    reads(ninjutso(0xE010), script(0), (66, true, Mouse));
}

#[test]
fn redragon_ryunix_and_iqunix() {
    let redragon = |p| dev(0x258A, p, 1, 0xFF00, 1).sizes(8, 0, 520).feat(&[5, 8]);
    let level = || hex("05 90 11 64 00 00 00 00");
    reads(
        redragon(0x002F),
        vec![
            ("> 05 80", hex("05 80 01 01 00 00 00 00")),
            ("> 05 90", level()),
        ],
        (100, false, Mouse),
    );
    silent(
        redragon(0x002F),
        vec![
            ("> 05 80", hex("05 80 00 02 00 00 00 00")),
            ("> 05 90", level()),
        ],
    );
    reads(
        redragon(0x002E),
        vec![("> 05 90", hex("05 90 10 01 00 00 00 00"))],
        (None, true, Mouse),
    );

    let ryunix = dev(0x04F3, 0x026F, 1, 0x000A, 0xC7).sizes(10, 0, 0);
    reads(
        ryunix.clone(),
        vec![("<", hex("04 01 02 04 54 01 02"))],
        (84, true, Mouse),
    );
    silent(ryunix, vec![("<", hex("04 00 02 01 37 00 00 00 01 20"))]);
    let x23 = dev(0x04F3, 0x026F, 1, 0x000A, 0)
        .sizes(32, 0, 0)
        .inp(&[4])
        .named("X23 Pro Receiver");
    reads(
        x23,
        vec![("<", hex("04 01 02 04 54 01 02"))],
        (84, true, Mouse),
    );

    let headset = dev(0x3869, 0x771A, 3, 0xFF90, 1).out(&[0x55]);
    reads(
        headset.clone(),
        vec![("> 55 65 01", pad(64, "55 65 32 03 00 00 01 1E"))],
        (50, true, Headphones),
    );
    silent(headset, vec![("> 55 65 01", pad(64, "55 65 FE"))]);
    let mouse = dev(0x3869, 0x7D68, 1, 0xFF10, 1)
        .sizes(65, 65, 65)
        .feat(&[0]);
    reads(
        mouse,
        vec![("> 00 82", pad(64, "82 00 00 00 00 00 00 00 C1 01"))],
        (65, true, Mouse),
    );
}

#[test]
fn mchose_headsets_and_mice_of_their_own_families() {
    let v9 = |name: &str| dev(0x291D, 0x385D, 3, 0xFF90, 1).inp(&[0x55]).named(name);
    let say = |tail: &str| vec![("> 55 65 01", pad(64, &format!("55 65 {tail}")))];
    reads(v9("MCHOSE V9 PRO"), say("3C 00"), (60, true, Headphones));
    reads(v9("MCHOSE V9 PRO"), say("14 02"), (20, false, Headphones));
    reads(v9("MCHOSE V9 PRO"), say("55 03"), (None, true, Headphones));
    reads(v9("MCHOSE V9 PRO"), say("64 04"), (100, false, Headphones));
    silent(v9("MCHOSE V9 PRO Receiver"), say("64 04"));
    silent(v9("MCHOSE V9 PRO"), say("50 1A"));
    // The G9 needs report 0x55 listed as output.
    reads(
        v9("MCHOSE G9 PRO").out(&[0x55]),
        say("3C 02"),
        (60, false, Headphones),
    );
    unasked(v9("MCHOSE G9 PRO"));
    unasked(v9("MCHOSE S9 PRO").out(&[0x55]));

    let g7 = dev(0x41E4, 0x1204, 1, 0xFF00, 1).sizes(0, 0, 64).feat(&[3]);
    reads(
        g7,
        vec![("> 03", pad(64, "03 50 00 0B 02 01 C9"))],
        (73, true, Mouse),
    );
}

#[test]
fn atk_and_eweadn_mice() {
    let nearlink = |p, id| dev(0x373B, p, 1, 0xFFB2, 1).out(&[id]);
    reads(
        nearlink(0x108C, 5),
        vec![("> 05 00 00 1A", pad(64, "05 01 00 1A 06 00 00 00 50 00"))],
        (80, false, Mouse),
    );
    reads(
        nearlink(0x108B, 4),
        vec![("> 04 00 00 1A", pad(64, "04 01 00 1A 06 00 00 00 50 01"))],
        (80, true, Mouse),
    );

    let hechi = |p| dev(0x373B, p, 1, 0xFFA0, 2).out(&[0x0B]);
    let info = with(with(pad(64, "0B 13 3F 00"), 18, 77), 20, 1);
    reads(
        hechi(0x1196),
        vec![("> 0B 13", with(info.clone(), 17, 1))],
        (77, true, Mouse),
    );
    silent(hechi(0x1196), vec![("> 0B 13", with(info.clone(), 20, 0))]);
    reads(
        hechi(0x1147),
        vec![("> 0B 13", with(info, 20, 0))],
        (77, false, Mouse),
    );

    let beiyin = dev(0x372E, 0x1026, 0, 0xFF00, 1).sizes(0, 0, 64).feat(&[3]);
    reads(
        beiyin.clone(),
        vec![("> 03", pad(64, "03 50 00 0B 02 01 49"))],
        (73, false, Mouse),
    );
    reads(
        beiyin.clone(),
        vec![("> 03", pad(64, "03 50 00 0B 00 01 C9"))],
        (73, true, Mouse),
    );
    silent(beiyin, vec![("> 03", pad(64, "03 50 00 0B 01 01 49"))]);

    let info = |v, p| dev(v, p, 1, 0xFF01, 0x10).sizes(33, 33, 0).out(&[0]);
    reads(
        info(0x089D, 0x062F),
        vec![(
            "> 00 30",
            pad(32, "30 00 01 0B 4D 31 33 37 01 22 95 AA 01 52 01"),
        )],
        (82, true, Mouse),
    );
    reads(
        info(0x088D, 0x062E),
        vec![(
            "> 00 30",
            pad(32, "30 00 01 0B 4D 31 35 36 01 22 95 AA 00 46 01"),
        )],
        (70, true, Mouse),
    );
    silent(info(0x089D, 0x062F), vec![("> 00 30", pad(32, "30 02"))]);
}

#[test]
fn darmoshark_and_machenike_mice() {
    let telink = |p| {
        dev(0x248A, p, 1, 0x008C, 1)
            .sizes(33, 33, 1001)
            .out(&[0xB2])
            .feat(&[0x51, 0x52])
    };
    let level = || vec![("> 51 06", pad(21, "51 06 01 00 8A 24 12 FF 09 02 00 4B 01"))];
    reads(telink(0xFF30), level(), (75, true, Mouse));
    reads(telink(0xFF12), level(), (75, true, Mouse));
    reads(telink(0xFF4C), level(), (75, true, Mouse));
    let io = fake(&telink(0xFF30), level(), |_, r| r);
    io.read();
    assert!(io.writes()[0].starts_with(&[0x51, 3]));
    silent(
        telink(0xFF30),
        vec![("> 51 06", pad(21, "51 03 01 8A 24 10 FF 00"))],
    );

    let m3s = dev(0x1915, 0x0723, 1, 0xFF0A, 1).sizes(65, 65, 0).out(&[0]);
    reads(
        m3s.clone(),
        vec![("> 00 41 00 81 01", pad(64, "41 00 81 01 00 02 55 01"))],
        (85, false, Mouse),
    );
    reads(
        m3s,
        vec![("> 00 41", pad(64, "41 00 81 01 00 08 15 19 00 00 00 50"))],
        (80, false, Mouse),
    );
}

#[test]
fn bytech_and_vgn_keyboards() {
    let wired = |p, id| dev(0x258A, p, 1, 0xFF02, 1).sizes(64, 0, 520).feat(&[id]);
    reads(
        wired(0x010C, 6),
        vec![(
            "> 06 87 00 00 01 00 02",
            pad(520, "06 87 00 00 01 00 02 00 50 01"),
        )],
        (80, false, Keyboard),
    );
    reads(
        wired(0x019D, 5),
        vec![(
            "> 05 87 00 00 01 00 02",
            pad(520, "05 87 00 00 01 00 02 00 50 10"),
        )],
        (80, true, Keyboard),
    );
    let receiver = |v, p| dev(v, p, 1, 0xFF02, 2).sizes(20, 20, 0).out(&[0x13]);
    let level = || vec![("> 13 4A 01", summed(20, "13 4A 01 00 02 50 10"))];
    reads(receiver(0x379A, 0xA002), level(), (80, true, Keyboard));
    reads(receiver(0x391D, 0x2A01), level(), (80, true, Keyboard));
    reads(receiver(0x391D, 0x2A02), level(), (80, true, Keyboard));
    silent(
        receiver(0x391D, 0x2A01),
        vec![(
            "> 13 4A 01",
            with(summed(20, "13 4A 01 00 02 50 10"), 19, 0),
        )],
    );
    let via = |v, p, id| dev(v, p, 1, 0xFF60, 0x61).out(&[id]);
    let level = pad(64, "09 87 00 00 01 00 02 3C 10");
    reads(
        via(0x391D, 0x2A08, 9),
        vec![("> 09 87", level.clone())],
        (60, true, Keyboard),
    );
    reads(
        via(0x372E, 0x10E5, 1),
        vec![("> 01 87", with(level, 0, 1))],
        (60, true, Keyboard),
    );
    let io = fake(&via(0x372E, 0x10E5, 1), vec![], |_, r| r);
    io.read();
    assert_eq!(io.writes()[0][63], 0x76);
    unasked(via(0x391D, 0x2A08, 0));
}

#[test]
fn keychron_platform_mice() {
    let level = |byte| with(pad(64, "B4 06"), 20, byte);
    let mouse = |v, p, page, mi| dev(v, p, mi, page, 1).out(&[0xB3]);
    for col in [
        mouse(0x362D, 0xD107, 0x008C, 1),
        mouse(0x391D, 0x1A22, 0xFFC1, 1),
        mouse(0x362D, 0xFF09, 0xFFC1, 1),
        mouse(0x0BDA, 0xFFE0, 0xFFC1, 1),
        mouse(0x3434, 0xD028, 0xFFC1, 4),
    ] {
        reads(col, vec![("> B3 06", level(0xD5))], (85, true, Mouse));
    }
    reads(
        dev(0x3434, 0xD060, 1, 0xC1FF, 0x0100)
            .sizes(64, 0, 64)
            .feat(&[0xB3]),
        vec![("> B3 06", level(0x55))],
        (85, false, Mouse),
    );
    unasked(mouse(0x3434, 0xD077, 0xFFC1, 1));

    let gravastar = |p| mouse(0x362D, p, 0xFFC1, 1).out(&[0xB5]);
    let linked = |on| with(pad(21, "B6 03"), 7, on);
    reads(
        gravastar(0xFF1C),
        vec![("> B5 03", linked(1)), ("> B3 06", level(0x55))],
        (85, false, Mouse),
    );
    silent(
        gravastar(0xFF1C),
        vec![("> B5 03", linked(0)), ("> B3 06", level(0x55))],
    );
    reads(
        gravastar(0xFF1E),
        vec![("> B3 06", level(0xD5))],
        (85, true, Mouse),
    );
    assert_eq!(
        fallback_name(gravastar(0xFF1B), vec![("> B3 06", level(0x55))]),
        "GravaStar R1"
    );
}

#[test]
fn status_report_four_devices() {
    let status = |v, p, name: &str| dev(v, p, 1, 0xFF1C, 0x92).out(&[4]).named(name);
    reads(
        status(0x320F, 0x22BA, "AULA-X9Pro"),
        vec![("> 04 00 00 1A 18", pad(64, "04 00 00 1A 38 00 00 00 4B 01"))],
        (75, true, Mouse),
    );
    reads(
        status(0x320F, 0x22B6, "AULA-V9Ultra"),
        vec![("> 04 00 00 1A 38", pad(64, "04 00 00 1A 38 00 00 00 4B 00"))],
        (75, false, Mouse),
    );
    unasked(status(0x320F, 0x22BA, "VGN F1"));
    reads(
        status(0x320F, 0x706E, ""),
        vec![("> 04 20 00 1A 06", pad(64, "04 21 00 1A 06 00 00 00 40"))],
        (64, false, Mouse),
    );
    silent(
        status(0x320F, 0x706E, ""),
        vec![("> 04", pad(64, "04 20 00 1A 06 00 00 FE 40"))],
    );
    let cherry = status(0x046A, 0x01E0, "MX 2.0S Pro Dongle");
    reads(
        cherry.clone(),
        vec![("> 04 20 00 1A 06", pad(64, "04 20 00 1A 06 00 00 00 3A 01"))],
        (58, true, Keyboard),
    );
    silent(
        cherry,
        vec![("> 04", pad(64, "04 20 00 1A 06 00 00 01 37 00"))],
    );
    // The Dongles class's own two.
    reads(
        status(0x046A, 0x01E4, ""),
        vec![("> 04 00 00 1A 04", pad(64, "04 00 00 1A 04 00 00 00 31 01"))],
        (49, true, Keyboard),
    );
    reads(
        status(0x35BB, 0xD00B, ""),
        vec![("> 04 00 00 1A 00", pad(64, "04 00 00 1A 00 00 00 00 16 01"))],
        (22, true, Mouse),
    );
}

#[test]
fn sonix_huafenda_and_ajazz_keyboards() {
    let via = |v, p, mi, len, name: &str| {
        dev(v, p, mi, 0xFF60, 0x61)
            .sizes(len, len, 0)
            .out(&[0])
            .named(name)
    };
    let info = with(with(pad(64, "55 10 18"), 24, 2), 25, 58);
    for col in [
        via(0x05AC, 0x024F, 3, 33, "2.4G Wireless Receiver"),
        via(0x0C45, 0xFEFE, 3, 33, ""),
    ] {
        reads(
            col.clone(),
            vec![("> 00 20 01", summed(32, "20 01 00 61"))],
            (97, false, Keyboard),
        );
        reads(
            col,
            vec![("> 00 AA 10 18", info.clone())],
            (58, false, Keyboard),
        );
    }
    unasked(via(0x05AC, 0x024F, 4, 33, ""));
    reads(
        via(0x0C45, 0xFEF9, 2, 65, "NUT75 2.4G"),
        vec![("> 00 AA 10 30", with(info.clone(), 26, 1))],
        (58, true, Keyboard),
    );
    unasked(via(0x0C45, 0xFEF9, 2, 65, "2.4G Receiver"));
    let mk87 = dev(0x0C45, 0x8039, 1, 0xFF68, 0x61)
        .sizes(65, 65, 0)
        .out(&[0]);
    reads(
        mk87,
        vec![("> 00 AA 10 38 00 00 00 01", info)],
        (58, false, Keyboard),
    );

    let af82 = dev(0x05AC, 0x024F, 1, 0x00C0, 1).sizes(65, 65, 0).out(&[7]);
    let info = |two, five| {
        with(with(pad(65, "07 55 AA 80 20 80 48 "), 25, 1), 26, 4)
            .into_iter()
            .enumerate()
            .map(|(at, b)| {
                if at == 2 {
                    two
                } else if at == 5 {
                    five
                } else {
                    b
                }
            })
            .collect::<Vec<u8>>()
    };
    reads(
        af82.clone(),
        vec![("> 07 55 AA 80", info(0xAA, 0x80))],
        (72, true, Keyboard),
    );
    let link = |on| with(pad(65, "07 55 BB"), 5, on);
    reads(
        af82.clone(),
        vec![
            ("> 07 55 AA 80", info(0xBB, 0xC0)),
            ("> 07 55 BB", link(0x80)),
        ],
        (100, false, Keyboard),
    );
    silent(
        af82.clone(),
        vec![("> 07 55 AA 80", info(0xBB, 0xC0)), ("> 07 55 BB", link(0))],
    );
    silent(af82, vec![("> 07 55 AA 80", with(info(0xAA, 0x80), 25, 2))]);
}

#[test]
fn ajazz_mice_and_headset() {
    let c = pad(64, "F0 30 01 00 00 00 00 00 51 01");
    let mouse = |v, p| dev(v, p, 1, 0xFF01, 0x10).out(&[0xF0]);
    reads(
        mouse(0xA8A4, 0x2255),
        vec![("> F0 30 01", c.clone())],
        (81, true, Mouse),
    );
    reads(
        mouse(0xA8A7, 0x2224),
        vec![("> F0 30 01", c.clone())],
        (81, true, Mouse),
    );
    // The AI's other checksum, and its FA/D0 level report.
    reads(
        mouse(0xA8A9, 0x2213),
        vec![("> F0 30 01 31", c)],
        (81, true, Mouse),
    );
    reads(
        mouse(0xA8A9, 0x2213),
        vec![("> F0 30 01", pad(64, "F0 FA 00 00 00 00 00 00 D0 43"))],
        (67, false, Mouse),
    );

    let ahub = |p| dev(0x363C, p, 1, 0xFFA0, 2).out(&[0x0B]);
    let info = |charging, linked| {
        with(
            with(
                with(
                    pad(64, "0A 13 37 00 00 FE F6 98 CD E3 85 2B 01 2B 01 02 01"),
                    17,
                    charging,
                ),
                18,
                0x48,
            ),
            20,
            linked,
        )
    };
    let awake = || pad(64, "0A 14 03 00 01");
    reads(
        ahub(0xED00),
        vec![("> 0B 14", awake()), ("> 0B 13", info(0, 1))],
        (72, false, Mouse),
    );
    silent(
        ahub(0xED00),
        vec![
            ("> 0B 14", pad(64, "0A 14 03 00 00 01")),
            ("> 0B 13", info(0, 1)),
        ],
    );
    silent(
        ahub(0xED00),
        vec![("> 0B 14", awake()), ("> 0B 13", with(info(0, 1), 3, 1))],
    );
    reads(
        ahub(0xED06),
        vec![("> 0B 13", info(1, 0))],
        (72, true, Mouse),
    );
    unasked(ahub(0xED20));

    let ahm10 = dev(0x0D8C, 0x0364, 3, 0xFF00, 1)
        .inp(&[0x55])
        .named("AJAZZ AHM10 MAX");
    reads(
        ahm10.clone(),
        vec![("> 55 65 01", pad(64, "55 65 53 03"))],
        (83, true, Headphones),
    );
    silent(ahm10, vec![("> 55 65 01", pad(64, "55 65 FF 1A"))]);
}

#[test]
fn aula_devices() {
    let sc380 = dev(0x258A, 0x0138, 0, 0xFF02, 2)
        .sizes(0, 0, 520)
        .feat(&[9]);
    reads(
        sc380,
        vec![(
            "> 09 0C 09 01 01 00 01 00",
            pad(520, "09 0C 09 01 01 00 01 00 4E"),
        )],
        (78, false, Mouse),
    );

    let l9 = |p, name: &str| dev(0x38A6, p, 1, 0xFFA8, 2).out(&[0x0B]).named(name);
    reads(
        l9(0x28F9, ""),
        vec![("> 0B 81", with(with(pad(32, "0A 81"), 17, 1), 18, 0x40))],
        (64, true, Mouse),
    );
    unasked(l9(0x28FA, ""));
    unasked(l9(0x2F40, "AULA Bootloader"));

    let neos = dev(0x6D66, 0x8572, 1, 0xFF60, 0x61)
        .sizes(33, 33, 0)
        .out(&[0])
        .named("AULA-Neos75 dongle");
    let level = pad(32, "51 16 00 00 00 01 00 00 50 01");
    // The request's CRC-16/CCITT-FALSE is in the match.
    reads(
        neos.clone(),
        vec![("> 00 51 16 00 00 00 00 B5 38", level.clone())],
        (80, true, Keyboard),
    );
    silent(neos.clone(), vec![("> 00 51", with(level, 5, 0))]);
    unasked(neos.named("USB Keyboard"));

    let a9 = dev(0x38A6, 0x001D, 3, 0xFF90, 1)
        .out(&[0x55])
        .named("AULA-A9");
    reads(
        a9.clone(),
        vec![("> 55 65", pad(64, "55 65 63 04"))],
        (99, true, Headphones),
    );
    silent(a9, vec![("> 55 65", pad(64, "55 65 50 1A"))]);
}

/// A G-COME reply: the data at 8, the checksum of bytes 4 to 63 at 3.
fn gcome(command: u8, len: u8, offset: u8, data: &str) -> Vec<u8> {
    let mut r = pad(64, "AA");
    (r[1], r[4], r[5]) = (command, len, offset);
    let data = hex(data);
    r[8..8 + data.len()].copy_from_slice(&data);
    r[3] = sum(&r[4..]);
    r
}

#[test]
fn nuphy_and_gravastar_keyboards() {
    let config = |p, name: &str| {
        dev(0x19F5, p, 1, 0x0001, 0)
            .sizes(65, 65, 0)
            .out(&[0])
            .named(name)
    };
    let u1 = || config(0x2620, "NuPhy U1 Dongle");
    reads(
        u1(),
        vec![(
            "> 00 55 05 00 61 01 60 00 00",
            pad(65, "00 AA 05 00 96 01 60 00 00 35"),
        )],
        (53, false, Keyboard),
    );
    reads(
        u1(),
        vec![("> 00 55 05", pad(64, "FA FB 07 00 01 32"))],
        (50, true, Keyboard),
    );
    silent(u1(), vec![("> 00 55 05", pad(64, "FA FB 06 00"))]);
    silent(
        u1(),
        vec![("> 00 55 05 00 61", with(gcome(5, 1, 0x60, "35"), 20, 0x55))],
    );
    unasked(config(0x1021, ""));
    unasked(config(0x1050, "NuPhy DFU"));

    // The WH80 is asked its mode first, and the level of that mode.
    let base = "> 00 55 04 00 10 10";
    reads(
        config(0x8F01, ""),
        vec![
            (base, gcome(4, 0x10, 0, "02 04")),
            ("> 00 55 05 00 A1 01 A0", gcome(5, 1, 0xA0, "CE")),
        ],
        (78, true, Keyboard),
    );
    reads(
        config(0x8F01, ""),
        vec![
            (base, gcome(4, 0x10, 0, "00 04")),
            ("> 00 55 05 00 21 01 20", gcome(5, 1, 0x20, "41")),
        ],
        (65, false, Keyboard),
    );

    reads(
        config(0xFB8E, ""),
        vec![("> 00 55 05 00 21 01 20", gcome(5, 1, 0x20, "41"))],
        (65, false, Keyboard),
    );
    unasked(config(0xB016, ""));
}

/// GravaStar.cs's 14-byte pieces, as the 8K receiver sends them.
fn pieces(message: &[u8], first_sync: u8) -> Vec<Vec<u8>> {
    let count = message.len().div_ceil(14) as u8;
    message
        .chunks(14)
        .enumerate()
        .map(|(n, data)| {
            let sync = (first_sync + n as u8) & 7;
            let mut r = pad(20, "01 66");
            r[2] = count | (sync & 4) << 5;
            r[3] = (n as u8 + 1) | (sync & 2) << 6;
            r[4] = data.len() as u8 | (sync & 1) << 7;
            r[5..5 + data.len()].copy_from_slice(data);
            r[5 + data.len()] = sum(&r[1..5 + data.len()]);
            r
        })
        .collect()
}

/// A receiver that acknowledges every piece, then answers `reply`; `linked` false once the keyboard is off.
fn gravastar_8k(instance: u8, reply: Vec<u8>, linked: bool, acks: bool) -> FakeHid {
    let col = collection(0x372E, 0x106C, 1, 0xFF60, 0x61, instance)
        .sizes(20, 20, 0)
        .out(&[1]);
    FakeHid::new(vec![col], move |_, sent| {
        let Sent::Write(r) = sent else {
            return Vec::new();
        };
        let (count, number, len) = (r[2] & 0x7F, r[3] & 0x7F, r[4] & 0x7F);
        if len == 0 || !acks {
            return Vec::new();
        }
        let mut ack = pad(20, "01 66");
        (ack[2], ack[3], ack[4]) = (r[2], r[3], r[4] & 0x80);
        ack[5] = sum(&ack[1..5]);
        let mut out = vec![ack];
        if number == count {
            if linked {
                out.extend(pieces(&reply, 3));
            } else {
                out.push(pad(20, "01 0A 01 00 04 02 00"));
            }
        }
        out
    })
}

#[test]
fn gravastar_8k_receiver_sends_and_reassembles_acknowledged_pieces() {
    let reply = pad(64, "01 87 00 00 01 00 02 50 10");
    let io = gravastar_8k(1, reply.clone(), true, true);
    let list = io.read();
    assert_eq!((list[0].battery, list[0].charging), (Some(80), Some(true)));
    // Five pieces sent, five acknowledged.
    assert_eq!(io.writes().len(), 10);
    // Without its report id in front, as some receivers send it.
    let bare = gravastar_8k(2, reply[1..].to_vec(), true, true).read();
    assert_eq!(bare[0].battery, Some(80));
    assert!(gravastar_8k(3, reply.clone(), false, true)
        .read()
        .is_empty());
    // An unacknowledged piece is sent three times and no more.
    let mute = gravastar_8k(4, reply, true, false);
    assert!(mute.read().is_empty());
    assert_eq!(mute.writes().len(), 3);
}

#[test]
fn darkrim_headset_checks_its_crc_and_stands_aside() {
    let col = dev(0x3654, 0x6901, 3, 0xFF02, 2).sizes(65, 65, 0).out(&[0]);
    let request = "> 00 FE 00 10 00 02 00 00 03 00 09 01 00 E2 3C";
    let level = pad(64, "FE 00 11 00 03 00 00 03 00 01 01 5A 98 B4");
    reads(
        col.clone(),
        vec![(request, level.clone())],
        (90, false, Headphones),
    );
    silent(col.clone(), vec![(request, with(level.clone(), 13, 0xB5))]);
    let mut io = fake(&col, vec![(request, level)], |_, r| r);
    io.running_processes.insert("DARKRIM.exe".into());
    assert!(io.read().is_empty() && io.sent.borrow().is_empty());
}

#[test]
fn steelseries_sony_and_zhuaudio_headsets() {
    let elite = dev(0x1038, 0x2244, 3, 0xFFC0, 1).out(&[1]);
    reads(
        elite.clone(),
        vec![("> 01 B0", pad(64, "01 B0 00 00 01 00 1F 64"))],
        (31, false, Headphones),
    );
    reads(
        elite.clone(),
        vec![(
            "> 01 B0",
            pad(64, "01 B0 00 00 01 00 1F 64 00 00 00 00 00 00 02"),
        )],
        (31, true, Headphones),
    );
    silent(
        elite,
        vec![(
            "> 01 B0",
            pad(64, "01 B0 00 00 01 00 00 00 00 00 00 00 00 00 08"),
        )],
    );

    let wireless = |mi| {
        dev(0x1038, 0x1290, mi, 0xFF00, 1)
            .sizes(32, 31, 0)
            .out(&[0x40, 0x41])
    };
    let script =
        |link: &str, level: &str| vec![("> 41 AA", pad(31, link)), ("> 40 AA", pad(31, level))];
    reads(wireless(0), script("04", "03"), (75, false, Headphones));
    silent(wireless(0), script("02", "03"));
    silent(wireless(0), script("04", "05"));
    unasked(wireless(3));

    let pulse = |status: u8, model| {
        let mut r = pad(64, "B0 50 01");
        (r[29], r[30], r[39], r[55], r[56]) = (0x11, model, 1, status, 0xFF);
        r
    };
    let receiver = dev(0x054C, 0x0ECC, 3, 0xFF01, 0x20)
        .sizes(64, 0, 64)
        .feat(&[0xB0]);
    reads(
        receiver.clone(),
        vec![("? B0", pulse(0xDD, 0))],
        (87, false, Headphones),
    );
    silent(receiver, vec![("? B0", pulse(0xDD, 1))]);
    let case = dev(0x054C, 0x0ED0, 3, 0xFF13, 1)
        .sizes(64, 62, 64)
        .out(&[6])
        .feat(&[0xB0])
        .named("PULSE Explore");
    reads(
        case.clone(),
        vec![("? B0", with(pulse(0xBF, 1), 56, 0x3F))],
        (73, true, Headphones),
    );
    silent(case, vec![("? B0", with(pulse(0xBF, 1), 56, 0x0F))]);

    let inzone = |payload: &str| {
        let payload = hex(payload);
        let len = 12 + payload.len();
        let mut r = pad(64, "02 00 04 FF 00 00 96 C3 14 04 10 02 00");
        (r[1], r[4]) = (len as u8, len as u8 - 3);
        r[13..13 + payload.len()].copy_from_slice(&payload);
        r[len + 1] = sum(&r[5..=len]);
        r
    };
    let request = "> 02 0C 01 00 FC 08 96 C3 41 04 01 02 00 A1";
    let buds = dev(0x054C, 0x0EC2, 3, 0xFF04, 1).out(&[2]);
    reads(
        buds.clone(),
        vec![(request, inzone("00 64 01 5F 00 61"))],
        (95, true, Headphones),
    );
    reads(
        buds.clone(),
        vec![(request, inzone("00 FF 00 64 00 50"))],
        (100, false, Headphones),
    );
    silent(buds, vec![(request, inzone("00 FF 00 FF 00 50"))]);
    let h5 = dev(0x054C, 0x0EBF, 0, 0xFF04, 2).out(&[2]);
    reads(
        h5.clone(),
        vec![(request, inzone("01 32"))],
        (50, true, Headphones),
    );
    silent(h5, vec![(request, with(inzone("00 50"), 15, 0))]);

    let hub = dev(0x3654, 0x5055, 3, 0xFF00, 1).out(&[0xCD]);
    let linked = || pad(64, "05 08 AA CC 00 02 C0 A0 02 01");
    let level = |byte| {
        with(
            pad(64, "05 EE 80 00 09 00 FF 01 05 FE 07 00 00 00 AA"),
            11,
            byte,
        )
    };
    reads(
        hub.clone(),
        vec![("> CD 07 AA 5A CC", linked()), ("> CD EE 80", level(0xCB))],
        (75, true, Headphones),
    );
    silent(
        hub.clone(),
        vec![
            ("> CD 07 AA 5A CC", pad(64, "05 AA CC 00 02 01 60 02 00")),
            ("> CD EE 80", level(0x4B)),
        ],
    );
    silent(
        hub,
        vec![("> CD 07 AA 5A CC", linked()), ("> CD EE 80", level(0x80))],
    );
}

#[test]
fn hyperx_mice_and_shinetek_devices() {
    let haste = |p| {
        dev(if p > 0x1000 { 0x0951 } else { 0x03F0 }, p, 1, 0xFF00, 1)
            .sizes(65, 65, 0)
            .out(&[0])
    };
    let script = |online| {
        vec![
            ("> 00 46", with(pad(64, "46 00 00 01"), 4, online)),
            ("> 00 51", pad(64, "51 00 00 03 62 01 0F 66 10 00 40")),
        ]
    };
    reads(haste(0x028E), script(1), (98, true, Mouse));
    reads(haste(0x16E1), script(1), (98, true, Mouse));
    silent(haste(0x028E), script(0));
    let haste2 = dev(0x03F0, 0x0D97, 2, 0xFF00, 1).out(&[0x50, 0x52]);
    let script = |online| {
        vec![
            ("> 52 01", with(pad(64, "53 01"), 2, online)),
            ("> 50 02", pad(64, "51 02 50 01")),
        ]
    };
    reads(haste2.clone(), script(1), (80, true, Mouse));
    silent(haste2, script(0));

    let shinetek = |p| dev(0x1A2C, p, 1, 0xFF02, 2).sizes(65, 65, 0).out(&[0]);
    let ask = "> 00 AA 55 CC 33 0E";
    reads(
        shinetek(0xA143),
        vec![(ask, pad(64, "AA 55 CC 33 0E 4B 01"))],
        (75, true, Keyboard),
    );
    reads(
        shinetek(0x8FFF),
        vec![("> 00 BB AA 99 88 09 FD", pad(64, "AA 55 CC 33 09 4B 02"))],
        (75, false, Mouse),
    );
    silent(
        shinetek(0x8FFF),
        vec![(ask, pad(64, "AA 55 CC 33 0E 4B 00"))],
    );
    reads(
        shinetek(0x9015),
        vec![("> 00 08 FD", pad(64, "AA 55 CC 33 09 4B 03"))],
        (75, true, Mouse),
    );
}

#[test]
fn razer_headsets_of_each_protocol() {
    let col = |p, page, usage, id| dev(0x1532, p, 5, page, usage).out(&[id]);
    // Remote mode is switched on before the reading and off after it.
    let pa = col(0x0555, 0xFF00, 1, 2);
    let script: Script = vec![
        (
            "> 02 80 08 00 00 50 41 08 00 03 21",
            pad(64, "02 0E 50 49 08 CE 92 DE 05 00 04 00 21 01 01 4F"),
        ),
        (
            "> 02 80 08 00 00 50 41 08 00 03 2A",
            pad(64, "02 0E 50 49 08 CF B6 E0 05 00 04 00 2A 01 01 01"),
        ),
    ];
    reads(pa.clone(), script.clone(), (79, true, Headphones));
    let io = fake(&pa, script, |_, r| r);
    io.read();
    assert!(io.writes()[0].starts_with(&hex("02 80 07 00 00 50 41 0E 00 02 E1 01")));
    assert!(io
        .writes()
        .last()
        .unwrap()
        .starts_with(&hex("02 80 07 00 00 50 41 0E 00 02 E1 00")));
    let mute = fake(&pa, vec![], |_, r| r);
    assert!(mute.read().is_empty() && mute.writes().last().unwrap()[11] == 0);

    let barracuda = col(0x053A, 0xFF00, 0, 1);
    reads(
        barracuda,
        vec![
            (
                "> 01 80 08 50 41 08 08 03 21",
                pad(64, "01 80 0A 50 49 08 00 00 00 00 00 00 00 21 01 01 37"),
            ),
            (
                "> 01 80 08 50 41 08 08 03 2A",
                pad(64, "01 80 0A 50 49 08 00 00 00 00 00 00 00 2A 01 01 00"),
            ),
        ],
        (55, false, Headphones),
    );

    let v3x = dev(0x1532, 0x057D, 3, 0xFF00, 1).sizes(0, 0, 64).feat(&[7]);
    let level = with(pad(64, "07 00 03 00 00 00 02 07 80 00 5C"), 62, 0xD9);
    reads(
        v3x.clone(),
        vec![("> 07 00 03 00 00 00 02 07 80", level.clone())],
        (92, false, Headphones),
    );
    silent(v3x, vec![("> 07", with(level, 62, 0xD8))]);

    let v3 = |p| col(p, 0xFF14, 1, 2);
    let dongle: Script = vec![(
        "> 02 00 60 00 00 00 04 00 00 80 21",
        with(
            pad(64, "02 02 60 00 00 00 05 00 00 80 21 01 01 61"),
            62,
            0xA5,
        ),
    )];
    reads(v3(0x057A), dongle.clone(), (97, false, Headphones));
    let io = fake(&v3(0x101B), dongle, |_, r| r);
    assert_eq!(io.read()[0].name, "Razer BlackShark V3 Pro for PlayStation");
    // Three frames wake the dongle; the checksums are BrimDeck's.
    let sent: Vec<_> = io.writes().iter().map(|f| (f[9], f[10], f[62])).collect();
    assert_eq!(
        sent,
        [
            (0, 0x02, 0x64),
            (0, 0x2A, 0x4C),
            (0x80, 0x2A, 0xCC),
            (0x80, 0x21, 0xC7)
        ]
    );
    // The cable is asked as itself first, and its level is enough.
    let cable: Script = vec![(
        "> 02 00 60 00 00 00 04 00 00 00 21",
        xored(1, "02 02 60 00 00 00 05 00 80 00 21 01 01 4B"),
    )];
    reads(v3(0x101C), cable.clone(), (75, false, Headphones));
    let io = fake(&v3(0x101C), cable, |_, r| r);
    io.read();
    assert_eq!(io.writes().len(), 1);
    silent(
        v3(0x057A),
        vec![(
            "> 02 00 60 00 00 00 04 00 00 80 21",
            xored(0, "02 02 60 00 00 00 05 00 00 80 21 01 01 FF"),
        )],
    );
}

#[test]
fn an_unlisted_razer_device_is_tried_with_each_transaction() {
    let reply = |status: u8, sent: &Sent| {
        let Sent::GetFeature { after, .. } = sent else {
            return Vec::new();
        };
        let mut r = after.clone();
        (r[1], r[10]) = (status, if r[8] == 0x80 { 0x80 } else { 1 });
        r[89] = xor(&r[3..89]);
        vec![r]
    };
    let col = |p, name: &str| {
        dev(0x1532, p, 0, 0x0001, 2)
            .sizes(8, 0, 91)
            .feat(&[0])
            .named(name)
    };
    let io = FakeHid::new(
        vec![col(0x0FFE, "Razer Future Wireless")],
        move |_, sent| match sent {
            Sent::GetFeature { after, .. } if after[2] == 0x3F => reply(2, sent),
            Sent::GetFeature { .. } => reply(4, sent),
            _ => Vec::new(),
        },
    );
    let list = io.read();
    assert_eq!((list[0].battery, list[0].charging), (Some(50), Some(true)));
    let tried: Vec<_> = io.writes().iter().map(|r| (r[2], r[8])).collect();
    assert_eq!(tried, [(0x1F, 0x80), (0x3F, 0x80), (0x3F, 0x84)]);
    // Wired by its name, or kept out by its id.
    unasked(col(0x0FFE, "Razer Huntsman V3 Pro"));
    unasked(col(0x052E, "Razer Wireless Receiver"));
}

#[test]
fn receivers_that_send_their_level_unasked() {
    let delux = || dev(0x1D57, 0xFA65, 2, 0x000A, 0).sizes(5, 0, 0);
    reads(
        delux(),
        vec![("<", hex("03 30 40 03 59"))],
        (89, true, Mouse),
    );
    reads(
        delux(),
        vec![("<", hex("03 30 40 02 59"))],
        (100, false, Mouse),
    );
    reads(
        delux(),
        vec![("<", hex("03 93 40 01 50"))],
        (80, false, Mouse),
    );
    silent(delux(), vec![("<", hex("03 93 40 03 50"))]);

    let rapoo = |p| dev(0x24AE, p, 1, 0xFF00, 2).sizes(19, 0, 0);
    reads(
        rapoo(0x1413),
        vec![(
            "<",
            hex("07 10 02 02 08 02 08 01 2C 00 03 08 01 13 46 01 02 00 C1"),
        )],
        (44, false, Mouse),
    );
    let status = |state, level| with(with(with(pad(19, "07 20"), 7, state), 8, level), 18, 0xD2);
    reads(rapoo(0x1413), vec![("<", status(2, 60))], (60, true, Mouse));
    silent(rapoo(0x1413), vec![("<", status(0, 80))]);
    silent(rapoo(0x1413), vec![("<", status(1, 0))]);
    assert_eq!(
        fallback_name(rapoo(0x4613), vec![("<", status(1, 60))]),
        "Rapoo VT7"
    );

    let keyboard = |p, len| dev(0x24AE, p, 1, 0xFF00, 1).sizes(len, 0, 0);
    reads(
        keyboard(0x1924, 20),
        vec![("<", hex("BD 01 00 07 00 46 00 02 32 00"))],
        (50, true, Keyboard),
    );
    reads(
        keyboard(0x1924, 20),
        vec![("<", hex("BD 01 00 07 00 46 00 01 54 00"))],
        (84, false, Keyboard),
    );
    let telink = |level, state: u8| {
        with(
            with(with(pad(20, "BD 01"), 9, level), 10, 0x40),
            11,
            state << 6 | 1,
        )
    };
    reads(
        keyboard(0x4814, 20),
        vec![("<", telink(66, 1))],
        (66, false, Keyboard),
    );
    reads(
        keyboard(0x4814, 20),
        vec![("<", telink(40, 2))],
        (40, true, Keyboard),
    );
    silent(keyboard(0x4814, 20), vec![("<", telink(66, 0))]);

    // The VT68's frames are masked by their own third byte.
    let masked = |key: u8, data: &str| {
        let data = hex(data);
        let mut r = pad(65, "00 AA A2");
        (r[3], r[5]) = (key, data.len() as u8);
        r[9..9 + data.len()].copy_from_slice(&data);
        r[4] = sum(&r[5..9 + data.len()]);
        r[4..].iter_mut().for_each(|b| *b ^= key);
        r
    };
    let vt68 = || dev(0x24AE, 0x4832, 0, 0x0001, 0).sizes(65, 0, 0);
    let level = masked(0x5A, "FA FB 07 00 01 4B");
    reads(vt68(), vec![("<", level.clone())], (75, true, Keyboard));
    let garbled = level[10] ^ 1;
    silent(vt68(), vec![("<", with(level, 10, garbled))]);

    let jbl = dev(0x0ECB, 0x2088, 3, 0xFF13, 1);
    reads(
        jbl.clone(),
        vec![("<", hex("08 1E"))],
        (30, false, Headphones),
    );
    silent(jbl, vec![("<", hex("09 00"))]);
}

#[test]
fn compx_dongles() {
    // Asked by a feature report, or by an output report where that says nothing.
    let old = || dev(0x373B, 0x1119, 1, 0xFF04, 2).sizes(17, 17, 17);
    reads(
        old(),
        vec![("> 08 04", compx("08 04 00 00 00 02 5F 01 10 61"))],
        (95, true, Mouse),
    );

    let framed = |v, p| dev(v, p, 1, 0xFF02, 2).sizes(17, 17, 0);
    let level = || hex("08 04 00 00 00 02 5F 00 10 01 00 00 00 00 00 00 D7");
    let request = "> 08 04 00 00 00 00 00 00 00 00 00 00 00 00 00 00 49";
    reads(
        framed(0x3710, 0x5502),
        vec![(request, level())],
        (95, false, Mouse),
    );
    reads(
        framed(0x3554, 0xF523),
        vec![(request, level())],
        (95, false, Keyboard),
    );
    // Pulsar's needs its status byte 0.
    let busy = hex("08 04 01 00 00 02 5F 00 10 01 00 00 00 00 00 00 D6");
    silent(framed(0x3710, 0x5502), vec![(request, busy.clone())]);
    reads(
        framed(0x3554, 0xF54B),
        vec![(request, busy)],
        (95, false, Mouse),
    );

    // Set as a feature on one collection, answered on another.
    let split = |v, p, script: Script| {
        let ask = dev(v, p, 1, 0xFF02, 2).sizes(0, 0, 17).feat(&[8]);
        let mut hear = dev(v, p, 1, 0xFF01, 0).sizes(17, 0, 0);
        hear.path.push_str("hear");
        let mut io = FakeHid::new(vec![ask.clone(), hear.clone()], move |_, sent| match sent {
            Sent::SetFeature(_) => answers(&script, sent).into_iter().collect(),
            _ => Vec::new(),
        });
        io.answers_on.insert(ask.path, hear.path);
        io.read()
            .first()
            .map(|r| (r.name.clone(), r.battery, r.charging))
    };
    let named = |name: &str, level, charging| Some((name.to_owned(), Some(level), Some(charging)));
    assert_eq!(
        split(
            0x260D,
            0x1074,
            vec![("> 08 04", compx("09 04 00 00 00 0B 5A"))]
        ),
        named("DAREU A950", 90, false)
    );
    assert_eq!(
        split(
            0x260D,
            0x1074,
            vec![("> 08 04", compx("09 04 01 00 00 02 5A"))]
        ),
        None
    );
    assert_eq!(
        split(
            0x3367,
            0x1961,
            vec![("> 08 04", compx("09 04 00 00 00 02 5A"))]
        ),
        named("Endgame Gear XM2we", 90, false)
    );
    assert_eq!(
        split(
            0x3367,
            0x1961,
            vec![("> 08 04", compx("09 04 00 00 00 0B 5A"))]
        ),
        None
    );
    let irocks = |online| {
        vec![
            ("> 08 03", with(compx("09 03 00 00 00 01 00"), 6, online)),
            ("> 08 04", compx("08 04 00 00 00 02 37 01")),
        ]
    };
    // Its online reply sums to 0x55 too.
    let fixed = |online: u8| {
        irocks(online)
            .into_iter()
            .map(|(key, r)| {
                (
                    key,
                    if key == "> 08 03" {
                        let c = 0x55u8.wrapping_sub(sum(&r[..16]));
                        with(r, 16, c)
                    } else {
                        r
                    },
                )
            })
            .collect::<Script>()
    };
    assert_eq!(
        split(0x14A5, 0xC009, fixed(1)),
        named("iRocks M31R", 55, true)
    );
    assert_eq!(split(0x14A5, 0xC009, fixed(0)), None);
}

#[test]
fn atk_nano_and_evision_keyboards() {
    let nano = dev(0x373B, 0x1216, 1, 0xFF05, 1).inp(&[8]);
    let script: Script = vec![
        (
            "> 08 7D 72 02 00 01 07 01",
            pad(64, "08 00 00 00 01 07 01 4D"),
        ),
        (
            "> 08 85 72 02 00 01 0F 01",
            pad(64, "08 00 00 00 01 0F 01 01"),
        ),
    ];
    reads(nano.clone(), script.clone(), (77, true, Mouse));
    silent(nano.inp(&[9]), script);

    let atk = |p| dev(0x373B, p, 1, 0xFF1C, 0x92);
    let level = |charging| {
        vec![(
            "> 04 00 00 1A 06",
            with(pad(64, "04 00 01 1A 06 00 00 00 5C"), 9, charging),
        )]
    };
    reads(atk(0x118F), level(2), (92, true, Keyboard));
    reads(atk(0x118F), level(1), (92, false, Keyboard));
    reads(atk(0x1012), level(1), (92, true, Keyboard));
    silent(atk(0x118F), vec![("> 04", pad(64, "04 00 00 FF 06"))]);
}

#[test]
fn feature_report_mice() {
    let endgame = dev(0x3367, 0x1970, 1, 0xFF01, 2).sizes(0, 0, 32);
    reads(
        endgame.clone(),
        vec![("> A1 B4", with(pad(32, "A1 01"), 16, 77))],
        (77, false, Mouse),
    );
    silent(endgame, vec![("> A1 B4", pad(32, "A1 03"))]);

    for col in [
        dev(0x3057, 0x0001, 1, 0xFF05, 1).sizes(0, 0, 8),
        dev(0x3710, 0x9604, 1, 0xFF05, 1).sizes(0, 0, 64),
    ] {
        reads(
            col,
            vec![("> 0E A5 0B 01 01", hex("0E 00 00 00 00 11 00 00"))],
            (85, false, Mouse),
        );
    }

    let inphic = |product| dev(0x249A, product, 1, 0xFF01, 1).sizes(0, 0, 33);
    let level = |code: &[u8], percent, state| {
        let mut r = pad(33, "0C 00 20 00 00 00 01");
        r[8..8 + code.len()].copy_from_slice(code);
        (r[0x12], r[0x13]) = (percent, state);
        r
    };
    let ask = "> 0C 01 20 00";
    reads(
        inphic(0x5C30),
        vec![(ask, level(b"", 66, 2))],
        (66, true, Mouse),
    );
    reads(
        inphic(0x5C30),
        vec![(ask, level(b"M263", 100, 1))],
        (None, true, Mouse),
    );
    reads(
        inphic(0x5C30),
        vec![(ask, level(b"M909", 100, 1))],
        (100, true, Mouse),
    );
    silent(inphic(0x5C30), vec![(ask, with(level(b"", 66, 2), 6, 0))]);

    let lingbao = dev(0x3151, 0x402D, 2, 0xFFFF, 2).sizes(0, 0, 65).feat(&[0]);
    reads(
        lingbao,
        vec![("> 00 F7", pad(65, "00 00 00 5A 01 01 01 02"))],
        (90, true, Mouse),
    );

    let nordic = |p| dev(0x1915, p, 1, 0xFFA0, 1).sizes(0, 0, 32);
    let level = |charging, awake| with(with(with(pad(32, "05"), 9, 52), 10, charging), 12, awake);
    let ask = "> 05 15 00 00 01";
    reads(nordic(0xAE1C), vec![(ask, level(1, 1))], (52, true, Mouse));
    reads(nordic(0xAC1C), vec![(ask, level(0, 1))], (52, false, Mouse));
    silent(nordic(0xAE1C), vec![(ask, level(0, 0))]);
    // The mouse on its cable is always awake and charging.
    reads(nordic(0xAE11), vec![(ask, level(0, 0))], (52, true, Mouse));
}

#[test]
fn ajazz_and_gmouse_dongles() {
    let info = |percent, awake| {
        let mut r = pad(32, "10 00 01 0B 4D 30 34 31 00 00 11");
        (r[13], r[14]) = (percent, awake);
        r
    };
    let ajazz = |v, p| dev(v, p, 2, 0x0001, 0).sizes(33, 33, 0);
    reads(
        ajazz(0x249A, 0x5C2F),
        vec![("> 00 10", info(92, 1))],
        (92, false, Mouse),
    );
    assert_eq!(
        fallback_name(ajazz(0x248A, 0x5C2E), vec![("> 00 10", info(92, 1))]),
        "M041"
    );
    reads(
        ajazz(0x249A, 0x5C2F),
        vec![("> 00 10", hex("C0 01 37 01"))],
        (55, true, Mouse),
    );

    let gmouse = |v, p, name: &str| {
        dev(v, p, 1, 0xFF01, 0x10)
            .sizes(65, 65, 0)
            .out(&[0])
            .named(name)
    };
    let ask = "> 00 55 30 A5 0B 2E 01 01 01";
    for col in [
        gmouse(0xA8A5, 0x2266, ""),
        gmouse(0xA8A5, 0x2255, ""),
        gmouse(0xA8A4, 0x2255, "MCHOSE G7"),
        gmouse(0x3837, 0x4030, "MCHOSE G3 Mouse"),
    ] {
        reads(
            col,
            vec![(ask, pad(65, "00 AA 30 A5 3C 0A 01 01 01 2E 01"))],
            (46, true, Mouse),
        );
    }
    unasked(gmouse(0xA8A4, 0x2255, "MCHOSE G7 MAX"));
    // The G3 V2's receiver is asked whether its mouse is there first.
    let g3 = |online| {
        vec![
            ("> 00 55 ED", with(pad(64, "AA ED"), 8, online)),
            (ask, pad(64, "AA 30 A5 0B 0A 01 01 01 2E 00")),
        ]
    };
    reads(
        gmouse(0x3837, 0x4245, "MCHOSE G3 V2"),
        g3(2),
        (46, false, Mouse),
    );
    silent(gmouse(0x3837, 0x4245, "MCHOSE G3 V2"), g3(1));

    let n87 = dev(0xA8A4, 0x2355, 2, 0xFF01, 0x10).out(&[0xF0]);
    let level = pad(64, "F0 30 02 00 02 00 00 00 41 01");
    let level = with(level.clone(), 3, sum(&level[4..]));
    reads(
        n87.clone(),
        vec![("> F0 30 02 00 02", level.clone())],
        (65, true, Keyboard),
    );
    silent(
        n87,
        vec![("> F0 30 02 00 02", with(level.clone(), 3, level[3] + 1))],
    );
}

#[test]
fn f83_mice() {
    let f83 = |v, p, mi| dev(v, p, mi, 0xFFFF, 1).sizes(0, 0, 65);
    let ask = "> 00 00 00 02 02 00 83";
    let level = |head: &str| vec![(ask, pad(65, head))];
    reads(
        f83(0x36A7, 0xA880, 1),
        level("00 A1 00 02 02 00 83 01 4B"),
        (75, true, Mouse),
    );
    silent(f83(0x36A7, 0xA880, 1), level("00 A2 00 02 02 00 83 00 00"));
    unasked(f83(0x36A7, 0xA856, 1).named("BEAST X V2 DFU"));
    // Its heartbeat, where the query is not answered.
    reads(
        f83(0x36A7, 0xA880, 1).sizes(64, 0, 65),
        vec![("<", hex("03 00 40 01"))],
        (64, true, Mouse),
    );

    reads(
        f83(0x33E4, 0x3854, 1),
        level("00 A1 00 02 02 00 83 00 50"),
        (80, false, Mouse),
    );
    silent(f83(0x33E4, 0x3854, 1), level("00 A2 00 02 02 00 83 00 50"));
    // G-Wolves' older mice have a query of their own.
    reads(
        f83(0x33E4, 0x5804, 1),
        vec![("> 00 00 02 8F", pad(65, "00 A1 02 8F 00 01 50"))],
        (80, true, Mouse),
    );
    // MCHOSE's level is clamped to 100.
    reads(
        f83(0x2023, 0xF013, 1),
        level("00 A1 00 02 02 00 83 01 6E"),
        (100, true, Mouse),
    );
    unasked(f83(0x2023, 0xF024, 1));
    reads(
        f83(0x2023, 0xF024, 2),
        level("00 A1 00 02 02 00 83 01 6E"),
        (100, true, Mouse),
    );
    reads(
        f83(0x37B0, 0x0048, 2),
        level("00 A1 00 02 02 02 83 01 55"),
        (85, true, Mouse),
    );
}

/// MCHOSE's RealTek reply: the fields inverted after the report id and F9.
fn realtek(id: u8, fields: &str) -> Vec<u8> {
    let mut r: Vec<u8> = pad(19, fields).iter().map(|b| b ^ 0xFF).collect();
    r.splice(0..0, [id, 0xF9]);
    r
}

#[test]
fn mchose_mice() {
    let real = |v, p, len, id| dev(v, p, 1, 0xFF01, 1).sizes(0, 0, len).feat(&[id]);
    // Measured on an A7.
    let a7 = pad(21, "11 F9 AC AD 8F FF F9 FA FC FD F6 9E FF 62 FF");
    reads(
        real(0x5253, 0x1021, 21, 0x11),
        vec![("> 11 F9 FF FF", a7.clone())],
        (97, false, Mouse),
    );
    assert_eq!(
        fallback_name(real(0x5253, 0x1021, 21, 0x11), vec![("> 11 F9", a7)]),
        "MCHOSE A7"
    );
    reads(
        real(0x3837, 0x1001, 65, 0x12),
        vec![(
            "> 12 F9 FF FF",
            realtek(0x12, "37 38 31 00 05 02 07 00 09 50 02"),
        )],
        (80, true, Mouse),
    );
    // 41E4 charges on 1 alone.
    reads(
        real(0x41E4, 0x1101, 21, 0x11),
        vec![("> 11 F9", realtek(0x11, "E4 41 31 00 05 02 07 00 09 50 02"))],
        (80, false, Mouse),
    );
    reads(
        real(0x41E4, 0x1101, 21, 0x11),
        vec![("> 11 F9", realtek(0x11, "E4 41 31 00 05 02 07 00 09 50 01"))],
        (80, true, Mouse),
    );
    silent(
        real(0x5253, 0x1021, 21, 0x11),
        vec![("> 11 F9", realtek(0x11, "53 52 31 00 05 02 07 00 09 00 00"))],
    );
    // The A5 V2's receiver takes its request with zeros after the first 21 bytes.
    let a5 = |fields: &str| vec![("> 11 F9 FF FF", realtek(0x11, fields))];
    reads(
        real(0x3837, 0x100C, 21, 0x11),
        a5("37 38 21 40 01 00 00 00 09 29 02"),
        (41, true, Mouse),
    );
    reads(
        real(0x3837, 0x100C, 65, 0x11),
        a5("E4 41 01 11 06 02 06 00 09 51 00"),
        (81, false, Mouse),
    );
    silent(
        real(0x3837, 0x100C, 21, 0x11),
        a5("53 52 21 40 01 00 00 00 09 29 00"),
    );
    unasked(real(0x3837, 0x100C, 64, 0x11));

    let four_d = dev(0x3837, 0x5011, 1, 0xFF0B, 1)
        .out(&[0x4D])
        .named("迈从无线鼠标");
    let ask = "> 4D 01 01 00 00 09 00 00 08";
    let level = pad(
        64,
        "4d 01 01 10 00 09 00 00 37 38 26 40 04 00 00 00 00 10 02 00 53 00 08 e4 d8",
    );
    reads(
        four_d.clone(),
        vec![(ask, level.clone())],
        (83, false, Mouse),
    );
    silent(four_d.clone(), vec![(ask, with(level, 24, 0xD9))]);
    silent(
        four_d,
        vec![(ask, pad(64, "4d 01 01 01 00 09 00 00 fe f7"))],
    );
}

#[test]
fn mchose_keyboards() {
    let config = dev(0x3837, 0x3033, 1, 0x0001, 0)
        .sizes(65, 65, 0)
        .out(&[0])
        .named("MCHOSE K87S 2.4G");
    let ask = "> 00 55 05 00 38 38 00 00 00";
    // Issue #291's captures.
    let level = pad(64, "AA 05 00 88 38 00 00 00 50 00 AA BB 01 01 00 E1 0E 50 00 00 00 00 B6 4D 4D 00 00 00 FF 00 00 00 00 0A 00 01 01 FF 00 00 35 00 02 0A 00 01 01 00 FF FF FF 00 10 10 10 10 10 10 10 10 10 10 10 10");
    let charging = with(with(level.clone(), 3, 0x08), 40, 0xB5);
    reads(
        config.clone(),
        vec![(ask, level.clone())],
        (53, false, Keyboard),
    );
    reads(config.clone(), vec![(ask, charging)], (53, true, Keyboard));
    silent(config, vec![(ask, with(level, 3, 0x89))]);

    // The sequence number is echoed.
    let qhw = dev(0x3837, 0x1015, 1, 0xFF80, 1)
        .sizes(32, 32, 0)
        .out(&[0x4D])
        .named("MCHOSE G98 V3 2.4G");
    let answer = |shift: u8| {
        FakeHid::new(vec![qhw.clone()], move |_, sent| match sent {
            Sent::Write(q) if q.starts_with(&hex("4D 01 03 00 04 09 00")) => {
                assert_eq!(q[8], 0x0E ^ q[7]);
                let mut r = pad(32, "4D 01 03 02 04 09 00 00 01 37");
                r[7] = q[7].wrapping_add(shift);
                r[10] = xor(&r[2..10]);
                vec![r]
            }
            _ => Vec::new(),
        })
        .read()
    };
    let list = answer(0);
    assert_eq!((list[0].battery, list[0].charging), (Some(55), Some(true)));
    assert!(answer(1).is_empty());
    unasked(qhw.named("CH585"));

    let keyboard = |v, p| dev(v, p, 1, 0xFF02, 2).sizes(20, 20, 0).out(&[0x13]);
    let identity = || summed(20, "13 05 01 00 0A 03 00 00 00 02 1C");
    let level = |head: &str| vec![("> 13 05 01", identity()), ("> 13 4A 01", summed(20, head))];
    reads(
        keyboard(0x41E4, 0x2001),
        level("13 4A 01 00 02 34 10"),
        (52, true, Keyboard),
    );
    // Full on its cable is not charging.
    reads(
        keyboard(0x41E4, 0x2004),
        level("13 4A 01 00 02 64 10"),
        (100, false, Keyboard),
    );
    reads(
        keyboard(0x3837, 0x201B),
        level("13 4A 01 00 02 34 00"),
        (52, false, Keyboard),
    );
    silent(keyboard(0x41E4, 0x2001), level("13 4A 01 00 02 34 30"));
    assert_eq!(
        fallback_name(keyboard(0x41E4, 0x2001), level("13 4A 01 00 02 34 10")),
        "MCHOSE G87"
    );
    unasked(dev(0x41E4, 0x2001, 1, 0xFF02, 1).sizes(20, 20, 0).out(&[6]));
}

#[test]
fn mchose_headsets() {
    let col = |p, name: &str| dev(0x3837, p, 1, 0xFF00, 1).out(&[0x55]).named(name);
    let audio = "> 55 AA 01 00 01 00 01 0B 00";
    let status = "> 55 65 01";
    reads(
        col(0x600D, "V9 Turbo"),
        vec![(audio, pad(64, "55 AA 01 00 03 00 01 0B 01 CD 00"))],
        (77, true, Headphones),
    );
    silent(
        col(0x600D, "V9 Turbo"),
        vec![(audio, pad(64, "55 AA 01 00 03 00 01 0B 00 4D 00"))],
    );
    silent(
        col(0x600D, "V9 Turbo"),
        vec![(audio, pad(64, "55 AA 01 01 03 00 01 0B 01 4D 00"))],
    );
    reads(
        col(0x600A, ""),
        vec![(status, pad(64, "55 65 50 02"))],
        (80, false, Headphones),
    );
    reads(
        col(0x6045, "X9"),
        vec![(status, pad(64, "55 65 50 03"))],
        (None, true, Headphones),
    );
    silent(col(0x600A, ""), vec![(status, pad(64, "55 65 00 1A"))]);
    reads(
        col(0x4011, "MCHOSE K99 Keyboard"),
        vec![(status, pad(64, "55 65 28 03"))],
        (40, true, Keyboard),
    );
    // Its lights answer on 6008, and nothing else.
    unasked(col(0x6008, "V9 Turbo"));
}

#[test]
fn rapoo_and_aula_dongles() {
    let gen1 = |p| dev(0x24AE, p, 1, 0xFF00, 1).sizes(33, 33, 0).out(&[0xBA]);
    // Busy once the receiver has the request, then the answer; one before any busy is the last one's.
    let answering = |col: HidCollectionInfo,
                     ask: &'static str,
                     replies: &'static [&'static str]| {
        let mut left = replies.iter();
        let mut asked = false;
        FakeHid::new(vec![col], move |_, sent| match sent {
            Sent::Write(q) => {
                assert!(q.starts_with(&hex(ask)), "{q:02X?}");
                asked = true;
                Vec::new()
            }
            Sent::GetInput(0xBA) if asked => left.next().map(|r| pad(33, r)).into_iter().collect(),
            _ => Vec::new(),
        })
        .read()
        .first()
        .map(|r| (r.battery, r.charging))
    };
    assert_eq!(
        answering(
            gen1(0x1231),
            "BA A5 AA",
            &["BA 01 01 63", "BA 02 01 63", "BA 01 02 37"]
        ),
        Some((Some(55), Some(true)))
    );
    assert_eq!(
        answering(gen1(0x4431), "BA FF AA", &["BA 02", "BA 01 01 37"]),
        Some((Some(55), Some(false)))
    );
    assert_eq!(answering(gen1(0x1231), "BA A5 AA", &["BA 02 01 37"]), None);
    let query = dev(0x24AE, 0x1870, 3, 0xFF00, 0x0E)
        .sizes(32, 32, 0)
        .out(&[0xBA]);
    assert_eq!(
        answering(query, "BA A5 AA", &["BA 01 01 41"]),
        Some((Some(65), Some(false)))
    );

    let aula = || {
        dev(0x3554, 0xFA09, 1, 0xFF02, 2)
            .sizes(20, 20, 0)
            .out(&[0x13])
    };
    reads(
        aula(),
        vec![("> 13 05 01", summed(20, "13 0A 01 00 04 05 57 10"))],
        (87, true, Keyboard),
    );
    // Not the identity's own numbers.
    silent(
        aula(),
        vec![(
            "> 13 05 01",
            summed(20, "13 05 01 00 0A 03 00 00 00 02 12 01"),
        )],
    );
}

#[test]
fn asus_headsets_and_earbuds() {
    let col = |p| dev(0x0B05, p, 3, 0xFF00, 1).sizes(65, 65, 0).out(&[0xCC]);
    let script = |level: &str, charging: &str| {
        vec![
            ("> CC 12 07", pad(65, level)),
            ("> CC 12 08", pad(65, charging)),
        ]
    };
    reads(
        col(0x1AFA),
        script("CC 12 07 00 00 05 59", "CC 12 08 00 00 01"),
        (89, true, Headphones),
    );
    // The emptier earbud, not the case.
    reads(
        col(0x1AD3),
        script("CC 12 07 00 00 05 4D 3C 14", "CC 12 08 00 00 00"),
        (60, false, Headphones),
    );
    silent(col(0x1AFA), script("CC FF AA", "CC FF AA"));
}

#[test]
fn headsets_on_a_virtual_serial_port() {
    let read = |v, p, reply: Option<Vec<u8>>| {
        let mut io = FakeHid::new(vec![dev(v, p, 3, 0x000C, 1)], |_, _| Vec::new());
        io.serial_reply = reply;
        io.read()
            .first()
            .map(|r| (r.name.clone(), r.battery, r.charging))
    };
    assert_eq!(
        read(0x373B, 0x11CB, Some(pad(64, "03 00 03 00 D7"))),
        Some(("ATK N9 Pro".into(), Some(87), Some(true)))
    );
    assert_eq!(read(0x373B, 0x1203, Some(pad(64, "02 00 03"))), None);
    assert_eq!(
        read(0x1395, 0x009A, Some(hex("04 0E 05 01 9C FC 00 50"))),
        Some(("Sennheiser GSP 370".into(), Some(80), None))
    );
    assert_eq!(
        read(0x1395, 0x00AB, Some(hex("04 0E 04 01 9C FC 0C"))),
        None
    );
    assert_eq!(read(0x1395, 0x00AB, None), None);
}
