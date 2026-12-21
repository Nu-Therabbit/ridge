//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceArrivals.cs and src/BrimDeck/DeviceNotices.cs. Copyright the BrimDeck authors; modified for Ridge.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::bluetooth::normalize_mac;
use super::apple::Part;
use super::hid::is_hid_key;
use super::DeviceReading;

pub const WARNING_LEVEL: u8 = 20;
pub const CRITICAL_LEVEL: u8 = 10;
pub const CHARGED_LEVEL: u8 = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NoticeReason {
    Connect,
    Disconnect,
    Charged,
    Warning,
    Critical,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BtNotice {
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
    pub charging: Option<bool>,
    pub categories: Vec<String>,
    pub reason: NoticeReason,
}

#[derive(Clone, Debug)]
struct TrackedDevice {
    key: String,
    container: Option<[u8; 16]>,
    macs: HashSet<String>,
    name: String,
    categories: Vec<String>,
    thresholds: Thresholds,
    parts: HashMap<Part, Thresholds>,
}

#[derive(Clone, Debug, Default)]
struct Thresholds {
    warned_low: bool,
    warned_critical: bool,
    notified_charged: bool,
}

impl Thresholds {
    fn seed(p: Option<u8>, charging: Option<bool>) -> Self {
        let charging = charging.unwrap_or(false);
        Self { warned_low: !charging && p.is_some_and(|v| v <= WARNING_LEVEL), warned_critical: !charging && p.is_some_and(|v| v <= CRITICAL_LEVEL), notified_charged: p.is_some_and(|v| v >= CHARGED_LEVEL) }
    }

    fn update(&mut self, p: u8, charging: Option<bool>) -> Option<NoticeReason> {
        if charging == Some(true) {
            if p > WARNING_LEVEL { self.warned_low = false; self.warned_critical = false; }
            else if p > CRITICAL_LEVEL { self.warned_critical = false; }
            if p >= CHARGED_LEVEL {
                if !std::mem::replace(&mut self.notified_charged, true) { return Some(NoticeReason::Charged); }
            } else { self.notified_charged = false; }
            return None;
        }
        if p < CHARGED_LEVEL { self.notified_charged = false; }
        if p > WARNING_LEVEL { self.warned_low = false; self.warned_critical = false; }
        else if p <= CRITICAL_LEVEL {
            if !self.warned_critical { self.warned_critical = true; self.warned_low = true; return Some(NoticeReason::Critical); }
        } else {
            self.warned_critical = false;
            if !std::mem::replace(&mut self.warned_low, true) { return Some(NoticeReason::Warning); }
        }
        None
    }
}

impl TrackedDevice {
    fn collect_macs(d: &DeviceReading) -> HashSet<String> {
        let mut macs: HashSet<String> = d.macs.iter().cloned().collect();
        if let Some(m) = normalize_mac(&d.address) {
            macs.insert(m);
        }
        macs
    }

    fn matches(&self, d: &DeviceReading) -> bool {
        if self.key == d.key {
            return true;
        }
        if is_hid_key(&self.key) && is_hid_key(&d.key) {
            return false;
        }
        if self.container.is_some() && self.container == d.container {
            return true;
        }
        if d.macs.iter().any(|m| self.macs.contains(m)) {
            return true;
        }
        if let Some(m) = normalize_mac(&d.address) {
            if self.macs.contains(&m) {
                return true;
            }
        }
        false
    }

    fn absorb_identity(&mut self, d: &DeviceReading) {
        self.key = d.key.clone();
        if self.container.is_none() {
            self.container = d.container;
        }
        self.macs.extend(Self::collect_macs(d));
    }

    fn from_reading(d: &DeviceReading) -> Self {
        Self {
            key: d.key.clone(),
            container: d.container,
            macs: Self::collect_macs(d),
            name: d.name.clone(),
            categories: d.categories.clone(),
            thresholds: Thresholds::seed(d.battery, d.charging),
            parts: d.parts.iter().map(|part| (part.part, Thresholds::seed(part.battery, Some(part.charging)))).collect(),
        }
    }
}

/// Tracks connected Bluetooth/BLE devices and emits connect, disconnect, 80% charged,
/// warning (`<= 20%`), and critical (`<= 10%`) notices once per threshold crossing.
#[derive(Default)]
pub struct DeviceNoticeTracker {
    initialized: bool,
    devices: Vec<TrackedDevice>,
}

impl DeviceNoticeTracker {
    /// Records the initial connected devices without emitting notices (what is already connected at startup stays silent).
    pub fn seed(&mut self, readings: &[DeviceReading]) {
        self.devices.clear();
        for d in readings.iter().filter(|d| d.connected) {
            if let Some(existing) = self.devices.iter_mut().find(|t| t.matches(d)) {
                existing.absorb_identity(d);
            } else {
                self.devices.push(TrackedDevice::from_reading(d));
            }
        }
        self.initialized = true;
    }

    /// Clears tracked state so the next scan starts a fresh baseline.
    pub fn reset(&mut self) {
        self.devices.clear();
        self.initialized = false;
    }

    /// Compares `readings` against tracked state and returns any notices to emit.
    pub fn update(&mut self, readings: &[DeviceReading]) -> Vec<BtNotice> {
        if !self.initialized {
            self.seed(readings);
            return Vec::new();
        }

        let mut notices = Vec::new();
        let connected: Vec<&DeviceReading> = readings.iter().filter(|d| d.connected).collect();
        let mut matched = vec![false; self.devices.len()];

        for d in connected {
            let found = self
                .devices
                .iter()
                .enumerate()
                .find(|(idx, t)| !matched[*idx] && t.matches(d))
                .map(|(idx, _)| idx);

            match found {
                None => {
                    self.devices.push(TrackedDevice::from_reading(d));
                    matched.push(true);
                    notices.push(BtNotice {
                        name: d.name.clone(),
                        connected: true,
                        battery: d.battery,
                        charging: d.charging,
                        categories: d.categories.clone(),
                        reason: NoticeReason::Connect,
                    });
                }
                Some(idx) => {
                    matched[idx] = true;
                    let tracked = &mut self.devices[idx];
                    tracked.absorb_identity(d);
                    tracked.name = d.name.clone();
                    tracked.categories = d.categories.clone();
                    let mut push = |name, battery, charging, reason| notices.push(BtNotice { name, connected: true, battery: Some(battery), charging, categories: d.categories.clone(), reason });
                    // The buds' own levels stand for the device; with none of them heard (the case alone, or nothing), its
                    // single level is followed as for any device.
                    let buds = d.parts.iter().any(|part| part.part != Part::Case && part.battery.is_some());
                    if !buds {
                        if let Some(p) = d.battery {
                            if let Some(reason) = tracked.thresholds.update(p, d.charging) { push(d.name.clone(), p, d.charging, reason); }
                        }
                    } else {
                        tracked.thresholds = Thresholds::seed(d.battery, d.charging);
                    }
                    // Advertisement parts appear and disappear without a Bluetooth disconnect. Keep their latches until the
                    // parent device disconnects, and don't emit false connect/disconnect notices for a case. A part heard for the
                    // first time starts from its level, as a device does when it connects: only a later crossing is told.
                    for part in &d.parts {
                        let Some(p) = part.battery else { continue };
                        match tracked.parts.entry(part.part) {
                            std::collections::hash_map::Entry::Vacant(first) => {
                                first.insert(Thresholds::seed(Some(p), Some(part.charging)));
                            }
                            std::collections::hash_map::Entry::Occupied(mut state) => {
                                if let Some(reason) = state.get_mut().update(p, Some(part.charging)) {
                                    push(format!("{} · {}", d.name, part.part.label()), p, Some(part.charging), reason);
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut remaining = Vec::with_capacity(self.devices.len());
        for (idx, prev) in self.devices.drain(..).enumerate() {
            if matched[idx] {
                remaining.push(prev);
            } else {
                notices.push(BtNotice {
                    name: prev.name,
                    connected: false,
                    battery: None,
                    charging: None,
                    categories: prev.categories,
                    reason: NoticeReason::Disconnect,
                });
            }
        }
        self.devices = remaining;

        notices
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::apple::PartBattery;

    #[test]
    fn each_airpods_part_warns_once_without_false_disconnects() {
        let make = |left: u8, right: u8, case: u8| DeviceReading {
            key: "airpods".into(), name: "AirPods".into(), connected: true, battery: Some(left.min(right)),
            parts: vec![PartBattery { part: Part::Left, battery: Some(left), charging: false },
                        PartBattery { part: Part::Right, battery: Some(right), charging: false },
                        PartBattery { part: Part::Case, battery: Some(case), charging: false }],
            ..Default::default()
        };
        let mut tracker = DeviceNoticeTracker::default();
        assert!(tracker.update(&[make(50u8, 80, 90)]).is_empty());
        let notices = tracker.update(&[make(15, 80, 90)]);
        assert_eq!(notices.len(), 1); assert_eq!((notices[0].name.as_str(), &notices[0].reason), ("AirPods · Left", &NoticeReason::Warning));
        let notices = tracker.update(&[make(15, 18, 7)]);
        assert_eq!(notices.len(), 2);
        assert_eq!((notices[0].name.as_str(), &notices[0].reason), ("AirPods · Right", &NoticeReason::Warning));
        assert_eq!((notices[1].name.as_str(), &notices[1].reason), ("AirPods · Case", &NoticeReason::Critical));
        let mut hidden = make(15, 18, 7); hidden.parts.clear();
        assert!(tracker.update(&[hidden]).is_empty());
        assert!(tracker.update(&[make(15, 18, 7)]).is_empty());
        let notices = tracker.update(&[]);
        assert_eq!(notices.len(), 1); assert_eq!(notices[0].reason, NoticeReason::Disconnect);
    }

    #[test]
    fn a_part_first_heard_after_connect_is_told_only_at_a_later_crossing() {
        let reading = |parts: Vec<PartBattery>| DeviceReading {
            key: "airpods".into(), name: "AirPods".into(), connected: true, battery: Some(60), parts, ..Default::default()
        };
        let part = |part, battery, charging| PartBattery { part, battery: Some(battery), charging };
        let mut tracker = DeviceNoticeTracker::default();
        // Connected with nothing heard yet (the scan missed it, or the case was shut).
        assert!(tracker.update(&[reading(vec![])]).is_empty());
        // The case appears full on its charger, the left bud already low: both start from where they are.
        assert!(tracker.update(&[reading(vec![part(Part::Left, 15, false), part(Part::Right, 60, false), part(Part::Case, 90, true)])]).is_empty());
        let notices = tracker.update(&[reading(vec![part(Part::Left, 8, false), part(Part::Right, 60, false), part(Part::Case, 90, true)])]);
        assert_eq!(notices.len(), 1);
        assert_eq!((notices[0].name.as_str(), &notices[0].reason), ("AirPods · Left", &NoticeReason::Critical));
    }

    #[test]
    fn with_only_the_case_heard_the_device_level_is_still_followed() {
        let reading = |battery: u8| DeviceReading {
            key: "airpods".into(), name: "AirPods".into(), connected: true, battery: Some(battery), charging: Some(false),
            parts: vec![PartBattery { part: Part::Case, battery: Some(70), charging: false }], ..Default::default()
        };
        let mut tracker = DeviceNoticeTracker::default();
        assert!(tracker.update(&[reading(25)]).is_empty());
        let notices = tracker.update(&[reading(18)]);
        assert_eq!(notices.len(), 1);
        assert_eq!((notices[0].name.as_str(), &notices[0].reason), ("AirPods", &NoticeReason::Warning));
        assert!(tracker.update(&[reading(17)]).is_empty());
    }
}
