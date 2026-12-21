//! Translated in part from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/Devices.cs (how readings of one device are merged). Copyright the BrimDeck authors; modified for Ridge.
//!
//! Device battery readers and notice tracking for Bluetooth and BLE peripherals.
//!
//! Uses Windows' paired device store (`DeviceInformationKind::Device`) and already-connected
//! device nodes / cached GATT handles — never association-endpoint watchers or active radio scans
//! (issue #48). The one exception is AirPods' and Beats' levels (apple.rs): a short passive
//! advertisement scan, only while one is connected, at most every 45 seconds.

pub mod apple;
pub mod ble;
pub mod bluetooth;
#[cfg(windows)]
mod device_use;
pub mod gaming;
pub mod hid;
#[cfg(test)]
mod hid_brand_tests;
pub mod hid_asus;
pub mod hid_corsair;
pub mod hid_controllers;
pub mod hid_dongles;
pub mod hid_headset;
pub mod hid_headsets_extra;
pub mod hid_logitech;
pub mod hid_mice_extra;
pub mod hid_pushes;
pub mod hid_razer;
pub mod hid_razer_headsets;
pub mod hid_serial;
pub mod hid_standard;
pub mod hid_steelseries;
#[cfg(windows)]
pub mod hid_win;
pub mod notices;
pub mod pace;

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use ble::{parse_gatt_report, BleBatteryReport};
use bluetooth::{normalize_mac, DevNodeBattery};

/// A paired Bluetooth/BLE node as reported by Windows' device store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairedNode {
    pub id: String,
    pub name: String,
    pub categories: Vec<String>,
    pub address: String,
    pub container: Option<[u8; 16]>,
    pub connected: bool,
    pub is_le: bool,
}

/// Merged device reading (classic + LE nodes combined by container or MAC).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceReading {
    pub key: String,
    pub id: String,
    pub name: String,
    pub categories: Vec<String>,
    pub address: String,
    pub macs: Vec<String>,
    pub container: Option<[u8; 16]>,
    pub connected: bool,
    pub battery: Option<u8>,
    pub charging: Option<bool>,
    pub time_left_mins: Option<u32>,
    pub time_to_full_mins: Option<u32>,
    pub parts: Vec<apple::PartBattery>,
    /// USB-IF/Bluetooth vendor and product ids where they are known: a controller Windows.Gaming.Input reads takes
    /// the connected Bluetooth entry with the same ids (BrimDeck's Devices.Merge), and a renamed Apple device is told.
    pub hardware: Option<(u16, u16)>,
}

/// Edge seam for device I/O so tests can supply fake paired nodes, DevNode readings, and BLE GATT reports.
pub trait DeviceSeam {
    fn list_paired(&self) -> Vec<PairedNode>;
    fn read_devnode_battery(&self, address: &str, container: Option<[u8; 16]>) -> Option<DevNodeBattery>;
    fn read_ble_gatt(&self, id: &str, address: &str) -> Option<BleBatteryReport>;
    fn read_hid_devices(&self) -> Vec<DeviceReading> {
        Vec::new()
    }
    fn read_apple_advertisement(&self, _target: &DeviceReading) -> Option<Vec<u8>> { None }
    fn read_game_controllers(&self, _readings: &[DeviceReading]) -> Vec<DeviceReading> { Vec::new() }
    /// The vendor and product ids of a paired Bluetooth device, from its device nodes' hardware ids.
    fn read_hardware(&self, _reading: &DeviceReading) -> Option<(u16, u16)> { None }
}

fn stable_key(container: Option<[u8; 16]>, address: &str, id: &str) -> String {
    if let Some(c) = container {
        let hex: String = c.iter().map(|b| format!("{b:02x}")).collect();
        return format!("container:{hex}");
    }
    if let Some(mac) = normalize_mac(address) {
        return format!("mac:{mac}");
    }
    format!("id:{id}")
}

fn same_device(a: &DeviceReading, b: &PairedNode) -> bool {
    if a.container.is_some() && a.container == b.container {
        return true;
    }
    match normalize_mac(&b.address) {
        Some(mb) => a.macs.iter().any(|ma| ma == &mb) || normalize_mac(&a.address).as_deref() == Some(mb.as_str()),
        None => false,
    }
}

fn same_hid_device(a: &DeviceReading, b: &DeviceReading) -> bool {
    if a.key == b.key || (a.container.is_some() && a.container == b.container) {
        return true;
    }
    let a_macs: Vec<String> = a
        .macs
        .iter()
        .chain(normalize_mac(&a.address).iter())
        .cloned()
        .collect();
    if a_macs.is_empty() {
        return false;
    }
    b.macs
        .iter()
        .chain(normalize_mac(&b.address).iter())
        .any(|mb| a_macs.iter().any(|ma| ma == mb))
}

