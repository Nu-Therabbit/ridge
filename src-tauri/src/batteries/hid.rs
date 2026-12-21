//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck/Native/Hid.cs and src/BrimDeck/Native/HidBatteries.cs.
//! Ported from device-battery-viewer by CharlesGool (MIT License).
//! Copyright the BrimDeck authors; modified for Ridge.
//!
//! The shared half of the HID battery readers: the edge the brands talk through (`HidIo`, `HidChannel`),
//! the flush-send-wait exchange, and the pass that keeps a sleeping device's last reading.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::{hid_asus, hid_controllers, hid_corsair, hid_dongles, hid_headset, hid_headsets_extra, hid_logitech, hid_mice_extra, hid_pushes, hid_razer, hid_razer_headsets, hid_standard, hid_steelseries};
use super::DeviceReading;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatteryReportType {
    Input,
    Feature,
}

/// A battery or charging usage a collection declares in one of its reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HidBatteryField {
    pub report_type: BatteryReportType,
    pub report_id: u8,
    pub usage_page: u16,
    pub usage: u16,
    pub logical_min: i32,
    pub logical_max: i32,
    /// Declared as a button (on/off) rather than a value.
    pub button: bool,
}

impl HidBatteryField {
    pub fn is_charging_usage(&self) -> bool {
        self.usage_page == 0x85 && self.usage == 0x44
    }
}

#[derive(Clone, Debug, Default)]
pub struct HidCollectionInfo {
    pub path: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub input_len: usize,
    pub output_len: usize,
    pub feature_len: usize,
    pub product_name: String,
    pub serial: String,
    pub container: Option<[u8; 16]>,
    pub input_ids: HashSet<u8>,
    pub output_ids: HashSet<u8>,
    pub feature_ids: HashSet<u8>,
    /// Individual report sizes when descriptor fields are unambiguous byte arrays.
    pub feature_sizes: HashMap<u8, usize>,
    pub battery_fields: Vec<HidBatteryField>,
}

impl HidCollectionInfo {
    pub fn is_bluetooth(&self) -> bool {
        is_bluetooth_path(&self.path)
    }

    /// The physical device the collection belongs to: its container, else what its path says.
    pub fn device_id(&self) -> String {
        match self.container {
            Some(c) => c.iter().map(|b| format!("{b:02x}")).collect(),
            None => group_key_from_path(&self.path),
        }
    }

    /// The USB interface number (`mi_XX`), when the path names one.
    pub fn interface(&self) -> Option<u8> {
        let lower = self.path.to_ascii_lowercase();
        let at = lower.find("&mi_")? + 4;
        u8::from_str_radix(lower.get(at..at + 2)?, 16).ok()
    }

    /// The device's notice key: its serial where it has one, else its physical device.
    pub fn key(&self) -> String {
        self.key_for_product(self.product_id)
    }

    /// A cable and receiver may share a model ID when their serial or container identifies the same unit.
    pub fn key_for_product(&self, product_id: u16) -> String {
        let slot = if self.serial.is_empty() { self.device_id() } else { self.serial.clone() };
        hid_device_key(self.vendor_id, product_id, &slot)
    }

    pub fn name_or(&self, fallback: &str) -> String {
        if self.product_name.is_empty() {
            fallback.to_owned()
        } else {
            self.product_name.clone()
        }
    }
}

pub fn is_bluetooth_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.contains("{00001124-") || lower.contains("{00001812-") || lower.contains("bthledevice")
}

pub fn group_key_from_path(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    let mut parts = lower.split('#');
    let prefix = parts.next().unwrap_or("");
    let hw = parts.next().unwrap_or("");
    let inst = parts.next().unwrap_or("");

    // Strip &colXX / &mi_XX only from the hardware ID segment so distinct USB ports/instances stay distinct.
    let mut hw_base = hw;
    if let Some(idx) = hw_base.find("&col") {
        hw_base = &hw_base[..idx];
    }
    if let Some(idx) = hw_base.find("&mi_") {
        hw_base = &hw_base[..idx];
    }
    let inst_base = if hw.contains("&col") {
        let segs: Vec<&str> = inst.split('&').collect();
        if segs.len() >= 4 {
            segs[..3].join("&")
        } else {
            inst.to_owned()
        }
    } else {
        inst.to_owned()
    };
    if hw_base.is_empty() && inst_base.is_empty() {
        prefix.to_owned()
    } else {
        format!("{prefix}#{hw_base}#{inst_base}")
    }
}

const HID_KEY_PREFIX: &str = "hid:";

pub fn hid_device_key(vendor_id: u16, product_id: u16, slot_or_serial: &str) -> String {
    format!("{HID_KEY_PREFIX}{vendor_id:04x}:{product_id:04x}:{slot_or_serial}")
}

/// Whether a notice key names a HID device (as opposed to a paired Bluetooth one).
pub fn is_hid_key(key: &str) -> bool {
    key.starts_with(HID_KEY_PREFIX)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeviceKind {
    Mouse,
    Keyboard,
    Headphones,
    Controller,
    #[default]
    Other,
}

impl DeviceKind {
    /// Windows' category name, which the frontend picks the icon by.
    pub fn category(self) -> &'static str {
        match self {
            Self::Mouse => "Input.Mouse",
            Self::Keyboard => "Input.Keyboard",
            Self::Headphones => "Audio.Headphone",
            Self::Controller => "Input.Gamepad",
            Self::Other => "Input",
        }
    }

    /// The kind a product name gives away.
    pub fn named(name: &str) -> Self {
        let name = name.to_lowercase();
        if name.contains("keyboard") {
            Self::Keyboard
        } else if name.contains("mouse") {
            Self::Mouse
        } else if name.contains("headset") || name.contains("headphone") {
            Self::Headphones
        } else {
            Self::Other
        }
    }
}

