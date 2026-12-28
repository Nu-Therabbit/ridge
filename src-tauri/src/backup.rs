//! Backups of Ridge's saved data. The frontend collects the data (every `notch:` entry of the web view's storage) and checks
//! a file before it restores it (src/lib/backup.ts); this side writes the file into Documents\Ridge\Backups,
//! reads the one the user picks and finds the newest by its name. API keys and passwords are never in it: they stay in the
//! system's credential store.
//! Errors are short codes the settings translate.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use jiff::civil::DateTime;
use serde::Serialize;
use tauri::{AppHandle, Manager, WebviewWindow};

use crate::picker::{self, Pick};

/// A backup takes a few hundred KB; a file far past that is not one.
const MAX_BYTES: u64 = 32 * 1024 * 1024;

/// A backup's file name: this, a space and the local time.
const BACKUP: &str = "Ridge backup";
const STAMP: &str = "%Y-%m-%d %H%M%S";

/// Documents/Ridge/Backups, which may not exist yet.
fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().document_dir().map_err(|_| "no-folder")?.join("Ridge").join("Backups"))
}

/// Writes `text` as a new file, "Ridge backup 2026-11-10 140501.json" ("Ridge before restore …" for the copy of the data
/// a restore replaces), next to the earlier ones; its path.
#[tauri::command]
pub async fn backup_save(text: String, before_restore: bool, app: AppHandle) -> Result<String, String> {
    if text.len() as u64 > MAX_BYTES {
        return Err("too-big".into());
    }
    let dir = folder(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        fs::create_dir_all(&dir).map_err(|_| "no-folder")?;
        let prefix = if before_restore { "Ridge before restore" } else { BACKUP };
        let base = format!("{prefix} {}", jiff::Zoned::now().strftime(STAMP));
        let (path, mut file) = create(&dir, &base).map_err(|_| "write")?;
        if file.write_all(text.as_bytes()).and_then(|_| file.sync_all()).is_err() {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err("write".to_string());
        }
        Ok(path.to_string_lossy().into_owned())
    })
    .await
    .map_err(|_| "write".to_string())?
}

/// A new file `<base>.json` in `dir`, or `<base> (2).json` and on while the name is taken; never one that exists.
fn create(dir: &Path, base: &str) -> std::io::Result<(PathBuf, File)> {
    let mut n = 1;
    loop {
        let path = dir.join(if n == 1 { format!("{base}.json") } else { format!("{base} ({n}).json") });
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 1000 => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Asks for a backup file, starting in the backups folder, and returns its text; None when the picker was cancelled.
#[tauri::command]
pub async fn backup_open(app: AppHandle, window: WebviewWindow) -> Result<Option<String>, String> {
    let dir = folder(&app).ok().filter(|d| d.is_dir());
    let Some(path) = picker::pick(Pick::File { name: "Ridge backup", exts: &["json"], dir }, &window).await else { return Ok(None) };
    tauri::async_runtime::spawn_blocking(move || read(Path::new(&path)).map(Some)).await.map_err(|_| "unreadable".to_string())?
}

/// The newest backup the user made. `made` is the local time in its name, "2026-11-10T14:05:01".
#[derive(Debug, PartialEq, Serialize)]
pub struct Latest {
    path: String,
    made: String,
}

/// The newest backup in the backups folder; None without one.
#[tauri::command]
pub async fn backup_latest(app: AppHandle) -> Result<Option<Latest>, String> {
    let dir = folder(&app)?;
    tauri::async_runtime::spawn_blocking(move || latest(&dir)).await.map_err(|_| "unreadable".to_string())?
}

/// By the names alone: a file's own time changes when it is copied or synced. No file is opened.
fn latest(dir: &Path) -> Result<Option<Latest>, String> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("unreadable".into()),
    };
    // A listing that breaks off could miss the newest, so it is no answer.
    let entries: Vec<_> = entries.collect::<Result<_, _>>().map_err(|_| "unreadable")?;
    let newest = entries
        .into_iter()
        .filter_map(|entry| Some((made(entry.file_name().to_str()?)?, entry)))
        .filter(|(_, entry)| entry.metadata().is_ok_and(|m| m.is_file() && m.len() > 0))
        .max_by_key(|(made, _)| *made);
    Ok(newest.map(|((at, _), entry)| Latest {
        path: entry.path().to_string_lossy().into_owned(),
        made: at.strftime("%Y-%m-%dT%H:%M:%S").to_string(),
    }))
}

/// When the backup of this file name was made and its number within that second; None for any name `backup_save` does not
/// give a backup, the copies a restore makes among them.
fn made(name: &str) -> Option<(DateTime, u32)> {
    let base = name.strip_prefix(BACKUP)?.strip_prefix(' ')?.strip_suffix(".json")?;
    let (time, number) = match base.split_once(" (") {
        Some((time, rest)) => (time, rest.strip_suffix(')')?.parse().ok().filter(|n| *n > 1)?),
        None => (base, 1),
    };
    let at = DateTime::strptime(STAMP, time).ok()?;
    // Reading is more lenient than writing ("2026-12-1", "(02)"): only the exact name counts.
    let exact = if number == 1 { at.strftime(STAMP).to_string() } else { format!("{} ({number})", at.strftime(STAMP)) };
    (exact == base).then_some((at, number))
}

