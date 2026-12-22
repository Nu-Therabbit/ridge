//! The bar's input language (Windows only): the keyboard layout of the window in front, as Windows' indicator by the tray
//! writes it, with the input method's name from Windows' text services (TSF). Read again when the front changes (tasks.rs) and,
//! while the main bar draws it, by a timer that compares the front's layout. Windows tells a change to the window typed in alone
//! (WM_INPUTLANGCHANGE) and to hooks inside every app; the shell hook's `HSHELL_LANGUAGE` never came on Windows 11 26300.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Globalization::{GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SISO3166CTRYNAME, LOCALE_SISO639LANGNAME2};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList};
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, ITfInputProcessorProfileMgr, ITfInputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, TF_INPUTPROCESSORPROFILE,
    TF_PROFILETYPE_INPUTPROCESSOR,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, KillTimer, SetTimer};

use super::{bar, tasks};
use crate::sysevents;

/// Compares the front's layout, on the taskbar thread's window (mod.rs).
pub(super) const INPUT_TIMER: usize = 5;
const INPUT_MS: u32 = 500;
/// The main bar draws the input language (`taskbar_input_watch`).
static WATCHED: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The layout the timer last saw.
    static SEEN: Cell<usize> = const { Cell::new(0) };
}

/// "ITA" over "IT", and the input method's name where it is more than a keyboard layout: Microsoft Pinyin, WeChat Input, Rime
/// and Sogou all share one zh-CN layout (#99).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InputLang {
    lang: String,
    region: String,
    method: Option<String>,
}

/// The last one the bar has: sent by `changed`, or read by the page itself (`taskbar_input`).
static LAST: Mutex<Option<InputLang>> = Mutex::new(None);

/// The parts as the indicator writes them: upper case, without spaces around.
fn label(iso639_3: &str, iso3166: &str) -> InputLang {
    InputLang { lang: iso639_3.trim().to_uppercase(), region: iso3166.trim().to_uppercase(), method: None }
}

/// One field of locale `name` (NUL ended); empty when Windows has none.
fn info(name: &[u16], kind: u32) -> String {
    let mut buf = [0u16; 16];
    let n = unsafe { GetLocaleInfoEx(PCWSTR(name.as_ptr()), kind, Some(&mut buf)) };
    String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1).min(buf.len())])
}

/// Whether Windows shows its indicator: with more than one keyboard layout, or with a Chinese, Japanese or Korean one, whose
/// input methods all share one layout (Microsoft Pinyin, WeChat and the rest are one zh-CN layout, #99).
fn shown(layouts: i32, langid: u32) -> bool {
    // The primary language: LANG_CHINESE, LANG_JAPANESE, LANG_KOREAN.
    layouts >= 2 || (layouts == 1 && matches!(langid & 0x3ff, 0x04 | 0x11 | 0x12))
}

/// Whether TSF's active profile names the input method of the window in front: an input processor, not a keyboard layout, of the
/// same language. TSF answers for the thread that asks, which follows the user's choice unless each app window keeps its own.
fn names_front(kind: u32, profile_lang: u16, front_lang: u32) -> bool {
    kind == TF_PROFILETYPE_INPUTPROCESSOR && u32::from(profile_lang) == front_lang
}

/// The active input method's name as Windows' switcher lists it ("Microsoft Pinyin", "微信输入法"); None for a plain keyboard
/// layout, or another language than `front_lang`. The thread needs COM, which the hook thread and the main thread have.
fn method(front_lang: u32) -> Option<String> {
    unsafe {
        let mgr: ITfInputProcessorProfileMgr = CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER).ok()?;
        let mut p = TF_INPUTPROCESSORPROFILE::default();
        mgr.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut p).ok()?;
        if !names_front(p.dwProfileType, p.langid, front_lang) {
            return None;
        }
        let name = mgr.cast::<ITfInputProcessorProfiles>().ok()?.GetLanguageProfileDescription(&p.clsid, p.langid, &p.guidProfile).ok()?;
        Some(name.to_string().trim().to_owned()).filter(|n| !n.is_empty())
    }
}

/// The foreground window's keyboard layout as Windows' indicator writes it: "ITA" over "IT"; None where Windows shows no
/// indicator (`shown`), or when the layout has no locale.
pub(crate) fn current() -> Option<InputLang> {
    let tid = unsafe { GetWindowThreadProcessId(GetForegroundWindow(), None) };
    // The low word is the language id, which is the locale id with the default sort.
    let langid = unsafe { GetKeyboardLayout(tid) }.0 as usize as u32 & 0xffff;
    if !shown(unsafe { GetKeyboardLayoutList(None) }, langid) {
        return None;
    }
    let mut name = [0u16; 85];
    if unsafe { LCIDToLocaleName(langid, Some(&mut name), 0) } == 0 {
        return None;
    }
    let lang = label(&info(&name, LOCALE_SISO639LANGNAME2), &info(&name, LOCALE_SISO3166CTRYNAME));
    (!lang.lang.is_empty()).then(|| InputLang { method: method(langid), ..lang })
}

