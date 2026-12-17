//! Coexistence with other notch apps (Crest and known forks).
//!
//! While another notch app's process runs, Ridge controls none of the five Windows-changing features:
//! taskbar replacement, volume/brightness indicator hiding, banner hiding, notification sound muting,
//! and Win+number keys. Before every change, Ridge writes a restore record (`coexistence-restore.json`
//! in Ridge's own data folder) with Windows' values from before the change and the values Ridge set.
//! On hand-over, exit, crash recovery, or uninstall, Ridge restores only values that still equal what
//! Ridge last set, leaves externally changed values alone, and clears each resolved value one by one
//! while keeping unresolved values for the next try without ever overwriting an unresolved original.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use windows::Win32::System::ProcessStatus::EnumProcesses;

const OTHER_NOTCH_APPS: &[&str] = &["crest.exe"];
const POLL_INTERVAL: Duration = Duration::from_millis(1000);

static PAUSED: AtomicBool = AtomicBool::new(false);
static RECORD_LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn is_other_notch_app(exe_or_path: &str) -> bool {
    let name = exe_or_path.rsplit(['\\', '/']).next().unwrap_or(exe_or_path);
    OTHER_NOTCH_APPS.iter().any(|known| name.eq_ignore_ascii_case(known))
}

pub(crate) fn other_app_running() -> bool {
    let mut cap = 1024usize;
    let mut pids: Vec<u32>;
    let mut count;
    loop {
        pids = vec![0u32; cap];
        let mut needed = 0u32;
        let bytes = (pids.len() * std::mem::size_of::<u32>()) as u32;
        if unsafe { EnumProcesses(pids.as_mut_ptr(), bytes, &mut needed) }.is_err() {
            return false;
        }
        count = (needed as usize) / std::mem::size_of::<u32>();
        if count < cap || cap >= 16384 {
            break;
        }
        cap *= 2;
    }
    let self_pid = std::process::id();
    pids[..count.min(pids.len())]
        .iter()
        .copied()
        .filter(|&pid| pid != 0 && pid != self_pid)
        .any(|pid| crate::mixer::process_path(pid).is_some_and(|p| is_other_notch_app(&p)))
}

pub(crate) fn is_paused() -> bool {
    PAUSED.load(Ordering::SeqCst)
}

