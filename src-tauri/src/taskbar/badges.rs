//! The badges apps send through Windows' BadgeUpdateManager (a count, or a glyph such as `newMessage`), which Windows' taskbar
//! draws on their buttons and no API lets another program read: the new Outlook, Teams, Viber, Slack and other Store apps.
//!
//! Windows keeps them in the user's notification database (`wpndatabase.db`, SQLite in WAL mode, owned by WpnUserService). While
//! the bar runs, a thread watches that folder; half a second after its writes stop, and once a minute in case a change went
//! unnoticed, it compares the database's and its WAL's size and last-write time with those of its last copy. Only when they
//! differ, or ten minutes after that copy, does it copy both into a folder of Ridge's own, read the badges from the copy and
//! delete it: the files are a few MB, and copying them every minute would write GBs a day for data that rarely changes.
//! The live files are only ever opened for reading with every kind of sharing allowed, so the service never meets a lock of
//! Ridge's: a SQLite reader on the live files would write its read marks into their -shm and could hold back a checkpoint.
//! Windows' own SQLite (winsqlite3.dll) reads the copy; without it there are no badges. The bars get `taskbar://badges`, the
//! badges by lower-case AppUserModelID, each time they change.

use std::collections::BTreeMap;
use std::ffi::{c_void, CString};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use windows::core::{s, w, HSTRING};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject};

/// How long the folder's writes must stop before the badges are read: a toast is several writes.
const GATHER_MS: u32 = 500;
/// The look at the files' size and time without a change, and the wait before watching a folder that could not be watched again.
const SAFETY_MS: u32 = 60_000;
/// A copy even when the files look unchanged: NTFS may not move the last-write time of a file the service keeps open.
const FORCE: Duration = Duration::from_secs(600);
/// The glyphs a badge can carry (`<badge value="newMessage"/>`); `none` and anything else is no badge.
const GLYPHS: [&str; 12] = ["activity", "alarm", "alert", "attention", "available", "away", "busy", "error", "newMessage", "paused", "playing", "unavailable"];
/// 100 ns intervals from 1601 to 1970, to turn the clock into a FILETIME as the database keeps times.
const UNIX_EPOCH_FILETIME: i64 = 116_444_736_000_000_000;

/// One app's badge as the bars get it: a count above 0, or a glyph's name.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Badge {
    Count(u32),
    Glyph(&'static str),
}

/// A badge row of the database: its app's AppUserModelID, its XML, and when it expires (0: never) and arrived, as FILETIMEs.
#[derive(Debug)]
struct Row {
    app: String,
    payload: Vec<u8>,
    expiry: i64,
    arrival: i64,
}

/// The thread's stop event, as a number (a HANDLE does not cross threads), and the thread.
static WATCH: Mutex<Option<(isize, JoinHandle<()>)>> = Mutex::new(None);
/// What the bars last heard.
static SENT: Mutex<BTreeMap<String, Badge>> = Mutex::new(BTreeMap::new());
/// The files' stamps at the last copy, and when it was made.
static LAST_COPY: Mutex<Option<(Stamps, Instant)>> = Mutex::new(None);

/// What a badge's XML shows: `<badge value="3"/>` a count, `<badge value="busy"/>` a glyph; 0, `none`, an unknown glyph or
/// anything malformed shows nothing.
fn parse(payload: &str) -> Option<Badge> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(payload);
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) | Event::Empty(e) => {
                if AsRef::<str>::as_ref(&e.name()) != "badge" {
                    return None;
                }
                let value = e.attributes().flatten().find(|a| AsRef::<str>::as_ref(&a.key) == "value")?.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok()?;
                let value = value.trim();
                if let Ok(n) = value.parse::<u32>() {
                    return (n > 0).then_some(Badge::Count(n));
                }
                return GLYPHS.iter().find(|g| **g == value).map(|g| Badge::Glyph(g));
            }
            Event::Eof => return None,
            // The declaration, comments and white space before the element.
            _ => {}
        }
    }
}

