//! Ridge's own sensor reader: `ridge-sensors.exe` (src-tauri/sensors), for the CPU's temperature and power and the board's fans,
//! which Windows gives only to administrators with a kernel driver (PawnIO, which the user installs). Ridge keeps running
//! without either:
//!
//! - The switch runs Ridge once with administrator rights (`--sensors-install <SID>`). That puts the reader, which is packed
//!   into ridge.exe, into a folder under Program Files that only administrators can write, and registers a scheduled task that
//!   runs it as Windows' own SYSTEM account and that this account may start, but not change. Starting it asks nothing.
//!   Not as the user with administrator rights: such a program would take the user's environment variables, which any program
//!   can write, and .NET loads the DLL they name (COR_PROFILER_PATH) before the reader's first line.
//! - Ridge starts the task while something wants temperatures and holds a mutex meanwhile; without it the reader ends.
//! - The readings come one way, through a block of shared memory that Ridge can only read.
//!
//! Which accounts have it on is kept in the folder, not in the settings: it is a fact about the PC.

use std::io::{Cursor, Read, Write};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use windows::core::{w, BSTR, HSTRING};
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT};
use windows::Win32::Security::{
    GetAce, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, INHERIT_ONLY_ACE, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
};
use windows::Win32::Storage::FileSystem::{CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE};
use windows::Win32::System::TaskScheduler::{ITaskFolder, ITaskService, TaskScheduler, TASK_CREATE, TASK_LOGON_SERVICE_ACCOUNT};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

use super::external::{mapping_bytes, pick, Device, Entry, Kind, Reading, LHM};
use crate::fps::unlock;

/// The reader and its libraries as a zip (build.rs); empty in a build without them.
static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sensors.zip"));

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
        let bytes = mapping_bytes(w!("Global\\RidgeSensors"))?;
        let again = mapping_bytes(w!("Global\\RidgeSensors"))?;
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
const PROBLEMS: [Option<&str>; 3] = [None, Some("silent"), Some("empty")];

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
        // Right after the PC slept the block looks old until the reader's next second.
        let (state, entries) = state_and_entries().or_else(|| {
            thread::sleep(Duration::from_millis(1500));
            state_and_entries()
        })?;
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
            // Refused while another signed-in account holds it: the reader then stays for that one.
            self.wanted = unsafe { CreateMutexW(None, false, w!("Global\\RidgeSensorsWanted")) }.ok().map(Wanted);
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
                    problem = 2;
                }
                Some((STARTING, _)) | None => {}
                Some(_) => problem = 2,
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
        let _ = tasks().and_then(|t| unsafe { t.GetTask(&BSTR::from(task(&sid)))?.Run(&VARIANT::default()) });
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

/// Task Scheduler's own folder, straight from Windows: a schtasks.exe would have to be found first, with rights to protect.
fn tasks() -> windows::core::Result<ITaskFolder> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let none = VARIANT::default();
        service.Connect(&none, &none, &none, &none)?;
        service.GetFolder(&BSTR::from("\\"))
    }
}

/// Windows and administrators own the task; the account may read and start it. The owner is named, as an owner may always
/// change the rights.
fn task_rights(sid: &str) -> String {
    format!("O:BAG:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FRFX;;;{sid})")
}

/// Always a new task: any program may have left one of this name, which it would then own.
fn register(sid: &str, exe: &Path) -> std::io::Result<()> {
    unregister(sid)?;
    let none = VARIANT::default();
    unsafe {
        tasks().map_err(std::io::Error::other)?.RegisterTask(&BSTR::from(task(sid)), &BSTR::from(task_xml(exe)), TASK_CREATE.0, &none, &none, TASK_LOGON_SERVICE_ACCOUNT, &VARIANT::from(BSTR::from(task_rights(sid)))).map_err(std::io::Error::other)?;
    }
    Ok(())
}

fn unregister(sid: &str) -> std::io::Result<()> {
    let (folder, name) = (tasks().map_err(std::io::Error::other)?, BSTR::from(task(sid)));
    unsafe {
        if folder.DeleteTask(&name, 0).is_err() && folder.GetTask(&name).is_ok() {
            return Err(failed("the task is still there"));
        }
    }
    Ok(())
}

