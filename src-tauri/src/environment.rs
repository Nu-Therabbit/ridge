//! The environment variables of apps opened from Ridge: as set in Windows now, not as they were when Ridge started (#222).

use std::collections::HashSet;
use std::ffi::{c_void, OsString};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{Mutex, OnceLock};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::{TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_QUERY};
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock, SetEnvironmentVariableW};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// The user's environment as a new logon would build it, so PATH changes made after Ridge
/// started reach the apps opened from it. Freed on drop.
struct Environment(*mut c_void);

impl Drop for Environment {
    fn drop(&mut self) {
        let _ = unsafe { DestroyEnvironmentBlock(self.0) };
    }
}

/// None when any step fails.
unsafe fn fresh_environment() -> Option<Environment> {
    let mut token = HANDLE::default();
    OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_IMPERSONATE, &mut token).ok()?;
    let token = OwnedHandle::from_raw_handle(token.0);
    let mut block = std::ptr::null_mut();
    CreateEnvironmentBlock(&mut block, Some(HANDLE(token.as_raw_handle())), false).ok()?;
    Some(Environment(block))
}

/// Parses a Windows UTF-16 double-NUL-terminated environment block into `(key, value)` pairs.
fn parse_env_wide(wide: &[u16]) -> Vec<(OsString, OsString)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < wide.len() {
        let len = wide[i..].iter().position(|&c| c == 0).unwrap_or(wide.len() - i);
        if len == 0 {
            break;
        }
        let entry = &wide[i..i + len];
        // Skip cmd's internal drive-working-directory entries like `=C:=C:\...`.
        if entry[0] != b'=' as u16 {
            if let Some(eq) = entry.iter().position(|&c| c == b'=' as u16) {
                if eq > 0 {
                    out.push((OsString::from_wide(&entry[..eq]), OsString::from_wide(&entry[eq + 1..])));
                }
            }
        }
        i += len + 1;
    }
    out
}

/// Reads the double-NUL-terminated UTF-16 block from `CreateEnvironmentBlock` into pairs.
/// Returns an empty list if the terminating double NUL is not found within `MAX_U16`, so callers skip rather than apply a truncated block.
unsafe fn read_env_block(ptr: *const u16) -> Vec<(OsString, OsString)> {
    if ptr.is_null() {
        return Vec::new();
    }
    // Find the terminating double NUL (bounded so a malformed block can never scan forever).
    const MAX_U16: usize = 512 * 1024;
    let mut len = 0usize;
    let mut found = false;
    while len + 1 < MAX_U16 {
        let a = *ptr.add(len);
        let b = *ptr.add(len + 1);
        len += 1;
        if a == 0 && b == 0 {
            len += 1;
            found = true;
            break;
        }
    }
    if !found {
        return Vec::new();
    }
    parse_env_wide(std::slice::from_raw_parts(ptr, len))
}

/// Computes variables to set and previously tracked variables to remove, plus the updated tracked key set (#222).
fn env_diff<'a>(
    tracked: &HashSet<String>,
    fresh: &'a [(OsString, OsString)],
    current: impl Fn(&OsString) -> Option<OsString>,
) -> (Vec<(&'a OsString, &'a OsString)>, Vec<String>, HashSet<String>) {
    let mut next_keys = HashSet::with_capacity(fresh.len());
    let mut to_set = Vec::new();
    for (k, v) in fresh {
        let name = k.to_string_lossy().to_ascii_lowercase();
        // WebView2 reads these as a Ridge window opens: changed while Ridge runs, they would give the next window options the
        // running ones lack, which WebView2 refuses. They take effect at Ridge's next start.
        if name.starts_with("webview2_") {
            continue;
        }
        if current(k).as_ref() != Some(v) {
            to_set.push((k, v));
        }
        next_keys.insert(name);
    }
    let mut to_remove: Vec<String> = tracked.iter().filter(|old| !next_keys.contains(*old)).cloned().collect();
    to_remove.sort();
    (to_set, to_remove, next_keys)
}