/// Each app's badge from the rows, by lower-case AppUserModelID: its newest row that has not expired at `now`, when that shows one.
fn badges(rows: Vec<Row>, now: i64) -> BTreeMap<String, Badge> {
    let mut newest: BTreeMap<String, Row> = BTreeMap::new();
    for row in rows.into_iter().filter(|r| r.expiry <= 0 || r.expiry > now) {
        let app = row.app.trim().to_lowercase();
        if app.is_empty() || newest.get(&app).is_some_and(|n| n.arrival >= row.arrival) {
            continue;
        }
        newest.insert(app, row);
    }
    newest.into_iter().filter_map(|(app, row)| Some((app, parse(std::str::from_utf8(&row.payload).ok()?)?))).collect()
}

fn filetime_now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    UNIX_EPOCH_FILETIME + (since.as_nanos() / 100) as i64
}

/// The folder of the user's notification database.
fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\Windows\Notifications"))
}

/// Starts watching the badges (mod.rs `start`, with the bar).
pub(crate) fn watch(app: &AppHandle) {
    let mut watch = WATCH.lock().unwrap_or_else(|e| e.into_inner());
    if watch.is_some() {
        return;
    }
    let Ok(stop) = (unsafe { CreateEventW(None, true, false, None) }) else { return };
    let stop = stop.0 as isize;
    let app = app.clone();
    *watch = Some((stop, std::thread::spawn(move || run(&app, HANDLE(stop as _)))));
}

