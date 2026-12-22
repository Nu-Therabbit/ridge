//! Ridge's own sensor reader: `ridge-sensors.exe` (src-tauri/sensors), for the CPU's temperature and power and the board's fans,
//! which Windows gives only to administrators with a kernel driver (PawnIO, which the user installs). Ridge keeps running
//! without either:
//!
//! - The switch runs Ridge once with administrator rights (`--sensors-install <SID>`). That puts the reader, which is packed
//!   into ridge.exe, into a folder under Program Files that only administrators can write, and registers a scheduled task that
//!   runs it with the highest rights. Starting such a task asks nothing.
//! - Ridge starts the task while something wants temperatures and holds a mutex meanwhile; without it the reader ends.
//! - The readings come one way, through a block of shared memory that Ridge can only read.
//!
//! Which accounts have it on is kept in the folder, not in the settings: it is a fact about the PC.

use std::io::{Cursor, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

use super::external::{mapping_bytes, pick, Device, Entry, Kind, Reading, LHM};
use crate::fps::unlock;

/// The reader and its libraries as a zip (build.rs); empty in a build without them.
static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sensors.zip"));

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const EXE: &str = "ridge-sensors.exe";
/// Written last: a folder without it is not a finished one.
const VERSION_FILE: &str = "version.txt";
/// The accounts it is on for: an empty file each, named by SID.
const USERS: &str = "users";
/// The reader opens the driver and finds the board's chip first.
const START_TIMEOUT: Duration = Duration::from_secs(8);
/// After a start that brought nothing.
const RETRY: Duration = Duration::from_secs(300);

// ---------- The block (src-tauri/sensors/Program.cs) ----------

const MAGIC: u32 = u32::from_le_bytes(*b"RSEN");
const VERSION: u32 = 1;
const HEADER: usize = 32;
const ENTRY: usize = 88;
const LABEL: usize = 72;
const MAX_ENTRIES: usize = 64;
/// The reader writes every second.
const STALE_MS: u64 = 5_000;

const STARTING: u32 = 0;
const READING: u32 = 1;
const NOT_ADMIN: u32 = 2;

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// The reader's state and entries, or None when the layout does not add up or the block is older than `STALE_MS`.
fn parse(b: &[u8], now: u64) -> Option<(u32, Vec<Entry>)> {
    if b.len() < HEADER || u32_at(b, 0) != MAGIC || u32_at(b, 4) != VERSION {
        return None;
    }
    let count = u32_at(b, 12) as usize;
    let written = u64::from_le_bytes(b[16..24].try_into().unwrap());
    if count > MAX_ENTRIES || b.len() < HEADER + count * ENTRY || now.saturating_sub(written) > STALE_MS {
        return None;
    }
    let mut entries = Vec::with_capacity(count);
    for e in b[HEADER..].chunks_exact(ENTRY).take(count) {
        let device = if u32_at(e, 0) == 0 { Device::Cpu } else { Device::Board };
        let kind = match u32_at(e, 4) {
            0 => Kind::Temp,
            1 => Kind::Power,
            2 => Kind::Fan,
            _ => return None,
        };
        let value = f64::from_le_bytes(e[8..16].try_into().unwrap());
        // Without its driver the library reports 0 °C and 0 W; a fan at 0 stands still.
        if !value.is_finite() || value < 0.0 || (kind != Kind::Fan && value == 0.0) {
            continue;
        }
        let label: Vec<u16> = e[16..16 + LABEL].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
        entries.push(Entry { device, kind, label: String::from_utf16_lossy(&label), value });
    }
    Some((u32_at(b, 24), entries))
}

/// The block as it stood between two writes: the reader makes its sequence odd while it writes, and the next copy must show
/// the same one.
fn block() -> Option<Vec<u8>> {
    for _ in 0..5 {
        let bytes = mapping_bytes(w!("Local\\RidgeSensors"))?;
        let again = mapping_bytes(w!("Local\\RidgeSensors"))?;
        if bytes.len() >= HEADER && again.len() >= HEADER && u32_at(&bytes, 8) % 2 == 0 && u32_at(&bytes, 8) == u32_at(&again, 8) {
            return Some(bytes);
        }
        thread::sleep(Duration::from_millis(5));
    }
    None
}

fn state_and_entries() -> Option<(u32, Vec<Entry>)> {
    parse(&block()?, unsafe { GetTickCount64() })
}

// ---------- Reading ----------

/// Why the last start brought no readings, for Settings.
static PROBLEM: AtomicU8 = AtomicU8::new(0);
const PROBLEMS: [Option<&str>; 4] = [None, Some("silent"), Some("rights"), Some("empty")];

/// While held, the reader stays (its `Wanted`).
struct Wanted(HANDLE);

impl Drop for Wanted {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The reader as `external.rs`'s thread uses it.
#[derive(Default)]
pub struct Own {
    wanted: Option<Wanted>,
    retry_at: Option<Instant>,
}

impl Own {
    pub fn read(&self) -> Option<Reading> {
        let (state, entries) = state_and_entries()?;
        (state == READING).then(|| pick("Ridge", &entries, &LHM))
    }

    /// Starts the reader where it is on and not running yet, waiting for its first readings, and reads it.
    pub fn start(&mut self) -> Option<Reading> {
        if !on_for_me() {
            self.release();
            PROBLEM.store(0, Ordering::Relaxed);
            return None;
        }
        if self.retry_at.is_some_and(|at| Instant::now() < at) {
            return None;
        }
        if self.wanted.is_none() {
            self.wanted = unsafe { CreateMutexW(None, false, w!("Local\\RidgeSensorsWanted")) }.ok().map(Wanted);
        }
        if state_and_entries().is_none() {
            run_task();
        }
        let until = Instant::now() + START_TIMEOUT;
        let mut problem = 1;
        while Instant::now() < until {
            match state_and_entries() {
                Some((READING, entries)) => {
                    let reading = pick("Ridge", &entries, &LHM);
                    if super::external::has_values(&reading) {
                        PROBLEM.store(0, Ordering::Relaxed);
                        self.retry_at = None;
                        return Some(reading);
                    }
                    // The first power reading needs two samples.
                    problem = 3;
                }
                Some((NOT_ADMIN, _)) => {
                    problem = 2;
                    break;
                }
                Some((STARTING, _)) | None => {}
                Some(_) => problem = 3,
            }
            thread::sleep(Duration::from_millis(200));
        }
        PROBLEM.store(problem, Ordering::Relaxed);
        self.release();
        self.retry_at = Some(Instant::now() + RETRY);
        None
    }

    /// Lets the reader end, a few seconds later.
    pub fn release(&mut self) {
        self.wanted = None;
    }

    /// The switch or the driver may have changed: the next start tries at once.
    pub fn forget(&mut self) {
        self.retry_at = None;
    }
}

fn run_task() {
    if let Some(sid) = unlock::current_user_sid() {
        let _ = schtasks(&["/run", "/tn", &task(&sid)]);
    }
}

// ---------- Where it is ----------

fn folder() -> Option<PathBuf> {
    // Not %ProgramFiles%: the elevated process inherits the user's variables.
    unsafe {
        let text = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let path = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        Some(Path::new(&path?).join("Ridge Sensors"))
    }
}

fn task(sid: &str) -> String {
    format!("Ridge Sensors {sid}")
}

/// True when Windows accepted the command.
fn schtasks(args: &[&str]) -> bool {
    Command::new(super::system32("schtasks.exe")).args(args).creation_flags(CREATE_NO_WINDOW).output().is_ok_and(|o| o.status.success())
}

fn on_for(dir: &Path, sid: &str) -> bool {
    dir.join(USERS).join(sid).is_file()
}

fn on_for_me() -> bool {
    !PACKED.is_empty() && folder().zip(unlock::current_user_sid()).is_some_and(|(dir, sid)| on_for(&dir, &sid))
}

fn packed_version() -> Option<String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(PACKED)).ok()?;
    let mut text = String::new();
    zip.by_name(VERSION_FILE).ok()?.read_to_string(&mut text).ok()?;
    Some(text.trim().to_string())
}