/// Collections opened together. Writes go to one of them; an input report from any of them is read.
pub trait HidChannel {
    /// Drops the input reports still queued.
    fn flush(&mut self);
    /// Writes an output report (`data[0]` its id) to the `index`-th collection, padded to its length.
    fn write(&mut self, index: usize, data: &[u8]) -> bool;
    /// The next input report, or `None` after the timeout.
    fn read(&mut self, timeout: Duration) -> Option<Vec<u8>>;
    // The feature and input report calls go to the first collection.
    fn get_feature(&mut self, report_id: u8, len: usize) -> Option<Vec<u8>>;
    fn set_feature(&mut self, data: &[u8]) -> bool;
    /// An input report got on request (answers even while the device is idle).
    fn get_input(&mut self, report_id: u8, len: usize) -> Option<Vec<u8>>;
    /// The value of `field`'s usage in `report`; a button is 1 when set, else 0.
    fn usage_value(&mut self, field: &HidBatteryField, report: &[u8]) -> Option<i32>;
}

/// Edge seam for HID collection enumeration and report I/O.
pub trait HidIo {
    fn list_collections(&self) -> Vec<HidCollectionInfo>;
    /// Opens the collections together; `None` when the first cannot be opened. `read_write` is needed
    /// to write output reports and to read input reports as they arrive.
    fn open<'a>(&'a self, collections: &[&HidCollectionInfo], read_write: bool) -> Option<Box<dyn HidChannel + 'a>>;
    /// A read-only input stream, used when a device does not implement on-demand input reports.
    fn open_input<'a>(&'a self, collection: &HidCollectionInfo) -> Option<Box<dyn HidChannel + 'a>>;
    /// Some proprietary hubs reset a device's wireless link when another reader sends requests.
    fn process_running(&self, _name: &str) -> bool { false }
    fn prepare_device_use(&self, _collections: &[HidCollectionInfo]) {}
    fn used_since(&self, _collection: &HidCollectionInfo, _kind: DeviceKind, _asked_at: Instant) -> bool { true }
    fn serial_exchange(&self, _collection: &HidCollectionInfo, _request: super::hid_serial::SerialRequest) -> Option<Vec<u8>> { None }
    /// Keep passive input subscriptions only while their collections remain present.
    fn retain_input_events(&self, _collections: &[HidCollectionInfo]) {}
    /// Reports delivered since the last poll. Fakes and other implementations can provide a bounded read instead.
    fn input_events(&self, collection: &HidCollectionInfo) -> Vec<Vec<u8>> {
        let Some(mut channel) = self.open_input(collection) else { return Vec::new() };
        let deadline = Instant::now() + Duration::from_millis(500);
        let mut reports = Vec::new();
        while reports.len() < 64 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() { break; }
            let Some(report) = channel.read(left) else { break };
            reports.push(report);
        }
        reports
    }
    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// Reads until `parse` accepts a report or the time runs out. Reports it passes over (movement, another
/// program's reply) are dropped.
pub fn receive<T>(channel: &mut dyn HidChannel, timeout: Duration, mut parse: impl FnMut(&[u8]) -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        if let Some(found) = parse(&channel.read(left)?) {
            return Some(found);
        }
    }
}

/// Flushes, writes `request` to the first collection, and waits for the reply `parse` accepts.
pub fn transact<T>(
    channel: &mut dyn HidChannel,
    request: &[u8],
    timeout: Duration,
    parse: impl FnMut(&[u8]) -> Option<T>,
) -> Option<T> {
    channel.flush();
    if !channel.write(0, request) {
        return None;
    }
    receive(channel, timeout, parse)
}

/// An unnumbered input report arrives from Windows with a leading zero in place of its id.
pub fn strip_zero(report: &[u8]) -> &[u8] {
    match report.split_first() {
        Some((0, rest)) => rest,
        _ => report,
    }
}

/// The collections `wanted` takes, by physical device.
pub fn by_device<'a>(
    collections: &'a [HidCollectionInfo],
    wanted: impl Fn(&HidCollectionInfo) -> bool,
) -> BTreeMap<String, Vec<&'a HidCollectionInfo>> {
    let mut devices: BTreeMap<String, Vec<&HidCollectionInfo>> = BTreeMap::new();
    for col in collections.iter().filter(|c| wanted(c)) {
        devices.entry(col.device_id()).or_default().push(col);
    }
    devices
}

/// What a device answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub key: String,
    pub name: String,
    pub kind: DeviceKind,
    /// Physical container of the device itself, when available. A shared receiver's slots have none.
    pub container: Option<[u8; 16]>,
    /// `None` while the device reports only that it charges.
    pub percent: Option<u8>,
    pub charging: Option<bool>,
}

struct Remembered {
    reading: Option<DeviceReading>,
    device_id: String,
    answered_at: Instant,
    asked_at: Instant,
    razer_hint: Option<(String, u8)>,
    logitech_hint: Option<(u16, u8)>,
    /// How many passes in a row got no answer here.
    missed: u32,
}

/// Unanswered passes in a row before a receiver gives way to the cable that reads its mouse.
const TWIN_MISSES: u32 = 2;