/// The input language for the bar's page as it starts; it follows `taskbar://input` after.
#[tauri::command]
pub fn taskbar_input() -> Option<InputLang> {
    let now = current();
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = now.clone();
    now
}

/// The main bar's page draws the input language, or no longer does.
#[tauri::command]
pub fn taskbar_input_watch(on: bool) {
    WATCHED.store(on, Ordering::SeqCst);
    super::input_watched();
}

/// On the taskbar thread, as it starts and when the page's wish changes: the timer runs only while the button is drawn.
pub(super) fn arm(window: HWND) {
    unsafe {
        if WATCHED.load(Ordering::SeqCst) {
            let _ = SetTimer(Some(window), INPUT_TIMER, INPUT_MS, None);
        } else {
            let _ = KillTimer(Some(window), INPUT_TIMER);
        }
    }
}

/// The bar is off (mod.rs `stop`): its page went without saying so.
pub(super) fn forget() {
    WATCHED.store(false, Ordering::SeqCst);
}

/// Whether the layout `now` is one to read the language for: 0 is no answer, from a front that is just changing.
fn is_new(now: usize, seen: usize) -> bool {
    now != 0 && now != seen
}

/// The timer: three short questions to Windows, and the language itself only when the layout is another. Nobody sees it on a
/// locked screen or a bar that is away; the first tick after catches up.
pub(super) fn on_timer() {
    if sysevents::locked() || !bar::shown(bar::LABEL) {
        return;
    }
    let now = unsafe { GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None)) }.0 as usize;
    if is_new(now, SEEN.get()) && tasks::language_changed() {
        SEEN.set(now);
    }
}

/// The front or the layout changed (tasks.rs): the primary bar hears the input language when it is another. Only the primary
/// bar draws it, as Windows draws it by the main taskbar's tray.
pub(super) fn changed(app: &AppHandle) {
    let now = current();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last != now {
        *last = now.clone();
        let _ = app.emit_to(bar::LABEL, "taskbar://input", now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_label_is_upper_case_and_trimmed() {
        assert_eq!(label("ita", "it"), InputLang { lang: "ITA".into(), region: "IT".into(), method: None });
        assert_eq!(label(" eng ", "gb"), InputLang { lang: "ENG".into(), region: "GB".into(), method: None });
    }

    #[test]
    fn shown_with_two_layouts_or_with_a_chinese_japanese_or_korean_one() {
        // Italian alone: Windows shows no indicator; with English as well, it does.
        assert!(!shown(1, 0x0410));
        assert!(shown(2, 0x0410));
        // Every Chinese input method shares one layout (#99): Windows still shows its indicator, as for Japanese and Korean.
        for langid in [0x0804, 0x0404, 0x0c04, 0x0411, 0x0412] {
            assert!(shown(1, langid), "{langid:#06x}");
        }
        assert!(!shown(0, 0x0409));
    }

    #[test]
    fn only_another_layout_is_read() {
        assert!(is_new(0x0409_0409, 0) && is_new(0x041e_041e, 0x0409_0409));
        assert!(!is_new(0x0409_0409, 0x0409_0409) && !is_new(0, 0x0409_0409));
    }

    #[test]
    fn empty_parts_give_empty_strings() {
        assert_eq!(label("", ""), InputLang { lang: String::new(), region: String::new(), method: None });
    }

    #[test]
    fn a_locale_gives_its_iso_names() {
        let name: Vec<u16> = "it-IT\0".encode_utf16().collect();
        assert_eq!(label(&info(&name, LOCALE_SISO639LANGNAME2), &info(&name, LOCALE_SISO3166CTRYNAME)), label("ita", "it"));
    }

    #[test]
    fn only_an_input_processor_of_the_front_language_is_named() {
        use windows::Win32::UI::TextServices::TF_PROFILETYPE_KEYBOARDLAYOUT;
        assert!(names_front(TF_PROFILETYPE_INPUTPROCESSOR, 0x0804, 0x0804));
        // A plain layout has no input method of its own; a Chinese one while the front types English belongs to another thread.
        assert!(!names_front(TF_PROFILETYPE_KEYBOARDLAYOUT, 0x0809, 0x0809));
        assert!(!names_front(TF_PROFILETYPE_INPUTPROCESSOR, 0x0804, 0x0409));
    }

    #[test]
    fn tsf_answers_on_this_pc() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let langid = unsafe { GetKeyboardLayout(0) }.0 as usize as u32 & 0xffff;
        // Whatever this PC has: a keyboard layout gives None, an input method its name. It must not fail either way.
        let mut p = TF_INPUTPROCESSORPROFILE::default();
        let active = unsafe { CoCreateInstance::<_, ITfInputProcessorProfileMgr>(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER) }
            .and_then(|mgr| unsafe { mgr.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut p) });
        println!("langid {langid:#06x}: {active:?}, type {} lang {:#06x}, method {:?}", p.dwProfileType, p.langid, method(langid));
    }
}
