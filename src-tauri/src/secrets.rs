//! API keys in Windows Credential Manager (on a Mac in the login Keychain, service "Ridge", account "Ridge/<name>").
//!
//! The frontend can only set, delete and check whether a key exists. Only Rust can
//! read them (for HTTP calls), so no secret ever reaches the WebView.
//! Visible under Control Panel → Credential Manager → "Ridge/…".

#[cfg(windows)]
use windows::core::{HSTRING, PWSTR};
#[cfg(windows)]
use windows::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
};

/// Allowed names, so the frontend can't create arbitrary entries.
const ALLOWED: &[&str] = &["t212.key", "t212.secret", "ai.anthropic", "ai.openai", "ai.openrouter", "ai.gemini", "ai.custom", "discord.secret", "discord.token", "usage.deepseek", "usage.zai", "usage.claude-web", "github.token", "stripe.key", "cloudflare.token", "kraken.key", "kraken.secret", "coinbase.key", "coinbase.secret", "binance.key", "binance.secret", "bitpanda.key", "etoro.key", "etoro.user", "ibkr.token", "ibkr.query"];

const PREFIX: &str = "Ridge/";

/// Calendar sources keep their ICS link or CalDAV password as `calendar.<source id>` (src-tauri/src/calendar.rs).
fn calendar_name(name: &str) -> bool {
    name.strip_prefix("calendar.").is_some_and(|id| !id.is_empty() && id.len() <= 24 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

fn target_name(name: &str) -> Result<String, String> {
    if !ALLOWED.contains(&name) && !calendar_name(name) {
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
fn delete_target(target: &str) {
    let target = HSTRING::from(target);
    // Not existing isn't an error.
    let _ = unsafe { CredDeleteW(&target, CRED_TYPE_GENERIC, None) };
}

#[cfg(target_os = "macos")]
const SERVICE: &str = "Ridge";

#[cfg(target_os = "macos")]
fn read_target(target: &str) -> Option<String> {
    String::from_utf8(security_framework::passwords::get_generic_password(SERVICE, target).ok()?).ok()
}

#[cfg(target_os = "macos")]
fn write_target(target: &str, value: &str) -> Result<(), String> {
    security_framework::passwords::set_generic_password(SERVICE, target, value.as_bytes()).map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
fn delete_target(target: &str) {
    let _ = security_framework::passwords::delete_generic_password(SERVICE, target);
}

// Linux: the desktop's secret store (GNOME Keyring, KWallet, KeePassXC), through the Secret Service.
#[cfg(target_os = "linux")]
fn read_target(target: &str) -> Option<String> {
    crate::linux::secrets::read(target)
}

#[cfg(target_os = "linux")]
fn write_target(target: &str, value: &str) -> Result<(), String> {
    crate::linux::secrets::write(target, value)
}

#[cfg(target_os = "linux")]
fn delete_target(target: &str) {
    crate::linux::secrets::delete(target)
}

pub fn read(name: &str) -> Option<String> {
    read_target(&target_name(name).ok()?)
}

#[tauri::command]
pub fn secret_set(name: String, value: String) -> Result<(), String> {
    let target = target_name(&name)?;
    let value = value.trim();
    if value.is_empty() {
        return secret_delete(name);
    }
    write_target(&target, value)
}

/// Not a command: the webview deletes by setting an empty value.
pub fn secret_delete(name: String) -> Result<(), String> {
    delete_target(&target_name(&name)?);
    Ok(())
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
        assert_eq!(target_name("ai.openai").unwrap(), "Ridge/ai.openai");
        assert_eq!(target_name("discord.token").unwrap(), "Ridge/discord.token");
        assert_eq!(target_name("calendar.k3x9a").unwrap(), "Ridge/calendar.k3x9a");
    }

    #[test]
    fn unknown_names_are_rejected() {
        assert!(target_name("ai.other").is_err());
        assert!(target_name("Notch/ai.openai").is_err());
        assert!(target_name("").is_err());
        assert!(target_name("calendar.").is_err());
        assert!(target_name("calendar.A/b").is_err());
    }
}