/// Where 0 % and not charging is a level. Any other receiver says it for a device asleep or switched off. The readers of
/// Logitech's and Corsair's own protocols are told apart that a device is away (Corsair's gives tenths of a percent and
/// refuses 0), as are Sony's controllers and PULSE 3D; the standard usages speak for the device itself, and so do the ids
/// (BrimDeck's HidBatteries.UsbCable). By reader and not by brand: hid_dongles reads Corsair receivers too.
fn reports_empty(source: &str, col: &HidCollectionInfo) -> bool {
    ["standard:", "logitech:", "corsair:"].iter().any(|reader| source.starts_with(reader))
        || col.vendor_id == 0x054C && (source.starts_with("controller:") || source.starts_with("push:"))
        || matches!(
            (col.vendor_id, col.product_id),
            (0x3151, 0x4015)
                | (0x0BDA, 0xFFD4)
                | (0x258A, 0x0136)
                | (0x391D, 0x1023..=0x1026 | 0x103C | 0x103D | 0x1042 | 0x1043 | 0x1045)
                | (0x373B, 0x1261 | 0x12D3 | 0x12D5)
                | (0x0955, 0x7210)
        )
}

/// What each place asked (a receiver's slot, a headset's dongle) last answered, kept between passes.
#[derive(Default)]
pub struct HidMemory {
    sources: HashMap<String, Remembered>,
    /// The collections of the last pass.
    paths: HashSet<String>,
    last_readings: Vec<DeviceReading>,
}

impl HidMemory {
    fn readings(&self) -> Vec<DeviceReading> {
        self.last_readings.clone()
    }
}

/// One pass over the collections. A source that is neither `answered` nor `silent` in it is forgotten.
pub struct Pass<'m> {
    memory: &'m mut HidMemory,
    seen: HashMap<String, Remembered>,
    /// A device came or went since the last pass: every device is asked, used or not.
    changed: bool,
    /// Readings, each with whether the device answered this pass.
    out: Vec<(bool, DeviceReading)>,
}

impl Pass<'_> {
    /// The most recent report for this source, including one already received in this pass.
    pub fn previous(&self, source: &str) -> Option<&DeviceReading> {
        self.seen.get(source).or_else(|| self.memory.sources.get(source))?.reading.as_ref()
    }

    /// A previously identified, noncharging device is asked only when that device has been used.
    /// When the native edge cannot establish identity or use, the normal polling path still runs.
    pub fn reuse_if_idle(&mut self, io: &dyn HidIo, source: &str, col: &HidCollectionInfo) -> bool {
        let Some(entry) = self.memory.sources.get(source) else { return false };
        let Some(reading) = entry.reading.as_ref() else { return false };
        // One that just missed an answer is asked once more, used or not, to tell a busy moment from a device gone quiet.
        if self.changed || (1..TWIN_MISSES).contains(&entry.missed) { return false; }
        if reading.charging != Some(false) || entry.device_id != col.device_id() { return false; }
        let kind = if reading.categories.iter().any(|c| c == DeviceKind::Mouse.category()) {
            DeviceKind::Mouse
        } else if reading.categories.iter().any(|c| c == DeviceKind::Keyboard.category()) {
            DeviceKind::Keyboard
        } else if reading.categories.iter().any(|c| c == DeviceKind::Headphones.category()) {
            DeviceKind::Headphones
        } else { return false };
        if io.used_since(col, kind, entry.asked_at) { return false; }
        self.keep(source.to_owned(), col);
        true
    }

    /// Passive reports may arrive seconds apart. Keep the last state unchanged while the collection exists.
    pub fn keep(&mut self, source: String, _col: &HidCollectionInfo) {
        if let Some(entry) = self.memory.sources.remove(&source) {
            if let Some(reading) = &entry.reading {
                self.out.push((false, reading.clone()));
            }
            self.seen.insert(source, entry);
        }
    }

    pub fn answered(&mut self, source: String, col: &HidCollectionInfo, found: Found) {
        if found.percent == Some(0) && found.charging != Some(true) && !reports_empty(&source, col) {
            // No level to keep if the last one was 0 too (while it charged).
            if let Some(entry) = self.memory.sources.get_mut(&source) {
                entry.reading.take_if(|last| last.battery == Some(0));
            }
            return self.silent(source, col, (found.kind == DeviceKind::Controller).then_some(hid_controllers::KEEP_SILENT));
        }
        let percent = found.percent.or_else(|| {
            let previous = self.memory.sources.get(&source)?.reading.as_ref()?;
            (previous.key == found.key).then(|| previous.battery).flatten()
        });
        let reading = DeviceReading {
            key: found.key,
            id: col.path.clone(),
            name: found.name,
            categories: vec![found.kind.category().into()],
            container: found.container,
            connected: true,
            battery: percent,
            charging: found.charging,
            ..Default::default()
        };
        self.out.push((true, reading.clone()));
        let now = Instant::now();
        let previous = self.memory.sources.get(&source).filter(|previous| previous.reading.as_ref().is_some_and(|old| old.key == reading.key));
        let razer_hint = previous.and_then(|previous| previous.razer_hint.clone());
        let logitech_hint = previous.and_then(|previous| previous.logitech_hint);
        let answered = Remembered { reading: Some(reading), device_id: col.device_id(), answered_at: now, asked_at: now, razer_hint, logitech_hint, missed: 0 };
        self.seen.insert(source, answered);
    }

    /// The receiver gave its device's last level and said the device is asleep.
    pub fn asleep(&mut self, source: String, col: &HidCollectionInfo, found: Found) {
        self.answered(source.clone(), col, Found { charging: Some(false), ..found });
        if let Some(entry) = self.seen.get_mut(&source) {
            entry.missed = entry.missed.max(TWIN_MISSES);
        }
        if let Some((fresh, _)) = self.out.last_mut() {
            *fresh = false;
        }
    }

    /// The device did not answer (asleep or off): it stays listed with its last level, not charging,
    /// for `keep` after it last answered (`None`: as long as its collections are there).
    pub fn silent(&mut self, source: String, col: &HidCollectionInfo, keep: Option<Duration>) {
        // Told already in this pass, by another of the device's collections.
        if self.seen.contains_key(&source) { return; }
        let before = self.memory.sources.remove(&source);
        let now = Instant::now();
        let mut entry = before.unwrap_or(Remembered { reading: None, device_id: col.device_id(), answered_at: now, asked_at: now, razer_hint: None, logitech_hint: None, missed: 0 });
        entry.missed += 1;
        entry.asked_at = now;
        if keep.is_some_and(|keep| entry.answered_at.elapsed() >= keep) {
            entry.reading = None;
        }
        if let Some(reading) = &mut entry.reading {
            reading.charging = Some(false);
            self.out.push((false, reading.clone()));
        }
        self.seen.insert(source, entry);
    }

    /// Whether the last pass got no answer here, so this one can wait less.
    pub fn was_silent(&self, source: &str) -> bool {
        self.memory.sources.get(source).is_some_and(|r| r.missed > 0)
    }

    /// Some headsets lose their link when queried repeatedly; reuse their last answer until the allowed interval passes.
    pub fn asked_within(&self, source: &str, interval: Duration) -> bool {
        self.memory.sources.get(source).is_some_and(|r| r.asked_at.elapsed() < interval)
    }

    pub fn razer_hint(&self, source: &str) -> Option<(&str, u8)> {
        self.memory.sources.get(source)?.razer_hint.as_ref().map(|(path, id)| (path.as_str(), *id))
    }

    pub fn remember_razer_hint(&mut self, source: &str, path: &str, transaction: u8) {
        if let Some(entry) = self.seen.get_mut(source) {
            entry.razer_hint = Some((path.to_owned(), transaction));
        }
    }

    pub fn logitech_hint(&self, source: &str) -> Option<(u16, u8)> {
        self.memory.sources.get(source)?.logitech_hint
    }

    pub fn remember_logitech_hint(&mut self, source: &str, feature: Option<(u16, u8)>) {
        if let Some(entry) = self.seen.get_mut(source) {
            entry.logitech_hint = feature;
        }
    }

    /// Whether a brand reader already lists a reading of this physical device.
    pub fn claimed(&self, device_id: &str) -> bool {
        self.seen.values().any(|r| r.reading.is_some() && r.device_id == device_id)
    }
}

