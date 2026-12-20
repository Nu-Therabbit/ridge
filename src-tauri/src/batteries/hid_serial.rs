//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck), v1.4.2 commit 8a7ba429.
//! src/BrimDeck.Core/Brands/{AtkHeadsets,Epos}.cs and src/BrimDeck/Native/UsbSerial.cs.
//! Copyright the BrimDeck authors; modified for Ridge.

use super::hid::{by_device, DeviceKind, Found, HidCollectionInfo, HidIo, Pass};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SerialRequest {
    Atk,
    Epos,
}

impl SerialRequest {
    pub fn baud(self) -> u32 {
        match self {
            Self::Atk => 9600,
            Self::Epos => 921600,
        }
    }
    pub fn data(self) -> Vec<u8> {
        match self {
            Self::Atk => {
                let mut data = vec![2, 0, 3];
                data.resize(64, 0);
                data
            }
            Self::Epos => vec![1, 0x9C, 0xFC, 0],
        }
    }
    pub fn modem_lines(self) -> bool {
        self == Self::Epos
    }
    pub fn settle(self) -> Duration {
        Duration::from_millis(if self == Self::Epos { 500 } else { 0 })
    }
    pub fn timeout(self) -> Duration {
        Duration::from_millis(if self == Self::Epos { 2000 } else { 1500 })
    }

    /// Outer option means the response is complete, inner option means an actual battery reading.
    pub fn parse(self, bytes: &[u8]) -> Option<Option<(u8, bool)>> {
        match self {
            Self::Atk => bytes.chunks_exact(64).find_map(|r| {
                let level = r[4] & 0x7F;
                (r[0] >= 2 && r[1..3] == [0, 3] && (1..=100).contains(&level))
                    .then_some(Some((level, r[4] & 0x80 != 0)))
            }),
            Self::Epos => {
                for i in 0..bytes.len().saturating_sub(6) {
                    let r = &bytes[i..];
                    if r[..2] != [4, 0x0E] || r[3..6] != [1, 0x9C, 0xFC] {
                        continue;
                    }
                    let len = usize::from(r[2]);
                    if len < 4 || r.len() < len + 3 {
                        return None;
                    }
                    return Some((r[6] == 0 && len == 5 && r[7] <= 100).then(|| (r[7], false)));
                }
                None
            }
        }
    }
}

fn model(col: &HidCollectionInfo) -> Option<(SerialRequest, &'static str)> {
    Some(match (col.vendor_id, col.product_id) {
        (0x373B, 0x11CB | 0x11CA) => (SerialRequest::Atk, "ATK N9 Pro"),
        (0x373B, 0x1204 | 0x1203) => (SerialRequest::Atk, "ATK N9 Ultra"),
        (0x1395, 0x009A) => (SerialRequest::Epos, "Sennheiser GSP 370"),
        (0x1395, 0x00AB) => (SerialRequest::Epos, "EPOS GSP 370"),
        _ => return None,
    })
}

pub fn poll(collections: &[HidCollectionInfo], io: &dyn HidIo, pass: &mut Pass) {
    for (device, cols) in by_device(collections, |c| model(c).is_some()) {
        if pass.claimed(&device) {
            continue;
        }
        let col = cols[0];
        let (request, name) = model(col).unwrap();
        let source = format!("serial-headset:{device}");
        if pass.reuse_if_idle(io, &source, col) {
            continue;
        }
        match io
            .serial_exchange(col, request)
            .and_then(|bytes| request.parse(&bytes))
            .flatten()
        {
            Some((percent, charging)) => pass.answered(
                source,
                col,
                Found {
                    key: col.key(),
                    name: name.into(),
                    kind: DeviceKind::Headphones,
                    container: col.container,
                    percent: Some(percent),
                    charging: (request == SerialRequest::Atk).then_some(charging),
                },
            ),
            None => pass.silent(source, col, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn serial_parsers_skip_unrelated_packets_and_wait_for_complete_frames() {
        let mut bytes = vec![0; 64];
        let mut packet = vec![2, 0, 3, 0, 0x80 | 88];
        packet.resize(64, 0);
        bytes.extend(packet);
        assert_eq!(SerialRequest::Atk.parse(&bytes[..100]), None);
        assert_eq!(SerialRequest::Atk.parse(&bytes), Some(Some((88, true))));
        let epos = [0, 9, 4, 0x0E, 5, 1, 0x9C, 0xFC, 0, 70];
        assert_eq!(SerialRequest::Epos.parse(&epos[..9]), None);
        assert_eq!(SerialRequest::Epos.parse(&epos), Some(Some((70, false))));
        assert_eq!(
            SerialRequest::Epos.parse(&[4, 0x0E, 4, 1, 0x9C, 0xFC, 0x0C]),
            Some(None)
        );
    }
}