/// Reads battery/charging for connected nodes via `seam`, merges dual classic+LE nodes, and sorts connected first then by name.
pub fn merge_and_read(seam: &dyn DeviceSeam) -> Vec<DeviceReading> {
    let nodes = seam.list_paired();
    let mut merged: Vec<DeviceReading> = Vec::new();

    for node in nodes {
        let (battery, charging) = if node.connected {
            let devnode = seam.read_devnode_battery(&node.address, node.container);
            let mut level = devnode.map(|d| d.level);
            let mut charging = devnode.and_then(|d| d.charging);

            if level.is_none() || (node.is_le && charging.is_none()) {
                if let Some(report) = seam.read_ble_gatt(&node.id, &node.address) {
                    if let Some((gatt_level, gatt_charging)) = parse_gatt_report(&report) {
                        level = level.or(Some(gatt_level));
                        charging = charging.or(gatt_charging);
                    }
                }
            }
            (level, charging)
        } else {
            (None, None)
        };

        let macs: Vec<String> = normalize_mac(&node.address).into_iter().collect();
        let reading = DeviceReading {
            key: stable_key(node.container, &node.address, &node.id),
            id: node.id.clone(),
            name: node.name.clone(),
            categories: node.categories.clone(),
            address: node.address.clone(),
            macs,
            container: node.container,
            connected: node.connected,
            battery,
            charging,
            time_left_mins: None,
            time_to_full_mins: None,
            parts: Vec::new(),
            hardware: None,
        };

        if let Some(existing) = merged.iter_mut().find(|r| same_device(r, &node)) {
            let any_connected = existing.connected || reading.connected;
            let best_battery = existing.battery.or(reading.battery);
            let best_charging = existing.charging.or(reading.charging);
            let best_container = existing.container.or(reading.container);
            let mut combined_macs = existing.macs.clone();
            combined_macs.extend(reading.macs.iter().cloned());
            combined_macs.sort();
            combined_macs.dedup();
            let best_address = match (normalize_mac(&existing.address), normalize_mac(&reading.address)) {
                (Some(ea), Some(ra)) => {
                    if ea <= ra {
                        existing.address.clone()
                    } else {
                        reading.address.clone()
                    }
                }
                (Some(_), None) => existing.address.clone(),
                (None, Some(_)) => reading.address.clone(),
                (None, None) => existing.address.clone(),
            };
            let stable_id = existing.id.clone();
            if reading.connected && !existing.connected {
                *existing = reading;
            }
            existing.connected = any_connected;
            existing.battery = best_battery;
            existing.charging = best_charging;
            existing.container = best_container;
            existing.address = best_address;
            existing.macs = combined_macs;
            existing.key = stable_key(existing.container, &existing.address, &stable_id);
        } else {
            merged.push(reading);
        }
    }

    let bt_count = merged.len();
    for hid_dev in seam.read_hid_devices() {
        if let Some(bt) = merged[..bt_count].iter_mut().find(|r| same_hid_device(r, &hid_dev)) {
            bt.connected = bt.connected || hid_dev.connected;
            if bt.battery.is_none() {
                bt.battery = hid_dev.battery;
            }
            if bt.charging.is_none() {
                bt.charging = hid_dev.charging;
            }
            continue;
        }
        if merged[bt_count..].iter().any(|r| r.key == hid_dev.key) {
            continue;
        }
        merged.push(hid_dev);
    }

    let controllers = seam.read_game_controllers(&merged);
    for controller in &controllers {
        if merged.iter().any(|d| d.key == controller.key || d.id == controller.id) {
            continue;
        }
        // A controller has no Bluetooth address in Windows.Gaming.Input. One that is the only controller with its ids, while
        // exactly one connected Bluetooth device has them, is that device: it takes the controller's level and keeps its own
        // key, so it is listed and announced once (BrimDeck's Devices.Merge).
        if let Some(hw) = controller.hardware {
            if controllers.iter().filter(|c| c.hardware == Some(hw)).count() == 1 {
                let mut same = Vec::new();
                for (i, d) in merged[..bt_count].iter_mut().enumerate() {
                    if !d.connected || normalize_mac(&d.address).is_none() {
                        continue;
                    }
                    if d.hardware.is_none() {
                        d.hardware = seam.read_hardware(d);
                    }
                    if d.hardware == Some(hw) {
                        same.push(i);
                    }
                }
                if let [i] = same[..] {
                    let bt = &mut merged[i];
                    if controller.battery.is_some() || bt.battery.is_none() {
                        bt.battery = controller.battery;
                        bt.charging = controller.charging;
                    }
                    continue;
                }
            }
        }
        merged.push(controller.clone());
    }
    apple::enrich(&mut merged, seam);
    merged.sort_by_key(|r| (!r.connected, r.name.to_lowercase()));
    merged
}

#[cfg(windows)]
pub struct WinDeviceSeam {
    paired: Vec<PairedNode>,
    /// How long the HID readings are waited for; `None` for a caller that can wait for every device.
    patience: Option<std::time::Duration>,
}

#[cfg(windows)]
impl WinDeviceSeam {
    pub fn from_paired(paired: Vec<PairedNode>) -> Self {
        Self { paired, patience: None }
    }

    pub fn from_device_store() -> Result<Self, String> {
        use windows::core::HSTRING;
        use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
        let all = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
            &HSTRING::from(crate::sysevents::BT_PAIRED),
            &crate::sysevents::bt_props(),
            DeviceInformationKind::Device,
        )
        .and_then(|op| op.join())
        .map_err(|_| "failed".to_string())?;

        let paired = all.into_iter().filter_map(|d| paired_node_from_info(&d)).collect();
        // The quick panel waits on this one.
        Ok(Self { paired, patience: Some(std::time::Duration::from_millis(1500)) })
    }
}

