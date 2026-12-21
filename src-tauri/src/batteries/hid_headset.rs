//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceProtocols.cs (`Headsets`) and src/BrimDeck/Native/HidBatteries.cs (`ReadHeadset`).
//! Copyright the BrimDeck authors; modified for Ridge.
//!
//! SteelSeries and HyperX wireless headsets on their own dongles: a request on one interface and a reply with
//! the level. BrimDeck takes the classic SteelSeries models from HeadsetControl and myfinder-device-battery,
//! and the HyperX ones from HaloBattery, HeadsetControl and HyperHeadset (protocol facts only).

use std::time::Duration;

use super::hid::{by_device, receive, strip_zero, DeviceKind, Found, HidChannel, HidCollectionInfo, HidIo, Pass};

const STEELSERIES: u16 = super::hid_steelseries::VENDOR_ID;
const HYPERX_HP: u16 = 0x03F0;
const HYPERX_KINGSTON: u16 = 0x0951;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Model {
    Arctis7,
    /// The Arctis 7 of 2018, asked first whether its headset is linked.
    Arctis7Linked,
    Arctis9,
    Nova7Percent,
    Nova7Steps,
    NovaPro,
    CloudAlpha,
    CloudII,
    CloudFlight,
    CloudIII,
    CloudIIIS,
    CloudAlpha2,
    CloudIIKingston,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    /// The headset is off or out of range.
    Asleep,
    /// No percent while a headset on its cable reports only a charging voltage.
    Read(Option<u8>, bool),
}

/// The Cloud II Core has one product on its dongle and another on its cable: one device.
fn key(col: &HidCollectionInfo) -> String {
    match (col.vendor_id, col.product_id) {
        (HYPERX_HP, 0x0995 | 0x0795) => col.key_for_product(0x0995),
        _ => col.key(),
    }
}

fn find(vendor: u16, product: u16) -> Option<Model> {
    use Model::*;
    Some(match (vendor, product) {
        (STEELSERIES, 0x1260 | 0x1252) => Arctis7,
        (STEELSERIES, 0x12AD) => Arctis7Linked,
        (STEELSERIES, 0x12C2 | 0x12C4) => Arctis9,
        (STEELSERIES, 0x22A1 | 0x227E | 0x2258 | 0x229E | 0x22AD | 0x22A9 | 0x22A5 | 0x22A7 | 0x2298) => Nova7Percent,
        (STEELSERIES, 0x2202 | 0x2206 | 0x223A | 0x227A | 0x22A4 | 0x220A) => Nova7Steps,
        (STEELSERIES, 0x12E0 | 0x12E5) => NovaPro,
        (HYPERX_HP, 0x098D) => CloudAlpha,
        (HYPERX_HP, 0x0696 | 0x018B) => CloudII,
        (HYPERX_KINGSTON, 0x16C4 | 0x1723) => CloudFlight,
        (HYPERX_KINGSTON, 0x1718) => CloudIIKingston,
        (HYPERX_HP, 0x05B7 | 0x0C9D | 0x0FCC | 0x0995 | 0x0795) => CloudIII,
        (HYPERX_HP, 0x02CC | 0x06BE) => CloudIIIS,
        (HYPERX_HP, 0x08BE) => CloudAlpha2,
        _ => return None,
    })
}

impl Model {
    /// Whether the request goes to this collection. Only vendor pages are asked, never the headset's audio
    /// controls.
    fn reads(self, col: &HidCollectionInfo) -> bool {
        use Model::*;
        let vendor = col.usage_page >= 0xFF00;
        match self {
            Arctis7 | Arctis7Linked => col.interface() == Some(5) && vendor,
            Arctis9 => col.interface() == Some(0) && vendor,
            NovaPro => matches!(col.interface(), Some(3 | 4)) && vendor,
            Nova7Percent | Nova7Steps => col.usage_page == 0xFFC0,
            CloudII => col.usage_page == 0xFF90,
            CloudIII | CloudIIKingston => col.usage_page == 0xFF13,
            CloudAlpha2 => col.usage_page == 0xFF13 && col.usage == 0xFF00,
            CloudIIIS => col.interface() == Some(3) && vendor,
            CloudAlpha | CloudFlight => vendor,
        }
    }