/// One reading a key: a device that answered beats one kept from before, and a charging one beats one that
/// is not (a headset heard on its cable and its receiver).
fn merge(mut readings: Vec<(bool, DeviceReading)>) -> Vec<DeviceReading> {
    readings.sort_by_key(|(fresh, r)| (!fresh, r.charging != Some(true)));
    let mut merged: Vec<DeviceReading> = Vec::new();
    for (_, reading) in readings {
        match merged.iter_mut().find(|m| m.key == reading.key) {
            Some(kept) => {
                kept.battery = kept.battery.or(reading.battery);
                kept.charging = kept.charging.or(reading.charging);
                kept.container = kept.container.or(reading.container);
            }
            None => merged.push(reading),
        }
    }
    merged.sort_by_key(|r| (r.name.to_lowercase(), r.key.clone()));
    merged
}

/// Reads battery status across all supported HID / 2.4 GHz collections via `io`.
pub fn read_all_hid(io: &dyn HidIo, memory: &mut HidMemory) -> Vec<DeviceReading> {
    read_hid_group(io, memory, HidGroup::All)
}

#[derive(Clone, Copy)]
pub enum HidGroup { All, Corsair, Other }

fn read_hid_group(io: &dyn HidIo, memory: &mut HidMemory, group: HidGroup) -> Vec<DeviceReading> {
    let mut collections = io.list_collections();
    // A machine always has some HID collection: none at all is a listing that failed.
    if collections.is_empty() {
        return memory.readings();
    }
    io.retain_input_events(&collections);
    io.prepare_device_use(&collections);
    collections.retain(|c| match group {
        HidGroup::All => true,
        HidGroup::Corsair => c.vendor_id == hid_corsair::VENDOR_ID,
        HidGroup::Other => c.vendor_id != hid_corsair::VENDOR_ID,
    });

    let paths: HashSet<String> = collections.iter().map(|c| c.path.clone()).collect();
    let changed = memory.paths != paths;
    memory.paths = paths;
    let mut pass = Pass { memory, seen: HashMap::new(), changed, out: Vec::new() };
    hid_controllers::poll(&collections, io, &mut pass);
    collections.retain(|c| !c.is_bluetooth() || hid_mice_extra::takes_bluetooth(c));
    hid_logitech::poll(&collections, io, &mut pass);
    hid_razer::poll(&collections, io, &mut pass);
    hid_corsair::poll(&collections, io, &mut pass);
    hid_steelseries::poll(&collections, io, &mut pass);
    hid_headset::poll(&collections, io, &mut pass);
    hid_razer_headsets::poll(&collections, io, &mut pass);
    hid_headsets_extra::poll(&collections, io, &mut pass);
    super::hid_serial::poll(&collections, io, &mut pass);
    hid_asus::poll(&collections, io, &mut pass);
    hid_mice_extra::poll(&collections, io, &mut pass);
    hid_dongles::poll(&collections, io, &mut pass);
    hid_pushes::poll(&collections, io, &mut pass);
    // Last: the standard usages only speak for devices no brand reader listed.
    hid_standard::poll(&collections, io, &mut pass);

    let Pass { memory, seen, mut out, .. } = pass;
    memory.sources = seen;
    // A model with both USB and 2.4 GHz paths should show the fresh cable reading.
    // Keep the receiver's memory so unplugging the cable does not lose its last level.
    let fresh_cables: Vec<_> = out.iter().filter_map(|(fresh, reading)| {
        let known_live = *fresh || memory.sources.values().any(|entry| {
            entry.missed == 0 && entry.reading.as_ref().is_some_and(|cached| cached.id == reading.id)
        });
        (known_live && reading.battery.is_some()).then(|| collections.iter().find(|c| c.path == reading.id)).flatten()
            .map(|col| (col, reading.charging == Some(true), reading.name.clone()))
    }).collect();
    out.retain(|(_, reading)| {
        let Some(receiver) = collections.iter().find(|c| c.path == reading.id) else { return true };
        // A twin gives way only while it does not answer: one that does may be another mouse of the same model. A mouse in
        // use misses an answer now and then, so one miss is not enough.
        let asleep = memory.sources.values().any(|entry| {
            entry.missed >= TWIN_MISSES && entry.reading.as_ref().is_some_and(|cached| cached.key == reading.key && cached.id == reading.id)
        });
        !fresh_cables.iter().any(|(cable, charging, name)| {
            receiver.path != cable.path
                && (hid_dongles::cable_wins(receiver, cable, *charging) 
                    || asleep
                        && (hid_dongles::twins(receiver, cable) || hid_dongles::ajazz_twins(receiver, cable) && *name == reading.name))
        })
    });
    let readings = merge(out);
    memory.last_readings = readings.clone();
    readings
}