fn driver_installed() -> bool {
    let mut key = HKEY::default();
    unsafe {
        let found = RegOpenKeyExW(HKEY_LOCAL_MACHINE, w!("SYSTEM\\CurrentControlSet\\Services\\PawnIO"), None, KEY_READ, &mut key).is_ok();
        if found {
            let _ = RegCloseKey(key);
        }
        found
    }
}

// ---------- Settings ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// This build has the reader.
    available: bool,
    on: bool,
    /// On, but from another version of Ridge.
    outdated: bool,
    driver: bool,
    /// This account can approve administrator rights itself: the task runs as the account.
    administrator: bool,
    /// "silent": started, no answer; "rights": it runs without administrator rights; "empty": it answers without readings.
    problem: Option<&'static str>,
}

#[tauri::command]
pub async fn sensors_status() -> Status {
    tauri::async_runtime::spawn_blocking(status).await.unwrap_or_else(|_| status())
}

fn status() -> Status {
    let on = on_for_me();
    let installed = folder().and_then(|dir| std::fs::read_to_string(dir.join(VERSION_FILE)).ok());
    Status {
        available: !PACKED.is_empty(),
        on,
        outdated: on && installed.map(|v| v.trim().to_string()) != packed_version(),
        driver: driver_installed(),
        administrator: unlock::may_elevate(),
        problem: if on { PROBLEMS[(PROBLEM.load(Ordering::Relaxed) as usize).min(PROBLEMS.len() - 1)] } else { None },
    }
}