    fn name(self) -> &'static str {
        use Model::*;
        match self {
            Arctis7 | Arctis7Linked => "SteelSeries Arctis 7",
            Arctis9 => "SteelSeries Arctis 9",
            Nova7Percent | Nova7Steps => "SteelSeries Arctis Nova 7",
            NovaPro => "SteelSeries Arctis Nova Pro Wireless",
            CloudAlpha => "HyperX Cloud Alpha Wireless",
            CloudII | CloudIIKingston => "HyperX Cloud II Wireless",
            CloudFlight => "HyperX Cloud Flight",
            CloudIII => "HyperX Cloud III Wireless",
            CloudIIIS => "HyperX Cloud III S Wireless",
            CloudAlpha2 => "HyperX Cloud Alpha 2",
        }
    }

    fn wait(self) -> Duration {
        use Model::*;
        Duration::from_millis(match self {
            CloudAlpha2 => 1500,
            CloudIII | CloudIIIS | CloudIIKingston => 1000,
            _ => 600,
        })
    }

    /// The level request, report id first.
    fn request(self) -> Vec<u8> {
        use Model::*;
        match self {
            Arctis7 | Arctis7Linked => vec![0x06, 0x18],
            Arctis9 => vec![0x00, 0x20],
            Nova7Percent | Nova7Steps => vec![0x00, 0xB0],
            NovaPro => padded(&[0x06, 0xB0], 31),
            CloudAlpha => padded(&[0x21, 0xBB, 0x0B], 31),
            CloudII => padded(&[0x06, 0xFF, 0xBB, 0x02], 52),
            CloudFlight => padded(&[0x21, 0xFF, 0x05], 20),
            CloudIII => padded(&[0x66, 0x89], 62),
            // 01 at 3 asks for a value; 00 would set one, which is never sent.
            CloudIIIS => padded(&[0x0C, 0x02, 0x03, 0x01, 0x00, 0x06], 64),
            CloudAlpha2 => padded(&[0x50, 0x02], 64),
            CloudIIKingston => kingston(0x02),
        }
    }

    /// Asks whether the headset is linked at all, where a dongle without one may still answer with a level.
    fn connection_request(self) -> Option<Vec<u8>> {
        match self {
            Model::CloudAlpha => Some(padded(&[0x21, 0xBB, 0x03], 31)),
            Model::Arctis7Linked => Some(vec![0x06, 0x14]),
            _ => None,
        }
    }

    fn connected(self, r: &[u8]) -> Option<bool> {
        match (self, r) {
            (Model::CloudAlpha, [0x21, 0xBB, 0x03, state, ..]) => Some(*state != 0x01),
            (Model::Arctis7Linked, [0x06, 0x14, link, _, ..]) => Some(*link == 0x03),
            _ => None,
        }
    }

    /// The charging state where it comes apart from the level.
    fn charging_request(self) -> Option<Vec<u8>> {
        use Model::*;
        Some(match self {
            CloudAlpha => padded(&[0x21, 0xBB, 0x0C], 31),
            CloudII => padded(&[0x06, 0xFF, 0xBB, 0x03], 52),
            CloudIII => padded(&[0x66, 0x8A], 62),
            CloudIIIS => padded(&[0x0C, 0x02, 0x03, 0x01, 0x00, 0x48], 64),
            CloudIIKingston => kingston(0x03),
            _ => return None,
        })
    }

    /// The reading in a reply; `None` for another report.
    fn battery(self, r: &[u8]) -> Option<Level> {
        use Level::{Asleep, Read};
        use Model::*;
        let at = |i: usize| r.get(i).copied();
        let upto = |i: usize, max: u8| at(i).filter(|&v| v <= max);
        let head = |bytes: &[u8]| r.starts_with(bytes);
        match self {
            Arctis7 | Arctis7Linked if head(&[0x06, 0x18]) && r.len() >= 4 => {
                if self == Arctis7 && r[2] == 0 {
                    Some(Asleep)
                } else {
                    Some(Read(Some(r[2].min(100)), false))
                }
            }
            Arctis9 if r.len() >= 5 && matches!(r[0], 0xAA | 0x55) => Some(if r[0] == 0xAA && r[1] == 0x01 {
                let raw = u32::from(r[3].clamp(0x64, 0x9A) - 0x64);
                Read(Some((raw * 100 / (0x9A - 0x64)) as u8), r[4] == 0x01)
            } else {
                Asleep
            }),
            // 02 at 1: the headset is not connected, and the dongle repeats its last level.
            Nova7Percent | Nova7Steps if r.len() >= 4 && r[1] == 0x02 => Some(Asleep),
            Nova7Percent if r.len() >= 4 && r[3] != 0 => upto(2, 100).map(|p| Read(Some(p), matches!(r[3], 1 | 2))),
            Nova7Steps if r.len() >= 4 && r[3] != 0 => upto(2, 4).map(|p| Read(Some(p * 25), matches!(r[3], 1 | 2))),
            // The reply does not echo the request: only the documented states at 15 are taken.
            NovaPro if r.len() >= 16 && r[15] == 0x01 => Some(Asleep),
            NovaPro if r.len() >= 16 && matches!(r[15], 0x02 | 0x08) => {
                upto(6, 8).map(|step| Read(Some((u32::from(step) * 100 / 8) as u8), r[15] == 0x02))
            }
            CloudAlpha if head(&[0x21, 0xBB, 0x0B]) => upto(3, 100).map(|p| Read(Some(p), false)),
            CloudII if head(&[0x06, 0xFF, 0xBB, 0x02]) => upto(7, 100).map(|p| Read(Some(p), false)),
            // Millivolts; above 4107 the headset is on its cable.
            CloudFlight if head(&[0x21, 0xFF, 0x05]) && r.len() >= 5 => {
                let mv = u32::from(r[3]) << 8 | u32::from(r[4]);
                let level = || (((f64::from(mv) - 3648.0) * 100.0 / (3975.0 - 3648.0)).round()).clamp(0.0, 100.0) as u8;
                (mv > 3000).then(|| if mv > 4107 { Read(None, true) } else { Read(Some(level()), false) })
            }
            // 2 and 3 both 0: no reading yet.
            CloudIII if r.len() >= 5 && r[0] == 0x66 && matches!(r[1], 0x89 | 0x0D) && (r[2] != 0 || r[3] != 0) => {
                upto(4, 100).map(|p| Read(Some(p), false))
            }
            CloudIIIS if r.len() >= 7 && r[0] == 0x0C && r[5] == 0x06 => upto(6, 100).map(|p| Read(Some(p), false)),
            CloudIIIS if r.len() >= 6 && r[0] == 0x0D && r[4] == 0x01 => upto(5, 100).map(|p| Read(Some(p), false)),
            CloudAlpha2 if head(&[0x51, 0x02]) && r.len() >= 7 => upto(2, 100).map(|p| Read(Some(p), r[6] & 0x80 != 0)),
            CloudIIKingston if r.len() >= 8 && r[0] == 0x0B && r[2] == 0xBB && r[3] == 0x02 => {
                upto(7, 100).map(|p| Read(Some(p), false))
            }
            _ => None,
        }
    }

    /// The charging request's answer. 1 is charging and 2 full on the cable, both charging.
    fn charging(self, r: &[u8]) -> Option<bool> {
        use Model::*;
        let state = match (self, r) {
            (CloudAlpha, [0x21, 0xBB, 0x0C, s, ..]) => return Some(*s == 1),
            (CloudII, [0x06, 0xFF, 0xBB, 0x03, s, ..]) => return Some(*s == 1),
            (CloudIII, [0x66, 0x8A | 0x0C, s, ..]) => *s,
            (CloudIIIS, [0x0C, _, _, _, _, 0x48, s, ..]) => *s,
            (CloudIIIS, [0x0D, _, _, _, 0x0A, s, ..]) => *s,
            (CloudIIKingston, [0x0B, _, 0xBB, 0x03, s, ..]) => *s,
            _ => return None,
        };
        (state <= 2).then_some(state != 0)
    }
}

