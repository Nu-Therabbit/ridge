//! The system's picker for a file, over the notch: for restoring a backup, a notice sound and an app for the Launcher.
//! The frontend keeps the notch open meanwhile (`holdOpen`), as the dialog takes the pointer and the focus away from it.

use std::path::PathBuf;

use tauri::WebviewWindow;

/// What the picker asks for: a file of one kind (the kind's name in the dialog and its extensions), shown first in `dir`
/// when there is one (else where the system's picker was last).
pub enum Pick {
    File { name: &'static str, exts: &'static [&'static str], dir: Option<PathBuf> },
}

/// The chosen path, None when cancelled.
#[cfg(windows)]
pub async fn pick(what: Pick, window: &WebviewWindow) -> Option<String> {
    let owner = window.hwnd().ok()?.0 as isize;
    let (tx, rx) = tokio::sync::oneshot::channel();
    // The dialog needs a thread of its own in a single-threaded COM apartment.
    std::thread::spawn(move || {
        let _ = tx.send(dialog(what, owner));
    });
    rx.await.ok().flatten()
}

#[cfg(windows)]
fn dialog(what: Pick, owner: isize) -> Option<String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, FOS_FORCEFILESYSTEM, FOS_NODEREFERENCELINKS, SIGDN_FILESYSPATH};
    // The filter's texts, alive until the dialog is gone.
    let Pick::File { name, exts, dir } = what;
    let spec = exts.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
    // Asking for shortcuts: the shortcut itself, not the file it points to.
    let links = exts.iter().any(|e| matches!(*e, "lnk" | "url"));
    let (label, spec) = (HSTRING::from(format!("{name} ({spec})")), HSTRING::from(spec));
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = (|| {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let mut options = dialog.GetOptions().ok()? | FOS_FORCEFILESYSTEM;
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(label.as_ptr()), pszSpec: PCWSTR(spec.as_ptr()) }]).ok()?;
            // A folder that cannot be opened is skipped: the dialog then starts where it was last.
            if let Some(folder) = dir.and_then(|d| SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(d.as_os_str()), None).ok()) {
                let _ = dialog.SetFolder(&folder);
            }
            if links {
                options |= FOS_NODEREFERENCELINKS;
            }
            dialog.SetOptions(options).ok()?;
            // Cancelling returns an error.
            dialog.Show(Some(HWND(owner as *mut _))).ok()?;
            let path = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let text = path.to_string().ok();
            CoTaskMemFree(Some(path.0 as _));
            text
        })();
        CoUninitialize();
        result
    }
}