fn stop(sid: &str) {
    let _ = tasks().and_then(|t| unsafe { t.GetTask(&BSTR::from(task(sid)))?.Stop(0) });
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
    /// "silent": started, no answer; "empty": it answers without readings.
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
    // SYSTEM runs what lies there: whoever can change Program Files could put another folder in its place.
    if !dir.parent().is_some_and(protected) {
        return Err(failed("others can change the folder it goes into"));
    }
    let users = accounts(dir, protected);
    // Off until all is in place, so this account's Ridge does not start it meanwhile.
    if !users.is_empty() {
        let _ = std::fs::remove_file(dir.join(USERS).join(sid));
    }
    let others: Vec<String> = users.iter().filter(|account| *account != sid).cloned().collect();
    unpack(PACKED, dir, &others, || users.iter().for_each(|sid| stop(sid)), make_folder)?;
    register(sid, &dir.join(EXE))?;
    std::fs::write(dir.join(USERS).join(sid), "")
}

/// Takes the reader from one account, and its folder with the last one.
fn remove(dir: &Path, sid: &str) -> std::io::Result<()> {
    // Before the folder is checked: a task that runs as SYSTEM must not stay on one others can change.
    stop(sid);
    unregister(sid)?;
    remove_files(dir, sid, protected)
}

/// With administrator rights, a path someone else can redirect deletes or writes where they like. So nothing is touched under a
/// parent that is not `safe`, and where the folder itself or its list of accounts is not, it goes as a whole: that follows no link.
fn remove_files(dir: &Path, sid: &str, safe: fn(&Path) -> bool) -> std::io::Result<()> {
    if !dir.parent().is_some_and(safe) {
        return Err(failed("others can change the folder it is in"));
    }
    if accounts(dir, safe).iter().any(|account| account != sid) {
        return match std::fs::remove_file(dir.join(USERS).join(sid)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    retrying(|| remove_folder(&dir.with_extension("old")).and_then(|()| remove_folder(dir)))
}

/// The folder with all in it, if there is one. A link, as itself or anywhere inside, goes itself; what it points to stays.
fn remove_folder(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Administrators and SYSTEM own and change it, everyone may read; the last entry takes from any other owner of a file in it the
/// right to change its rights.
const FOLDER_RIGHTS: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)(A;OICI;RC;;;OW)";

/// Its rights are its own from the first moment, whatever the folder above hands down.
fn make_folder(dir: &Path) -> std::io::Result<()> {
    make_folder_with(dir, &format!("O:BAG:BA{FOLDER_RIGHTS}"))
}

fn make_folder_with(dir: &Path, rights: &str) -> std::io::Result<()> {
    unsafe {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(rights), SDDL_REVISION_1, &mut descriptor, None)?;
        let attributes = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor.0, bInheritHandle: false.into() };
        // An error when something is there already.
        let made = CreateDirectoryW(&HSTRING::from(dir), Some(&attributes));
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        Ok(made?)
    }
}

/// Whether this is a real folder (no link to another) that only Windows and administrators can change.
fn only_admins_change(dir: &Path) -> std::io::Result<bool> {
    // SYSTEM, administrators, TrustedInstaller.
    const TRUSTED: [&str; 3] = ["S-1-5-18", "S-1-5-32-544", "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464"];
    const OWNER_RIGHTS: &str = "S-1-3-4";
    // Add files and folders, write attributes (which can make it a link), delete it or what is in it, change rights or owner, and
    // the generic rights that hold these.
    const CHANGE: u32 = 0x2 | 0x4 | 0x10 | 0x40 | 0x100 | 0x1_0000 | 0x4_0000 | 0x8_0000 | 0x1000_0000 | 0x4000_0000;
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Ok(false);
    }
    unsafe {
        let (mut owner, mut list, mut descriptor) = (PSID::default(), std::ptr::null_mut::<ACL>(), PSECURITY_DESCRIPTOR::default());
        GetNamedSecurityInfoW(&HSTRING::from(dir), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, Some(&mut owner), None, Some(&mut list), None, &mut descriptor).ok()?;
        let trusted = |sid: &Option<String>| sid.as_deref().is_some_and(|s| TRUSTED.contains(&s));
        // An owner may change the rights, unless an entry says what owners may do.
        let mut owner_held = trusted(&unlock::sid_string(owner));
        // No list at all lets everyone in.
        let mut safe = !list.is_null();
        for i in 0..if safe { (*list).AceCount as u32 } else { 0 } {
            let mut entry = std::ptr::null_mut();
            if GetAce(list, i, &mut entry).is_err() {
                safe = false;
                break;
            }
            let head = &*(entry as *const ACE_HEADER);
            // Only for what is made inside it, or taking rights away.
            if head.AceFlags as u32 & INHERIT_ONLY_ACE.0 != 0 || head.AceType as u32 == ACCESS_DENIED_ACE_TYPE {
                continue;
            }
            if head.AceType as u32 != ACCESS_ALLOWED_ACE_TYPE {
                safe = false;
                break;
            }
            let allowed = &*(entry as *const ACCESS_ALLOWED_ACE);
            let who = unlock::sid_string(PSID(&allowed.SidStart as *const u32 as *mut _));
            if !trusted(&who) && allowed.Mask & CHANGE != 0 {
                safe = false;
                break;
            }
            owner_held |= who.as_deref() == Some(OWNER_RIGHTS);
        }
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        Ok(safe && owner_held)
    }
}

