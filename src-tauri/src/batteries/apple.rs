//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck), v1.4.2 commit 8a7ba429.
//! src/BrimDeck.Core/DeviceProtocols.cs (AppleAdvert), src/BrimDeck/Native/AppleBatteries.cs.
//! Copyright the BrimDeck authors; modified for Ridge.
//! Apple's proximity advertisement includes each bud's and case's level. A short, passive,
//! filtered read with a cooldown avoids keeping the Bluetooth radio on a continuous scan.
//!
//! The advertisement carries no address to match: it comes from a random address that rotates, which Windows cannot resolve to
//! AirPods paired over classic Bluetooth. As in BrimDeck, it is read for one connected AirPods or Beats device only, and only
//! from a strong signal (the buds next to the PC) of the family its name tells. A neighbour's AirPods of the same family at
//! arm's length could be read instead; the signal threshold keeps it to that.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Left,
    Right,
    Case,
}

impl Part {
    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Case => "Case",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartBattery {
    pub part: Part,
    pub battery: Option<u8>,
    pub charging: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppleBattery {
    pub parts: Vec<PartBattery>,
    pub battery: Option<u8>,
    pub charging: Option<bool>,
}

const COMPANY: u16 = 0x004c;
/// The weakest signal read: about arm's length (BrimDeck's StrongSignal).
const STRONG_SIGNAL: i16 = -60;

fn family(name: &str) -> Option<bool> {
    let name = name.to_ascii_lowercase();
    if name.contains("airpods") {
        Some(true)
    } else if name.contains("beats") {
        Some(false)
    } else {
        None
    }
}

fn apple_model(id: u16) -> Option<bool> {
    match id {
        0x0220 | 0x0f20 | 0x1320 | 0x1920 | 0x1b20 | 0x0e20 | 0x1420 | 0x2420 | 0x2720 | 0x0a20
        | 0x1f20 => Some(true),
        0x0b20 | 0x0520 | 0x1020 | 0x0620 | 0x0c20 | 0x0920 | 0x1720 | 0x1120 | 0x1620 | 0x1220
        | 0x0320 => Some(false),
        _ => None,
    }
}

fn level(n: u8) -> Option<u8> {
    (n <= 10).then_some(n * 10)
}

pub fn parse(company: u16, data: &[u8], target: &str) -> Option<AppleBattery> {
    if company != COMPANY || data.len() < 8 || !data.starts_with(&[7, 0x19]) {
        return None;
    }
    let model = u16::from_be_bytes([data[3], data[4]]);
    if family(target)
        .zip(apple_model(model))
        .is_some_and(|(a, b)| a != b)
    {
        return None;
    }
    let high = level(data[6] >> 4);
    let low = level(data[6] & 15);
    let case_level = level(data[7] & 15);
    let charging = data[7] >> 4;
    let lone =
        apple_model(model).is_none() && case_level.is_none() && high.is_some() != low.is_some();
    let single = lone
        || matches!(
            model,
            0x0a20 | 0x1f20 | 0x0620 | 0x0c20 | 0x0920 | 0x1720 | 0x0520 | 0x1020 | 0x0320
        );
    if single {
        let (battery, charging) = if low.is_some() {
            (low, charging & 1 != 0)
        } else if lone {
            (high, charging & 2 != 0)
        } else {
            (None, false)
        };
        return battery.map(|p| AppleBattery {
            parts: Vec::new(),
            battery: Some(p),
            charging: Some(charging),
        });
    }
    let flipped = data[5] & 0x20 == 0;
    let (left, right) = if flipped { (high, low) } else { (low, high) };
    let (lc, rc) = if flipped {
        (charging & 2 != 0, charging & 1 != 0)
    } else {
        (charging & 1 != 0, charging & 2 != 0)
    };
    let mut parts = Vec::new();
    if left.is_some() || right.is_some() {
        parts.push(PartBattery {
            part: Part::Left,
            battery: left,
            charging: lc,
        });
        parts.push(PartBattery {
            part: Part::Right,
            battery: right,
            charging: rc,
        });
    }
    if case_level.is_some() {
        parts.push(PartBattery {
            part: Part::Case,
            battery: case_level,
            charging: charging & 4 != 0,
        });
    }
    if parts.is_empty() {
        return None;
    }
    let battery = left.into_iter().chain(right).min();
    let charging = battery.map(|_| (left.is_none() || lc) && (right.is_none() || rc));
    Some(AppleBattery {
        parts,
        battery,
        charging,
    })
}

/// A connected AirPods or Beats device: by its name, or for one the user renamed, by Apple's vendor id in its hardware ids
/// (BrimDeck's AppleAdvert.Owns).
fn accepts(d: &mut super::DeviceReading, seam: &dyn super::DeviceSeam) -> bool {
    if !d.connected || d.address.is_empty() {
        return false;
    }
    if family(&d.name).is_some() {
        return true;
    }
    if !d.categories.iter().any(|c| c.starts_with("Audio.")) {
        return false;
    }
    if d.hardware.is_none() {
        d.hardware = seam.read_hardware(d);
    }
    d.hardware.is_some_and(|(vendor, _)| vendor == COMPANY)
}

/// The advertisement is read for one connected Apple device: one whose name tells its family first, the more certain of two,
/// then the lowest key, so the notice worker and the quick panel, which list devices in different orders, read the same one.
pub fn enrich(readings: &mut [super::DeviceReading], seam: &dyn super::DeviceSeam) {
    let mut chosen: Option<usize> = None;
    for i in 0..readings.len() {
        if !accepts(&mut readings[i], seam) {
            continue;
        }
        let rank = |d: &super::DeviceReading| (family(&d.name).is_none(), d.key.clone());
        if chosen.is_none_or(|c| rank(&readings[i]) < rank(&readings[c])) {
            chosen = Some(i);
        }
    }
    let Some(target) = chosen.map(|i| &mut readings[i]) else { return };
    if let Some(parsed) = seam
        .read_apple_advertisement(target)
        .and_then(|raw| parse(COMPANY, &raw, &target.name))
    {
        target.parts = parsed.parts;
        if parsed.battery.is_some() {
            target.battery = parsed.battery;
            target.charging = parsed.charging;
        }
    }
}

#[cfg(windows)]
pub fn read_cached(target: &super::DeviceReading) -> Option<Vec<u8>> {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    struct Cache {
        at: Instant,
        data: Option<Vec<u8>>,
    }
    static CACHE: OnceLock<Mutex<std::collections::HashMap<String, Cache>>> = OnceLock::new();
    if crate::standby::asleep() {
        return None;
    }
    let cache = CACHE.get_or_init(Mutex::default);
    {
        let mut cache = cache.lock().ok()?;
        if let Some(old) = cache
            .get(&target.key)
            .filter(|c| c.at.elapsed() < Duration::from_secs(45))
        {
            return old.data.clone();
        }
        // The quick panel and notice worker share the same per-device cooldown. The scan's start counts as a read, so the
        // other one takes the last reading at once instead of waiting for the scan or starting its own.
        cache.retain(|_, entry| entry.at.elapsed() < Duration::from_secs(300));
        let last = cache.get(&target.key).and_then(|c| c.data.clone());
        cache.insert(target.key.clone(), Cache { at: Instant::now(), data: last });
    }
    let data = scan(target);
    cache.lock().ok()?.insert(
        target.key.clone(),
        Cache {
            at: Instant::now(),
            data: data.clone(),
        },
    );
    data
}

#[cfg(windows)]
fn scan(target: &super::DeviceReading) -> Option<Vec<u8>> {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use windows::core::Ref;
    use windows::Devices::Bluetooth::Advertisement::{
        BluetoothLEAdvertisementBytePattern, BluetoothLEAdvertisementReceivedEventArgs,
        BluetoothLEAdvertisementWatcher, BluetoothLEScanningMode,
    };
    use windows::Foundation::TypedEventHandler;
    use windows::Storage::Streams::{DataReader, DataWriter};

    let watcher = BluetoothLEAdvertisementWatcher::new().ok()?;
    watcher
        .SetScanningMode(BluetoothLEScanningMode::Passive)
        .ok()?;
    let writer = DataWriter::new().ok()?;
    writer.WriteBytes(&[0x4c, 0, 7, 0x19]).ok()?;
    let pattern =
        BluetoothLEAdvertisementBytePattern::Create(0xff, 0, &writer.DetachBuffer().ok()?).ok()?;
    watcher
        .AdvertisementFilter()
        .ok()?
        .BytePatterns()
        .ok()?
        .Append(&pattern)
        .ok()?;
    let name = target.name.clone();
    let seen = Arc::new(Mutex::new(None::<Vec<u8>>));
    let output = seen.clone();
    let token = watcher
        .Received(&TypedEventHandler::new(
            move |_, args: Ref<BluetoothLEAdvertisementReceivedEventArgs>| {
                let read = || -> Option<()> {
                    let args = args.as_ref()?;
                    // The buds next to the PC only; `parse` then drops another family than the name tells.
                    if args.RawSignalStrengthInDBm().ok()? < STRONG_SIGNAL {
                        return None;
                    }
                    let manufacturer = args.Advertisement().ok()?.ManufacturerData().ok()?;
                    for i in 0..manufacturer.Size().ok()? {
                        let data = manufacturer.GetAt(i).ok()?;
                        if data.CompanyId().ok()? != COMPANY {
                            continue;
                        }
                        let buffer = data.Data().ok()?;
                        let len = buffer.Length().ok()? as usize;
                        if !(8..=256).contains(&len) {
                            continue;
                        }
                        let mut raw = vec![0; len];
                        DataReader::FromBuffer(&buffer)
                            .ok()?
                            .ReadBytes(&mut raw)
                            .ok()?;
                        if parse(COMPANY, &raw, &name).is_some() {
                            *output.lock().ok()? = Some(raw);
                        }
                    }
                    Some(())
                };
                let _ = read();
                Ok(())
            },
        ))
        .ok()?;
    let started = watcher.Start().is_ok();
    if started {
        std::thread::sleep(Duration::from_millis(1100));
    }
    let _ = watcher.Stop();
    let _ = watcher.RemoveReceived(token);
    if !started {
        return None;
    }
    // Nothing heard (the buds in their closed case, or too far): the system's single level stays.
    let seen = seen.lock().ok()?;
    seen.clone()
}

#[cfg(test)]
mod tests {
    use super::super::ble::BleBatteryReport;
    use super::super::bluetooth::DevNodeBattery;
    use super::super::{merge_and_read, DeviceReading, DeviceSeam, PairedNode};
    use super::*;
    #[test]
    fn airpods_levels_and_flip_are_independent() {
        let mut data = [7, 0x19, 0, 0x14, 0x20, 0x20, 0x85, 0x46];
        let a = parse(COMPANY, &data, "AirPods Pro").unwrap();
        assert_eq!(a.battery, Some(50));
        assert_eq!(
            a.parts,
            vec![
                PartBattery {
                    part: Part::Left,
                    battery: Some(50),
                    charging: false
                },
                PartBattery {
                    part: Part::Right,
                    battery: Some(80),
                    charging: false
                },
                PartBattery {
                    part: Part::Case,
                    battery: Some(60),
                    charging: true
                }
            ]
        );
        data[5] = 0;
        data[7] = 0x1f;
        let a = parse(COMPANY, &data, "AirPods Pro").unwrap();
        assert_eq!(a.parts.len(), 2);
        assert_eq!(a.parts[0].battery, Some(80));
        assert!(a.parts[1].charging);
    }
    #[test]
    fn malformed_wrong_family_and_single_unit() {
        assert!(parse(COMPANY, &[7, 0x19], "AirPods").is_none());
        let data = [7, 0x19, 0, 0x0a, 0x20, 0, 0xf8, 0x1f];
        assert!(parse(COMPANY, &data, "Beats").is_none());
        let a = parse(COMPANY, &data, "AirPods Max").unwrap();
        assert!(a.parts.is_empty());
        assert_eq!(a.battery, Some(80));
        assert_eq!(a.charging, Some(true));
    }

    #[test]
    fn merged_device_keeps_single_identity_and_both_buds() {
        struct Seam {
            two: bool,
        }
        impl DeviceSeam for Seam {
            fn list_paired(&self) -> Vec<PairedNode> {
                (0..if self.two { 2 } else { 1 })
                    .map(|i| PairedNode {
                        id: format!("airpods-{i}"),
                        name: "AirPods Pro".into(),
                        categories: vec!["Audio.Headphone".into()],
                        address: format!("AABBCCDDEE0{i}"),
                        container: None,
                        connected: true,
                        is_le: false,
                    })
                    .collect()
            }
            fn read_devnode_battery(&self, _: &str, _: Option<[u8; 16]>) -> Option<DevNodeBattery> {
                None
            }
            fn read_ble_gatt(&self, _: &str, _: &str) -> Option<BleBatteryReport> {
                None
            }
            fn read_apple_advertisement(&self, target: &DeviceReading) -> Option<Vec<u8>> {
                Some(vec![
                    7,
                    0x19,
                    0,
                    0x14,
                    0x20,
                    0x20,
                    if target.id == "airpods-0" { 0x85 } else { 0x92 },
                    0x46,
                ])
            }
        }
        let list = merge_and_read(&Seam { two: false });
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].parts.len(), 3);
        assert_eq!(list[0].battery, Some(50));
        // With no address to match, two connected AirPods would both take the one heard: only one is read.
        let list = merge_and_read(&Seam { two: true });
        assert_eq!(list.len(), 2);
        assert_eq!(list.iter().filter(|d| d.parts.len() == 3).count(), 1);
        assert_eq!(list.iter().filter(|d| d.parts.is_empty()).count(), 1);
    }

