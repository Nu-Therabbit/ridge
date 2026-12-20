//! Translated from BrimDeck (Apache-2.0, github.com/MoFeng2223/BrimDeck, v1.4.2 commit 8a7ba429),
//! src/BrimDeck.Core/DeviceBatteryPace.cs and src/BrimDeck/Native/DeviceBatteryPaceStore.cs.
//! Copyright the BrimDeck authors; modified for Ridge.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::DeviceReading;

pub const MAX_SAMPLES: usize = 48;
pub const KEEP_FOR_MS: i64 = 7 * 24 * 60 * 60 * 1000;
pub const MIN_DISCHARGE_SPAN_MS: i64 = 5 * 60 * 1000;
pub const MIN_CHARGE_SPAN_MS: i64 = 2 * 60 * 1000;
pub const LONGEST_MINS: u32 = 60 * 24 * 60;
pub const MAX_AWAY_MS: i64 = 5 * 60 * 1000;
pub const RATE_WEIGHT: f64 = 0.25;
pub const MIN_INTERVAL_MS: i64 = 60 * 1000;
pub const REVERSE_SLACK_PERCENT: i32 = 1;
const SLOWEST_CHARGE: f64 = 0.5;
const SLOWEST_DISCHARGE: f64 = 0.05;
const PACE_FILE_NAME: &str = "device-battery-pace.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceBatteryEstimate {
    pub time_left_mins: Option<u32>,
    pub time_to_full_mins: Option<u32>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Sample {
    at: i64,
    percent: u8,
    charging: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Rates {
    discharge: Option<f64>,
    charge: Option<f64>,
}

impl Rates {
    fn in_mode(self, charging: bool) -> Option<f64> {
        if charging { self.charge } else { self.discharge }
    }

    fn any(self) -> bool {
        self.discharge.is_some() || self.charge.is_some()
    }
}

#[derive(Clone, Copy, Debug)]
struct Edge {
    at: Option<i64>,
    percent: u8,
    charging: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceRow {
    key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    discharge_rate: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    charge_rate: Option<f64>,
    #[serde(default)]
    samples: Vec<Sample>,
}

#[derive(Default)]
pub struct DeviceBatteryPace {
    series: HashMap<String, Vec<Sample>>,
    rates: HashMap<String, Rates>,
    last_seen: HashMap<String, i64>,
    edges: HashMap<String, Edge>,
    mac_to_key: HashMap<String, String>,
    pub dirty: bool,
}

fn valid_rate(rate: Option<f64>) -> Option<f64> {
    rate.filter(|&v| v.is_finite() && v > 0.0)
}

fn bounded_mins(hours: f64) -> Option<u32> {
    if !hours.is_finite() || hours <= 0.0 {
        return None;
    }
    let mins = (hours * 60.0).round();
    if !mins.is_finite() || mins <= 0.0 {
        return None;
    }
    let m = mins as u64;
    (m > 0 && m <= LONGEST_MINS as u64).then_some(m as u32)
}

fn from_rate(rate: f64, charging: bool, percent: u8) -> DeviceBatteryEstimate {
    if charging {
        if rate < SLOWEST_CHARGE || percent >= 100 {
            return DeviceBatteryEstimate::default();
        }
        DeviceBatteryEstimate {
            time_left_mins: None,
            time_to_full_mins: bounded_mins((100 - percent) as f64 / rate),
        }
    } else {
        if rate < SLOWEST_DISCHARGE || percent == 0 {
            return DeviceBatteryEstimate::default();
        }
        DeviceBatteryEstimate {
            time_left_mins: bounded_mins(percent as f64 / rate),
            time_to_full_mins: None,
        }
    }
}

fn trim_samples(list: &mut Vec<Sample>, now_ms: i64) -> bool {
    let keep = now_ms - KEEP_FOR_MS;
    let drop_count = list.iter().take_while(|s| s.at < keep).count();
    if drop_count > 0 {
        list.drain(0..drop_count);
        true
    } else {
        false
    }
}

fn session_suffix(mode: &[Sample], charging: bool) -> &[Sample] {
    if mode.is_empty() {
        return &[];
    }
    let mut start = mode.len() - 1;
    for i in (0..mode.len() - 1).rev() {
        let delta = mode[i + 1].percent as i32 - mode[i].percent as i32;
        if charging {
            if delta < -REVERSE_SLACK_PERCENT {
                break;
            }
        } else if delta > REVERSE_SLACK_PERCENT {
            break;
        }
        start = i;
    }
    &mode[start..]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SlopeKind {
    Incomplete,
    Ready,
    Unusable,
}

fn try_slope(points: &[Sample], charging: bool, percent: u8) -> (SlopeKind, DeviceBatteryEstimate) {
    if points.len() < 2 {
        return (SlopeKind::Incomplete, DeviceBatteryEstimate::default());
    }
    let last = points[points.len() - 1];
    let Some(first_idx) = points.iter().position(|s| s.percent != last.percent) else {
        return (SlopeKind::Incomplete, DeviceBatteryEstimate::default());
    };
    let span_ms = last.at - points[first_idx].at;
    let min_span = if charging { MIN_CHARGE_SPAN_MS } else { MIN_DISCHARGE_SPAN_MS };
    if span_ms < min_span {
        return (SlopeKind::Incomplete, DeviceBatteryEstimate::default());
    }
    let moved = if charging {
        last.percent as i32 - points[first_idx].percent as i32
    } else {
        points[first_idx].percent as i32 - last.percent as i32
    };
    if moved <= 0 {
        return (SlopeKind::Incomplete, DeviceBatteryEstimate::default());
    }
    let rate = moved as f64 / (span_ms as f64 / 3_600_000.0);
    let est = from_rate(rate, charging, percent);
    if est.time_left_mins.is_none() && est.time_to_full_mins.is_none() {
        (SlopeKind::Unusable, DeviceBatteryEstimate::default())
    } else {
        (SlopeKind::Ready, est)
    }
}

fn holdover(mode: &[Sample], current_count: usize, charging: bool, percent: u8) -> Option<DeviceBatteryEstimate> {
    let mut keep = mode.len().saturating_sub(current_count);
    while keep > 0 {
        let rest = &mode[..keep];
        let sess = session_suffix(rest, charging);
        if sess.is_empty() {
            break;
        }
        let (kind, est) = try_slope(sess, charging, percent);
        if kind == SlopeKind::Ready {
            return Some(est);
        }
        if sess.len() >= keep {
            break;
        }
        keep -= sess.len();
    }
    None
}

fn alias_keys(d: &DeviceReading) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(c) = d.container {
        let hex: String = c.iter().map(|b| format!("{b:02x}")).collect();
        let ck = format!("container:{hex}");
        if ck != d.key {
            out.push(ck);
        }
    }
    for m in &d.macs {
        if let Some(norm) = super::bluetooth::normalize_mac(m) {
            let mk = format!("mac:{norm}");
            if mk != d.key && !out.contains(&mk) {
                out.push(mk);
            }
        }
    }
    if let Some(norm) = super::bluetooth::normalize_mac(&d.address) {
        let mk = format!("mac:{norm}");
        if mk != d.key && !out.contains(&mk) {
            out.push(mk);
        }
    }
    out
}

fn normalized_macs(d: &DeviceReading) -> Vec<String> {
    let mut out = Vec::new();
    for m in &d.macs {
        if let Some(norm) = super::bluetooth::normalize_mac(m) {
            if !out.contains(&norm) {
                out.push(norm);
            }
        }
    }
    if let Some(norm) = super::bluetooth::normalize_mac(&d.address) {
        if !out.contains(&norm) {
            out.push(norm);
        }
    }
    out
}

impl DeviceBatteryPace {
    fn reconcile_key(&mut self, d: &DeviceReading) {
        let mut aliases = alias_keys(d);
        let macs = normalized_macs(d);
        for mac in &macs {
            if let Some(prev_key) = self.mac_to_key.get(mac) {
                if prev_key != &d.key && !aliases.contains(prev_key) {
                    aliases.push(prev_key.clone());
                }
            }
        }
        for old in aliases {
            if let Some(old_samples) = self.series.remove(&old) {
                let target = self.series.entry(d.key.clone()).or_default();
                target.extend(old_samples);
                target.sort_by_key(|s| s.at);
                target.dedup_by(|a, b| a.at == b.at && a.percent == b.percent && a.charging == b.charging);
                if target.len() > MAX_SAMPLES {
                    let excess = target.len() - MAX_SAMPLES;
                    target.drain(0..excess);
                }
                self.dirty = true;
            }
            if let Some(old_rates) = self.rates.remove(&old) {
                let cur = self.rates.entry(d.key.clone()).or_default();
                cur.discharge = cur.discharge.or(old_rates.discharge);
                cur.charge = cur.charge.or(old_rates.charge);
                self.dirty = true;
            }
            if let Some(old_seen) = self.last_seen.remove(&old) {
                let cur = self.last_seen.entry(d.key.clone()).or_insert(old_seen);
                if old_seen > *cur {
                    *cur = old_seen;
                }
            }
            if let Some(old_edge) = self.edges.remove(&old) {
                self.edges.entry(d.key.clone()).or_insert(old_edge);
            }
            for v in self.mac_to_key.values_mut() {
                if v == &old {
                    *v = d.key.clone();
                }
            }
        }
        for mac in macs {
            self.mac_to_key.insert(mac, d.key.clone());
        }
    }

    pub fn clear(&mut self) {
        self.series.clear();
        self.rates.clear();
        self.last_seen.clear();
        self.edges.clear();
        self.mac_to_key.clear();
        self.dirty = false;
    }

    pub fn load(&mut self, json: Option<&str>, now_ms: i64) {
        self.clear();
        let Some(raw) = json.map(str::trim).filter(|s| !s.is_empty()) else {
            return;
        };
        let Ok(rows) = serde_json::from_str::<Vec<DeviceRow>>(raw) else {
            return;
        };
        for row in rows.into_iter().filter(|r| !r.key.is_empty()).take(256) {
            let mut list: Vec<Sample> = row.samples.into_iter().filter(|s| s.percent <= 100).take(MAX_SAMPLES).collect();
            list.sort_by_key(|s| s.at);
            trim_samples(&mut list, now_ms);
            if list.len() > MAX_SAMPLES {
                let excess = list.len() - MAX_SAMPLES;
                list.drain(0..excess);
            }
            let rates = Rates {
                discharge: valid_rate(row.discharge_rate),
                charge: valid_rate(row.charge_rate),
            };
            if !list.is_empty() {
                self.series.insert(row.key.clone(), list);
            }
            if rates.any() {
                self.rates.insert(row.key, rates);
            }
        }
        self.dirty = false;
    }

    pub fn observe(&mut self, readings: &[DeviceReading], now_ms: i64) {
        let mut seen = HashSet::new();
        for d in readings {
            if !d.connected {
                continue;
            }
            let Some(percent_raw) = d.battery else {
                continue;
            };
            self.reconcile_key(d);
            let charging = d.charging.unwrap_or(false);
            let percent = percent_raw.min(100);
            let key = d.key.clone();
            seen.insert(key.clone());

            let list = self.series.entry(key.clone()).or_default();
            if trim_samples(list, now_ms) {
                self.dirty = true;
            }

            let in_view = self
                .last_seen
                .get(&key)
                .is_some_and(|&prev| now_ms >= prev && now_ms - prev <= MAX_AWAY_MS);
            self.last_seen.insert(key.clone(), now_ms);

            match self.edges.get(&key).copied() {
                Some(edge) if in_view && edge.charging == charging => {
                    let ahead = if charging {
                        percent as i32 - edge.percent as i32
                    } else {
                        edge.percent as i32 - percent as i32
                    };
                    if ahead > 0 {
                        if let Some(from) = edge.at {
                            self.learn(&key, now_ms - from, ahead, charging);
                        }
                        self.edges.insert(
                            key.clone(),
                            Edge {
                                at: Some(now_ms),
                                percent,
                                charging,
                            },
                        );
                    } else if -ahead > REVERSE_SLACK_PERCENT {
                        self.edges.insert(
                            key.clone(),
                            Edge {
                                at: None,
                                percent,
                                charging,
                            },
                        );
                    }
                }
                _ => {
                    self.edges.insert(
                        key.clone(),
                        Edge {
                            at: None,
                            percent,
                            charging,
                        },
                    );
                }
            }

            let list = self.series.get_mut(&key).unwrap();
            if list.last().is_some_and(|last| last.percent == percent && last.charging == charging) {
                continue;
            }
            list.push(Sample {
                at: now_ms,
                percent,
                charging,
            });
            if list.len() > MAX_SAMPLES {
                let excess = list.len() - MAX_SAMPLES;
                list.drain(0..excess);
            }
            self.dirty = true;
        }

        self.last_seen.retain(|k, _| seen.contains(k));
        self.edges.retain(|k, _| seen.contains(k));
        let mut to_remove = Vec::new();
        for (k, list) in &mut self.series {
            if !seen.contains(k) {
                if trim_samples(list, now_ms) {
                    self.dirty = true;
                }
                if list.is_empty() {
                    to_remove.push(k.clone());
                }
            }
        }
        for k in to_remove {
            self.series.remove(&k);
            self.dirty = true;
        }
    }

    fn learn(&mut self, key: &str, span_ms: i64, moved: i32, charging: bool) {
        if moved <= 0 || span_ms < MIN_INTERVAL_MS {
            return;
        }
        let per_percent = (span_ms as f64 / 3_600_000.0) / moved as f64;
        let rates = self.rates.get(key).copied().unwrap_or_default();
        let learned = match rates.in_mode(charging) {
            Some(old) => 1.0 / old + RATE_WEIGHT * (per_percent - 1.0 / old),
            None => per_percent,
        };
        let next = 1.0 / learned;
        let updated = if charging {
            Rates { charge: Some(next), ..rates }
        } else {
            Rates { discharge: Some(next), ..rates }
        };
        self.rates.insert(key.to_owned(), updated);
        self.dirty = true;
    }

    pub fn estimate(&mut self, d: &DeviceReading, now_ms: i64) -> DeviceBatteryEstimate {
        if !d.connected {
            return DeviceBatteryEstimate::default();
        }
        let Some(percent_raw) = d.battery else {
            return DeviceBatteryEstimate::default();
        };
        self.reconcile_key(d);
        let charging = d.charging.unwrap_or(false);
        let percent = percent_raw.min(100);
        if (charging && percent >= 100) || (!charging && percent == 0) {
            return DeviceBatteryEstimate::default();
        }
        let mut est = if let Some(rate) = self.rates.get(&d.key).and_then(|r| r.in_mode(charging)) {
            from_rate(rate, charging, percent)
        } else {
            let Some(list) = self.series.get_mut(&d.key) else {
                return DeviceBatteryEstimate::default();
            };
            if trim_samples(list, now_ms) {
                self.dirty = true;
            }
            if list.is_empty() {
                return DeviceBatteryEstimate::default();
            }
            let mut mode = Vec::new();
            for s in list.iter().rev() {
                if s.charging != charging {
                    break;
                }
                mode.push(*s);
            }
            mode.reverse();
            let points = session_suffix(&mode, charging);
            let (kind, est) = try_slope(points, charging, percent);
            match kind {
                SlopeKind::Ready => est,
                SlopeKind::Unusable => return DeviceBatteryEstimate::default(),
                SlopeKind::Incomplete => holdover(&mode, points.len(), charging, percent).unwrap_or_default(),
            }
        };
        if d.charging.is_none() {
            est.time_to_full_mins = None;
        }
        est
    }

    pub fn serialize(&mut self) -> String {
        self.dirty = false;
        let mut keys: Vec<String> = self
            .series
            .keys()
            .chain(self.rates.keys())
            .cloned()
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        keys.sort();
        let rows: Vec<DeviceRow> = keys
            .into_iter()
            .map(|key| {
                let rates = self.rates.get(&key).copied().unwrap_or_default();
                let samples = self.series.get(&key).cloned().unwrap_or_default();
                DeviceRow {
                    key,
                    discharge_rate: rates.discharge,
                    charge_rate: rates.charge,
                    samples,
                }
            })
            .collect();
        serde_json::to_string_pretty(&rows).unwrap_or_else(|_| "[]".into())
    }
}

pub struct PaceStore {
    folder: PathBuf,
}

impl PaceStore {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn read(&self) -> Option<String> {
        let path = self.folder.join(PACE_FILE_NAME);
        std::fs::read_to_string(path).ok()
    }

    pub fn save(&self, pace: &mut DeviceBatteryPace) {
        if !pace.dirty {
            return;
        }
        let text = pace.serialize();
        if std::fs::create_dir_all(&self.folder).is_err() {
            return;
        }
        let path = self.folder.join(PACE_FILE_NAME);
        let tmp = self.folder.join(format!("{PACE_FILE_NAME}.tmp"));
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(key: &str, battery: Option<u8>, charging: Option<bool>) -> DeviceReading {
        DeviceReading {
            key: key.into(),
            id: key.into(),
            name: "Mouse".into(),
            categories: vec!["Input.Mouse".into()],
            address: "aa:bb:cc:dd:ee:ff".into(),
            macs: vec!["AABBCCDDEEFF".into()],
            container: None,
            connected: true,
            battery,
            charging,
            time_left_mins: None,
            time_to_full_mins: None,
            parts: Vec::new(),
            hardware: None,
        }
    }

    #[test]
    fn too_few_readings_or_short_span_returns_none() {
        let mut pace = DeviceBatteryPace::default();
        let d0 = reading("m1", Some(80), Some(false));
        pace.observe(&[d0.clone()], 0);
        assert_eq!(pace.estimate(&d0, 0), DeviceBatteryEstimate::default());

        // Only 2 minutes elapsed (< 5m MinDischargeSpan) -> still None.
        let d1 = reading("m1", Some(78), Some(false));
        pace.observe(&[d1.clone()], 2 * 60_000);
        assert_eq!(pace.estimate(&d1, 2 * 60_000), DeviceBatteryEstimate::default());
    }

    #[test]
    fn steady_discharge_and_charging_series_estimate_time_left_and_full() {
        let mut pace = DeviceBatteryPace::default();
        // 10% drop in 30 minutes = 20%/hr -> at 60%, ~180 mins left.
        let r0 = reading("m1", Some(70), Some(false));
        pace.observe(&[r0], 0);
        let r1 = reading("m1", Some(60), Some(false));
        pace.observe(&[r1.clone()], 30 * 60_000);
        let est = pace.estimate(&r1, 30 * 60_000);
        assert_eq!(est.time_left_mins, Some(180));
        assert_eq!(est.time_to_full_mins, None);

        // Switch to charging: 10% gain in 12 minutes = 50%/hr -> at 70%, ~36 mins to full.
        let c0 = reading("m1", Some(60), Some(true));
        pace.observe(&[c0], 31 * 60_000);
        let c1 = reading("m1", Some(70), Some(true));
        pace.observe(&[c1.clone()], 43 * 60_000);
        let cest = pace.estimate(&c1, 43 * 60_000);
        assert_eq!(cest.time_left_mins, None);
        assert_eq!(cest.time_to_full_mins, Some(36));
    }

    #[test]
    fn continuous_ticks_learn_ema_rate_while_gaps_do_not_teach() {
        let mut pace = DeviceBatteryPace::default();
        // Continuous ticks every 1 minute from 90% -> 89% (initial edge) -> 88% (teaches 1%/3m = 20%/hr).
        pace.observe(&[reading("m1", Some(90), Some(false))], 0);
        pace.observe(&[reading("m1", Some(89), Some(false))], 60_000);
        pace.observe(&[reading("m1", Some(89), Some(false))], 2 * 60_000);
        pace.observe(&[reading("m1", Some(89), Some(false))], 3 * 60_000);
        let r_learn = reading("m1", Some(88), Some(false));
        pace.observe(&[r_learn.clone()], 4 * 60_000);
        assert!(pace.rates.get("m1").and_then(|r| r.discharge).is_some());
        let est = pace.estimate(&r_learn, 4 * 60_000);
        assert!(est.time_left_mins.is_some());

        // Gap > MAX_AWAY_MS (7 minutes away) must not learn a rate on another device.
        let mut gapped = DeviceBatteryPace::default();
        gapped.observe(&[reading("m2", Some(90), Some(false))], 0);
        gapped.observe(&[reading("m2", Some(89), Some(false))], 60_000);
        // 7 minute gap before 88%
        gapped.observe(&[reading("m2", Some(88), Some(false))], 8 * 60_000);
        assert!(gapped.rates.get("m2").and_then(|r| r.discharge).is_none());
    }

    #[test]
    fn serialize_and_load_round_trip_and_handle_corrupt_json() {
        let mut pace = DeviceBatteryPace::default();
        pace.observe(&[reading("m1", Some(80), Some(false))], 1_000_000);
        pace.observe(&[reading("m1", Some(70), Some(false))], 1_000_000 + 30 * 60_000);
        let json = pace.serialize();
        assert!(!pace.dirty);

        let mut loaded = DeviceBatteryPace::default();
        loaded.load(Some(&json), 1_000_000 + 31 * 60_000);
        let est = loaded.estimate(&reading("m1", Some(70), Some(false)), 1_000_000 + 31 * 60_000);
        assert_eq!(est.time_left_mins, Some(210));

        loaded.load(Some("{not valid json"), 1_000_000);
        assert_eq!(loaded.estimate(&reading("m1", Some(70), Some(false)), 1_000_000), DeviceBatteryEstimate::default());
    }

    #[test]
    fn unknown_charging_state_still_learns_discharge_and_estimates_time_left() {
        let mut pace = DeviceBatteryPace::default();
        let d0 = reading("m-unk", Some(80), None);
        let d1 = reading("m-unk", Some(70), None);
        pace.observe(&[d0], 0);
        pace.observe(&[d1.clone()], 30 * 60_000);
        let est = pace.estimate(&d1, 30 * 60_000);
        assert_eq!(est.time_left_mins, Some(210));
        assert_eq!(est.time_to_full_mins, None);
    }

    #[test]
    fn polling_at_122_seconds_keeps_continuous_learning() {
        let mut pace = DeviceBatteryPace::default();
        pace.observe(&[reading("m-poll", Some(90), Some(false))], 0);
        pace.observe(&[reading("m-poll", Some(89), Some(false))], 122_000);
        pace.observe(&[reading("m-poll", Some(88), Some(false))], 244_000);
        assert!(pace.rates.get("m-poll").and_then(|r| r.discharge).is_some());
    }

    #[test]
    fn identity_migration_between_mac_and_container_preserves_history() {
        let mut pace = DeviceBatteryPace::default();
        let mut classic = reading("mac:AABBCCDDEEFF", Some(80), Some(false));
        classic.macs = vec!["AABBCCDDEEFF".into()];
        pace.observe(&[classic], 0);
        let mut classic2 = reading("mac:AABBCCDDEEFF", Some(70), Some(false));
        classic2.macs = vec!["AABBCCDDEEFF".into()];
        pace.observe(&[classic2], 30 * 60_000);

        let mut ble = reading("container:00000000000000000000000000000001", Some(68), Some(false));
        ble.container = Some([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        ble.macs = vec!["AABBCCDDEEFF".into()];
        pace.observe(&[ble.clone()], 32 * 60_000);
        let est = pace.estimate(&ble, 32 * 60_000);
        assert!(est.time_left_mins.is_some());
        assert!(!pace.series.contains_key("mac:AABBCCDDEEFF"));

        // Switch back Container -> MAC (even when the new reading has container: None).
        let mut back_mac = reading("mac:AABBCCDDEEFF", Some(66), Some(false));
        back_mac.container = None;
        back_mac.macs = vec!["AABBCCDDEEFF".into()];
        pace.observe(&[back_mac.clone()], 34 * 60_000);
        let back_est = pace.estimate(&back_mac, 34 * 60_000);
        assert!(back_est.time_left_mins.is_some());
        assert!(!pace.series.contains_key("container:00000000000000000000000000000001"));
    }
}