fn protected(dir: &Path) -> bool {
    only_admins_change(dir).unwrap_or(false)
}

/// The accounts it is on for; none where the folder or the list in it is not `safe`.
fn accounts(dir: &Path, safe: fn(&Path) -> bool) -> Vec<String> {
    if !safe(dir) || !safe(&dir.join(USERS)) {
        return Vec::new();
    }
    std::fs::read_dir(dir.join(USERS)).map(|list| list.flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default()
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

/// The packed files into `dir`, which `make` makes anew: nothing of an older one stays but `users`, the accounts it is on for,
/// neither its files nor its rights. The version last. `stop` ends the readers that keep the old files.
fn unpack(packed: &[u8], dir: &Path, users: &[String], stop: impl Fn(), make: impl Fn(&Path) -> std::io::Result<()>) -> std::io::Result<()> {
    let mut zip = zip::ZipArchive::new(Cursor::new(packed)).map_err(std::io::Error::other)?;
    let mut files = Vec::new();
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(std::io::Error::other)?;
        let name = file.name().map_err(std::io::Error::other)?.into_owned();
        if file.is_dir() || name.contains(['/', '\\', ':']) || name.starts_with('.') {
            return Err(failed("an unexpected file in the package"));
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        files.push((name, bytes));
    }
    // Moved aside whole and only then deleted: while something keeps it, all of it stays, the other accounts' reader included.
    let old = dir.with_extension("old");
    // Each time: another account's Ridge may start it again in between.
    retrying(|| {
        stop();
        remove_folder(&old)?;
        // A link moves itself.
        match std::fs::rename(dir, &old) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    })?;
    // What is left of it goes the next time.
    let _ = retrying(|| remove_folder(&old));
    make(dir)?;
    // First, so an error further on does not turn it off for the others.
    std::fs::create_dir(dir.join(USERS))?;
    users.iter().try_for_each(|sid| std::fs::write(dir.join(USERS).join(sid), ""))?;
    files.sort_by_key(|(name, _)| name == VERSION_FILE);
    for (name, bytes) in files {
        std::fs::File::create(dir.join(name))?.write_all(&bytes)?;
    }
    Ok(())
}

/// As SYSTEM, no trigger, one at a time, on battery too, and no time limit.
fn task_xml(exe: &Path) -> String {
    let exe = exe.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;");
    format!(
        r#"<?xml version="1.0"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Reads the CPU's temperature and the fans for Ridge while Ridge shows them.</Description></RegistrationInfo>
  <Principals><Principal id="Author"><UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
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

    /// Task Scheduler reads the XML without registering it.
    #[test]
    fn task_scheduler_accepts_the_task() {
        use windows::Win32::System::TaskScheduler::TASK_VALIDATE_ONLY;
        let none = VARIANT::default();
        let xml = task_xml(Path::new(r"C:\Program Files\Ridge Sensors\ridge-sensors.exe"));
        let check = |xml: &str| unsafe { tasks().unwrap().RegisterTask(&BSTR::from("Ridge Sensors test"), &BSTR::from(xml), TASK_VALIDATE_ONLY.0, &none, &none, TASK_LOGON_SERVICE_ACCOUNT, &none).map(|_| ()) };
        // The binding makes an error of the task that a check does not return: one without a failure code.
        let accepted = |r: windows::core::Result<()>| r.map_or_else(|e| e.code().is_ok(), |()| true);
        let result = check(&xml);
        assert!(accepted(result.clone()), "{result:?}");
        assert!(!accepted(check(&xml.replace("IgnoreNew", "Nonsense"))));
    }

    fn packed(files: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn junction(link: &Path, target: &Path) {
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).args([link, target]).output().unwrap().status.success());
    }

    /// `protected` for folders a test without administrator rights can fill.
    fn no_link(dir: &Path) -> bool {
        std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0)
    }

    #[test]
    fn removal_follows_no_link_and_needs_a_protected_parent() {
        const ME: &str = "S-1-5-21-1";
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("target");
        std::fs::create_dir(&target).unwrap();
        let kept = target.join(ME);
        std::fs::write(&kept, "x").unwrap();

        // The list of accounts leads elsewhere: the folder goes, what it led to stays.
        let dir = temp.path().join("reader");
        std::fs::create_dir(&dir).unwrap();
        junction(&dir.join(USERS), &target);
        assert!(accounts(&dir, no_link).is_empty());
        // Others can change the folder it is in: nothing is touched.
        assert!(remove_files(&dir, ME, protected).is_err());
        assert!(dir.join(USERS).exists() && kept.is_file());
        remove_files(&dir, ME, no_link).unwrap();
        assert!(!dir.exists() && kept.is_file());

        // The folder itself does.
        std::fs::create_dir(target.join(USERS)).unwrap();
        std::fs::write(target.join(USERS).join(ME), "x").unwrap();
        junction(&dir, &target);
        remove_files(&dir, ME, no_link).unwrap();
        assert!(std::fs::symlink_metadata(&dir).is_err() && target.join(USERS).join(ME).is_file());

        // The folder it is in does.
        let parent = temp.path().join("parent");
        junction(&parent, temp.path());
        assert!(remove_files(&parent.join("target"), ME, no_link).is_err());
        assert!(target.join(USERS).join(ME).is_file());
    }

    #[test]
    fn the_folder_goes_with_its_last_account() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("reader");
        std::fs::create_dir_all(dir.join(USERS)).unwrap();
        for sid in ["S-1-5-21-1", "S-1-5-21-2"] {
            std::fs::write(dir.join(USERS).join(sid), "").unwrap();
        }
        remove_files(&dir, "S-1-5-21-1", no_link).unwrap();
        assert_eq!(accounts(&dir, no_link), ["S-1-5-21-2"]);
        remove_files(&dir, "S-1-5-21-2", no_link).unwrap();
        assert!(!dir.exists());
        remove_files(&dir, "S-1-5-21-2", no_link).unwrap();
    }

    /// The list of accounts takes its rights from the folder, and an upgrade must find it `protected`.
    #[test]
    fn the_accounts_folder_is_protected_too() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("reader");
        // As FOLDER_RIGHTS, with leave to add the folder inside it, which the rights handed down do not have.
        make_folder_with(&dir, &format!("{FOLDER_RIGHTS}(A;;0x4;;;BU)")).unwrap();
        std::fs::create_dir(dir.join(USERS)).unwrap();
        assert!(protected(&dir.join(USERS)));
    }

    #[test]
    fn a_new_version_replaces_every_file_and_keeps_the_accounts() {
        let dir = std::env::temp_dir().join(format!("ridge-sensors-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(USERS)).unwrap();
        std::fs::write(dir.join(USERS).join("S-1-5-21-1"), "").unwrap();
        let users = accounts(&dir, no_link);
        unpack(&packed(&[(VERSION_FILE, "1"), (EXE, "a"), ("old.dll", "x")]), &dir, &users, || {}, |d| std::fs::create_dir(d)).unwrap();
        unpack(&packed(&[(VERSION_FILE, "2"), (EXE, "b")]), &dir, &users, || {}, |d| std::fs::create_dir(d)).unwrap();
        let bad = unpack(&packed(&[("../out.dll", "x")]), &dir, &users, || {}, |d| std::fs::create_dir(d));
        let state = (std::fs::read_to_string(dir.join(VERSION_FILE)).unwrap(), std::fs::read_to_string(dir.join(EXE)).unwrap(), dir.join("old.dll").exists(), accounts(&dir, no_link));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(state, ("2".into(), "b".into(), false, vec!["S-1-5-21-1".to_string()]));
        assert!(bad.is_err());
    }

    #[test]
    fn an_upgrade_that_cannot_replace_the_folder_leaves_it_whole() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("reader");
        std::fs::create_dir_all(dir.join(USERS)).unwrap();
        std::fs::write(dir.join(USERS).join("S-1-5-21-2"), "").unwrap();
        std::fs::write(dir.join(EXE), "a").unwrap();
        let held = std::fs::File::open(dir.join(EXE)).unwrap();
        let users = accounts(&dir, no_link);
        assert!(unpack(&packed(&[(VERSION_FILE, "2"), (EXE, "b")]), &dir, &users, || {}, |d| std::fs::create_dir(d)).is_err());
        drop(held);
        assert_eq!((accounts(&dir, no_link), std::fs::read_to_string(dir.join(EXE)).unwrap()), (users.clone(), "a".into()));
        unpack(&packed(&[(VERSION_FILE, "2"), (EXE, "b")]), &dir, &users, || {}, |d| std::fs::create_dir(d)).unwrap();
        assert!(!dir.with_extension("old").exists() && accounts(&dir, no_link) == users);
    }

    #[test]
    fn a_folder_others_can_change_is_told_apart() {
        assert!(only_admins_change(folder().unwrap().parent().unwrap()).unwrap(), "Program Files");
        let temp = tempfile::tempdir().unwrap();
        assert!(!only_admins_change(temp.path()).unwrap());
        // Made in a folder of the user's, it takes none of that folder's rights, and its owner has no more than others.
        let own = temp.path().join("own");
        make_folder_with(&own, FOLDER_RIGHTS).unwrap();
        assert!(only_admins_change(&own).unwrap());
        assert!(make_folder_with(&own, FOLDER_RIGHTS).is_err(), "one that is there is not taken over");
        let open = temp.path().join("open");
        make_folder_with(&open, "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;WD)").unwrap();
        assert!(!only_admins_change(&open).unwrap());
    }

    #[test]
    fn a_link_in_its_place_goes_and_its_target_stays() {
        let temp = tempfile::tempdir().unwrap();
        let (target, link) = (temp.path().join("target"), temp.path().join("link"));
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("keep.txt"), "x").unwrap();
        junction(&link, &target);
        assert!(!only_admins_change(&link).unwrap());
        unpack(&packed(&[(VERSION_FILE, "1"), (EXE, "a")]), &link, &[], || {}, |d| std::fs::create_dir(d)).unwrap();
        assert!(target.join("keep.txt").is_file() && !target.join(EXE).exists() && link.join(EXE).is_file());
    }

    #[test]
    fn the_package_never_carries_the_librarys_own_driver() {
        if PACKED.is_empty() {
            return; // A build without `npm run sensors`.
        }
        let zip = zip::ZipArchive::new(Cursor::new(PACKED)).unwrap();
        let names: Vec<_> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
        assert!([EXE, VERSION_FILE].iter().all(|f| names.iter().any(|n| n == f)), "{names:?}");
        assert!(!names.iter().any(|n| n.eq_ignore_ascii_case("BlackSharp.Driver.dll")), "HAWK");
        assert!(packed_version().is_some_and(|v| v.len() == 16));
    }

    #[test]
    fn the_task_runs_the_protected_file_as_system_and_the_account_may_only_start_it() {
        let xml = task_xml(Path::new(r"C:\Program Files\Ridge Sensors\ridge-sensors.exe"));
        assert!(xml.contains(r"<Command>C:\Program Files\Ridge Sensors\ridge-sensors.exe</Command>"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>") && xml.contains("<UserId>S-1-5-18</UserId>"));
        assert!(!xml.contains("Trigger") && !xml.contains("<Arguments>"));
        assert_eq!(task_rights("S-1-5-21-1").matches("S-1-5-21-1").count(), 1);
        assert!(task_rights("S-1-5-21-1").ends_with("(A;;FRFX;;;S-1-5-21-1)"));
    }
}
