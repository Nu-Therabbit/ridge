//! Coexistence with other notch apps (Crest, the only one known so far).
//!
//! While another notch app runs, Ridge controls none of the five features that change Windows: the taskbar replacement,
//! hiding the volume/brightness indicator, hiding banners, muting notification sounds and the Win+number keys. The user's
//! settings stay as they are; the notch's sync and every Rust entry point read `is_paused` and treat a feature as off.
//!
//! When the other app starts, `hand_over` turns all five off the normal way, at once. Each feature already keeps its own
//! restore record, written before it changes anything, and its normal "off" path restores from it: the taskbar's
//! `taskbar-hidden` record and Ridge's appbars (explorer.rs), the Win+number keys' `taskbar-keys` record (keys.rs, which
//! gives the value back without restarting Explorer while paused), the marks on hidden banners and muted sounds (banners.rs,
//! which leave a value someone else changed alone) and the indicator's guard (osd.rs). The same records are restored after
//! a crash, by the guards, at the next start and by the uninstaller. When the other app has gone, the notch hears
//! `coexistence://paused` and turns on again what its settings ask for.
//!
//! A process seen (or gone) for one poll only, such as the other app's installer or a helper run of its exe, changes nothing:
//! the state follows it only after `SETTLE` polls in a row. At start the first look counts at once, so Ridge never takes a
//! feature from an app that is already running.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use tauri::{AppHandle, Emitter};

/// The other notch apps' executables, by file name. Crest's installed, portable and Store builds all run `Crest.exe`.
const OTHER_NOTCH_APPS: &[&str] = &["crest.exe"];
const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// Polls in a row a change must last before Ridge follows it.
const SETTLE: u32 = 3;

static PAUSED: AtomicBool = AtomicBool::new(false);

/// Whether a process's exe (a file name or a full path) is another notch app's.
pub(crate) fn is_other_notch_app(exe_or_path: &str) -> bool {
    let name = exe_or_path.rsplit(['\\', '/']).next().unwrap_or(exe_or_path);
    OTHER_NOTCH_APPS.iter().any(|known| name.eq_ignore_ascii_case(known))
}

/// A process as the system's snapshot lists it.
struct Process {
    pid: u32,
    exe: String,
}

/// Another notch app among `processes`, in this user's session: one in another session (another signed-in user, seen by an
/// elevated Ridge) changes nothing on this desktop.
fn other_app_in(processes: &[Process], me: u32, session_of: impl Fn(u32) -> Option<u32>) -> bool {
    let Some(mine) = session_of(me) else { return false };
    processes.iter().any(|p| p.pid != 0 && p.pid != me && is_other_notch_app(&p.exe) && session_of(p.pid) == Some(mine))
}

/// Whether another notch app runs in this session now. One snapshot of the process list: no process is opened.
pub(crate) fn other_app_running() -> bool {
    other_app_in(&processes(), std::process::id(), session_of)
}

fn processes() -> Vec<Process> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    let mut out = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            out.push(Process { pid: entry.th32ProcessID, exe: String::from_utf16_lossy(&entry.szExeFile[..len]) });
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    out
}

fn session_of(pid: u32) -> Option<u32> {
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    let mut session = 0u32;
    unsafe { ProcessIdToSessionId(pid, &mut session) }.ok().map(|()| session)
}

/// Whether Ridge has handed the five features over: read by every place that would turn one on.
pub(crate) fn is_paused() -> bool {
    PAUSED.load(Ordering::SeqCst)
}

/// For the notch at start: whether Ridge is paused now (`coexistence://paused` reports each change after that).
#[tauri::command]
pub fn coexistence_paused() -> bool {
    is_paused()
}

/// The paused state, following what the polls see once it has lasted `SETTLE` polls.
struct Watch {
    paused: bool,
    streak: u32,
}

impl Watch {
    fn new(paused: bool) -> Self {
        Watch { paused, streak: 0 }
    }

    /// One poll: the new state when it changes now.
    fn observe(&mut self, running: bool) -> Option<bool> {
        if running == self.paused {
            self.streak = 0;
            return None;
        }
        self.streak += 1;
        if self.streak < SETTLE {
            return None;
        }
        self.streak = 0;
        self.paused = running;
        Some(running)
    }
}