#[tauri::command]
pub fn coexistence_paused() -> bool {
    is_paused()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueEntry<T> {
    pub original: T,
    pub set_by_ridge: T,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WinKeysEntry {
    pub original: Option<String>,
    pub set_by_ridge: String,
    pub added_chars: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreRecord {
    pub taskbar_autohide: Option<ValueEntry<bool>>,
    pub taskbar_hidden: Option<ValueEntry<bool>>,
    pub osd_hidden: Option<ValueEntry<bool>>,
    pub banners: BTreeMap<String, ValueEntry<Option<u32>>>,
    pub sounds: BTreeMap<String, ValueEntry<Option<String>>>,
    pub win_keys: Option<WinKeysEntry>,
}

impl RestoreRecord {
    pub fn is_empty(&self) -> bool {
        self.taskbar_autohide.is_none()
            && self.taskbar_hidden.is_none()
            && self.osd_hidden.is_none()
            && self.banners.is_empty()
            && self.sounds.is_empty()
            && self.win_keys.is_none()
    }

    pub fn load(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if self.is_empty() {
            return match fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            };
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        crate::write_atomic(path, &bytes)
    }

    /// Records `(original, set_by_ridge)` without overwriting an unresolved `original`.
    pub fn record_entry<T>(slot: &mut Option<ValueEntry<T>>, original: T, set_by_ridge: T) {
        match slot {
            Some(existing) => existing.set_by_ridge = set_by_ridge,
            None => *slot = Some(ValueEntry { original, set_by_ridge }),
        }
    }

    /// Records a per-app banner/sound change without overwriting an unresolved `original`.
    pub fn record_map_entry<T>(map: &mut BTreeMap<String, ValueEntry<T>>, app: &str, original: T, set_by_ridge: T) {
        match map.get_mut(app) {
            Some(existing) => existing.set_by_ridge = set_by_ridge,
            None => {
                map.insert(app.to_string(), ValueEntry { original, set_by_ridge });
            }
        }
    }

    /// Records `DisabledHotkeys` change without overwriting an unresolved `original`.
    pub fn record_win_keys(&mut self, original: Option<String>, set_by_ridge: String, added_chars: String) {
        match &mut self.win_keys {
            Some(existing) => {
                existing.set_by_ridge = set_by_ridge;
                for c in added_chars.chars() {
                    if !existing.added_chars.contains(c) {
                        existing.added_chars.push(c);
                    }
                }
            }
            None => {
                self.win_keys = Some(WinKeysEntry { original, set_by_ridge, added_chars });
            }
        }
    }
}

pub(crate) fn record_path() -> Option<PathBuf> {
    crate::taskbar::explorer::record_path().map(|p| p.with_file_name("coexistence-restore.json"))
}

fn update_live_record(f: impl FnOnce(&mut RestoreRecord)) {
    let _guard = RECORD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(path) = record_path() else { return };
    let mut record = RestoreRecord::load(&path);
    f(&mut record);
    let _ = record.save(&path);
}

pub(crate) fn record_taskbar_autohide(original: bool, set_by_ridge: bool) {
    update_live_record(|r| RestoreRecord::record_entry(&mut r.taskbar_autohide, original, set_by_ridge));
}

pub(crate) fn clear_taskbar_autohide() {
    update_live_record(|r| r.taskbar_autohide = None);
}

pub(crate) fn record_taskbar_hidden(original: bool, set_by_ridge: bool) {
    update_live_record(|r| RestoreRecord::record_entry(&mut r.taskbar_hidden, original, set_by_ridge));
}

pub(crate) fn clear_taskbar_hidden() {
    update_live_record(|r| r.taskbar_hidden = None);
}

pub(crate) fn record_osd_hidden(original: bool, set_by_ridge: bool) {
    update_live_record(|r| RestoreRecord::record_entry(&mut r.osd_hidden, original, set_by_ridge));
}

pub(crate) fn clear_osd_hidden() {
    update_live_record(|r| r.osd_hidden = None);
}

pub(crate) fn record_banner(app: &str, original: Option<u32>, set_by_ridge: Option<u32>) {
    update_live_record(|r| RestoreRecord::record_map_entry(&mut r.banners, app, original, set_by_ridge));
}

pub(crate) fn clear_banner(app: &str) {
    update_live_record(|r| {
        r.banners.remove(app);
    });
}

pub(crate) fn record_sound(app: &str, original: Option<String>, set_by_ridge: Option<String>) {
    update_live_record(|r| RestoreRecord::record_map_entry(&mut r.sounds, app, original, set_by_ridge));
}

pub(crate) fn clear_sound(app: &str) {
    update_live_record(|r| {
        r.sounds.remove(app);
    });
}

pub(crate) fn record_win_keys(original: Option<String>, set_by_ridge: String, added_chars: String) {
    update_live_record(|r| r.record_win_keys(original, set_by_ridge, added_chars));
}

pub(crate) fn clear_win_keys() {
    update_live_record(|r| r.win_keys = None);
}

/// Starts the coexistence watcher and evaluates initial pause state immediately.
pub(crate) fn init_and_watch(app: AppHandle) {
    let initial = other_app_running();
    PAUSED.store(initial, Ordering::SeqCst);
    thread::spawn(move || {
        let mut last = initial;
        loop {
            thread::sleep(POLL_INTERVAL);
            let now = other_app_running();
            if now != last {
                last = now;
                PAUSED.store(now, Ordering::SeqCst);
                if now {
                    hand_over(&app);
                }
                let _ = app.emit("coexistence://paused", now);
            }
        }
    });
}

/// Hands all five Windows-changing features back at once without restarting Explorer.
fn hand_over(app: &AppHandle) {
    crate::taskbar::bar::pause_for_coexistence(app);
    crate::taskbar::keys::pause_for_coexistence(app);
    crate::osd::set(false, false);
    crate::banners::restore();
}

// ---------- Testable coexistence seam ----------

pub trait ProcessProbe {
    fn other_notch_running(&self) -> bool;
}

pub trait WindowsBackend {
    fn get_taskbar_autohide(&self) -> Result<bool, String>;
    fn set_taskbar_autohide(&mut self, on: bool) -> Result<(), String>;
    fn get_taskbar_hidden(&self) -> Result<bool, String>;
    fn set_taskbar_hidden(&mut self, hidden: bool) -> Result<(), String>;
    fn get_osd_hidden(&self) -> Result<bool, String>;
    fn set_osd_hidden(&mut self, hidden: bool) -> Result<(), String>;
    fn get_banner(&self, app: &str) -> Result<Option<u32>, String>;
    fn set_banner(&mut self, app: &str, value: Option<u32>) -> Result<(), String>;
    fn get_sound(&self, app: &str) -> Result<Option<String>, String>;
    fn set_sound(&mut self, app: &str, value: Option<String>) -> Result<(), String>;
    fn get_disabled_hotkeys(&self) -> Result<Option<String>, String>;
    fn set_disabled_hotkeys(&mut self, value: Option<String>) -> Result<(), String>;
    fn restart_explorer(&mut self) -> bool;
}

#[derive(Clone, Debug, Default)]
pub struct WantedFeatures {
    pub taskbar: bool,
    pub osd: bool,
    pub hide_banners: Vec<String>,
    pub mute_sounds: Vec<String>,
    pub win_keys: bool,
}

#[derive(Debug)]
pub struct CoexistenceController {
    pub record: RestoreRecord,
    pub paused: bool,
    pub record_path: Option<PathBuf>,
}

const WIN_KEYS_CHARS: &str = "1234567890TB";

impl CoexistenceController {
    pub fn new(record_path: Option<PathBuf>) -> Self {
        let record = record_path.as_deref().map(RestoreRecord::load).unwrap_or_default();
        Self { record, paused: false, record_path }
    }

    fn persist(&self) {
        if let Some(path) = &self.record_path {
            let _ = self.record.save(path);
        }
    }

    fn restore_slot<T: PartialEq + Clone, W: ?Sized>(
        slot: &mut Option<ValueEntry<T>>,
        win: &mut W,
        read: impl FnOnce(&W) -> Result<T, String>,
        write: impl FnOnce(&mut W, T) -> Result<(), String>,
    ) {
        let Some(entry) = slot.clone() else { return };
        let Ok(current) = read(win) else { return };
        if current != entry.set_by_ridge {
            *slot = None;
            return;
        }
        if write(win, entry.original).is_ok() {
            *slot = None;
        }
    }

    fn restore_banners(&mut self, win: &mut impl WindowsBackend, keep_apps: &[String]) {
        let keys: Vec<String> = self
            .record
            .banners
            .keys()
            .filter(|k| !keep_apps.iter().any(|a| a.eq_ignore_ascii_case(k)))
            .cloned()
            .collect();
        for app in keys {
            let Some(entry) = self.record.banners.get(&app).cloned() else { continue };
            let Ok(current) = win.get_banner(&app) else { continue };
            if current != entry.set_by_ridge {
                self.record.banners.remove(&app);
                continue;
            }
            if win.set_banner(&app, entry.original).is_ok() {
                self.record.banners.remove(&app);
            }
        }
    }

    fn restore_sounds(&mut self, win: &mut impl WindowsBackend, keep_apps: &[String]) {
        let keys: Vec<String> = self
            .record
            .sounds
            .keys()
            .filter(|k| !keep_apps.iter().any(|a| a.eq_ignore_ascii_case(k)))
            .cloned()
            .collect();
        for app in keys {
            let Some(entry) = self.record.sounds.get(&app).cloned() else { continue };
            let Ok(current) = win.get_sound(&app) else { continue };
            if current != entry.set_by_ridge {
                self.record.sounds.remove(&app);
                continue;
            }
            if win.set_sound(&app, entry.original).is_ok() {
                self.record.sounds.remove(&app);
            }
        }
    }

    fn restore_win_keys(&mut self, win: &mut impl WindowsBackend, allow_explorer_restart: bool) {
        let Some(entry) = self.record.win_keys.clone() else { return };
        let Ok(current) = win.get_disabled_hotkeys() else { return };
        let mut changed = false;
        let write_result = if current.as_deref() == Some(entry.set_by_ridge.as_str()) {
            changed = true;
            win.set_disabled_hotkeys(entry.original)
        } else if let Some(cur) = current {
            let has_ours = entry.added_chars.chars().any(|c| cur.contains(c));
            if has_ours {
                let rest: String = cur.chars().filter(|c| !entry.added_chars.contains(*c)).collect();
                let next = if entry.original.is_some() || !rest.is_empty() { Some(rest) } else { None };
                changed = true;
                win.set_disabled_hotkeys(next)
            } else {
                Ok(())
            }
        } else {
            Ok(())
        };
        if write_result.is_ok() {
            self.record.win_keys = None;
            if allow_explorer_restart && changed {
                win.restart_explorer();
            }
        }
    }

    pub fn restore_all(&mut self, win: &mut impl WindowsBackend, allow_explorer_restart: bool) {
        Self::restore_slot(
            &mut self.record.taskbar_hidden,
            win,
            |w| w.get_taskbar_hidden(),
            |w, v| w.set_taskbar_hidden(v),
        );
        Self::restore_slot(
            &mut self.record.taskbar_autohide,
            win,
            |w| w.get_taskbar_autohide(),
            |w, v| w.set_taskbar_autohide(v),
        );
        Self::restore_slot(
            &mut self.record.osd_hidden,
            win,
            |w| w.get_osd_hidden(),
            |w, v| w.set_osd_hidden(v),
        );
        self.restore_banners(win, &[]);
        self.restore_sounds(win, &[]);
        self.restore_win_keys(win, allow_explorer_restart);
        self.persist();
    }

    pub fn restore_on_start(&mut self, win: &mut impl WindowsBackend) {
        if let Some(path) = &self.record_path {
            self.record = RestoreRecord::load(path);
        }
        self.restore_all(win, false);
    }

    pub fn restore_on_exit(&mut self, win: &mut impl WindowsBackend, allow_explorer_restart: bool) {
        self.restore_all(win, allow_explorer_restart);
    }

    pub fn sync(&mut self, wanted: &WantedFeatures, probe: &impl ProcessProbe, win: &mut impl WindowsBackend) {
        let other = probe.other_notch_running();
        self.paused = other;
        if other {
            // Never restart Explorer on hand-over while another notch app runs.
            self.restore_all(win, false);
            return;
        }

        if wanted.taskbar {
            if let Ok(orig_hide) = win.get_taskbar_autohide() {
                RestoreRecord::record_entry(&mut self.record.taskbar_autohide, orig_hide, true);
                self.persist();
                let _ = win.set_taskbar_autohide(true);
            }
            if let Ok(orig_hidden) = win.get_taskbar_hidden() {
                RestoreRecord::record_entry(&mut self.record.taskbar_hidden, orig_hidden, true);
                self.persist();
                let _ = win.set_taskbar_hidden(true);
            }
        } else {
            Self::restore_slot(
                &mut self.record.taskbar_hidden,
                win,
                |w| w.get_taskbar_hidden(),
                |w, v| w.set_taskbar_hidden(v),
            );
            Self::restore_slot(
                &mut self.record.taskbar_autohide,
                win,
                |w| w.get_taskbar_autohide(),
                |w, v| w.set_taskbar_autohide(v),
            );
            self.persist();
        }

        if wanted.osd {
            if let Ok(orig_osd) = win.get_osd_hidden() {
                RestoreRecord::record_entry(&mut self.record.osd_hidden, orig_osd, true);
                self.persist();
                let _ = win.set_osd_hidden(true);
            }
        } else {
            Self::restore_slot(
                &mut self.record.osd_hidden,
                win,
                |w| w.get_osd_hidden(),
                |w, v| w.set_osd_hidden(v),
            );
            self.persist();
        }

        self.restore_banners(win, &wanted.hide_banners);
        for app in &wanted.hide_banners {
            if let Ok(cur) = win.get_banner(app) {
                // Only claim Windows' default (None or Some(1)); never claim another app's or user's off state.
                if cur != Some(0) {
                    RestoreRecord::record_map_entry(&mut self.record.banners, app, cur, Some(0));
                    self.persist();
                    let _ = win.set_banner(app, Some(0));
                }
            }
        }
        self.persist();

        self.restore_sounds(win, &wanted.mute_sounds);
        for app in &wanted.mute_sounds {
            if let Ok(cur) = win.get_sound(app) {
                // Only claim Windows' default (None); never claim user silence or custom sound.
                if cur.is_none() {
                    RestoreRecord::record_map_entry(&mut self.record.sounds, app, cur, Some(String::new()));
                    self.persist();
                    let _ = win.set_sound(app, Some(String::new()));
                }
            }
        }
        self.persist();

        if wanted.win_keys {
            if let Ok(cur) = win.get_disabled_hotkeys() {
                let base = cur.as_deref().unwrap_or("");
                let added: String = WIN_KEYS_CHARS.chars().filter(|c| !base.contains(*c)).collect();
                let next = format!("{base}{added}");
                self.record.record_win_keys(cur, next.clone(), added);
                self.persist();
                let _ = win.set_disabled_hotkeys(Some(next));
            }
        } else {
            self.restore_win_keys(win, true);
            self.persist();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct FakeProbe {
        running: Cell<bool>,
    }

    impl FakeProbe {
        fn new(running: bool) -> Self {
            Self { running: Cell::new(running) }
        }
    }

    impl ProcessProbe for FakeProbe {
        fn other_notch_running(&self) -> bool {
            self.running.get()
        }
    }

    #[derive(Default)]
    struct FakeWindows {
        taskbar_autohide: bool,
        taskbar_hidden: bool,
        osd_hidden: bool,
        banners: BTreeMap<String, Option<u32>>,
        sounds: BTreeMap<String, Option<String>>,
        disabled_hotkeys: Option<String>,
        explorer_restarts: usize,
        fail_read_autohide: bool,
        fail_write_autohide: bool,
        fail_write_banner: BTreeMap<String, bool>,
        fail_write_hotkeys: bool,
        crest_markers: BTreeMap<String, String>,
    }

    impl WindowsBackend for FakeWindows {
        fn get_taskbar_autohide(&self) -> Result<bool, String> {
            if self.fail_read_autohide { Err("explorer-down".into()) } else { Ok(self.taskbar_autohide) }
        }
        fn set_taskbar_autohide(&mut self, on: bool) -> Result<(), String> {
            if self.fail_write_autohide { Err("refused".into()) } else { self.taskbar_autohide = on; Ok(()) }
        }
        fn get_taskbar_hidden(&self) -> Result<bool, String> {
            Ok(self.taskbar_hidden)
        }
        fn set_taskbar_hidden(&mut self, hidden: bool) -> Result<(), String> {
            self.taskbar_hidden = hidden;
            Ok(())
        }
        fn get_osd_hidden(&self) -> Result<bool, String> {
            Ok(self.osd_hidden)
        }
        fn set_osd_hidden(&mut self, hidden: bool) -> Result<(), String> {
            self.osd_hidden = hidden;
            Ok(())
        }
        fn get_banner(&self, app: &str) -> Result<Option<u32>, String> {
            Ok(self.banners.get(app).cloned().unwrap_or(None))
        }
        fn set_banner(&mut self, app: &str, value: Option<u32>) -> Result<(), String> {
            if self.fail_write_banner.get(app).copied().unwrap_or(false) {
                return Err("access-denied".into());
            }
            match value {
                Some(v) => {
                    self.banners.insert(app.to_string(), Some(v));
                }
                None => {
                    self.banners.remove(app);
                }
            }
            Ok(())
        }
        fn get_sound(&self, app: &str) -> Result<Option<String>, String> {
            Ok(self.sounds.get(app).cloned().unwrap_or(None))
        }
        fn set_sound(&mut self, app: &str, value: Option<String>) -> Result<(), String> {
            match value {
                Some(v) => {
                    self.sounds.insert(app.to_string(), Some(v));
                }
                None => {
                    self.sounds.remove(app);
                }
            }
            Ok(())
        }
        fn get_disabled_hotkeys(&self) -> Result<Option<String>, String> {
            Ok(self.disabled_hotkeys.clone())
        }
        fn set_disabled_hotkeys(&mut self, value: Option<String>) -> Result<(), String> {
            if self.fail_write_hotkeys {
                return Err("reg-denied".into());
            }
            self.disabled_hotkeys = value;
            Ok(())
        }
        fn restart_explorer(&mut self) -> bool {
            self.explorer_restarts += 1;
            true
        }
    }

    fn all_wanted() -> WantedFeatures {
        WantedFeatures {
            taskbar: true,
            osd: true,
            hide_banners: vec!["App.One".into()],
            mute_sounds: vec!["App.One".into()],
            win_keys: true,
        }
    }

    #[test]
    fn process_matching_detects_crest_and_ignores_ridge() {
        assert!(is_other_notch_app(r"C:\Program Files\Crest\Crest.exe"));
        assert!(is_other_notch_app("crest.exe"));
        assert!(!is_other_notch_app(r"C:\Program Files\Ridge\ridge.exe"));
        assert!(!is_other_notch_app("explorer.exe"));
    }

    #[test]
    fn pauses_all_five_features_when_other_app_runs() {
        let probe = FakeProbe::new(true);
        let mut win = FakeWindows::default();
        let mut ctrl = CoexistenceController::new(None);
        let wanted = all_wanted();

        ctrl.sync(&wanted, &probe, &mut win);
        assert!(ctrl.paused);
        assert!(!win.taskbar_autohide);
        assert!(!win.taskbar_hidden);
        assert!(!win.osd_hidden);
        assert_eq!(win.get_banner("App.One").unwrap(), None);
        assert_eq!(win.get_sound("App.One").unwrap(), None);
        assert_eq!(win.disabled_hotkeys, None);
        assert!(ctrl.record.is_empty());
        assert_eq!(win.explorer_restarts, 0);
    }

    #[test]
    fn hand_over_restores_all_five_without_restarting_explorer_and_clears_record() {
        let probe = FakeProbe::new(false);
        let mut win = FakeWindows::default();
        let mut ctrl = CoexistenceController::new(None);
        let wanted = all_wanted();

        ctrl.sync(&wanted, &probe, &mut win);
        assert!(!ctrl.paused);
        assert!(win.taskbar_autohide);
        assert!(win.taskbar_hidden);
        assert!(win.osd_hidden);
        assert_eq!(win.get_banner("App.One").unwrap(), Some(0));
        assert_eq!(win.get_sound("App.One").unwrap(), Some(String::new()));
        assert_eq!(win.disabled_hotkeys.as_deref(), Some(WIN_KEYS_CHARS));
        assert!(!ctrl.record.is_empty());

        // Crest starts -> Ridge hands over all five, without restarting Explorer.
        probe.running.set(true);
        ctrl.sync(&wanted, &probe, &mut win);
        assert!(ctrl.paused);
        assert!(!win.taskbar_autohide);
        assert!(!win.taskbar_hidden);
        assert!(!win.osd_hidden);
        assert_eq!(win.get_banner("App.One").unwrap(), None);
        assert_eq!(win.get_sound("App.One").unwrap(), None);
        assert_eq!(win.disabled_hotkeys, None);
        assert_eq!(win.explorer_restarts, 0);
        assert!(ctrl.record.is_empty());
    }

    #[test]
    fn take_back_when_other_app_exits_records_windows_values_afresh() {
        let probe = FakeProbe::new(true);
        let mut win = FakeWindows::default();
        let mut ctrl = CoexistenceController::new(None);
        let wanted = all_wanted();

        ctrl.sync(&wanted, &probe, &mut win);
        assert!(ctrl.paused);

        // User enabled auto-hide while Crest was running; Crest exits -> Ridge records true afresh.
        win.taskbar_autohide = true;
        probe.running.set(false);
        ctrl.sync(&wanted, &probe, &mut win);
        assert!(!ctrl.paused);
        assert_eq!(ctrl.record.taskbar_autohide, Some(ValueEntry { original: true, set_by_ridge: true }));

        // Turning Ridge's taskbar off restores user's auto-hide = true.
        ctrl.sync(&WantedFeatures::default(), &probe, &mut win);
        assert!(win.taskbar_autohide);
        assert!(ctrl.record.is_empty());
    }

    #[test]
    fn restore_leaves_externally_changed_values_alone_and_clears_them() {
        let probe = FakeProbe::new(false);
        let mut win = FakeWindows::default();
        let mut ctrl = CoexistenceController::new(None);
        ctrl.sync(&all_wanted(), &probe, &mut win);

        // Someone else changed banner to 1 and added 'Z' to DisabledHotkeys.
        win.banners.insert("App.One".into(), Some(1));
        win.disabled_hotkeys = Some(format!("{WIN_KEYS_CHARS}Z"));

        probe.running.set(true);
        ctrl.sync(&all_wanted(), &probe, &mut win);

        // Banner left at 1 (not overwritten), 'Z' kept in DisabledHotkeys, record cleared.
        assert_eq!(win.get_banner("App.One").unwrap(), Some(1));
        assert_eq!(win.disabled_hotkeys.as_deref(), Some("Z"));
        assert!(ctrl.record.is_empty());
    }

    #[test]
    fn failed_and_partial_restore_keeps_unresolved_values_and_clears_resolved_ones() {
        let probe = FakeProbe::new(false);
        let mut win = FakeWindows::default();
        let mut ctrl = CoexistenceController::new(None);
        ctrl.sync(&all_wanted(), &probe, &mut win);

        // Explorer refuses autohide write and registry denies App.One banner write; other values succeed.
        win.fail_write_autohide = true;
        win.fail_write_banner.insert("App.One".into(), true);

        probe.running.set(true);
        ctrl.sync(&all_wanted(), &probe, &mut win);

        assert!(!win.taskbar_hidden);
        assert!(!win.osd_hidden);
        assert_eq!(win.get_sound("App.One").unwrap(), None);
        assert_eq!(win.disabled_hotkeys, None);
        assert!(ctrl.record.taskbar_hidden.is_none());
        assert!(ctrl.record.osd_hidden.is_none());
        assert!(ctrl.record.sounds.is_empty());
        assert!(ctrl.record.win_keys.is_none());
        // Unresolved entries remain in the record.
        assert!(ctrl.record.taskbar_autohide.is_some());
        assert!(ctrl.record.banners.contains_key("App.One"));

        // On next try once Explorer/registry recover, unresolved entries restore and clear.
        win.fail_write_autohide = false;
        win.fail_write_banner.clear();
        ctrl.sync(&all_wanted(), &probe, &mut win);
        assert!(!win.taskbar_autohide);
        assert_eq!(win.get_banner("App.One").unwrap(), None);
        assert!(ctrl.record.is_empty());
    }

    #[test]
    fn take_back_never_overwrites_unresolved_original_and_later_restore_returns_true_original() {
        let probe = FakeProbe::new(false);
        let mut win = FakeWindows::default();
        win.taskbar_autohide = false; // True original before Ridge first touched it.
        let mut ctrl = CoexistenceController::new(None);
        ctrl.sync(&all_wanted(), &probe, &mut win);

        // Hand-over fails to restore autohide (stays true in Windows).
        win.fail_write_autohide = true;
        probe.running.set(true);
        ctrl.sync(&all_wanted(), &probe, &mut win);
        assert!(win.taskbar_autohide);
        assert_eq!(ctrl.record.taskbar_autohide, Some(ValueEntry { original: false, set_by_ridge: true }));

        // Other app exits; Ridge takes taskbar again while Windows still has autohide = true.
        win.fail_write_autohide = false;
        probe.running.set(false);
        ctrl.sync(&all_wanted(), &probe, &mut win);
        // Must preserve original: false!
        assert_eq!(ctrl.record.taskbar_autohide, Some(ValueEntry { original: false, set_by_ridge: true }));

        // Later restore returns to false!
        ctrl.sync(&WantedFeatures::default(), &probe, &mut win);
        assert!(!win.taskbar_autohide);
        assert!(ctrl.record.is_empty());
    }

    #[test]
    fn ridge_crash_restores_persisted_record_at_next_start_or_uninstall() {
        let dir = std::env::temp_dir().join(format!("ridge-coexist-crash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("coexistence-restore.json");
        let probe = FakeProbe::new(false);
        let mut win = FakeWindows::default();

        {
            let mut ctrl = CoexistenceController::new(Some(path.clone()));
            ctrl.sync(&all_wanted(), &probe, &mut win);
            assert!(path.exists());
            // Ridge "crashes" here without calling restore_on_exit.
        }

        let mut recovered = CoexistenceController::new(Some(path.clone()));
        recovered.restore_on_start(&mut win);
        assert!(!win.taskbar_autohide);
        assert!(!win.taskbar_hidden);
        assert!(!win.osd_hidden);
        assert_eq!(win.get_banner("App.One").unwrap(), None);
        assert_eq!(win.get_sound("App.One").unwrap(), None);
        assert_eq!(win.disabled_hotkeys, None);
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn other_app_crash_never_claims_or_clears_other_apps_markers_or_records() {
        let probe = FakeProbe::new(false);
        let mut win = FakeWindows::default();
        // Simulate Crest having crashed while holding App.Crest banner & marker.
        win.banners.insert("App.Crest".into(), Some(0));
        win.crest_markers.insert("App.Crest".into(), "CrestHidBanner".into());
        win.banners.insert("App.Ridge".into(), None);

        let mut ctrl = CoexistenceController::new(None);
        let wanted = WantedFeatures {
            hide_banners: vec!["App.Crest".into(), "App.Ridge".into()],
            ..Default::default()
        };
        ctrl.sync(&wanted, &probe, &mut win);

        // Ridge claims only App.Ridge, never App.Crest, and never clears Crest's marker.
        assert!(!ctrl.record.banners.contains_key("App.Crest"));
        assert!(ctrl.record.banners.contains_key("App.Ridge"));
        assert_eq!(win.crest_markers.get("App.Crest").map(String::as_str), Some("CrestHidBanner"));

        // When Ridge exits, App.Ridge is restored, while App.Crest stays untouched for Crest's guard/next start.
        ctrl.restore_on_exit(&mut win, true);
        assert_eq!(win.get_banner("App.Ridge").unwrap(), None);
        assert_eq!(win.get_banner("App.Crest").unwrap(), Some(0));
        assert_eq!(win.crest_markers.get("App.Crest").map(String::as_str), Some("CrestHidBanner"));
    }

    #[test]
    fn closing_in_every_order_and_usable_taskbar_when_other_app_taskbar_is_off() {
        let probe = FakeProbe::new(false);
        let mut win = FakeWindows::default();
        let mut ctrl = CoexistenceController::new(None);
        let wanted = all_wanted();

        // Order 1: Ridge starts first, then Crest starts (with Crest's taskbar off), then Ridge exits, then Crest exits.
        ctrl.sync(&wanted, &probe, &mut win);
        assert!(win.taskbar_hidden); // Ridge's bar is up.
        probe.running.set(true);
        ctrl.sync(&wanted, &probe, &mut win);
        assert!(!win.taskbar_hidden); // Windows taskbar is visible while Crest has its taskbar off.
        ctrl.restore_on_exit(&mut win, true);
        assert!(!win.taskbar_hidden);
        assert!(!win.taskbar_autohide);
        assert_eq!(win.disabled_hotkeys, None);

        // Order 2: Crest starts first, then Ridge starts, then Crest exits, then Ridge exits.
        let mut win2 = FakeWindows::default();
        let mut ctrl2 = CoexistenceController::new(None);
        probe.running.set(true);
        ctrl2.sync(&wanted, &probe, &mut win2);
        assert!(!win2.taskbar_hidden); // Windows taskbar (or Crest's bar) is usable.
        probe.running.set(false);
        ctrl2.sync(&wanted, &probe, &mut win2);
        assert!(win2.taskbar_hidden); // Ridge took over.
        ctrl2.restore_on_exit(&mut win2, true);
        assert!(!win2.taskbar_hidden);
        assert!(!win2.taskbar_autohide);
        assert!(!win2.osd_hidden);
        assert_eq!(win2.get_banner("App.One").unwrap(), None);
        assert_eq!(win2.get_sound("App.One").unwrap(), None);
        assert_eq!(win2.disabled_hotkeys, None);

        // Uninstalling Ridge with its app data deleted while Crest runs leaves Windows taskbar usable.
        let dir = std::env::temp_dir().join(format!("ridge-coexist-uninstall-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("coexistence-restore.json");
        let mut ctrl3 = CoexistenceController::new(Some(path.clone()));
        probe.running.set(false);
        ctrl3.sync(&wanted, &probe, &mut win2);
        probe.running.set(true);
        ctrl3.sync(&wanted, &probe, &mut win2);
        let _ = fs::remove_dir_all(&dir);
        assert!(!win2.taskbar_hidden);
        assert!(!win2.taskbar_autohide);
    }
}
