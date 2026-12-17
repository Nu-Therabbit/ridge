//! Windows' own minimize and maximize animation ("Animate windows when minimizing and maximizing", `SPI_SETANIMATION`). Versions up
//! to 1.4.2 turned it off for the whole system while Ridge animated windows, after writing what they found to `window-animation`
//! beside the taskbar's record (explorer.rs), "1" for on and "0" for off. It now stays on (#146): `give_back` puts back what such
//! a record says and removes it, at start (`give_back_left`), when the option or the bar changes, when Ridge quits, from the guard
//! after a crash and from the uninstaller.

use std::fs;
use std::path::{Path, PathBuf};

use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, ANIMATIONINFO, SPIF_SENDCHANGE, SPI_SETANIMATION};

/// What the record says the user had; None for anything else, which is left as it is.
fn parse(text: &str) -> Option<bool> {
    match text.trim() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

fn beside(taskbar_record: &Path) -> PathBuf {
    taskbar_record.with_file_name("window-animation")
}

pub(crate) fn record_path() -> Option<PathBuf> {
    super::super::explorer::record_path().map(|p| beside(&p))
}

fn write(on: bool) {
    let mut info = ANIMATIONINFO { cbSize: size_of::<ANIMATIONINFO>() as u32, iMinAnimate: on as i32 };
    let size = info.cbSize;
    let _ = unsafe { SystemParametersInfoW(SPI_SETANIMATION, size, Some(&mut info as *mut _ as *mut _), SPIF_SENDCHANGE) };
}

/// Puts back what the record says and removes it; without a record, nothing.
pub(crate) fn give_back() {
    let Some(path) = record_path() else { return };
    let Ok(text) = fs::read_to_string(&path) else { return };
    if let Some(on) = parse(&text) {
        write(on);
    }
    let _ = fs::remove_file(path);
}

/// At start: what a version that still turned it off left.
pub(crate) fn give_back_left() {
    give_back();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn the_record_keeps_the_value_crest_found() {
        assert_eq!(parse("1"), Some(true));
        assert_eq!(parse("0"), Some(false));
        assert_eq!(parse("garbage"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn the_record_lives_beside_the_taskbar_record() {
        assert_eq!(beside(Path::new(r"C:\Ridge\data\taskbar-hidden")), PathBuf::from(r"C:\Ridge\data\window-animation"));
    }
}