/// What a change of the paused state does to Windows and to the notch, so the tests can stand in for both.
trait Features {
    /// The bar off and Windows' taskbar back.
    fn bar_off(&self);
    /// The Win+number keys back to Windows, without restarting Explorer.
    fn keys_off(&self);
    /// The indicator shown again and its guard stopped.
    fn osd_off(&self);
    /// Every banner and sound Ridge turned off back on.
    fn banners_back(&self);
    /// Tells the notch, which turns its features off or on again from the settings.
    fn announce(&self, paused: bool);
}

/// All five features off the normal way, at once. (A panic ends Ridge: the release build aborts, and the guards restore.)
fn hand_over(features: &impl Features) {
    features.bar_off();
    features.keys_off();
    features.osd_off();
    features.banners_back();
}

/// One poll. On a change the flag is set first, so a feature turned on meanwhile sees it, then the features are handed over
/// (pausing) and the notch is told.
fn step(watch: &mut Watch, running: bool, paused: &AtomicBool, features: &impl Features) {
    let Some(now) = watch.observe(running) else { return };
    paused.store(now, Ordering::SeqCst);
    if now {
        hand_over(features);
    }
    features.announce(now);
}

struct Live(AppHandle);

impl Features for Live {
    fn bar_off(&self) {
        crate::taskbar::bar::pause_for_coexistence(&self.0);
    }
    fn keys_off(&self) {
        crate::taskbar::keys::pause_for_coexistence(&self.0);
    }
    fn osd_off(&self) {
        crate::osd::set(false, false);
    }
    fn banners_back(&self) {
        crate::banners::hand_back();
    }
    fn announce(&self, paused: bool) {
        let _ = self.0.emit("coexistence://paused", paused);
    }
}

