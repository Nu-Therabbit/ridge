//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck/Services/DeviceNotices.cs. Copyright the BrimDeck authors; modified for Ridge.

use std::collections::HashSet;

use serde::Serialize;

use super::bluetooth::normalize_mac;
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
    warned_low: bool,
    warned_critical: bool,
    notified_charged: bool,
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
        let charging = d.charging.unwrap_or(false);
        let p = d.battery;
        Self {
            key: d.key.clone(),
            container: d.container,
            macs: Self::collect_macs(d),
            name: d.name.clone(),
            categories: d.categories.clone(),
            warned_low: !charging && p.is_some_and(|v| v <= WARNING_LEVEL),
            warned_critical: !charging && p.is_some_and(|v| v <= CRITICAL_LEVEL),
            notified_charged: p.is_some_and(|v| v >= CHARGED_LEVEL),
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
    fn check_low(d: &DeviceReading, p: u8, tracked: &mut TrackedDevice, notices: &mut Vec<BtNotice>) {
        if p > WARNING_LEVEL {
            tracked.warned_low = false;
            tracked.warned_critical = false;
        } else if p <= CRITICAL_LEVEL {
            if !tracked.warned_critical {
                tracked.warned_critical = true;
                tracked.warned_low = true;
                notices.push(BtNotice {
                    name: d.name.clone(),
                    connected: true,
                    battery: Some(p),
                    charging: d.charging,
                    categories: d.categories.clone(),
                    reason: NoticeReason::Critical,
                });
            }
        } else {
            tracked.warned_critical = false;
            if !tracked.warned_low {
                tracked.warned_low = true;
                notices.push(BtNotice {
                    name: d.name.clone(),
                    connected: true,
                    battery: Some(p),
                    charging: d.charging,
                    categories: d.categories.clone(),
                    reason: NoticeReason::Warning,
                });
            }
        }
    }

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
                    if let Some(p) = d.battery {
                        match d.charging {
                            Some(true) => {
                                if p > WARNING_LEVEL {
                                    tracked.warned_low = false;
                                    tracked.warned_critical = false;
                                } else if p > CRITICAL_LEVEL {
                                    tracked.warned_critical = false;
                                }
                                if p >= CHARGED_LEVEL {
                                    if !tracked.notified_charged {
                                        tracked.notified_charged = true;
                                        notices.push(BtNotice {
                                            name: d.name.clone(),
                                            connected: true,
                                            battery: Some(p),
                                            charging: d.charging,
                                            categories: d.categories.clone(),
                                            reason: NoticeReason::Charged,
                                        });
                                    }
                                } else {
                                    tracked.notified_charged = false;
                                }
                            }
                            Some(false) => {
                                if p < CHARGED_LEVEL {
                                    tracked.notified_charged = false;
                                }
                                Self::check_low(d, p, tracked, &mut notices);
                            }
                            None => {
                                // Unknown charging state: keep `notified_charged` sticky while >= 80% so a transient
                                // `Some(true) -> None -> Some(true)` never fires a duplicate 80% notice.
                                if p < CHARGED_LEVEL {
                                    tracked.notified_charged = false;
                                }
                                Self::check_low(d, p, tracked, &mut notices);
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