#[cfg(windows)]
pub(crate) fn paired_node_from_info(d: &windows::Devices::Enumeration::DeviceInformation) -> Option<PairedNode> {
    let id = d.Id().ok()?.to_string();
    let (connected, dev) = crate::sysevents::read_device(d)?;
    let is_le = id.to_ascii_uppercase().contains("BTHLE") || dev.container.is_none();
    Some(PairedNode {
        id,
        name: dev.name,
        categories: dev.categories,
        address: dev.address,
        container: dev.container.map(bluetooth::guid_to_bytes),
        connected,
        is_le,
    })
}

#[cfg(windows)]
impl DeviceSeam for WinDeviceSeam {
    fn list_paired(&self) -> Vec<PairedNode> {
        self.paired.clone()
    }

    fn read_devnode_battery(&self, address: &str, container: Option<[u8; 16]>) -> Option<DevNodeBattery> {
        bluetooth::read_devnode_battery(address, container)
    }

    fn read_ble_gatt(&self, id: &str, address: &str) -> Option<BleBatteryReport> {
        ble::read_ble_gatt_cached(id, address)
    }

    fn read_hid_devices(&self) -> Vec<DeviceReading> {
        static HID: std::sync::LazyLock<hid::HidReadings> = std::sync::LazyLock::new(Default::default);
        static CORSAIR: std::sync::LazyLock<hid::HidReadings> = std::sync::LazyLock::new(Default::default);
        // Corsair's active receiver query can take seconds, so it has a pass of its own. The quick panel never waits for
        // it and takes its last reading. The notice worker waits for both passes, run side by side, so the devices connected
        // at start are in its first list (no false Connect notice) and a change is told on the read that saw it.
        match self.patience {
            None => std::thread::scope(|scope| {
                let corsair = scope.spawn(|| CORSAIR.read_group(&hid_win::WinHidIo, hid::HidGroup::Corsair));
                let mut devices = HID.read_group(&hid_win::WinHidIo, hid::HidGroup::Other);
                devices.extend(corsair.join().unwrap_or_else(|_| CORSAIR.last()));
                devices
            }),
            Some(patience) => {
                let corsair =
                    CORSAIR.recent(std::time::Duration::ZERO, |hid| hid.read_group(&hid_win::WinHidIo, hid::HidGroup::Corsair));
                let mut devices = HID.recent(patience, |hid| hid.read_group(&hid_win::WinHidIo, hid::HidGroup::Other));
                devices.extend(corsair);
                devices
            }
        }
    }

    fn read_apple_advertisement(&self, target: &DeviceReading) -> Option<Vec<u8>> {
        apple::read_cached(target)
    }
    fn read_game_controllers(&self, readings: &[DeviceReading]) -> Vec<DeviceReading> {
        gaming::read(readings)
    }
    fn read_hardware(&self, reading: &DeviceReading) -> Option<(u16, u16)> {
        // A device's ids never change: found ones are kept for the run. A device whose nodes name none (a BLE device without
        // a PnP ID) is asked again only after a while, not at every read.
        use std::time::{Duration, Instant};
        static KNOWN: OnceLock<Mutex<std::collections::HashMap<String, (Option<(u16, u16)>, Instant)>>> = OnceLock::new();
        let known = KNOWN.get_or_init(Mutex::default);
        if let Some((hw, at)) = known.lock().ok()?.get(&reading.key) {
            if hw.is_some() || at.elapsed() < Duration::from_secs(600) {
                return *hw;
            }
        }
        let hw = bluetooth::read_devnode_hardware(&reading.address, reading.container);
        known.lock().ok()?.insert(reading.key.clone(), (hw, Instant::now()));
        hw
    }
}

static PACE: OnceLock<Mutex<(pace::DeviceBatteryPace, Option<pace::PaceStore>)>> = OnceLock::new();

pub fn init_pace(data_dir: PathBuf) {
    let store = pace::PaceStore::new(data_dir);
    let mut engine = pace::DeviceBatteryPace::default();
    let json = store.read();
    engine.load(json.as_deref(), crate::now_ms() as i64);
    let _ = PACE.set(Mutex::new((engine, Some(store))));
}

pub fn enrich_estimates(readings: &mut [DeviceReading], now_ms: i64) {
    let cell = PACE.get_or_init(|| Mutex::new((pace::DeviceBatteryPace::default(), None)));
    let Ok(mut guard) = cell.lock() else { return };
    let (engine, store) = &mut *guard;
    engine.observe(readings, now_ms);
    for d in readings.iter_mut() {
        let est = engine.estimate(d, now_ms);
        d.time_left_mins = est.time_left_mins;
        d.time_to_full_mins = est.time_to_full_mins;
    }
    if let Some(s) = store.as_ref() {
        s.save(engine);
    }
}