    #[test]
    fn a_renamed_apple_device_is_read_by_its_vendor_id_and_a_named_one_comes_first() {
        struct Seam {
            names: Vec<&'static str>,
            asked: std::cell::RefCell<Vec<String>>,
        }
        impl DeviceSeam for Seam {
            fn list_paired(&self) -> Vec<PairedNode> {
                self.names
                    .iter()
                    .enumerate()
                    .map(|(i, name)| PairedNode {
                        id: format!("dev-{i}"),
                        name: (*name).into(),
                        categories: vec!["Audio.Headphone".into()],
                        address: format!("AABBCCDDEE0{i}"),
                        container: None,
                        connected: true,
                        is_le: false,
                    })
                    .collect()
            }
            fn read_devnode_battery(&self, _: &str, _: Option<[u8; 16]>) -> Option<DevNodeBattery> {
                None
            }
            fn read_ble_gatt(&self, _: &str, _: &str) -> Option<BleBatteryReport> {
                None
            }
            fn read_hardware(&self, reading: &DeviceReading) -> Option<(u16, u16)> {
                // Every headset here is Apple's; only a name that tells no family should need asking.
                Some((if reading.name == "Sony" { 0x054c } else { COMPANY }, 0x2014))
            }
            fn read_apple_advertisement(&self, target: &DeviceReading) -> Option<Vec<u8>> {
                self.asked.borrow_mut().push(target.name.clone());
                Some(vec![7, 0x19, 0, 0x14, 0x20, 0x20, 0x85, 0x46])
            }
        }
        let seam = Seam { names: vec!["Sony", "Pat's buds"], asked: Default::default() };
        let list = merge_and_read(&seam);
        assert_eq!(*seam.asked.borrow(), ["Pat's buds"]);
        assert!(list.iter().any(|d| d.name == "Pat's buds" && d.parts.len() == 3));
        let seam = Seam { names: vec!["Pat's buds", "AirPods Pro"], asked: Default::default() };
        merge_and_read(&seam);
        assert_eq!(*seam.asked.borrow(), ["AirPods Pro"]);
        // Two named ones: the same one whatever the order they are listed in.
        for names in [vec!["AirPods Max", "AirPods Pro"], vec!["AirPods Pro", "AirPods Max"]] {
            let seam = Seam { names, asked: Default::default() };
            let list = merge_and_read(&seam);
            let read = list.iter().find(|d| d.name == seam.asked.borrow()[0]).unwrap();
            assert_eq!(read.key, list.iter().map(|d| d.key.clone()).min().unwrap());
        }
    }
}