/// Stops watching (mod.rs `stop`): returns once the thread has ended, which it does at once unless a read is under way.
pub(crate) fn unwatch() {
    let Some((stop, thread)) = WATCH.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    let stop = HANDLE(stop as _);
    let _ = unsafe { SetEvent(stop) };
    let _ = thread.join();
    let _ = unsafe { CloseHandle(stop) };
    // The next bar hears them all again, from a new copy.
    SENT.lock().unwrap_or_else(|e| e.into_inner()).clear();
    *LAST_COPY.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The watch thread: a read at once, then one after each change and each SAFETY_MS, until the stop event is set.
fn run(app: &AppHandle, stop: HANDLE) {
    let Some(dir) = folder() else { return };
    loop {
        tell(app);
        let change = unsafe { FindFirstChangeNotificationW(&HSTRING::from(dir.as_os_str()), false, FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE) };
        if let Ok(change) = change {
            let stopped = changes(app, change, stop);
            let _ = unsafe { FindCloseChangeNotification(change) };
            if stopped {
                return;
            }
        } else if unsafe { WaitForSingleObject(stop, SAFETY_MS) } != WAIT_TIMEOUT {
            return;
        }
    }
}

/// Reads the badges GATHER_MS after the folder's writes stop, and every SAFETY_MS. True when the stop event is set or a wait failed;
/// false when the folder can no longer be watched, for `run` to watch it again.
fn changes(app: &AppHandle, change: HANDLE, stop: HANDLE) -> bool {
    let mut gathering = false;
    loop {
        let woke = unsafe { WaitForMultipleObjects(&[change, stop], false, if gathering { GATHER_MS } else { SAFETY_MS }) };
        if woke == WAIT_OBJECT_0 {
            gathering = true;
            if unsafe { FindNextChangeNotification(change) }.is_err() {
                return false;
            }
        } else if woke == WAIT_TIMEOUT {
            gathering = false;
            tell(app);
        } else {
            return true;
        }
    }
}

/// Every bar hears the badges when they differ from what they last heard; a failed read changes nothing.
fn tell(app: &AppHandle) {
    let Some(rows) = read() else { return };
    let now = badges(rows, filetime_now());
    {
        let mut sent = SENT.lock().unwrap_or_else(|e| e.into_inner());
        if *sent == now {
            return;
        }
        sent.clone_from(&now);
    }
    for (label, _) in super::screens::all() {
        let _ = app.emit_to(label, "taskbar://badges", &now);
    }
}

/// The badges for a bar page that has just loaded; `taskbar://badges` brings each change.
#[tauri::command]
pub fn taskbar_badges() -> BTreeMap<String, Badge> {
    SENT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The size and last-write time of the database and of its WAL (None: not there), from their metadata alone.
type Stamps = [Option<(u64, SystemTime)>; 2];

/// Copy now: the first read, a file whose size or time differs from the last copy's, or FORCE since that copy.
fn should_copy(last: Option<&(Stamps, Instant)>, now: &Stamps, at: Instant) -> bool {
    last.is_none_or(|(stamps, when)| stamps != now || at.saturating_duration_since(*when) >= FORCE)
}

fn stamps(dir: &Path) -> Stamps {
    ["wpndatabase.db", "wpndatabase.db-wal"].map(|name| std::fs::metadata(dir.join(name)).ok().and_then(|m| Some((m.len(), m.modified().ok()?))))
}

/// The badge rows of a copy of the database, which is deleted after; None when nothing changed since the last copy (`should_copy`),
/// or when it cannot be copied or read.
fn read() -> Option<Vec<Row>> {
    let live = folder()?;
    // No copy without the means to read it.
    sqlite()?;
    let (now, at) = (stamps(&live), Instant::now());
    {
        let mut last = LAST_COPY.lock().unwrap_or_else(|e| e.into_inner());
        if !should_copy(last.as_ref(), &now, at) {
            return None;
        }
        // Kept even when this copy fails: one the service wrote over meanwhile has other stamps by then, and is copied again.
        *last = Some((now, at));
    }
    let copy = std::env::temp_dir().join(format!("crest-badges-{}", std::process::id()));
    std::fs::create_dir_all(&copy).ok()?;
    let rows = copy_db(&live, &copy).and_then(|db| query(&db));
    let _ = std::fs::remove_dir_all(&copy);
    rows
}

/// The database and its WAL (which a checkpoint may have removed) copied into `to`; the -shm is not, SQLite builds it again
/// from the WAL. A write between the two copies can make them disagree: the read then fails or is a moment old, and the next fixes it.
fn copy_db(from: &Path, to: &Path) -> Option<PathBuf> {
    use std::os::windows::fs::OpenOptionsExt;
    let copy = |name: &str| -> std::io::Result<()> {
        let mut src = std::fs::OpenOptions::new().read(true).share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0).open(from.join(name))?;
        std::io::copy(&mut src, &mut std::fs::File::create(to.join(name))?).map(drop)
    };
    copy("wpndatabase.db").ok()?;
    match copy("wpndatabase.db-wal") {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => None,
        _ => Some(to.join("wpndatabase.db")),
    }
}

type Db = *mut c_void;
type Stmt = *mut c_void;

/// The few calls of winsqlite3.dll the read needs, loaded from System32 at the first read.
struct Sqlite {
    open: unsafe extern "system" fn(*const u8, *mut Db, i32, *const u8) -> i32,
    close: unsafe extern "system" fn(Db) -> i32,
    prepare: unsafe extern "system" fn(Db, *const u8, i32, *mut Stmt, *mut *const u8) -> i32,
    step: unsafe extern "system" fn(Stmt) -> i32,
    finalize: unsafe extern "system" fn(Stmt) -> i32,
    blob: unsafe extern "system" fn(Stmt, i32) -> *const c_void,
    bytes: unsafe extern "system" fn(Stmt, i32) -> i32,
    int64: unsafe extern "system" fn(Stmt, i32) -> i64,
}

fn sqlite() -> Option<&'static Sqlite> {
    static SQLITE: OnceLock<Option<Sqlite>> = OnceLock::new();
    SQLITE
        .get_or_init(|| unsafe {
            let lib = LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            macro_rules! f {
                ($name:expr) => {
                    std::mem::transmute(GetProcAddress(lib, $name)?)
                };
            }
            Some(Sqlite {
                open: f!(s!("sqlite3_open_v2")),
                close: f!(s!("sqlite3_close_v2")),
                prepare: f!(s!("sqlite3_prepare_v2")),
                step: f!(s!("sqlite3_step")),
                finalize: f!(s!("sqlite3_finalize")),
                blob: f!(s!("sqlite3_column_blob")),
                bytes: f!(s!("sqlite3_column_bytes")),
                int64: f!(s!("sqlite3_column_int64")),
            })
        })
        .as_ref()
}

