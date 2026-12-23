//! Files dropped on the notch (the Shelf): what kind each one is, and opening, copying,
//! previewing and revealing them. Originals are never modified.

use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;

use serde::Serialize;

pub(crate) const IMAGE_IN: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif", "ico", "tif", "tiff", "dds", "tga"];
const AUDIO_IN: &[&str] = &["mp3", "wav", "flac", "m4a", "aac", "ogg", "opus", "wma"];
const VIDEO_IN: &[&str] = &["mp4", "mov", "mkv", "avi", "webm", "wmv", "m4v"];
const DOC_IN: &[&str] = &["txt", "md", "markdown", "html", "htm", "pdf", "docx"];
const TABLE_IN: &[&str] = &["xlsx", "xlsm", "xls", "ods", "csv", "tsv"];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    path: String,
    name: String,
    /// "image" | "audio" | "video" | "document" | "table" | "other"
    kind: &'static str,
    ext: String,
    size: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    files: Vec<FileInfo>,
}

// async: a file on an unreachable network drive can stall a stat for a long time, not on the main thread.
#[tauri::command(async)]
pub fn convert_probe(paths: Vec<String>) -> Probe {
    let files = paths
        .into_iter()
        .filter_map(|p| {
            let path = PathBuf::from(&p);
            let meta = std::fs::metadata(&path).ok().filter(|m| m.is_file())?;
            let ext = extension(&path);
            Some(FileInfo {
                name: path.file_name()?.to_string_lossy().into_owned(),
                kind: kind_of(&ext),
                ext,
                size: meta.len(),
                path: p,
            })
        })
        .collect();
    Probe { files }
}

/// Opens a file with its default app, off the main thread: a path on a network share that does not answer stalls both the check
/// and the open for seconds.
#[tauri::command]
pub async fn open_path(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        if !Path::new(&path).exists() {
            return Err("Datei nicht mehr vorhanden".into());
        }
        // The associated app; not through `explorer <file>`, which splits a name with a comma. On an STA thread, as the main
        // thread was, since shell extensions expect one.
        #[cfg(windows)]
        crate::environment::refresh();
        crate::launcher::on_sta(move || crate::open_url(&path)).unwrap_or_else(|| Err("open-failed".into()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Puts files on the clipboard (Ctrl+V in Explorer pastes them).
#[tauri::command(async)]
pub fn copy_files(paths: Vec<String>) -> Result<(), String> {
    let files: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).filter(|p| p.exists()).collect();
    if files.is_empty() {
        return Err("Dateien nicht mehr vorhanden".into());
    }
    arboard::Clipboard::new().and_then(|mut c| c.set().file_list(&files)).map_err(|e| e.to_string())
}

/// A file on one of this PC's own drives. The Shelf draws its pictures by itself, and its list can come from a backup: a path
/// on another machine (`\\host\share`, a device path, a mapped network drive, a link to one of these) would connect there and offer
/// the user's sign-in. Looks at the drive and, one by one from its root, at the folders, without following any link.
fn on_this_pc(path: &str) -> bool {
    let b = path.as_bytes();
    if !(b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')) {
        return false;
    }
    #[cfg(windows)]
    {
        /// Removable, fixed, CD and RAM disk; they live in a feature Ridge does not turn on (as in taskbar/jumplist.rs).
        const LOCAL_DRIVES: [u32; 4] = [2, 3, 5, 6];
        let root = windows::core::HSTRING::from(format!("{}:\\", b[0] as char));
        LOCAL_DRIVES.contains(&unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(&root) }) && !through_a_link(Path::new(path))
    }
    #[cfg(not(windows))]
    true
}

/// Whether a symbolic link or a junction is on the way to `path` or is `path`, or that cannot be told. Where it leads is not
/// looked at. Folders of a cloud drive are no links.
#[cfg(windows)]
fn through_a_link(path: &Path) -> bool {
    let mut at = PathBuf::new();
    path.components().any(|part| {
        at.push(part);
        // `C:` alone is the current folder of that drive.
        !matches!(part, std::path::Component::Prefix(_)) && std::fs::symlink_metadata(&at).map_or(true, |m| m.file_type().is_symlink())
    })
}

/// Preview for image files on this PC (PNG data URL), otherwise None.
#[tauri::command]
pub async fn file_preview(path: String) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = Path::new(&path);
        (on_this_pc(&path) && crate::clipboard::is_image_file(p)).then(|| crate::clipboard::file_thumbnail(p)).flatten()
    })
    .await
    .ok()
    .flatten()
}

/// Shows the file selected in Explorer.
#[tauri::command(async)]
pub fn reveal_file(path: String) -> Result<(), String> {
    // Explorer opens Documents for a path it cannot find.
    if !Path::new(&path).exists() {
        return Err("Datei nicht mehr vorhanden".into());
    }
    #[cfg(windows)]
    let opened = {
        use std::os::windows::process::CommandExt;
        if path.contains('"') {
            return Err("bad-path".into());
        }
        // Explorer only reads /select,"path"; std quotes the whole argument when the name has a space,
        // and Explorer then falls back to opening Documents.
        crate::opener().raw_arg(format!("/select,\"{path}\"")).spawn()
    };
    opened.map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(windows)]
pub(crate) fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn kind_of(ext: &str) -> &'static str {
    if IMAGE_IN.contains(&ext) {
        "image"
    } else if AUDIO_IN.contains(&ext) {
        "audio"
    } else if VIDEO_IN.contains(&ext) {
        "video"
    } else if DOC_IN.contains(&ext) {
        "document"
    } else if TABLE_IN.contains(&ext) {
        "table"
    } else {
        "other"
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::on_this_pc;

    #[test]
    fn a_link_on_the_way_is_not_followed() {
        let temp = tempfile::tempdir().unwrap();
        // The temp folder's own path may go through a link.
        let base = std::fs::canonicalize(temp.path()).unwrap();
        let base = std::path::Path::new(base.to_str().unwrap().trim_start_matches(r"\\?\"));
        let (real, link) = (base.join("real"), base.join("link"));
        std::fs::create_dir(&real).unwrap();
        std::fs::write(real.join("a.png"), "x").unwrap();
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).args([&link, &real]).output().unwrap().status.success());
        let ok = |p: std::path::PathBuf| on_this_pc(p.to_str().unwrap());
        assert!(link.join("a.png").is_file());
        assert!(ok(real.join("a.png")));
        assert!(!ok(link.join("a.png")) && !ok(link.clone()) && !ok(real.join("missing.png")));
    }

    #[test]
    fn only_paths_on_this_pcs_drives_are_previewed() {
        let windows = std::env::var("SystemRoot").unwrap();
        assert!(on_this_pc(&windows) && on_this_pc(&windows.replace('\\', "/")));
        for path in [
            r"\\host\share\a.png",
            "//host/share/a.png",
            r"\/host\share\a.png",
            r"\\?\UNC\host\share\a.png",
            r"\\.\UNC\host\share\a.png",
            r"\??\UNC\host\share\a.png",
            r"\\host@80\dav\a.png",
            "file://host/share/a.png",
            r"C:a.png",
            r"\a.png",
            "a.png",
            "",
        ] {
            assert!(!on_this_pc(path), "{path}");
        }
    }
}