/// Turns the reader on (or brings it up to date) or off, with one UAC prompt. "ok", "cancelled" or "failed".
#[tauri::command]
pub async fn sensors_set(state: tauri::State<'_, super::SystemState>, on: bool) -> Result<&'static str, String> {
    let probe = state.0.clone();
    Ok(tauri::async_runtime::spawn_blocking(move || {
        let result = elevate(if on { "--sensors-install" } else { "--sensors-remove" });
        PROBLEM.store(0, Ordering::Relaxed);
        super::lock(&probe).external.look_again();
        result
    })
    .await
    .unwrap_or("failed"))
}

/// The driver's own site: Ridge neither carries nor installs it.
#[tauri::command]
pub fn sensors_driver_page() -> Result<(), String> {
    crate::open_url("https://pawnio.eu")
}

fn elevate(flag: &str) -> &'static str {
    let Some(sid) = unlock::current_user_sid() else { return "failed" };
    match unlock::run_elevated(&format!("{flag} {sid}")) {
        Err(result) => result,
        Ok(0) => "ok",
        Ok(_) => "failed",
    }
}

/// For the uninstaller: takes the reader off this PC with one UAC prompt, where it is on. Declining it leaves it there.
pub fn uninstall() {
    if folder().zip(unlock::current_user_sid()).is_some_and(|(dir, sid)| on_for(&dir, &sid)) {
        elevate("--sensors-remove");
    }
}

// ---------- With administrator rights (main.rs) ----------

/// `--sensors-install <SID>`: exit code 0 done, 2 failed. A failure leaves the account without it.
pub fn elevated_install(sid: &str) -> i32 {
    let Some(dir) = folder().filter(|_| unlock::is_user_sid(sid) && !PACKED.is_empty()) else { return 2 };
    if install(&dir, sid).is_ok() {
        return 0;
    }
    let _ = remove(&dir, sid);
    2
}

/// `--sensors-remove <SID>`: exit code 0 done, 2 failed.
pub fn elevated_remove(sid: &str) -> i32 {
    let Some(dir) = folder().filter(|_| unlock::is_user_sid(sid)) else { return 2 };
    if remove(&dir, sid).is_ok() { 0 } else { 2 }
}

fn failed(what: &str) -> std::io::Error {
    std::io::Error::other(what.to_string())
}

fn install(dir: &Path, sid: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir.join(USERS))?;
    stop_all(dir);
    unpack(PACKED, dir)?;
    // schtasks reads the task's settings only from a file, in UTF-16.
    let xml = dir.join("task.xml");
    std::fs::write(&xml, utf16_file(&task_xml(sid, &dir.join(EXE))))?;
    let registered = schtasks(&["/create", "/f", "/tn", &task(sid), "/xml", &xml.to_string_lossy()]);
    std::fs::remove_file(&xml)?;
    if !registered {
        return Err(failed("the task was not registered"));
    }
    std::fs::write(dir.join(USERS).join(sid), "")
}