const SQLITE_OK: i32 = 0;
const SQLITE_ROW: i32 = 100;
const SQLITE_DONE: i32 = 101;
/// Read-write: the copy's WAL is folded into a new -shm on opening. Only Ridge's copy is ever opened.
const SQLITE_OPEN_READWRITE: i32 = 0x2;
const QUERY: &str = "SELECT h.PrimaryId, n.Payload, n.ExpiryTime, n.ArrivalTime FROM Notification n JOIN NotificationHandler h ON h.RecordId = n.HandlerId WHERE n.Type = 'badge'";

/// The badge rows of the database at `path`; None when it cannot be opened or read to the end.
fn query(path: &Path) -> Option<Vec<Row>> {
    let api = sqlite()?;
    let path = CString::new(path.to_str()?).ok()?;
    let sql = CString::new(QUERY).ok()?;
    let mut db: Db = std::ptr::null_mut();
    unsafe {
        // A failed open still gives a handle to close.
        let opened = (api.open)(path.as_ptr().cast(), &mut db, SQLITE_OPEN_READWRITE, std::ptr::null()) == SQLITE_OK;
        let mut rows = Vec::new();
        let mut stmt: Stmt = std::ptr::null_mut();
        let mut done = false;
        if opened && (api.prepare)(db, sql.as_ptr().cast(), -1, &mut stmt, std::ptr::null_mut()) == SQLITE_OK && !stmt.is_null() {
            let column = |i: i32| -> Vec<u8> {
                let (data, len) = ((api.blob)(stmt, i), (api.bytes)(stmt, i));
                if data.is_null() || len <= 0 { Vec::new() } else { std::slice::from_raw_parts(data.cast::<u8>(), len as usize).to_vec() }
            };
            loop {
                match (api.step)(stmt) {
                    SQLITE_ROW => rows.push(Row { app: String::from_utf8_lossy(&column(0)).into_owned(), payload: column(1), expiry: (api.int64)(stmt, 2), arrival: (api.int64)(stmt, 3) }),
                    rc => {
                        done = rc == SQLITE_DONE;
                        break;
                    }
                }
            }
            (api.finalize)(stmt);
        }
        (api.close)(db);
        done.then_some(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(app: &str, payload: &str, expiry: i64, arrival: i64) -> Row {
        Row { app: app.into(), payload: payload.as_bytes().to_vec(), expiry, arrival }
    }

    #[test]
    fn a_payload_is_a_count_a_glyph_or_nothing() {
        assert_eq!(parse(r#"<badge value="3"/>"#), Some(Badge::Count(3)));
        assert_eq!(parse(r#"<?xml version="1.0"?> <badge version="1" value=" 120 "></badge>"#), Some(Badge::Count(120)));
        assert_eq!(parse(r#"<badge value="newMessage"/>"#), Some(Badge::Glyph("newMessage")));
        assert_eq!(parse(r#"<badge value="busy"/>"#), Some(Badge::Glyph("busy")));
        for nothing in [r#"<badge value="0"/>"#, r#"<badge value="none"/>"#, r#"<badge value="sparkles"/>"#, r#"<badge value="-2"/>"#, r#"<badge/>"#, r#"<tile value="3"/>"#, "<badge value=", "", "garbage"] {
            assert_eq!(parse(nothing), None, "{nothing}");
        }
    }

    #[test]
    fn each_app_shows_its_newest_badge_that_has_not_expired() {
        let rows = vec![
            row("MSTeams_8wekyb3d8bbwe!MSTeams", r#"<badge value="0"/>"#, 0, 134382734547486124),
            row("Microsoft.OutlookForWindows_8wekyb3d8bbwe!Microsoft.OutlookforWindows", r#"<badge value="2"/>"#, 0, 10),
            row("Microsoft.OutlookForWindows_8wekyb3d8bbwe!Microsoft.OutlookforWindows", r#"<badge value="5"/>"#, 0, 20),
            row("Old!App", r#"<badge value="4"/>"#, 50, 10),
            row("Later!App", r#"<badge value="alert"/>"#, 200, 10),
            row("Bad!App", "<badge value=", 0, 10),
            row("", r#"<badge value="1"/>"#, 0, 10),
        ];
        let got = badges(rows, 100);
        assert_eq!(
            got,
            BTreeMap::from([
                ("later!app".to_string(), Badge::Glyph("alert")),
                ("microsoft.outlookforwindows_8wekyb3d8bbwe!microsoft.outlookforwindows".to_string(), Badge::Count(5)),
            ])
        );
        // A newer row of 0 clears an older count.
        let cleared = badges(vec![row("A!b", r#"<badge value="3"/>"#, 0, 1), row("A!b", r#"<badge value="0"/>"#, 0, 2)], 100);
        assert!(cleared.is_empty());
    }

    #[test]
    fn badges_reach_the_bars_as_numbers_and_names() {
        let sent = BTreeMap::from([("a!b".to_string(), Badge::Count(3)), ("c!d".to_string(), Badge::Glyph("away"))]);
        assert_eq!(serde_json::to_string(&sent).unwrap(), r#"{"a!b":3,"c!d":"away"}"#);
    }

    #[test]
    fn the_database_is_copied_only_when_it_changed_or_after_ten_minutes() {
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000);
        let later = t + std::time::Duration::from_secs(5);
        let stamps: Stamps = [Some((1_048_576, t)), Some((3_000_000, t))];
        let at = Instant::now();
        let last = (stamps, at);
        // First read.
        assert!(should_copy(None, &stamps, at));
        // Nothing changed, a minute on and just under the forced read.
        assert!(!should_copy(Some(&last), &stamps, at + Duration::from_secs(60)));
        assert!(!should_copy(Some(&last), &stamps, at + FORCE - Duration::from_secs(1)));
        // The WAL grew, or its time moved, or it went (a checkpoint).
        assert!(should_copy(Some(&last), &[Some((1_048_576, t)), Some((3_100_000, t))], at));
        assert!(should_copy(Some(&last), &[Some((1_048_576, t)), Some((3_000_000, later))], at));
        assert!(should_copy(Some(&last), &[Some((1_048_576, later)), Some((3_000_000, t))], at));
        assert!(should_copy(Some(&last), &[Some((1_048_576, t)), None], at));
        // Unchanged, but ten minutes on: NTFS may not have moved the time of a file the service keeps open.
        assert!(should_copy(Some(&last), &stamps, at + FORCE));
    }

    #[test]
    fn the_clock_is_a_filetime() {
        // 2026 lies between these, as FILETIMEs.
        assert!((134_000_000_000_000_000..135_000_000_000_000_000).contains(&filetime_now()));
    }

    /// Reads a copy of this PC's real database, as the bar does: `cargo test --lib badges -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn reads_this_pcs_database() {
        let rows = read().expect("the copy could not be read");
        println!("{} badge rows", rows.len());
        for r in &rows {
            println!("{} {:?} expiry {} arrival {}", r.app, String::from_utf8_lossy(&r.payload), r.expiry, r.arrival);
        }
        println!("{:?}", badges(rows, filetime_now()));
        // Unless the service wrote meanwhile, the files are unchanged and nothing is copied.
        println!("copied again at once: {}", read().is_some());
    }
}