/// Refreshes Ridge's own process environment from the current user and system registry blocks (`CreateEnvironmentBlock`),
/// so apps launched via `ShellExecuteW` / `ShellExecuteExW` see variables added, changed or removed after Ridge started (#222).
pub fn refresh() {
    static TRACKED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let lock = TRACKED.get_or_init(|| Mutex::new(HashSet::new()));
    let mut tracked = lock.lock().unwrap_or_else(|e| e.into_inner());
    let Some(env) = (unsafe { fresh_environment() }) else { return };
    let pairs = unsafe { read_env_block(env.0 as *const u16) };
    if pairs.is_empty() {
        return;
    }
    let (to_set, to_remove, next_keys) = env_diff(&tracked, &pairs, |k| std::env::var_os(k));
    for (k, v) in to_set {
        let _ = unsafe { SetEnvironmentVariableW(&HSTRING::from(k.as_os_str()), &HSTRING::from(v.as_os_str())) };
    }
    for old in to_remove {
        let _ = unsafe { SetEnvironmentVariableW(&HSTRING::from(old.as_str()), PCWSTR::null()) };
    }
    *tracked = next_keys;
}

#[cfg(test)]
mod tests {
    use super::{env_diff, parse_env_wide};
    use std::collections::{HashMap, HashSet};
    use std::ffi::OsString;

    #[test]
    fn parses_windows_unicode_environment_blocks() {
        let mut wide: Vec<u16> = Vec::new();
        for s in ["=C:=C:\\Users", "RIDGE_TEST=hello", "COMPLEX=a=b=c", "EMPTY="] {
            wide.extend(s.encode_utf16());
            wide.push(0);
        }
        wide.push(0);
        // Trailing garbage after double-NUL must be ignored.
        wide.extend("IGNORED=1".encode_utf16());
        wide.push(0);
        let pairs = parse_env_wide(&wide);
        assert_eq!(
            pairs,
            vec![
                (OsString::from("RIDGE_TEST"), OsString::from("hello")),
                (OsString::from("COMPLEX"), OsString::from("a=b=c")),
                (OsString::from("EMPTY"), OsString::from("")),
            ]
        );
    }

    #[test]
    fn env_diff_plans_adds_updates_and_removals() {
        let tracked: HashSet<String> = ["keep", "update", "removed"].into_iter().map(String::from).collect();
        let current: HashMap<String, OsString> = [
            ("keep", "same"),
            ("update", "old"),
            ("removed", "gone"),
            ("process_only", "untouched"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), OsString::from(v)))
        .collect();
        let fresh = vec![
            (OsString::from("KEEP"), OsString::from("same")),
            (OsString::from("UPDATE"), OsString::from("new")),
            (OsString::from("ADDED"), OsString::from("val")),
        ];
        let (to_set, to_remove, next_keys) = env_diff(&tracked, &fresh, |k| current.get(&k.to_string_lossy().to_ascii_lowercase()).cloned());
        assert_eq!(
            to_set,
            vec![
                (&OsString::from("UPDATE"), &OsString::from("new")),
                (&OsString::from("ADDED"), &OsString::from("val")),
            ]
        );
        assert_eq!(to_remove, vec!["removed".to_owned()]);
        assert_eq!(next_keys, ["keep", "update", "added"].into_iter().map(String::from).collect());
    }

    #[test]
    fn env_diff_leaves_webview2_variables_alone() {
        let fresh = vec![
            (OsString::from("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"), OsString::from("--disable-gpu")),
            (OsString::from("WebView2_User_Data_Folder"), OsString::from(r"D:\wv")),
            (OsString::from("Path"), OsString::from(r"C:\bin")),
        ];
        let (to_set, to_remove, next_keys) = env_diff(&HashSet::new(), &fresh, |_| None);
        assert_eq!(to_set, vec![(&OsString::from("Path"), &OsString::from(r"C:\bin"))]);
        assert!(to_remove.is_empty());
        assert_eq!(next_keys, ["path"].into_iter().map(String::from).collect());
    }
}