/// Takes the reader from one account, and its folder with the last one.
fn remove(dir: &Path, sid: &str) -> std::io::Result<()> {
    let name = task(sid);
    schtasks(&["/end", "/tn", &name]);
    if !schtasks(&["/delete", "/f", "/tn", &name]) && schtasks(&["/query", "/tn", &name]) {
        return Err(failed("the task is still there"));
    }
    match std::fs::remove_file(dir.join(USERS).join(sid)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    if accounts(dir).is_empty() && dir.exists() {
        retrying(|| std::fs::remove_dir_all(dir))?;
    }
    Ok(())
}

fn accounts(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir.join(USERS)).map(|list| list.flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default()
}

fn stop_all(dir: &Path) {
    for sid in accounts(dir) {
        schtasks(&["/end", "/tn", &task(&sid)]);
    }
}

/// A program that was just ended keeps its files a moment.
fn retrying(mut act: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        match act() {
            Err(_) if Instant::now() < until => thread::sleep(Duration::from_millis(200)),
            result => return result,
        }
    }
}

/// The packed files into `dir`, in place of an older version's; the version last.
fn unpack(packed: &[u8], dir: &Path) -> std::io::Result<()> {
    let mut zip = zip::ZipArchive::new(Cursor::new(packed)).map_err(std::io::Error::other)?;
    let mut files = Vec::new();
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(std::io::Error::other)?;
        let name = file.name().to_string();
        if file.is_dir() || name.contains(['/', '\\', ':']) || name.starts_with('.') {
            return Err(failed("an unexpected file in the package"));
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        files.push((name, bytes));
    }
    for old in std::fs::read_dir(dir)?.flatten().filter(|f| f.file_type().is_ok_and(|t| t.is_file())) {
        retrying(|| std::fs::remove_file(old.path()))?;
    }
    files.sort_by_key(|(name, _)| name == VERSION_FILE);
    for (name, bytes) in files {
        std::fs::File::create(dir.join(name))?.write_all(&bytes)?;
    }
    Ok(())
}

/// Highest rights, no trigger, one at a time, on battery too, and no time limit.
fn task_xml(sid: &str, exe: &Path) -> String {
    let exe = exe.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Reads the CPU's temperature and the fans for Ridge while Ridge shows them.</Description></RegistrationInfo>
  <Principals><Principal id="Author"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command></Exec></Actions>
</Task>
"#
    )
}