/// The passes of a running app, one at a time: two would take each other's replies.
#[derive(Default)]
pub struct HidReadings {
    memory: Mutex<HidMemory>,
    last: Mutex<Vec<DeviceReading>>,
    refreshing: AtomicBool,
}

impl HidReadings {
    /// A pass, for a caller that can wait for every device (a Corsair receiver takes seconds).
    pub fn read(&self, io: &dyn HidIo) -> Vec<DeviceReading> {
        self.read_group(io, HidGroup::All)
    }

    pub fn read_group(&self, io: &dyn HidIo, group: HidGroup) -> Vec<DeviceReading> {
        let mut memory = self.memory.lock().unwrap_or_else(PoisonError::into_inner);
        let readings = read_hid_group(io, &mut memory, group);
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = readings.clone();
        readings
    }

    /// The readings of the last pass that ended.
    pub fn last(&self) -> Vec<DeviceReading> {
        self.last.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// For a caller someone is waiting on: `pass` runs on its own thread, and its readings are returned if
    /// it is done within `patience`; else those of the last pass.
    pub fn recent(
        &'static self,
        patience: Duration,
        pass: impl FnOnce(&Self) -> Vec<DeviceReading> + Send + 'static,
    ) -> Vec<DeviceReading> {
        struct Done(&'static AtomicBool);
        impl Drop for Done {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }

        if !self.refreshing.swap(true, Ordering::SeqCst) {
            let (send, receive) = std::sync::mpsc::channel();
            let done = Done(&self.refreshing);
            std::thread::spawn(move || {
                let readings = pass(self);
                drop(done);
                let _ = send.send(readings);
            });
            if let Ok(readings) = receive.recv_timeout(patience) {
                return readings;
            }
        }
        self.last.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// A HID edge for tests: the collections are given, and `respond` answers what is sent with input or
/// feature reports.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Sent {
        Write(Vec<u8>),
        SetFeature(Vec<u8>),
        /// A feature report asked for, with the last one set on the collection.
        GetFeature { id: u8, after: Vec<u8> },
        GetInput(u8),
        ReadInput,
    }

    type Respond = Box<dyn FnMut(&str, &Sent) -> Vec<Vec<u8>>>;

    pub struct FakeHid {
        pub collections: Vec<HidCollectionInfo>,
        respond: RefCell<Respond>,
        pub sent: RefCell<Vec<(String, Sent)>>,
        /// Where each usage's value sits in its report.
        pub usage_offsets: HashMap<u16, usize>,
        pub running_processes: HashSet<String>,
        pub idle_devices: HashSet<String>,
        /// A path whose answers arrive on another collection's input, by both paths.
        pub answers_on: HashMap<String, String>,
        inbox: RefCell<HashMap<String, VecDeque<Vec<u8>>>>,
        /// What a virtual serial port answers.
        pub serial_reply: Option<Vec<u8>>,
    }

    impl FakeHid {
        pub fn new(collections: Vec<HidCollectionInfo>, respond: impl FnMut(&str, &Sent) -> Vec<Vec<u8>> + 'static) -> Self {
            Self { collections, respond: RefCell::new(Box::new(respond)), sent: RefCell::default(), usage_offsets: HashMap::new(), running_processes: HashSet::new(), idle_devices: HashSet::new(), answers_on: HashMap::new(), inbox: RefCell::default(), serial_reply: None }
        }

        pub fn read(&self) -> Vec<DeviceReading> {
            read_all_hid(self, &mut HidMemory::default())
        }

        pub fn writes(&self) -> Vec<Vec<u8>> {
            self.sent
                .borrow()
                .iter()
                .filter_map(|(_, s)| match s {
                    Sent::Write(data) | Sent::SetFeature(data) => Some(data.clone()),
                    _ => None,
                })
                .collect()
        }

        fn send(&self, path: &str, sent: Sent) -> Vec<Vec<u8>> {
            let replies = (self.respond.borrow_mut())(path, &sent);
            self.sent.borrow_mut().push((path.to_owned(), sent));
            replies
        }
    }

    struct FakeChannel<'a> {
        io: &'a FakeHid,
        paths: Vec<String>,
        queue: VecDeque<Vec<u8>>,
        last_set: Vec<u8>,
    }

    impl FakeChannel<'_> {
        fn deliver(&mut self, path: &str, sent: Sent) {
            let replies = self.io.send(path, sent);
            match self.io.answers_on.get(path) {
                Some(other) => self.io.inbox.borrow_mut().entry(other.clone()).or_default().extend(replies),
                None => self.queue.extend(replies),
            }
        }
    }

