//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck/Services/DeviceNotices.cs. Copyright the BrimDeck authors; modified for Ridge.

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
                    if d.parts.is_empty() {
                        if let Some(p) = d.battery {
                            if let Some(reason) = tracked.thresholds.update(p, d.charging) { push(d.name.clone(), p, d.charging, reason); }
                        }
                    } else {
                        // Advertisement parts appear and disappear without a Bluetooth disconnect. Keep their latches
                        // until the parent device disconnects, and don't emit false connect/disconnect notices for a case.
                        tracked.thresholds = Thresholds::seed(d.battery, d.charging);
                        for part in &d.parts {
                            let Some(p) = part.battery else { continue };
                            let state = tracked.parts.entry(part.part).or_default();
                            if let Some(reason) = state.update(p, Some(part.charging)) {
                                push(format!("{} · {}", d.name, part.part.label()), p, Some(part.charging), reason);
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
}