fn padded(head: &[u8], len: usize) -> Vec<u8> {
    let mut frame = head.to_vec();
    frame.resize(len, 0);
    frame
}

fn kingston(command: u8) -> Vec<u8> {
    padded(&[0x06, 0x00, 0x02, 0x00, 0x9A, 0x00, 0x00, 0x68, 0x4A, 0x8E, 0x0A, 0x00, 0x00, 0x00, 0xBB, command], 62)
}

/// Flushes, sends and waits for the reply. Some Cloud III dongles refuse the output report and take the same
/// bytes as a feature report.
fn ask<T>(channel: &mut dyn HidChannel, model: Model, request: &[u8], parse: impl Fn(&[u8]) -> Option<T>) -> Option<T> {
    channel.flush();
    if !channel.write(0, request) && !(model == Model::CloudIII && channel.set_feature(request)) {
        return None;
    }
    receive(channel, model.wait(), |report| parse(strip_zero(report)))
}

enum Answer {
    Level(Level),
    /// The dongle says no headset is linked to it.
    Unlinked,
}

fn read_collection(channel: &mut dyn HidChannel, model: Model) -> Option<Answer> {
    if let Some(request) = model.connection_request() {
        if ask(channel, model, &request, |r| model.connected(r)) == Some(false) {
            return Some(Answer::Unlinked);
        }
    }
    let mut level = ask(channel, model, &model.request(), |r| model.battery(r))?;
    if let (Level::Read(_, charging), Some(request)) = (&mut level, model.charging_request()) {
        *charging |= ask(channel, model, &request, |r| model.charging(r)) == Some(true);
    }
    Some(Answer::Level(level))
}