fn utf16_file(text: &str) -> Vec<u8> {
    std::iter::once(0xFEFF).chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block_of(state: u32, tick: u64, entries: &[(u32, u32, f64, &str)]) -> Vec<u8> {
        let mut b = vec![0u8; HEADER + MAX_ENTRIES * ENTRY];
        for (at, v) in [(0, MAGIC), (4, VERSION), (8, 2), (12, entries.len() as u32), (24, state)] {
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        b[16..24].copy_from_slice(&tick.to_le_bytes());
        for (i, (device, kind, value, label)) in entries.iter().enumerate() {
            let e = &mut b[HEADER + i * ENTRY..][..ENTRY];
            e[0..4].copy_from_slice(&device.to_le_bytes());
            e[4..8].copy_from_slice(&kind.to_le_bytes());
            e[8..16].copy_from_slice(&value.to_le_bytes());
            for (j, c) in label.encode_utf16().enumerate() {
                e[16 + j * 2..18 + j * 2].copy_from_slice(&c.to_le_bytes());
            }
        }
        b
    }

    #[test]
    fn the_block_gives_the_cpu_and_the_named_fans() {
        // As read on an MSI PRO B860M-A WIFI.
        let b = block_of(READING, 1_000, &[(1, 2, 764.0, "CPU Fan"), (1, 2, 0.0, "Pump Fan #1"), (1, 2, 0.0, "System Fan #1"), (1, 2, 1303.0, "System Fan #3"), (0, 0, 52.0, "Core Max"), (0, 0, 51.0, "CPU Package"), (0, 1, 44.7, "CPU Package")]);
        let (state, entries) = parse(&b, 2_000).unwrap();
        assert_eq!(state, READING);
        let r = serde_json::to_value(pick("Ridge", &entries, &LHM)).unwrap();
        assert_eq!(r, serde_json::json!({ "source": "Ridge", "cpuTemp": 51.0, "cpuWatts": 44.7, "cpuFan": 764.0, "caseFan": 1303.0, "gpus": [] }));
    }

    /// On a PC where the reader is on: `cargo test --lib own::tests::live -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the reader switched on"]
    fn live() {
        let mut own = Own::default();
        let first = own.start().expect("no reading");
        println!("{}", serde_json::to_string(&first).unwrap());
        thread::sleep(Duration::from_secs(3));
        assert!(own.read().is_some_and(|r| super::super::external::has_values(&r)));
        own.release();
        thread::sleep(Duration::from_secs(14));
        assert!(block().is_none(), "the reader stays without Ridge");
    }

    #[test]
    fn a_reader_without_its_driver_gives_no_reading() {
        let b = block_of(READING, 0, &[(0, 1, 0.0, "CPU Package"), (0, 0, 0.0, "CPU Package"), (0, 0, f64::NAN, "Core Max")]);
        assert!(parse(&b, 0).unwrap().1.is_empty());
    }

    #[test]
    fn a_block_that_does_not_add_up_or_is_old_is_none() {
        let good = block_of(READING, 10_000, &[(0, 0, 51.0, "CPU Package")]);
        assert!(parse(&good, 10_000 + STALE_MS).is_some());
        assert!(parse(&good, 10_001 + STALE_MS).is_none(), "old");
        assert!(parse(&good[..HEADER - 1], 10_000).is_none(), "short");
        assert!(parse(&good[..HEADER + ENTRY - 1], 10_000).is_none(), "cut");
        let with = |at: usize, v: u32| {
            let mut b = good.clone();
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
            parse(&b, 10_000)
        };
        assert!(with(0, 1).is_none(), "another program's block");
        assert!(with(4, 2).is_none(), "another version");
        assert!(with(12, MAX_ENTRIES as u32 + 1).is_none(), "too many");
        assert!(with(HEADER + 4, 9).is_none(), "an unknown kind");
    }

    fn packed(files: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn a_new_version_replaces_every_file_and_keeps_the_accounts() {
        let dir = std::env::temp_dir().join(format!("ridge-sensors-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(USERS)).unwrap();
        std::fs::write(dir.join(USERS).join("S-1-5-21-1"), "").unwrap();
        unpack(&packed(&[(VERSION_FILE, "1"), (EXE, "a"), ("old.dll", "x")]), &dir).unwrap();
        unpack(&packed(&[(VERSION_FILE, "2"), (EXE, "b")]), &dir).unwrap();
        let bad = unpack(&packed(&[("../out.dll", "x")]), &dir);
        let state = (std::fs::read_to_string(dir.join(VERSION_FILE)).unwrap(), std::fs::read_to_string(dir.join(EXE)).unwrap(), dir.join("old.dll").exists(), accounts(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(state, ("2".into(), "b".into(), false, vec!["S-1-5-21-1".to_string()]));
        assert!(bad.is_err());
    }

    #[test]
    fn the_package_never_carries_the_librarys_own_driver() {
        if PACKED.is_empty() {
            return; // A build without `npm run sensors`.
        }
        let zip = zip::ZipArchive::new(Cursor::new(PACKED)).unwrap();
        let names: Vec<_> = zip.file_names().collect();
        assert!(names.contains(&EXE) && names.contains(&VERSION_FILE), "{names:?}");
        assert!(!names.iter().any(|n| n.eq_ignore_ascii_case("BlackSharp.Driver.dll")), "HAWK");
        assert!(packed_version().is_some_and(|v| v.len() == 16));
    }

    #[test]
    fn the_task_runs_the_protected_file_with_the_highest_rights_and_nothing_starts_it_but_ridge() {
        let xml = task_xml("S-1-5-21-1", Path::new(r"C:\Program Files\Ridge Sensors\ridge-sensors.exe"));
        assert!(xml.contains(r"<Command>C:\Program Files\Ridge Sensors\ridge-sensors.exe</Command>"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>") && xml.contains("<UserId>S-1-5-21-1</UserId>"));
        assert!(!xml.contains("Trigger") && !xml.contains("<Arguments>"));
        assert_eq!(&utf16_file("a"), &[0xFF, 0xFE, b'a', 0]);
    }
}