/// The file's text, at most `MAX_BYTES` read: anything larger, or not UTF-8, is no backup.
fn read(path: &Path) -> Result<String, String> {
    let mut text = String::new();
    File::open(path).and_then(|f| f.take(MAX_BYTES + 1).read_to_string(&mut text)).map_err(|_| "unreadable")?;
    if text.len() as u64 > MAX_BYTES {
        return Err("too-big".into());
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_name_never_replaces_an_earlier_backup() {
        let dir = std::env::temp_dir().join(format!("crest-backup-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (first, _) = create(&dir, "Ridge backup 2026-11-10 140501").unwrap();
        let (second, _) = create(&dir, "Ridge backup 2026-11-10 140501").unwrap();
        assert_eq!(first.file_name().unwrap(), "Ridge backup 2026-11-10 140501.json");
        assert_eq!(second.file_name().unwrap(), "Ridge backup 2026-11-10 140501 (2).json");
        fs::write(&first, "x".repeat(10)).unwrap();
        assert_eq!(read(&first).unwrap().len(), 10);
        assert_eq!(read(&dir.join("missing.json")), Err("unreadable".to_string()));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A folder with these files, each holding `{}`.
    fn holding(names: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for name in names {
            fs::write(dir.path().join(name), "{}").unwrap();
        }
        dir
    }

    fn newest(dir: &Path) -> Option<(String, String)> {
        latest(dir).unwrap().map(|l| (Path::new(&l.path).file_name().unwrap().to_string_lossy().into_owned(), l.made))
    }

    #[test]
    fn the_latest_backup_goes_by_the_date_in_its_name() {
        // Written last, so the file's own time would pick the oldest.
        let dir = holding(&["Ridge backup 2026-11-10 140501.json", "Ridge backup 2026-12-01 090000.json", "Ridge backup 2025-12-31 235959.json"]);
        assert_eq!(newest(dir.path()), Some(("Ridge backup 2026-12-01 090000.json".into(), "2026-12-01T09:00:00".into())));
    }

    #[test]
    fn of_backups_from_one_second_the_highest_number_is_the_latest() {
        let base = "Ridge backup 2026-11-10 140501";
        let dir = holding(&[&format!("{base} (10).json"), &format!("{base} (2).json"), &format!("{base}.json")]);
        assert_eq!(newest(dir.path()), Some((format!("{base} (10).json"), "2026-11-10T14:05:01".into())));
    }

    #[test]
    fn only_whole_backups_the_user_made_count() {
        let dir = holding(&[
            "Ridge backup 2026-01-02 030405.json",
            "Ridge before restore 2026-12-01 090000.json",
            "Crest backup 2026-12-01 090000.json",
            "Ridge backup 2026-12-01 090000 - Copy.json",
            "Ridge backup 2026-12-01 090000.json.tmp",
            "Ridge backup 2026-12-01 090000 (1).json",
            "Ridge backup 2026-12-01 090000 (02).json",
            "Ridge backup 2026-13-01 090000.json",
            "Ridge backup 2026-02-30 090000.json",
            "Ridge backup 2026-12-1 90000.json",
            "Ridge backup .json",
        ]);
        fs::write(dir.path().join("Ridge backup 2026-12-02 090000.json"), "").unwrap();
        fs::create_dir(dir.path().join("Ridge backup 2026-12-03 090000.json")).unwrap();
        assert_eq!(newest(dir.path()).unwrap().0, "Ridge backup 2026-01-02 030405.json");
    }

    #[test]
    fn no_folder_and_no_backup_are_none_and_an_unreadable_folder_an_error() {
        let dir = holding(&["notes.txt"]);
        assert_eq!(latest(dir.path()), Ok(None));
        assert_eq!(latest(&dir.path().join("missing")), Ok(None));
        assert_eq!(latest(&dir.path().join("notes.txt")), Err("unreadable".to_string()));
    }

    #[test]
    fn a_backup_just_made_is_the_latest() {
        let dir = holding(&["Ridge backup 2026-11-10 140501.json"]);
        let (path, mut file) = create(dir.path(), "Ridge backup 2026-11-10 140501").unwrap();
        file.write_all(b"{}").unwrap();
        drop(file);
        assert_eq!(latest(dir.path()).unwrap().unwrap().path, path.to_string_lossy());
    }

    #[test]
    fn the_settings_may_ask_for_the_latest_backup() {
        assert!(crate::command_allowed("settings", "backup_latest"));
        let sent = serde_json::to_value(Latest { path: "p".into(), made: "2026-11-10T14:05:01".into() }).unwrap();
        assert_eq!(sent, serde_json::json!({ "path": "p", "made": "2026-11-10T14:05:01" }));
    }
}