#[cfg(windows)]
pub fn read_all_paired() -> Result<Vec<DeviceReading>, String> {
    let seam = WinDeviceSeam::from_device_store()?;
    let mut list = merge_and_read(&seam);
    enrich_estimates(&mut list, crate::now_ms() as i64);
    Ok(list)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::notices::{BtNotice, DeviceNoticeTracker, NoticeReason};
    use super::*;

    struct FakeDeviceSeam {
        nodes: Vec<PairedNode>,
        devnode: HashMap<String, DevNodeBattery>,
        gatt: HashMap<String, BleBatteryReport>,
    }

    impl FakeDeviceSeam {
        fn new(nodes: Vec<PairedNode>) -> Self {
            Self { nodes, devnode: HashMap::new(), gatt: HashMap::new() }
        }
    }

    impl DeviceSeam for FakeDeviceSeam {
        fn list_paired(&self) -> Vec<PairedNode> {
            self.nodes.clone()
        }

        fn read_devnode_battery(&self, address: &str, _container: Option<[u8; 16]>) -> Option<DevNodeBattery> {
            normalize_mac(address).and_then(|m| self.devnode.get(&m).copied())
        }

        fn read_ble_gatt(&self, id: &str, _address: &str) -> Option<BleBatteryReport> {
            self.gatt.get(id).cloned()
        }
    }

    fn node(id: &str, name: &str, mac: &str, container: Option<u128>, connected: bool, is_le: bool) -> PairedNode {
        PairedNode {
            id: id.into(),
            name: name.into(),
            categories: vec!["Audio.Headphone".into()],
            address: mac.into(),
            container: container.map(u128::to_be_bytes),
            connected,
            is_le,
        }
    }

    #[test]
    fn merges_classic_and_le_nodes_and_reads_ble_gatt_fallback() {
        let mut seam = FakeDeviceSeam::new(vec![
            node("classic-1", "Buds", "aa:bb:cc:dd:ee:ff", Some(1), false, false),
            node("le-1", "Buds", "aa:bb:cc:dd:ee:ff", Some(1), true, true),
        ]);
        seam.gatt.insert(
            "le-1".into(),
            BleBatteryReport {
                level_bytes: vec![65],
                power_state_bytes: Some(vec![0b0010_0000]),
                level_status_bytes: None,
            },
        );

        let list = merge_and_read(&seam);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Buds");
        assert!(list[0].connected);
        assert_eq!(list[0].battery, Some(65));
        assert_eq!(list[0].charging, Some(false));
    }

    #[test]
    fn devnode_battery_is_enriched_with_ble_charging_state() {
        let mut seam = FakeDeviceSeam::new(vec![node("le-mouse", "MX Mouse", "11:22:33:44:55:66", None, true, true)]);
        seam.devnode.insert("112233445566".into(), DevNodeBattery { level: 80, charging: None });
        seam.gatt.insert(
            "le-mouse".into(),
            BleBatteryReport {
                level_bytes: vec![80],
                power_state_bytes: Some(vec![0b0011_0000]),
                level_status_bytes: None,
            },
        );

        let list = merge_and_read(&seam);
        assert_eq!(list[0].battery, Some(80));
        assert_eq!(list[0].charging, Some(true));
    }

    #[test]
    fn threshold_notices_fire_once_per_crossing_and_handle_connect_disconnect() {
        let mut tracker = DeviceNoticeTracker::default();
        let make = |connected: bool, battery: Option<u8>, charging: Option<bool>| {
            vec![DeviceReading {
                key: "mac:AABBCCDDEEFF".into(),
                id: "le-1".into(),
                name: "WH-1000XM5".into(),
                categories: vec!["Audio.Headphone".into()],
                address: "aa:bb:cc:dd:ee:ff".into(),
                macs: vec!["AABBCCDDEEFF".into()],
                container: None,
                connected,
                battery,
                charging,
                time_left_mins: None,
                time_to_full_mins: None,
                parts: Vec::new(),
                hardware: None,
            }]
        };

        // Initial seed is silent even if already low.
        assert!(tracker.update(&make(true, Some(15), Some(false))).is_empty());

        // Disconnect emits disconnect notice.
        let off = tracker.update(&make(false, None, None));
        assert_eq!(off.len(), 1);
        assert_eq!(off[0].reason, NoticeReason::Disconnect);
        assert!(!off[0].connected);
        assert_eq!(off[0].battery, None);

        // Reconnect at 50% emits connect notice.
        let conn = tracker.update(&make(true, Some(50), Some(false)));
        assert_eq!(
            conn,
            vec![BtNotice {
                name: "WH-1000XM5".into(),
                connected: true,
                battery: Some(50),
                charging: Some(false),
                categories: vec!["Audio.Headphone".into()],
                reason: NoticeReason::Connect,
            }]
        );

        // Drop to 20% -> Warning once; 19% -> silent.
        let w1 = tracker.update(&make(true, Some(20), Some(false)));
        assert_eq!(w1.len(), 1);
        assert_eq!(w1[0].reason, NoticeReason::Warning);
        assert!(tracker.update(&make(true, Some(19), Some(false))).is_empty());

        // Drop to 10% -> Critical once; 8% -> silent.
        let c1 = tracker.update(&make(true, Some(10), Some(false)));
        assert_eq!(c1.len(), 1);
        assert_eq!(c1[0].reason, NoticeReason::Critical);
        assert!(tracker.update(&make(true, Some(8), Some(false))).is_empty());

        // Charge to 80% -> Charged once; 85% -> silent.
        assert!(tracker.update(&make(true, Some(50), Some(true))).is_empty());
        let ch1 = tracker.update(&make(true, Some(80), Some(true)));
        assert_eq!(ch1.len(), 1);
        assert_eq!(ch1[0].reason, NoticeReason::Charged);
        assert!(tracker.update(&make(true, Some(85), Some(true))).is_empty());

        // Unplug and drop back to 20% -> Warning fires again.
        assert!(tracker.update(&make(true, Some(75), Some(false))).is_empty());
        let w2 = tracker.update(&make(true, Some(20), Some(false)));
        assert_eq!(w2.len(), 1);
        assert_eq!(w2[0].reason, NoticeReason::Warning);
    }

    #[test]
    fn dual_mode_switching_classic_and_ble_keeps_stable_identity_without_false_notices() {
        let mut tracker = DeviceNoticeTracker::default();

        // 1. Classic-only connected (with container + MAC), BLE node missing/disconnected.
        let seam1 = FakeDeviceSeam::new(vec![node("classic-1", "Buds", "aa:bb:cc:dd:ee:ff", Some(42), true, false)]);
        let r1 = merge_and_read(&seam1);
        assert_eq!(r1.len(), 1);
        let key1 = r1[0].key.clone();
        assert!(tracker.update(&r1).is_empty(), "initial seed is silent");

        // 2. Both Classic and BLE connected (BLE node has no container, same MAC).
        let seam2 = FakeDeviceSeam::new(vec![
            node("classic-1", "Buds", "aa:bb:cc:dd:ee:ff", Some(42), true, false),
            node("le-1", "Buds", "aa:bb:cc:dd:ee:ff", None, true, true),
        ]);
        let r2 = merge_and_read(&seam2);
        assert_eq!(r2[0].key, key1);
        assert!(tracker.update(&r2).is_empty());

        // 3. Only BLE connected (Classic disconnected or removed, container absent).
        let seam3 = FakeDeviceSeam::new(vec![node("le-1", "Buds", "aa:bb:cc:dd:ee:ff", None, true, true)]);
        let r3 = merge_and_read(&seam3);
        assert!(tracker.update(&r3).is_empty(), "switching to BLE must not emit disconnect/connect");

        // 4. Back to Classic only.
        let r4 = merge_and_read(&seam1);
        assert_eq!(r4[0].key, key1);
        assert!(tracker.update(&r4).is_empty(), "switching back to Classic must not emit disconnect/connect");
    }

    #[test]
    fn dual_mode_same_container_different_macs_keeps_stable_identity_without_false_notices() {
        let mut tracker = DeviceNoticeTracker::default();

        // 1. Classic + BLE in same container with different MACs (Classic first).
        let seam_cb = FakeDeviceSeam::new(vec![
            node("classic-1", "Mouse", "aa:bb:cc:dd:ee:ff", Some(42), true, false),
            node("le-1", "Mouse", "11:22:33:44:55:66", Some(42), true, true),
        ]);
        let r_cb = merge_and_read(&seam_cb);
        assert_eq!(r_cb.len(), 1);
        assert!(r_cb[0].key.starts_with("container:"));
        assert!(tracker.update(&r_cb).is_empty(), "initial seed is silent");

        // 2. Reversed order (BLE first, Classic second) produces the exact same key.
        let seam_bc = FakeDeviceSeam::new(vec![
            node("le-1", "Mouse", "11:22:33:44:55:66", Some(42), true, true),
            node("classic-1", "Mouse", "aa:bb:cc:dd:ee:ff", Some(42), true, false),
        ]);
        let r_bc = merge_and_read(&seam_bc);
        assert_eq!(r_bc[0].key, r_cb[0].key);
        assert!(tracker.update(&r_bc).is_empty());

        // 3. Only Classic connected (same container, MAC A).
        let seam_c = FakeDeviceSeam::new(vec![node("classic-1", "Mouse", "aa:bb:cc:dd:ee:ff", Some(42), true, false)]);
        let r_c = merge_and_read(&seam_c);
        assert_eq!(r_c[0].key, r_cb[0].key);
        assert!(tracker.update(&r_c).is_empty(), "switching to Classic-only must not emit disconnect/connect");

        // 4. Only BLE connected (same container, MAC B).
        let seam_b = FakeDeviceSeam::new(vec![node("le-1", "Mouse", "11:22:33:44:55:66", Some(42), true, true)]);
        let r_b = merge_and_read(&seam_b);
        assert_eq!(r_b[0].key, r_cb[0].key);
        assert!(tracker.update(&r_b).is_empty(), "switching to BLE-only with same container must not emit disconnect/connect");

        // 5. Only BLE connected without container (matched by remembered MAC B).
        let seam_b_nocontainer = FakeDeviceSeam::new(vec![node("le-1", "Mouse", "11:22:33:44:55:66", None, true, true)]);
        let r_bn = merge_and_read(&seam_b_nocontainer);
        assert!(tracker.update(&r_bn).is_empty(), "switching to BLE-only without container must match remembered MAC");
    }

    #[test]
    fn charged_80_notice_does_not_repeat_when_charging_goes_unknown_then_back_to_charging() {
        let mut tracker = DeviceNoticeTracker::default();
        let reading = |battery: u8, charging: Option<bool>| {
            vec![DeviceReading {
                key: "mac:112233445566".into(),
                id: "le-1".into(),
                name: "Mouse".into(),
                categories: vec!["Input.Mouse".into()],
                address: "11:22:33:44:55:66".into(),
                macs: vec!["112233445566".into()],
                container: None,
                connected: true,
                battery: Some(battery),
                charging,
                time_left_mins: None,
                time_to_full_mins: None,
                parts: Vec::new(),
                hardware: None,
            }]
        };

        assert!(tracker.update(&reading(60, Some(true))).is_empty()); // seed at 60% charging
        let n1 = tracker.update(&reading(80, Some(true)));
        assert_eq!(n1.len(), 1);
        assert_eq!(n1[0].reason, NoticeReason::Charged);

        // Transient unknown charging state at >= 80% must NOT reset notified_charged.
        assert!(tracker.update(&reading(82, None)).is_empty());
        assert!(tracker.update(&reading(85, Some(true))).is_empty());

        // Dropping below 80% resets, so charging to 80% again fires once more.
        assert!(tracker.update(&reading(75, None)).is_empty());
        let n2 = tracker.update(&reading(80, Some(true)));
        assert_eq!(n2.len(), 1);
        assert_eq!(n2[0].reason, NoticeReason::Charged);
    }

    #[test]
    fn charged_80_notice_does_not_repeat_when_unplugged_at_85_and_replugged() {
        let mut tracker = DeviceNoticeTracker::default();
        let reading = |battery: u8, charging: Option<bool>| {
            vec![DeviceReading {
                key: "mac:112233445566".into(),
                id: "le-1".into(),
                name: "Mouse".into(),
                categories: vec!["Input.Mouse".into()],
                address: "11:22:33:44:55:66".into(),
                macs: vec!["112233445566".into()],
                container: None,
                connected: true,
                battery: Some(battery),
                charging,
                time_left_mins: None,
                time_to_full_mins: None,
                parts: Vec::new(),
                hardware: None,
            }]
        };

        assert!(tracker.update(&reading(60, Some(true))).is_empty());
        let n1 = tracker.update(&reading(80, Some(true)));
        assert_eq!(n1.len(), 1);
        assert_eq!(n1[0].reason, NoticeReason::Charged);

        // Unplugging at 85% and replugging at 85% must NOT re-emit 80% charged notice.
        assert!(tracker.update(&reading(85, Some(false))).is_empty());
        assert!(tracker.update(&reading(85, Some(true))).is_empty());

        // Dropping below 80% while discharging resets so charging to 80% later emits once.
        assert!(tracker.update(&reading(79, Some(false))).is_empty());
        let n2 = tracker.update(&reading(80, Some(true)));
        assert_eq!(n2.len(), 1);
        assert_eq!(n2[0].reason, NoticeReason::Charged);
    }

    #[test]
    fn low_and_critical_notices_do_not_repeat_when_charging_toggles_within_threshold() {
        let mut tracker = DeviceNoticeTracker::default();
        let reading = |battery: u8, charging: Option<bool>| {
            vec![DeviceReading {
                key: "mac:112233445566".into(),
                id: "le-1".into(),
                name: "Mouse".into(),
                categories: vec!["Input.Mouse".into()],
                address: "11:22:33:44:55:66".into(),
                macs: vec!["112233445566".into()],
                container: None,
                connected: true,
                battery: Some(battery),
                charging,
                time_left_mins: None,
                time_to_full_mins: None,
                parts: Vec::new(),
                hardware: None,
            }]
        };

        assert!(tracker.update(&reading(50, Some(false))).is_empty());
        let w1 = tracker.update(&reading(20, Some(false)));
        assert_eq!(w1.len(), 1);
        assert_eq!(w1[0].reason, NoticeReason::Warning);

        // Plugging in and unplugging at 18% must NOT re-emit Warning.
        assert!(tracker.update(&reading(18, Some(true))).is_empty());
        assert!(tracker.update(&reading(18, Some(false))).is_empty());

        // Dropping to 10% emits Critical once.
        let c1 = tracker.update(&reading(10, Some(false)));
        assert_eq!(c1.len(), 1);
        assert_eq!(c1[0].reason, NoticeReason::Critical);

        // Plugging in and unplugging at 8% must NOT re-emit Critical or Warning.
        assert!(tracker.update(&reading(8, Some(true))).is_empty());
        assert!(tracker.update(&reading(8, Some(false))).is_empty());

        // Charging to 15% clears critical latch only; unplugging at 15% is silent, dropping to 10% emits Critical.
        assert!(tracker.update(&reading(15, Some(true))).is_empty());
        assert!(tracker.update(&reading(15, Some(false))).is_empty());
        let c2 = tracker.update(&reading(10, Some(false)));
        assert_eq!(c2.len(), 1);
        assert_eq!(c2[0].reason, NoticeReason::Critical);

        // Charging above 20% clears low/critical latches; unplugging at 20% emits Warning.
        assert!(tracker.update(&reading(25, Some(true))).is_empty());
        let w2 = tracker.update(&reading(20, Some(false)));
        assert_eq!(w2.len(), 1);
        assert_eq!(w2[0].reason, NoticeReason::Warning);
    }

    #[test]
    fn hid_devices_merge_and_trigger_notices_through_device_seam() {
        struct HidSeam {
            hid: Vec<DeviceReading>,
        }
        impl DeviceSeam for HidSeam {
            fn list_paired(&self) -> Vec<PairedNode> {
                Vec::new()
            }
            fn read_devnode_battery(&self, _a: &str, _c: Option<[u8; 16]>) -> Option<DevNodeBattery> {
                None
            }
            fn read_ble_gatt(&self, _id: &str, _a: &str) -> Option<BleBatteryReport> {
                None
            }
            fn read_hid_devices(&self) -> Vec<DeviceReading> {
                self.hid.clone()
            }
        }

        let make_hid = |battery: u8, charging: Option<bool>| DeviceReading {
            key: "hid:046d:c547:slot:1".into(),
            id: "hid#046d#1".into(),
            name: "G Pro X Superlight".into(),
            categories: vec!["Input.Mouse".into()],
            address: String::new(),
            macs: Vec::new(),
            container: None,
            connected: true,
            battery: Some(battery),
            charging,
            ..Default::default()
        };

        let mut tracker = DeviceNoticeTracker::default();
        let r0 = merge_and_read(&HidSeam { hid: vec![make_hid(50, Some(false))] });
        assert_eq!(r0.len(), 1);
        assert!(tracker.update(&r0).is_empty());

        let r_low = merge_and_read(&HidSeam { hid: vec![make_hid(15, Some(false))] });
        let n_low = tracker.update(&r_low);
        assert_eq!(n_low.len(), 1);
        assert_eq!(n_low[0].reason, NoticeReason::Warning);

        let r_chg = merge_and_read(&HidSeam { hid: vec![make_hid(82, Some(true))] });
        let n_chg = tracker.update(&r_chg);
        assert_eq!(n_chg.len(), 1);
        assert_eq!(n_chg[0].reason, NoticeReason::Charged);
    }

    #[test]
    fn same_name_bt_and_hid_devices_are_not_deduplicated() {
        struct MixedSeam {
            nodes: Vec<PairedNode>,
            hid: Vec<DeviceReading>,
        }
        impl DeviceSeam for MixedSeam {
            fn list_paired(&self) -> Vec<PairedNode> {
                self.nodes.clone()
            }
            fn read_devnode_battery(&self, _a: &str, _c: Option<[u8; 16]>) -> Option<DevNodeBattery> {
                Some(DevNodeBattery { level: 55, charging: Some(false) })
            }
            fn read_ble_gatt(&self, _id: &str, _a: &str) -> Option<BleBatteryReport> {
                None
            }
            fn read_hid_devices(&self) -> Vec<DeviceReading> {
                self.hid.clone()
            }
        }

        let bt_node = node("le-1", "G Pro X Superlight", "aa:bb:cc:dd:ee:ff", Some(10), true, true);
        let distinct_hid = DeviceReading {
            key: "hid:046d:c547:serial1".into(),
            id: "\\\\?\\hid#vid_046d&pid_c547#1".into(),
            name: "G Pro X Superlight".into(),
            categories: vec!["Input.Mouse".into()],
            container: Some(20u128.to_be_bytes()),
            connected: true,
            battery: Some(90),
            charging: Some(true),
            ..Default::default()
        };
        let second_hid_same_receiver = DeviceReading {
            key: "hid:046d:c547:serial1:slot:2".into(),
            id: "\\\\?\\hid#vid_046d&pid_c547#1#2".into(),
            name: "MX Keys".into(),
            categories: vec!["Input.Keyboard".into()],
            container: Some(20u128.to_be_bytes()),
            connected: true,
            battery: Some(75),
            charging: Some(false),
            ..Default::default()
        };
        let same_container_hid = DeviceReading {
            key: "hid:046d:c547:serial2".into(),
            id: "\\\\?\\hid#vid_046d&pid_c547#2".into(),
            name: "G Pro X Superlight".into(),
            categories: vec!["Input.Mouse".into()],
            container: Some(10u128.to_be_bytes()),
            connected: true,
            battery: Some(55),
            charging: Some(false),
            ..Default::default()
        };

        let list = merge_and_read(&MixedSeam {
            nodes: vec![bt_node],
            hid: vec![distinct_hid, second_hid_same_receiver, same_container_hid],
        });
        assert_eq!(list.len(), 3, "distinct HID units (even sharing a receiver container) stay; BT-matching container is deduped");
        assert!(list.iter().any(|d| d.battery == Some(55)));
        assert!(list.iter().any(|d| d.battery == Some(75)));
        assert!(list.iter().any(|d| d.battery == Some(90)));
    }

    #[test]
    fn disconnected_bt_merges_connected_hid_battery_when_container_matches() {
        struct MixedSeam {
            nodes: Vec<PairedNode>,
            hid: Vec<DeviceReading>,
        }
        impl DeviceSeam for MixedSeam {
            fn list_paired(&self) -> Vec<PairedNode> {
                self.nodes.clone()
            }
            fn read_devnode_battery(&self, _a: &str, _c: Option<[u8; 16]>) -> Option<DevNodeBattery> {
                None
            }
            fn read_ble_gatt(&self, _id: &str, _a: &str) -> Option<BleBatteryReport> {
                None
            }
            fn read_hid_devices(&self) -> Vec<DeviceReading> {
                self.hid.clone()
            }
        }

        let bt_node = node("le-1", "Viper V3 Pro", "aa:bb:cc:dd:ee:ff", Some(10), false, true);
        let hid_dev = DeviceReading {
            key: "hid:1532:00b9:serial1".into(),
            id: "\\\\?\\hid#vid_1532&pid_00b9#1".into(),
            name: "Viper V3 Pro".into(),
            categories: vec!["Input.Mouse".into()],
            container: Some(10u128.to_be_bytes()),
            connected: true,
            battery: Some(80),
            charging: Some(true),
            ..Default::default()
        };

        let list = merge_and_read(&MixedSeam {
            nodes: vec![bt_node],
            hid: vec![hid_dev],
        });
        assert_eq!(list.len(), 1);
        assert!(list[0].connected);
        assert_eq!(list[0].battery, Some(80));
        assert_eq!(list[0].charging, Some(true));
    }

    #[test]
    fn multi_device_hid_receiver_sharing_container_tracks_notices_independently() {
        let shared_container = Some(20u128.to_be_bytes());
        let make_mouse = |battery: u8| DeviceReading {
            key: "hid:046d:c547:recv:slot:1".into(),
            id: "\\\\?\\hid#vid_046d&pid_c547#1#1".into(),
            name: "G Pro X Superlight".into(),
            categories: vec!["Input.Mouse".into()],
            container: shared_container,
            connected: true,
            battery: Some(battery),
            charging: Some(false),
            ..Default::default()
        };
        let make_kbd = |battery: u8| DeviceReading {
            key: "hid:046d:c547:recv:slot:2".into(),
            id: "\\\\?\\hid#vid_046d&pid_c547#1#2".into(),
            name: "MX Keys".into(),
            categories: vec!["Input.Keyboard".into()],
            container: shared_container,
            connected: true,
            battery: Some(battery),
            charging: Some(false),
            ..Default::default()
        };

        let mut tracker = DeviceNoticeTracker::default();
        // Initial seed is silent.
        assert!(tracker.update(&[make_mouse(60), make_kbd(80)]).is_empty());
        // Second poll with both devices present must NOT emit spurious Connect notice.
        assert!(tracker.update(&[make_mouse(60), make_kbd(80)]).is_empty());

        // Dropping mouse to 15% emits Warning ONLY for Mouse.
        let warn = tracker.update(&[make_mouse(15), make_kbd(80)]);
        assert_eq!(warn.len(), 1);
        assert_eq!(warn[0].name, "G Pro X Superlight");
        assert_eq!(warn[0].reason, NoticeReason::Warning);

        // Disconnecting Keyboard emits Disconnect ONLY for Keyboard.
        let disc = tracker.update(&[make_mouse(15)]);
        assert_eq!(disc.len(), 1);
        assert_eq!(disc[0].name, "MX Keys");
        assert_eq!(disc[0].reason, NoticeReason::Disconnect);
    }

    #[test]
    fn a_controller_takes_its_bluetooth_entry_only_when_the_ids_name_one_of_each() {
        struct PadSeam {
            nodes: Vec<PairedNode>,
            pads: Vec<DeviceReading>,
        }
        impl DeviceSeam for PadSeam {
            fn list_paired(&self) -> Vec<PairedNode> {
                self.nodes.clone()
            }
            fn read_devnode_battery(&self, _: &str, _: Option<[u8; 16]>) -> Option<DevNodeBattery> {
                None
            }
            fn read_ble_gatt(&self, _: &str, _: &str) -> Option<BleBatteryReport> {
                None
            }
            fn read_game_controllers(&self, _: &[DeviceReading]) -> Vec<DeviceReading> {
                self.pads.clone()
            }
            fn read_hardware(&self, reading: &DeviceReading) -> Option<(u16, u16)> {
                reading.name.contains("Xbox").then_some((0x045e, 0x0b13))
            }
        }
        let xbox = |id: &str, mac: &str| PairedNode {
            categories: vec!["Input.Gamepad".into()],
            ..node(id, "Xbox Wireless Controller", mac, None, true, false)
        };
        let pad = |id: &str, battery: u8| DeviceReading {
            key: format!("gip:{id}"),
            id: format!("gip:{id}"),
            name: "Xbox Wireless Controller".into(),
            categories: vec!["Input.Gamepad".into()],
            connected: true,
            battery: Some(battery),
            charging: Some(false),
            hardware: Some((0x045e, 0x0b13)),
            ..Default::default()
        };
        let headset = node("bt-headset", "Headset", "11:22:33:44:55:66", None, true, false);

        // One pad, one Bluetooth entry with its ids: one row, the Bluetooth entry's key and the pad's level.
        let seam = PadSeam { nodes: vec![xbox("bt-pad", "AA:BB:CC:DD:EE:01"), headset.clone()], pads: vec![pad("1", 64)] };
        let list = merge_and_read(&seam);
        assert_eq!(list.len(), 2);
        let row = list.iter().find(|d| d.name.contains("Xbox")).unwrap();
        assert_eq!((row.key.as_str(), row.battery), ("mac:AABBCCDDEE01", Some(64)));
        // Listed and announced once.
        let mut tracker = DeviceNoticeTracker::default();
        tracker.seed(&[]);
        let connects = tracker.update(&list);
        assert_eq!(connects.iter().filter(|n| n.name.contains("Xbox")).count(), 1);

        // Two pads with the same ids and two entries: which is which cannot be told, so nothing is merged.
        let seam = PadSeam {
            nodes: vec![xbox("bt-pad", "AA:BB:CC:DD:EE:01"), xbox("bt-pad-2", "AA:BB:CC:DD:EE:02")],
            pads: vec![pad("1", 64), pad("2", 30)],
        };
        assert_eq!(merge_and_read(&seam).len(), 4);

        // A pad on its wireless adapter, with no Bluetooth entry of its ids: listed on its own.
        let seam = PadSeam { nodes: vec![headset], pads: vec![pad("1", 64)] };
        let list = merge_and_read(&seam);
        assert_eq!(list.len(), 2);
        assert!(list.iter().any(|d| d.key == "gip:1" && d.battery == Some(64)));
    }
}
