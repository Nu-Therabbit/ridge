//! Settings → Resources: what Ridge takes now, as Task Manager counts it. Read only while that page is open (it asks every 2 s).
//!
//! - Ridge's processes: ridge.exe and every descendant of it named ridge.exe, msedgewebview2.exe or Pomelo.exe; an app opened from
//!   the bar is Ridge's child too and does not count, nor does another app's WebView2.
//! - RAM: each one's private working set (Task Manager's Memory column).
//! - CPU: sysinfo between two calls, as a share of all cores.
//! - GPU: the "GPU Engine" counters per process (system.rs `Pdh`), Task Manager's way: the busiest engine kind, summed over them.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use serde::Serialize;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tauri::State;
use windows::core::w;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

use crate::system::Pdh;

/// Names of Ridge's own processes, lowercase.
const OURS: [&str; 3] = ["ridge.exe", "msedgewebview2.exe", "pomelo.exe"];

/// `root` and its descendants with one of Ridge's names, from (pid, parent, lowercase name). Pure.
fn ours(tree: &[(u32, u32, String)], root: u32) -> Vec<u32> {
    let mut found = vec![root];
    let mut i = 0;
    while i < found.len() {
        let parent = found[i];
        found.extend(tree.iter().filter(|(pid, p, name)| *p == parent && *pid != parent && OURS.contains(&name.as_str())).map(|(pid, ..)| *pid));
        i += 1;
    }
    found
}

/// Task Manager's GPU figure for a group of processes: per engine kind the sum over them, the busiest kind, 0 to 100. Pure.
fn gpu_percent(engines: &[(String, f64)], pids: &HashSet<u32>) -> f64 {
    let mut kinds: HashMap<&str, f64> = HashMap::new();
    for (name, value) in engines {
        let Some(pid) = name.strip_prefix("pid_").and_then(|r| r.split('_').next()).and_then(|n| n.parse::<u32>().ok()) else { continue };
        let Some(kind) = name.rsplit_once("engtype_").map(|(_, k)| k) else { continue };
        if pids.contains(&pid) {
            *kinds.entry(kind).or_default() += value;
        }
    }
    kinds.into_values().fold(0.0, f64::max).clamp(0.0, 100.0)
}

/// sysinfo's CPU (100 per busy core) as a share of all cores, 0 to 100. Pure.
fn cpu_share(per_core: f64, cores: usize) -> f64 {
    if cores == 0 {
        return 0.0;
    }
    (per_core / cores as f64).clamp(0.0, 100.0)
}

/// What the page shows; MB are 1024².
#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ResourcesNow {
    ram_mb: f64,
    cpu_percent: f64,
    gpu_percent: f64,
    crest_mb: f64,
    webview_mb: f64,
    graphics_mb: f64,
    pomelo_mb: f64,
}

/// Kept between calls: CPU and GPU are rates over the time since the last one.
pub struct ResourcesState(Mutex<Option<(System, Option<Pdh>)>>);

impl Default for ResourcesState {
    fn default() -> Self {
        Self(Mutex::new(None))
    }
}

// The PDH query is used only under the mutex.
unsafe impl Send for ResourcesState {}
unsafe impl Sync for ResourcesState {}

/// A process's private working set in MB; 0 when it cannot be read.
fn private_mb(pid: u32) -> f64 {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0.0 };
        let mut c = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        let read = GetProcessMemoryInfo(handle, &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb).is_ok();
        let _ = CloseHandle(handle);
        if read { c.PrivateWorkingSetSize as f64 / 1_048_576.0 } else { 0.0 }
    }
}

#[tauri::command]
pub fn resources_now(state: State<'_, ResourcesState>) -> Option<ResourcesNow> {
    let mut guard = state.0.lock().unwrap_or_else(|e| e.into_inner());
    let (sys, pdh) = guard.get_or_insert_with(|| (System::new(), Pdh::open(&[w!("\\GPU Engine(*)\\Utilization Percentage")])));
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_cpu().with_cmd(UpdateKind::OnlyIfNotSet));
    let tree: Vec<(u32, u32, String)> = sys
        .processes()
        .iter()
        .map(|(pid, p)| (pid.as_u32(), p.parent().map_or(0, |pp| pp.as_u32()), p.name().to_string_lossy().to_lowercase()))
        .collect();
    let pids = ours(&tree, std::process::id());
    let mut now = ResourcesNow::default();
    let mut cpu = 0.0;
    for &pid in &pids {
        let Some(p) = sys.process(sysinfo::Pid::from_u32(pid)) else { continue };
        let mb = private_mb(pid);
        cpu += f64::from(p.cpu_usage());
        let name = p.name().to_string_lossy().to_lowercase();
        if name == "pomelo.exe" {
            now.pomelo_mb += mb;
        } else if name == "ridge.exe" {
            now.crest_mb += mb;
        } else {
            now.webview_mb += mb;
            if p.cmd().iter().any(|a| a.to_string_lossy() == "--type=gpu-process") {
                now.graphics_mb += mb;
            }
        }
        now.ram_mb += mb;
    }
    now.cpu_percent = cpu_share(cpu, std::thread::available_parallelism().map_or(1, |n| n.get()));
    if let Some(pdh) = pdh.as_ref().filter(|q| q.collect()) {
        now.gpu_percent = gpu_percent(&pdh.read(0), &pids.iter().copied().collect());
    }
    Some(now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn p(pid: u32, parent: u32, name: &str) -> (u32, u32, String) {
        (pid, parent, name.to_string())
    }

    #[test]
    fn only_crest_and_its_own_webview2_and_pomelo_count() {
        let tree = [
            p(10, 1, "ridge.exe"),
            p(11, 10, "ridge.exe"),           // a guard
            p(20, 10, "msedgewebview2.exe"),  // Ridge's WebView2 browser
            p(21, 20, "msedgewebview2.exe"),  // its GPU process
            p(30, 10, "pomelo.exe"),          // the wheel
            p(40, 10, "chrome.exe"),          // an app opened from the bar
            p(41, 40, "chrome.exe"),
            p(50, 1, "msedgewebview2.exe"),   // another app's WebView2
            p(51, 50, "msedgewebview2.exe"),
        ];
        let mut got = ours(&tree, 10);
        got.sort_unstable();
        assert_eq!(got, vec![10, 11, 20, 21, 30]);
    }

    #[test]
    fn gpu_is_the_busiest_engine_kind_summed_over_crest_only() {
        let ours: HashSet<u32> = [21, 22].into();
        let engines = [
            ("pid_21_luid_0x0_0x1_phys_0_eng_0_engtype_3D".to_string(), 3.0),
            ("pid_22_luid_0x0_0x1_phys_0_eng_0_engtype_3D".to_string(), 2.5),
            ("pid_21_luid_0x0_0x1_phys_0_eng_5_engtype_Copy".to_string(), 4.0),
            ("pid_99_luid_0x0_0x1_phys_0_eng_0_engtype_3D".to_string(), 80.0), // a game
        ];
        assert_eq!(gpu_percent(&engines, &ours), 5.5);
        assert_eq!(gpu_percent(&[], &ours), 0.0);
        assert_eq!(gpu_percent(&[("pid_21_luid_x_engtype_3D".to_string(), 150.0)], &ours), 100.0);
    }

    #[test]
    fn cpu_is_a_share_of_all_cores() {
        assert_eq!(cpu_share(250.0, 8), 31.25);
        assert_eq!(cpu_share(900.0, 8), 100.0);
        assert_eq!(cpu_share(10.0, 0), 0.0);
    }
}