/// At start, before the notch can turn anything on: the first look decides at once (one snapshot, a few milliseconds). Paused
/// from the start, what an earlier run left behind (it crashed, or Windows signed out with the keys kept) is handed over on
/// the thread, as the notch's first sync would leave some of it until the notices' source has answered. Then one poll a second.
pub(crate) fn init_and_watch(app: AppHandle) {
    let initial = other_app_running();
    PAUSED.store(initial, Ordering::SeqCst);
    let features = Live(app);
    thread::spawn(move || {
        if initial {
            hand_over(&features);
        }
        let mut watch = Watch::new(initial);
        loop {
            thread::sleep(POLL_INTERVAL);
            step(&mut watch, other_app_running(), &PAUSED, &features);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn only_crest_counts_as_another_notch_app() {
        for exe in ["crest.exe", "Crest.exe", r"C:\Program Files\Crest\Crest.exe", r"C:\Program Files\WindowsApps\andrealo.CrestIsland_1.4.4.0_x64__abc\Crest.exe", "D:/Tools/Crest/CREST.EXE"] {
            assert!(is_other_notch_app(exe), "{exe}");
        }
        for exe in ["ridge.exe", "Ridge.exe", "ridge-notify.exe", "crest-notify.exe", "crest.exe.old", "notcrest.exe", r"C:\Crest\ridge.exe", ""] {
            assert!(!is_other_notch_app(exe), "{exe}");
        }
    }

    fn list(entries: &[(u32, &str)]) -> Vec<Process> {
        entries.iter().map(|&(pid, exe)| Process { pid, exe: exe.into() }).collect()
    }

    #[test]
    fn another_app_counts_only_in_this_session_and_never_ridge_itself() {
        // Session 1 is this user's; 4 is someone else signed in on the same PC; 9 has gone (no session).
        let session = |pid: u32| match pid {
            10 | 11 | 12 => Some(1),
            40 => Some(4),
            _ => None,
        };
        assert!(other_app_in(&list(&[(10, "ridge.exe"), (11, "explorer.exe"), (12, "Crest.exe")]), 10, session));
        assert!(!other_app_in(&list(&[(10, "ridge.exe"), (11, "explorer.exe")]), 10, session));
        assert!(!other_app_in(&list(&[(10, "ridge.exe"), (40, "Crest.exe")]), 10, session), "another user's Crest");
        assert!(!other_app_in(&list(&[(10, "ridge.exe"), (9, "Crest.exe")]), 10, session), "gone before its session was read");
        assert!(!other_app_in(&list(&[(0, "Crest.exe"), (12, "ridge.exe")]), 10, session), "the idle process");
        // Its own session unknown, Ridge pauses for nothing.
        assert!(!other_app_in(&list(&[(12, "Crest.exe")]), 99, session));
    }

    #[test]
    fn a_change_counts_once_it_has_lasted_settle_polls() {
        let mut w = Watch::new(false);
        // Crest's installer or a helper run of its exe, seen for less than SETTLE polls: nothing happens.
        for _ in 0..SETTLE - 1 {
            assert_eq!(w.observe(true), None);
        }
        assert_eq!(w.observe(false), None);
        for _ in 0..SETTLE - 1 {
            assert_eq!(w.observe(true), None);
        }
        assert_eq!(w.observe(true), Some(true));
        assert_eq!(w.observe(true), None);
        // Crest restarting after its update: gone for a moment only, Ridge stays paused.
        assert_eq!(w.observe(false), None);
        assert_eq!(w.observe(true), None);
        for _ in 0..SETTLE - 1 {
            assert_eq!(w.observe(false), None);
        }
        assert_eq!(w.observe(false), Some(false));
        // Started while Crest runs: paused from the first look, and stays so.
        let mut w = Watch::new(true);
        assert_eq!(w.observe(true), None);
    }

    /// Stands in for Windows and the notch: what was called, in order.
    #[derive(Default)]
    struct Fake {
        calls: RefCell<Vec<String>>,
    }

    impl Fake {
        fn call(&self, name: &str) {
            self.calls.borrow_mut().push(name.into());
        }
        fn taken(&self) -> Vec<String> {
            std::mem::take(&mut self.calls.borrow_mut())
        }
    }

    impl Features for Fake {
        fn bar_off(&self) {
            self.call("bar")
        }
        fn keys_off(&self) {
            self.call("keys")
        }
        fn osd_off(&self) {
            self.call("osd")
        }
        fn banners_back(&self) {
            self.call("banners")
        }
        fn announce(&self, paused: bool) {
            self.call(if paused { "paused" } else { "resumed" })
        }
    }

    fn polls(watch: &mut Watch, running: bool, n: u32, paused: &AtomicBool, fake: &Fake) {
        for _ in 0..n {
            step(watch, running, paused, fake);
        }
    }

    #[test]
    fn crest_starting_hands_over_all_five_and_crest_ending_gives_them_back_to_the_notch() {
        let (fake, paused) = (Fake::default(), AtomicBool::new(false));
        let mut w = Watch::new(false);
        polls(&mut w, false, 5, &paused, &fake);
        assert!(fake.taken().is_empty() && !paused.load(Ordering::SeqCst));
        // Crest starts: the flag first, then every feature the normal way (banners and sounds in one), then the notch.
        polls(&mut w, true, SETTLE, &paused, &fake);
        assert!(paused.load(Ordering::SeqCst));
        assert_eq!(fake.taken(), ["bar", "keys", "osd", "banners", "paused"]);
        // While it runs nothing more is done.
        polls(&mut w, true, 10, &paused, &fake);
        assert!(fake.taken().is_empty());
        // Crest ends (closed, or crashed: either way its process is gone): Rust changes nothing itself, the notch turns on
        // what the settings ask for.
        polls(&mut w, false, SETTLE, &paused, &fake);
        assert!(!paused.load(Ordering::SeqCst));
        assert_eq!(fake.taken(), ["resumed"]);
    }

    /// Live on this PC: the snapshot lists this test process, and finds no notch app in a list of none.
    #[test]
    fn the_snapshot_lists_this_process() {
        let me = std::process::id();
        let all = processes();
        assert!(all.iter().any(|p| p.pid == me), "{} processes", all.len());
        assert!(session_of(me).is_some());
        assert!(!other_app_in(&[], me, session_of));
    }
}
