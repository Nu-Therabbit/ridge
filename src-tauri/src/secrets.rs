//! API keys in Windows Credential Manager.
//!
//! The frontend can only set, delete and check whether a key exists. Only Rust can
//! read them (for HTTP calls), so no secret ever reaches the WebView.
//! Visible under Control Panel → Credential Manager → "Ridge/…".

#[cfg(windows)]
use windows::core::{HSTRING, PWSTR};
#[cfg(windows)]
use windows::Win32::Foundation::ERROR_NOT_FOUND;
#[cfg(windows)]
use windows::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
};

/// Allowed names, so the frontend can't create arbitrary entries.
const ALLOWED: &[&str] = &["ai.openrouter", "translate.deepl", "usage.deepseek", "usage.zai", "usage.claude-web"];

const PREFIX: &str = "Ridge/";

/// Calendar sources keep their ICS link or CalDAV password as `calendar.<source id>`, with the server it was entered for
/// (src-tauri/src/calendar.rs, `Stored`): only `calendar_secret_save` writes one, the page may only delete it here.
fn calendar_name(name: &str) -> bool {
    name.strip_prefix("calendar.").is_some_and(|id| !id.is_empty() && id.len() <= 24 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

fn custom_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 24 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// A Custom provider keeps its key as `usage.custom.<id>` (src-tauri/src/custom/mod.rs).
fn custom_name(name: &str) -> bool {
    name.strip_prefix("usage.custom.").is_some_and(custom_id)
}

/// Where the confirmation of a Custom provider's script is kept. Not a name `target_name` knows, so `secret_set` cannot write one.
fn confirmation_target(id: &str) -> Option<String> {
    custom_id(id).then(|| format!("{PREFIX}usage.custom-confirmed.{id}"))
}

pub(crate) fn custom_key(id: &str) -> Option<String> {
    read(&format!("usage.custom.{id}"))
}

pub(crate) fn custom_confirmation(id: &str) -> Option<String> {
    read_target(&confirmation_target(id)?)
}

#[cfg(windows)]
pub(crate) fn custom_confirm(id: &str, fingerprint: &str) -> Result<(), String> {
    write_target(&confirmation_target(id).ok_or("Unknown provider")?, fingerprint)
}

#[cfg(windows)]
pub(crate) fn custom_revoke(id: &str) -> Result<(), String> {
    let target = confirmation_target(id).ok_or("Unknown provider")?;
    delete_target(&target)
}

#[cfg(windows)]
pub(crate) fn custom_forget(id: &str) -> Result<(), String> {
    let target = confirmation_target(id).ok_or("Unknown provider")?;
    delete_target(&target)?;
    secret_delete(format!("usage.custom.{id}"))
}

fn target_name(name: &str) -> Result<String, String> {
    if !ALLOWED.contains(&name) && !calendar_name(name) && !custom_name(name) {
        return Err(format!("Unknown key: {name}"));
    }
    Ok(format!("{PREFIX}{name}"))
}

#[cfg(windows)]
fn read_target(target: &str) -> Option<String> {
    let target = HSTRING::from(target);
    unsafe {
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        CredReadW(&target, CRED_TYPE_GENERIC, None, &mut cred).ok()?;
        let blob = std::slice::from_raw_parts((*cred).CredentialBlob, (*cred).CredentialBlobSize as usize);
        let value = String::from_utf8(blob.to_vec()).ok();
        CredFree(cred as *const _);
        value
    }
}

#[cfg(windows)]
fn write_target(target: &str, value: &str) -> Result<(), String> {
    let mut blob = value.as_bytes().to_vec();
    let mut target_w: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target_w.as_mut_ptr()),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    unsafe { CredWriteW(&cred, 0) }.map_err(|e| e.message())
}

#[cfg(windows)]
fn delete_target(target: &str) -> Result<(), String> {
    let target = HSTRING::from(target);
    match unsafe { CredDeleteW(&target, CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(()),
        // Not existing isn't an error.
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        Err(e) => Err(e.message()),
    }
}

pub(crate) fn calendar_write(id: &str, record: &str) -> Result<(), String> {
    write_target(&target_name(&format!("calendar.{id}"))?, record)
}

pub fn read(name: &str) -> Option<String> {
    read_target(&target_name(name).ok()?)
}

#[tauri::command]
pub fn secret_set(name: String, value: String, state: tauri::State<'_, crate::custom::CustomState>) -> Result<(), String> {
    let target = target_name(&name)?;
    let value = value.trim();
    if value.is_empty() {
        secret_delete(name.clone())?;
    } else if calendar_name(&name) {
        return Err("A calendar's secret is saved with its server".into());
    } else {
        write_target(&target, value)?;
    }
    if let Some(id) = name.strip_prefix("usage.custom.") {
        state.clear(id);
    }
    Ok(())
}

/// Not a command: the webview deletes by setting an empty value.
pub fn secret_delete(name: String) -> Result<(), String> {
    delete_target(&target_name(&name)?)
}

#[tauri::command]
pub fn secret_has(name: String) -> bool {
    read(&name).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_use_the_ridge_prefix() {
        assert_eq!(target_name("ai.openrouter").unwrap(), "Ridge/ai.openrouter");
        assert_eq!(target_name("usage.zai").unwrap(), "Ridge/usage.zai");
        assert_eq!(target_name("calendar.k3x9a").unwrap(), "Ridge/calendar.k3x9a");
    }

    #[test]
    fn a_custom_providers_key_can_be_set_and_its_confirmation_cannot() {
        assert_eq!(target_name("usage.custom.k3x9a").unwrap(), "Ridge/usage.custom.k3x9a");
        assert_eq!(confirmation_target("k3x9a").unwrap(), "Ridge/usage.custom-confirmed.k3x9a");
        assert!(target_name("usage.custom-confirmed.k3x9a").is_err());
        assert!(target_name("usage.custom.").is_err() && target_name("usage.custom.a.b").is_err());
        assert!(confirmation_target("").is_none() && confirmation_target("../x").is_none());
    }

    #[test]
    fn unknown_names_are_rejected() {
        assert!(target_name("ai.other").is_err() && target_name("ai.openai").is_err());
        assert!(target_name("Notch/ai.openrouter").is_err());
        assert!(target_name("").is_err());
        assert!(target_name("calendar.").is_err());
        assert!(target_name("calendar.A/b").is_err());
    }
}