    impl HidChannel for FakeChannel<'_> {
        fn flush(&mut self) {
            self.queue.clear();
            for path in &self.paths {
                self.io.inbox.borrow_mut().remove(path);
            }
        }
        fn write(&mut self, index: usize, data: &[u8]) -> bool {
            let Some(path) = self.paths.get(index) else { return false };
            let path = path.clone();
            self.deliver(&path, Sent::Write(data.to_vec()));
            true
        }
        fn read(&mut self, _timeout: Duration) -> Option<Vec<u8>> {
            self.queue.pop_front().or_else(|| {
                let mut inbox = self.io.inbox.borrow_mut();
                self.paths.iter().find_map(|path| inbox.get_mut(path)?.pop_front())
            })
        }
        fn get_feature(&mut self, report_id: u8, _len: usize) -> Option<Vec<u8>> {
            let sent = Sent::GetFeature { id: report_id, after: self.last_set.clone() };
            self.io.send(&self.paths[0], sent).into_iter().next()
        }
        fn set_feature(&mut self, data: &[u8]) -> bool {
            self.last_set = data.to_vec();
            let path = self.paths[0].clone();
            self.deliver(&path, Sent::SetFeature(data.to_vec()));
            true
        }
        fn get_input(&mut self, report_id: u8, _len: usize) -> Option<Vec<u8>> {
            self.io.send(&self.paths[0], Sent::GetInput(report_id)).into_iter().next()
        }
        fn usage_value(&mut self, field: &HidBatteryField, report: &[u8]) -> Option<i32> {
            report.get(*self.io.usage_offsets.get(&field.usage)?).map(|&b| i32::from(b))
        }
    }

    impl HidIo for FakeHid {
        fn list_collections(&self) -> Vec<HidCollectionInfo> {
            self.collections.clone()
        }
        fn open<'a>(&'a self, collections: &[&HidCollectionInfo], _read_write: bool) -> Option<Box<dyn HidChannel + 'a>> {
            let paths = collections.iter().map(|c| c.path.clone()).collect();
            Some(Box::new(FakeChannel { io: self, paths, queue: VecDeque::new(), last_set: Vec::new() }))
        }
        fn open_input<'a>(&'a self, collection: &HidCollectionInfo) -> Option<Box<dyn HidChannel + 'a>> {
            Some(Box::new(FakeChannel {
                io: self,
                paths: vec![collection.path.clone()],
                queue: self.send(&collection.path, Sent::ReadInput).into(),
                last_set: Vec::new(),
            }))
        }
        fn process_running(&self, name: &str) -> bool {
            self.running_processes.iter().any(|process| process.eq_ignore_ascii_case(name))
        }
        fn used_since(&self, collection: &HidCollectionInfo, _kind: DeviceKind, _asked_at: Instant) -> bool {
            !self.idle_devices.contains(&collection.device_id())
        }
        fn serial_exchange(&self, _collection: &HidCollectionInfo, _request: super::super::hid_serial::SerialRequest) -> Option<Vec<u8>> {
            self.serial_reply.clone()
        }
        fn sleep(&self, _duration: Duration) {}
    }

    /// A USB collection of `vendor:product` on interface `mi`, one physical device per `instance`.
    pub fn collection(vendor_id: u16, product_id: u16, mi: u8, usage_page: u16, usage: u16, instance: u8) -> HidCollectionInfo {
        HidCollectionInfo {
            path: format!(
                "\\\\?\\hid#vid_{vendor_id:04x}&pid_{product_id:04x}&mi_{mi:02x}#7&{instance}{instance}&0&{usage_page:04x}{usage:04x}#{{4d1e55b2}}"
            ),
            vendor_id,
            product_id,
            usage_page,
            usage,
            input_len: 64,
            output_len: 64,
            feature_len: 91,
            container: Some([instance; 16]),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{collection, FakeHid, Sent};
    use super::*;

    /// A SteelSeries Aerox 3 receiver whose mouse gives `reply` to the battery command.
    fn aerox(reply: Option<Vec<u8>>) -> FakeHid {
        let mut col = collection(0x1038, 0x1838, 3, 0xFFC0, 1, 1);
        col.output_len = 65;
        FakeHid::new(vec![col], move |_, sent| match sent {
            Sent::Write(_) => reply.clone().into_iter().collect(),
            _ => Vec::new(),
        })
    }

    #[test]
    fn a_silent_device_keeps_its_last_level_without_charging() {
        let mut memory = HidMemory::default();
        let first = read_all_hid(&aerox(Some(vec![0, 0xD2, 0x80 | 60])), &mut memory);
        assert_eq!((first[0].battery, first[0].charging), (Some(60), Some(true)));

        let asleep = read_all_hid(&aerox(None), &mut memory);
        assert_eq!(asleep.len(), 1);
        assert_eq!((asleep[0].battery, asleep[0].charging, asleep[0].connected), (Some(60), Some(false), true));
        assert_eq!(asleep[0].key, first[0].key);

        let failed = FakeHid::new(Vec::new(), |_, _| Vec::new());
        let cached = read_all_hid(&failed, &mut memory);
        assert_eq!(cached[0].charging, Some(false));
        assert_eq!(cached[0].battery, Some(60));

        let woken = read_all_hid(&aerox(Some(vec![0, 0xD2, 5])), &mut memory);
        assert_eq!(woken[0].battery, Some(20));
    }

    #[test]
    fn a_known_idle_mouse_keeps_its_level_until_used_again() {
        let mut memory = HidMemory::default();
        let first = aerox(Some(vec![0, 0xD2, 11]));
        assert_eq!(read_all_hid(&first, &mut memory)[0].battery, Some(50));
        let mut idle = aerox(Some(vec![0, 0xD2, 10]));
        idle.idle_devices.insert(idle.collections[0].device_id());
        assert_eq!(read_all_hid(&idle, &mut memory)[0].battery, Some(50));
        assert!(idle.writes().is_empty());
        let used = aerox(Some(vec![0, 0xD2, 10]));
        assert_eq!(read_all_hid(&used, &mut memory)[0].battery, Some(45));
        assert_eq!(used.writes().len(), 1);
    }

    #[test]
    fn a_receiver_gives_way_to_its_cable_only_while_it_is_silent() {
        let pair = |receiver_answers: bool| {
            let mut receiver = collection(0x1038, 0x1838, 3, 0xFFC0, 1, 1);
            let mut cable = collection(0x1038, 0x183A, 3, 0xFFC0, 1, 2);
            receiver.output_len = 65;
            cable.output_len = 65;
            FakeHid::new(vec![receiver, cable], move |path, sent| match sent {
                Sent::Write(_) if path.contains("pid_183a") => vec![vec![0, 0x92, 0x80 | 15]],
                Sent::Write(_) if receiver_answers => vec![vec![0, 0xD2, 11]],
                _ => Vec::new(),
            })
        };
        let levels = |readings: Vec<DeviceReading>| {
            let mut levels: Vec<_> = readings.iter().map(|r| r.battery).collect();
            levels.sort();
            levels
        };
        let mut memory = HidMemory::default();
        // Both answer: two mice.
        assert_eq!(levels(read_all_hid(&pair(true), &mut memory)), [Some(50), Some(70)]);
        // The receiver missed an answer, then fell silent: its mouse is the one on the cable.
        assert_eq!(levels(read_all_hid(&pair(false), &mut memory)), [Some(50), Some(70)]);
        assert_eq!(levels(read_all_hid(&pair(false), &mut memory)), [Some(70)]);
        assert_eq!(levels(read_all_hid(&pair(true), &mut memory)), [Some(50), Some(70)]);
    }

    #[test]
    fn an_idle_receiver_still_gives_way_to_a_cable_plugged_in() {
        // The mouse was left alone before the cable came, or used up to then: the receiver is idle from there on.
        for used_before in [false, true] {
            let answers = |path: &str, sent: &Sent, awake: bool| match sent {
                Sent::Write(_) if path.contains("pid_183a") => vec![vec![0, 0x92, 0x80 | 15]],
                Sent::Write(_) if awake => vec![vec![0, 0xD2, 11]],
                _ => Vec::new(),
            };
            let mut receiver = collection(0x1038, 0x1838, 3, 0xFFC0, 1, 1);
            let mut cable = collection(0x1038, 0x183A, 3, 0xFFC0, 1, 2);
            (receiver.output_len, cable.output_len) = (65, 65);
            let id = receiver.device_id();
            let alone = FakeHid::new(vec![receiver.clone()], move |path, sent| answers(path, sent, true));
            let mut both = FakeHid::new(vec![receiver, cable], move |path, sent| answers(path, sent, false));
            if !used_before {
                both.idle_devices.insert(id.clone());
            }
            let mut memory = HidMemory::default();
            read_all_hid(&alone, &mut memory);
            assert_eq!(read_all_hid(&both, &mut memory).len(), 2, "one miss");
            both.idle_devices.insert(id);
            for _ in 0..3 {
                let list = read_all_hid(&both, &mut memory);
                assert_eq!(list.iter().map(|r| r.battery).collect::<Vec<_>>(), [Some(70)]);
            }
            // Two asks of the receiver, and then it is left alone.
            let asked = both.sent.borrow().iter().filter(|(path, sent)| path.contains("pid_1838") && matches!(sent, Sent::Write(_))).count();
            read_all_hid(&both, &mut memory);
            let again = both.sent.borrow().iter().filter(|(path, sent)| path.contains("pid_1838") && matches!(sent, Sent::Write(_))).count();
            assert!(asked > 0 && asked == again);
        }
    }

    #[test]
    fn a_corsair_mouse_on_a_shared_receiver_is_asleep_at_zero() {
        let sabre = |level: u8| {
            let mut col = collection(0x1B1C, 0x2B2A, 1, 0xFF02, 2, 1);
            (col.input_len, col.output_len, col.feature_len) = (17, 17, 0);
            FakeHid::new(vec![col], move |_, sent| match sent {
                Sent::Write(_) => {
                    let mut r = vec![8, 4, 0, 0, 0, 2, level, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                    r.push(0x55u8.wrapping_sub(r.iter().fold(0, |sum: u8, b| sum.wrapping_add(*b))));
                    vec![r]
                }
                _ => Vec::new(),
            })
        };
        let mut memory = HidMemory::default();
        assert_eq!(read_all_hid(&sabre(64), &mut memory)[0].battery, Some(64));
        assert_eq!(read_all_hid(&sabre(0), &mut memory)[0].battery, Some(64));
        assert!(sabre(0).read().is_empty());
    }

    #[test]
    fn a_device_told_silent_keeps_its_level_when_another_collection_says_zero() {
        let col = collection(0x37D7, 0x2401, 1, 0xFFA0, 1, 1);
        let found = |percent| Found { key: "k".into(), name: "Pad".into(), kind: DeviceKind::Controller, container: None, percent: Some(percent), charging: Some(false) };
        let mut memory = HidMemory::default();
        let mut pass = Pass { memory: &mut memory, seen: HashMap::new(), changed: false, out: Vec::new() };
        pass.answered("controller:k".into(), &col, found(60));
        let seen = pass.seen;
        memory.sources = seen;
        let mut pass = Pass { memory: &mut memory, seen: HashMap::new(), changed: false, out: Vec::new() };
        pass.silent("controller:k".into(), &col, Some(hid_controllers::KEEP_SILENT));
        pass.answered("controller:k".into(), &col, found(0));
        assert_eq!((pass.out.len(), pass.seen["controller:k"].missed), (1, 1));
        assert_eq!(pass.previous("controller:k").unwrap().battery, Some(60));
    }

    #[test]
    fn an_empty_level_from_a_receiver_is_a_mouse_asleep() {
        let vaxee = |level: u8| {
            let mut col = collection(0x3057, 0x0001, 1, 0xFF05, 1, 1);
            col.feature_len = 8;
            FakeHid::new(vec![col], move |_, sent| match sent {
                Sent::GetFeature { .. } => vec![vec![0x0E, 0, 0, 0, 0, level, 0, 0]],
                _ => Vec::new(),
            })
        };
        let mut memory = HidMemory::default();
        assert!(read_all_hid(&vaxee(0), &mut memory).is_empty(), "never read");
        assert_eq!(read_all_hid(&vaxee(17), &mut memory)[0].battery, Some(85));
        let asleep = read_all_hid(&vaxee(0), &mut memory);
        assert_eq!((asleep[0].battery, asleep[0].charging), (Some(85), Some(false)));
        assert!(reports_empty("standard:x", &collection(0x3057, 1, 1, 1, 1, 1)));
        assert!(reports_empty("logitech:x", &collection(0x046D, 1, 1, 1, 1, 1)));
        assert!(!reports_empty("dongle:x", &collection(0x3057, 1, 1, 1, 1, 1)));
    }

    #[test]
    fn an_ajazz_receiver_gives_way_to_a_cable_that_read_the_same_mouse() {
        let pair = |awake: u8, on_cable: &'static [u8]| {
            let mut receiver = collection(0x249A, 0x5C2F, 2, 0x0001, 0, 1);
            let mut cable = collection(0x248A, 0x5C2E, 2, 0x0001, 0, 2);
            for col in [&mut receiver, &mut cable] {
                (col.input_len, col.output_len) = (33, 33);
            }
            FakeHid::new(vec![receiver, cable], move |path, sent| match sent {
                Sent::Write(_) => {
                    let wired = path.contains("pid_5c2e");
                    let mut r = vec![0; 32];
                    r[..4].copy_from_slice(&[0x10, 0, 1, 0x0B]);
                    r[4..8].copy_from_slice(if wired { on_cable } else { b"M041" });
                    (r[10], r[13], r[14]) = (0x11, 92, if wired { 1 } else { awake });
                    vec![r]
                }
                _ => Vec::new(),
            })
        };
        for (on_cable, listed) in [(b"M041", 1), (b"M042", 2)] {
            let mut memory = HidMemory::default();
            assert_eq!(read_all_hid(&pair(1, on_cable), &mut memory).len(), 2);
            assert_eq!(read_all_hid(&pair(0, on_cable), &mut memory).len(), listed);
        }
    }

    #[test]
    fn someone_waiting_gets_the_last_readings_while_a_pass_is_slow() {
        let readings: &'static HidReadings = Box::leak(Box::default());
        let first = readings.recent(Duration::from_secs(5), |r| r.read(&aerox(Some(vec![0, 0xD2, 50]))));
        assert_eq!(first[0].battery, Some(50));

        let (release, held) = std::sync::mpsc::channel::<()>();
        let slow = move |r: &HidReadings| {
            let _ = held.recv();
            r.read(&aerox(Some(vec![0, 0xD2, 80])))
        };
        assert_eq!(readings.recent(Duration::from_millis(10), slow)[0].battery, Some(50));
        // While that pass runs no second one starts.
        let second = readings.recent(Duration::from_secs(5), |_| unreachable!());
        assert_eq!(second[0].battery, Some(50));
        release.send(()).unwrap();
    }

    #[test]
    fn a_device_never_heard_from_is_not_listed() {
        assert!(aerox(None).read().is_empty());
    }

    #[test]
    fn an_unplugged_receiver_is_forgotten_but_a_failed_listing_keeps_readings() {
        let mut memory = HidMemory::default();
        read_all_hid(&aerox(Some(vec![0, 0xD2, 50])), &mut memory);

        let failed = FakeHid::new(Vec::new(), |_, _| Vec::new());
        assert_eq!(read_all_hid(&failed, &mut memory).len(), 1);

        let unplugged = FakeHid::new(vec![collection(0x1234, 1, 0, 1, 2, 9)], |_, _| Vec::new());
        assert!(read_all_hid(&unplugged, &mut memory).is_empty());
        assert!(read_all_hid(&aerox(None), &mut memory).is_empty());
    }

    #[test]
    fn bluetooth_collections_are_not_asked() {
        let mut col = collection(0x1038, 0x1838, 3, 0xFFC0, 1, 1);
        col.path = "\\\\?\\hid#{00001812-0000-1000-8000-00805f9b34fb}&vid_1038&pid_1838".into();
        let io = FakeHid::new(vec![col], |_, _| Vec::new());
        assert!(io.read().is_empty());
        assert!(io.sent.borrow().is_empty());
    }

    #[test]
    fn collection_paths_give_their_interface_and_group() {
        let col = collection(0x1532, 0x00B9, 3, 1, 2, 1);
        assert_eq!(col.interface(), Some(3));
        assert!(is_hid_key(&col.key()));
        assert_eq!(
            group_key_from_path("\\\\?\\HID#VID_046D&PID_C547&MI_02&Col01#7&abc&0&0000#{x}"),
            group_key_from_path("\\\\?\\hid#vid_046d&pid_c547&mi_02&col02#7&abc&0&0001#{x}"),
        );
    }
}