pub fn poll(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    for (device_id, device) in by_device(collections, |c| find(c.vendor_id, c.product_id).is_some()) {
        let Some(model) = find(device[0].vendor_id, device[0].product_id) else { continue };
        let source = format!("headset:{device_id}");
        let mut candidates: Vec<&HidCollectionInfo> = device.iter().copied().filter(|c| model.reads(c)).collect();
        if model == Model::NovaPro {
            if let Some(previous) = pass.previous(&source) {
                candidates.sort_by_key(|col| col.path != previous.id);
            }
        }
        let Some(&first) = candidates.first() else { continue };
        if pass.reuse_if_idle(io, &source, first) { continue; }
        let answer = candidates.iter().find_map(|&col| {
            // The Cloud III S may answer on another collection of the interface than the one asked.
            let siblings = device.iter().copied().filter(|other| {
                model == Model::CloudIIIS
                    && other.path != col.path
                    && other.interface() == col.interface()
                    && other.input_len > 0
            });
            let opened: Vec<&HidCollectionInfo> = std::iter::once(col).chain(siblings).collect();
            let mut channel = io.open(&opened, true)?;
            Some((col, read_collection(channel.as_mut(), model)?))
        });
        match answer {
            Some((col, Answer::Level(Level::Read(percent, charging)))) => pass.answered(
                source,
                col,
                Found {
                    key: key(col),
                    name: col.name_or(model.name()),
                    kind: DeviceKind::Headphones,
                    container: col.container,
                    percent,
                    charging: Some(charging),
                },
            ),
            // Not linked: it is gone, not asleep.
            Some((_, Answer::Unlinked)) => {}
            _ => pass.silent(source, first, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batteries::hid::fake::{collection, FakeHid, Sent};

    #[test]
    fn nova_pro_reuses_the_previously_answering_interface() {
        use crate::batteries::hid::{read_all_hid, HidMemory};
        let first = collection(STEELSERIES, 0x12E0, 3, 0xFFC0, 1, 1);
        let second = collection(STEELSERIES, 0x12E0, 4, 0xFFC0, 1, 1);
        let second_path = second.path.clone();
        let io = FakeHid::new(vec![first, second], move |path, sent| match sent {
            Sent::Write(request) if path == second_path && request.starts_with(&[6, 0xB0]) => {
                let mut reply = vec![0; 16];
                reply[0] = 6;
                reply[6] = 6;
                reply[15] = 8;
                vec![reply]
            }
            _ => vec![],
        });
        let mut memory = HidMemory::default();
        assert_eq!(read_all_hid(&io, &mut memory)[0].battery, Some(75));
        io.sent.borrow_mut().clear();
        assert_eq!(read_all_hid(&io, &mut memory)[0].battery, Some(75));
        assert_eq!(io.writes().len(), 1);
    }

    /// A headset whose dongle answers each request starting with `prefix` with `reply` (as Windows hands an
    /// input report over).
    fn headset(vendor: u16, product: u16, mi: u8, page: u16, usage: u16, answers: Vec<(Vec<u8>, Vec<u8>)>) -> FakeHid {
        FakeHid::new(vec![collection(vendor, product, mi, page, usage, 1)], move |_, sent| match sent {
            Sent::Write(m) => answers.iter().filter(|(prefix, _)| m.starts_with(prefix)).map(|(_, r)| r.clone()).collect(),
            _ => Vec::new(),
        })
    }

    fn level(io: &FakeHid) -> (Option<u8>, Option<bool>) {
        let list = io.read();
        assert_eq!(list.len(), 1, "{list:?}");
        (list[0].battery, list[0].charging)
    }

    #[test]
    fn steelseries_headsets_read_their_replies() {
        let arctis7 = headset(STEELSERIES, 0x1260, 5, 0xFF43, 0x202, vec![(vec![0x06, 0x18], vec![0x06, 0x18, 120, 0])]);
        assert_eq!(level(&arctis7), (Some(100), Some(false)));
        assert_eq!(arctis7.writes(), vec![vec![0x06, 0x18]]);

        let arctis9 = headset(STEELSERIES, 0x12C2, 0, 0xFFC0, 1, vec![(vec![0x00, 0x20], vec![0, 0xAA, 0x01, 0, 0x7F, 0x01])]);
        assert_eq!(level(&arctis9), (Some(50), Some(true)));

        let nova7 = headset(STEELSERIES, 0x2202, 3, 0xFFC0, 1, vec![(vec![0x00, 0xB0], vec![0, 0xB0, 0x00, 3, 1])]);
        assert_eq!(level(&nova7), (Some(75), Some(true)));
        let percent = headset(STEELSERIES, 0x22A1, 3, 0xFFC0, 1, vec![(vec![0x00, 0xB0], vec![0, 0xB0, 0x00, 63, 3])]);
        assert_eq!(level(&percent), (Some(63), Some(false)));

        let mut pro = vec![0u8; 64];
        (pro[0], pro[6], pro[15]) = (0x06, 6, 0x08);
        let nova_pro = headset(STEELSERIES, 0x12E0, 4, 0xFFC0, 1, vec![(vec![0x06, 0xB0], pro)]);
        assert_eq!(level(&nova_pro), (Some(75), Some(false)));
        assert_eq!(nova_pro.writes()[0].len(), 31);
    }

    #[test]
    fn hyperx_headsets_read_level_and_charging() {
        let alpha = headset(
            HYPERX_HP,
            0x098D,
            3,
            0xFF43,
            0x202,
            vec![
                (vec![0x21, 0xBB, 0x03], vec![0x21, 0xBB, 0x03, 0x02]),
                (vec![0x21, 0xBB, 0x0B], vec![0x21, 0xBB, 0x0B, 64]),
                (vec![0x21, 0xBB, 0x0C], vec![0x21, 0xBB, 0x0C, 0x01]),
            ],
        );
        assert_eq!(level(&alpha), (Some(64), Some(true)));

        let cloud2 = headset(
            HYPERX_HP,
            0x0696,
            3,
            0xFF90,
            1,
            vec![
                (vec![0x06, 0xFF, 0xBB, 0x02], vec![0x06, 0xFF, 0xBB, 0x02, 0, 0, 0, 77]),
                (vec![0x06, 0xFF, 0xBB, 0x03], vec![0x06, 0xFF, 0xBB, 0x03, 0]),
            ],
        );
        assert_eq!(level(&cloud2), (Some(77), Some(false)));

        let cloud3 = headset(
            HYPERX_HP,
            0x05B7,
            3,
            0xFF13,
            1,
            vec![
                (vec![0x66, 0x89], vec![0x66, 0x89, 0x0E, 0x10, 90]),
                (vec![0x66, 0x8A], vec![0x66, 0x8A, 2]),
            ],
        );
        assert_eq!(level(&cloud3), (Some(90), Some(true)));

        let mut iiis = vec![0u8; 64];
        iiis[..7].copy_from_slice(&[0x0C, 0, 0, 0, 0, 0x06, 58]);
        let cloud3s = headset(HYPERX_HP, 0x02CC, 3, 0xFF00, 1, vec![(vec![0x0C, 0x02, 0x03, 0x01, 0x00, 0x06], iiis)]);
        assert_eq!(level(&cloud3s).0, Some(58));

        let alpha2 = headset(HYPERX_HP, 0x08BE, 3, 0xFF13, 0xFF00, vec![(vec![0x50, 0x02], vec![0x51, 0x02, 81, 0, 0, 0, 0x80])]);
        assert_eq!(level(&alpha2), (Some(81), Some(true)));

        let kingston2 = headset(
            HYPERX_KINGSTON,
            0x1718,
            3,
            0xFF13,
            1,
            vec![(vec![0x06, 0x00, 0x02, 0x00, 0x9A], vec![0x0B, 0, 0xBB, 0x02, 0, 0, 0, 45])],
        );
        assert_eq!(level(&kingston2).0, Some(45));
    }

    #[test]
    fn a_cloud_flight_gives_millivolts() {
        let reply = |mv: u16| {
            let [high, low] = mv.to_be_bytes();
            headset(HYPERX_KINGSTON, 0x16C4, 3, 0xFF53, 1, vec![(vec![0x21, 0xFF, 0x05], vec![0x21, 0xFF, 0x05, high, low])])
        };
        assert_eq!(level(&reply(3812)), (Some(50), Some(false)));
        assert_eq!(level(&reply(4150)), (None, Some(true)));
    }

    #[test]
    fn separate_cloud_ii_core_receivers_keep_separate_readings() {
        let cols = vec![collection(HYPERX_HP, 0x0995, 3, 0xFF13, 1, 1), collection(HYPERX_HP, 0x0995, 3, 0xFF13, 1, 2)];
        let first = cols[0].path.clone();
        let io = FakeHid::new(cols, move |path, sent| match sent {
            Sent::Write(m) if m.starts_with(&[0x66, 0x89]) => vec![vec![0x66, 0x89, 0x0E, 0x10, if path == first { 60 } else { 90 }]],
            Sent::Write(m) if m.starts_with(&[0x66, 0x8A]) => vec![vec![0x66, 0x8A, 2]],
            _ => Vec::new(),
        });
        let list = io.read();
        assert_eq!(list.len(), 2);
        assert_ne!(list[0].key, list[1].key);
    }

    #[test]
    fn a_headset_that_is_off_or_unlinked_is_not_listed() {
        let off = headset(STEELSERIES, 0x1260, 5, 0xFF43, 0x202, vec![(vec![0x06, 0x18], vec![0x06, 0x18, 0, 0])]);
        assert!(off.read().is_empty());
        let unlinked = headset(STEELSERIES, 0x12AD, 5, 0xFF43, 0x202, vec![(vec![0x06, 0x14], vec![0x06, 0x14, 0x01, 0])]);
        assert!(unlinked.read().is_empty());
        assert_eq!(unlinked.writes(), vec![vec![0x06, 0x14]], "the level is not asked");
    }

    #[test]
    fn requests_never_go_to_another_interface() {
        let io = headset(STEELSERIES, 0x1260, 3, 0xFF43, 0x202, Vec::new());
        assert!(io.read().is_empty());
        assert!(io.sent.borrow().is_empty());
    }
}
