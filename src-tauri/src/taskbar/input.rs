//! The bar's input language (Windows only): the keyboard layout of the window in front, as Windows' indicator by the tray
//! writes it, with the input method's name from Windows' text services (TSF). Read again when the front changes (tasks.rs) and,
//! while the main bar draws it, by a timer that compares the front's layout. Windows tells a change to the window typed in alone
//! (WM_INPUTLANGCHANGE) and to hooks inside every app; the shell hook's `HSHELL_LANGUAGE` never came on Windows 11 26300. Two input
//! methods that share a layout (#99) look the same to the timer: their name follows with the next window in front.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use windows::core::{w, Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SISO3166CTRYNAME, LOCALE_SISO639LANGNAME2, LOCALE_SLOCALIZEDDISPLAYNAME};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::{RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ};
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList};
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, ITfInputProcessorProfileMgr, ITfInputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, TF_INPUTPROCESSORPROFILE,
    TF_PROFILETYPE_INPUTPROCESSOR,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, KillTimer, PostMessageW, SetForegroundWindow, SetTimer, GUITHREADINFO, WM_INPUTLANGCHANGEREQUEST,
};

use super::{bar, screens, tasks};
use crate::sysevents;

/// Compares the front's layout, on the taskbar thread's window (mod.rs).
pub(super) const INPUT_TIMER: usize = 5;
const INPUT_MS: u32 = 500;
/// The main bar draws the input language (`taskbar_input_watch`).
static WATCHED: AtomicBool = AtomicBool::new(false);

/// "ITA" over "IT", and the input method's name where it is more than a keyboard layout: Microsoft Pinyin, WeChat Input, Rime
/// and Sogou all share one zh-CN layout (#99).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InputLang {
    lang: String,
    region: String,
    method: Option<String>,
}

/// What the bar has: sent by `changed`, or read by the page itself (`taskbar_input`). One record for every way in, or the timer
/// would hold a layout for known that an event has replaced since.
struct Last {
    /// The layout `lang` was read from, 0 for none.
    layout: usize,
    lang: Option<InputLang>,
}

static LAST: Mutex<Last> = Mutex::new(Last { layout: 0, lang: None });

fn last() -> MutexGuard<'static, Last> {
    LAST.lock().unwrap_or_else(|e| e.into_inner())
}

impl Last {
    /// Keeps a reading; true when the bar has another language than this one.
    fn take(&mut self, layout: usize, lang: Option<InputLang>) -> bool {
        self.layout = layout;
        std::mem::replace(&mut self.lang, lang) != self.lang
    }
}

/// The parts as the indicator writes them: upper case, without spaces around.
fn label(iso639_3: &str, iso3166: &str) -> InputLang {
    InputLang { lang: iso639_3.trim().to_uppercase(), region: iso3166.trim().to_uppercase(), method: None }
}

/// One field of locale `name` (NUL ended); empty when Windows has none.
fn info(name: &[u16], kind: u32) -> String {
    let mut buf = [0u16; 128];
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

/// The window typed in while `front` is in front: its thread's focused one, `front` where there is none or Windows will not say.
/// A WebView2 app (Ridge's own windows) or a Store app's frame types on another thread than `front`, with a layout of its own.
fn typing_window(front: HWND) -> Option<HWND> {
    let tid = unsafe { GetWindowThreadProcessId(front, None) };
    // Asked for thread 0, Windows would answer for the thread in front.
    if tid == 0 {
        return None;
    }
    let mut gui = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    Some(match unsafe { GetGUIThreadInfo(tid, &mut gui) } {
        Ok(()) if !gui.hwndFocus.is_invalid() => gui.hwndFocus,
        _ => front,
    })
}

/// The keyboard layout (HKL) typed with in the window in front; None while no window is, as in the middle of a change: asked for
/// thread 0, Windows would give the caller's own.
fn front_layout() -> Option<usize> {
    let tid = unsafe { GetWindowThreadProcessId(typing_window(GetForegroundWindow())?, None) };
    (tid != 0).then(|| unsafe { GetKeyboardLayout(tid) }.0 as usize).filter(|&layout| layout != 0)
}

/// Keyboard layout `layout` as Windows' indicator writes it: "ITA" over "IT"; None where Windows shows no indicator (`shown`), or
/// when the layout has no locale.
fn read(layout: usize) -> Option<InputLang> {
    // The low word is the language id, which is the locale id with the default sort.
    let langid = layout as u32 & 0xffff;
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
    // The "…" panel mounts the button while the bar is in front, whose layout is not the app's.
    if screens::is_bar(unsafe { GetForegroundWindow() }.0 as isize) && last().layout != 0 {
        return last().lang.clone();
    }
    let front = front_layout();
    let now = read(front.unwrap_or_else(|| unsafe { GetKeyboardLayout(0) }.0 as usize));
    last().take(front.unwrap_or(0), now.clone());
    now
}

/// One of the keyboard layouts of the bar's input menu.
#[derive(Serialize)]
pub struct InputLayout {
    /// The layout's HKL, which `taskbar_input_set` takes back.
    id: isize,
    /// The language and its country, in Windows' display language.
    name: String,
    /// "ENG", as on the button.
    lang: String,
    /// The keyboard's name as Windows' switcher lists it ("US", "Thai Kedmanee"); empty when the registry has none.
    keyboard: String,
    current: bool,
}

/// Every keyboard layout Windows has loaded.
fn layouts() -> Vec<isize> {
    let n = unsafe { GetKeyboardLayoutList(None) };
    let mut list = vec![Default::default(); n.max(0) as usize];
    let got = unsafe { GetKeyboardLayoutList(Some(&mut list)) };
    list.iter().take(got.max(0) as usize).map(|h| h.0 as isize).collect()
}

const LAYOUTS: PCWSTR = w!("SYSTEM\\CurrentControlSet\\Control\\Keyboard Layouts");

/// What names layout `hkl` in the registry: its high word is the layout's key itself ("0000041e"), or, from 0xF000 up, the
/// "Layout Id" one of the keys carries (the second and later layouts of a language).
#[derive(Debug, PartialEq)]
enum LayoutKey {
    Klid(u32),
    Id(u32),
}

fn layout_key(hkl: isize) -> LayoutKey {
    let high = (hkl as u32) >> 16;
    if high & 0xf000 == 0xf000 {
        LayoutKey::Id(high & 0x0fff)
    } else {
        LayoutKey::Klid(high)
    }
}

/// A string value of the key `sub` under HKEY_LOCAL_MACHINE.
fn machine_string(sub: &str, value: PCWSTR) -> Option<String> {
    let sub: Vec<u16> = sub.encode_utf16().chain([0]).collect();
    let mut buf = [0u16; 260];
    let mut size = size_of_val(&buf) as u32;
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(sub.as_ptr()), value, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size)) }
        .ok()
        .ok()?;
    Some(String::from_utf16_lossy(&buf).split('\0').next().unwrap_or_default().to_owned()).filter(|s| !s.is_empty())
}

/// The key under `LAYOUTS` whose "Layout Id" is `id`.
fn klid_by_id(id: u32) -> Option<String> {
    let mut root = HKEY::default();
    unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, LAYOUTS, None, KEY_READ, &mut root) }.ok().ok()?;
    let path = unsafe { LAYOUTS.to_string() }.ok()?;
    let found = (0..).map_while(|i| {
        let mut buf = [0u16; 16];
        let mut len = buf.len() as u32;
        unsafe { RegEnumKeyExW(root, i, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) }.ok().ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    })
    .find(|klid| machine_string(&format!("{path}\\{klid}"), w!("Layout Id")).and_then(|v| u32::from_str_radix(&v, 16).ok()) == Some(id));
    let _ = unsafe { RegCloseKey(root) };
    found
}

/// The keyboard's name in Windows' display language, its English "Layout Text" where there is no translation.
fn keyboard_name(hkl: isize) -> String {
    let klid = match layout_key(hkl) {
        LayoutKey::Klid(k) => Some(format!("{k:08x}")),
        LayoutKey::Id(id) => klid_by_id(id),
    };
    let Some(klid) = klid else { return String::new() };
    let key = format!("{}\\{klid}", unsafe { LAYOUTS.to_string() }.unwrap_or_default());
    let translated = machine_string(&key, w!("Layout Display Name")).and_then(|source| {
        let source: Vec<u16> = source.encode_utf16().chain([0]).collect();
        let mut out = [0u16; 128];
        unsafe { SHLoadIndirectString(PCWSTR(source.as_ptr()), &mut out, None) }.ok()?;
        Some(String::from_utf16_lossy(&out).split('\0').next().unwrap_or_default().to_owned()).filter(|s| !s.is_empty())
    });
    translated.or_else(|| machine_string(&key, w!("Layout Text"))).unwrap_or_default()
}

/// The layouts for the bar's input menu, the one of the window in front marked: the last read, as an open menu may hold the front.
#[tauri::command]
pub fn taskbar_input_list() -> Vec<InputLayout> {
    let current = last().layout;
    layouts()
        .into_iter()
        .filter_map(|id| {
            let mut locale = [0u16; 85];
            if unsafe { LCIDToLocaleName(id as u32 & 0xffff, Some(&mut locale), 0) } == 0 {
                return None;
            }
            let lang = label(&info(&locale, LOCALE_SISO639LANGNAME2), "").lang;
            Some(InputLayout { id, name: info(&locale, LOCALE_SLOCALIZEDDISPLAYNAME), lang, keyboard: keyboard_name(id), current: id as usize == current })
        })
        .collect()
}

/// How often, how long at most, and for how many polls in a row the focus must stay put (`focus_settled`).
const FOCUS_POLL: Duration = Duration::from_millis(10);
const FOCUS_POLLS: u32 = 50;
const FOCUS_STILL: u32 = 8;

/// Hands the keyboard back for `taskbar_input_set`: to the app in front, or, with none to go back to (the desktop, a Ridge window),
/// to the window in front before the bar, never to the bar itself. On the main thread, as `tasks::release` needs.
fn hand_back() -> Option<isize> {
    tasks::release().or_else(|| {
        let h = tasks::previous_front()?;
        let _ = unsafe { SetForegroundWindow(HWND(h as _)) };
        Some(h)
    })
}

/// Counts the polls the same focus window has been seen in a row; true once that is `FOCUS_STILL`. None restarts the count.
fn still(seen: &mut (isize, u32), focus: Option<isize>) -> bool {
    *seen = match focus {
        Some(f) if f == seen.0 => (f, seen.1 + 1),
        Some(f) => (f, 1),
        None => (0, 0),
    };
    seen.1 >= FOCUS_STILL
}

/// The window typed in once `front` has the keyboard. Activation reaches another process later, and a WebView2 app then moves the
/// focus from its frame on to its child: asked at once, Windows names the frame, whose thread is not the one typed with. A focus
/// still moving at the deadline is taken as it is; None when `front` never came to the front.
fn focus_settled(front: HWND) -> Option<HWND> {
    let mut seen = (0, 0);
    for _ in 0..FOCUS_POLLS {
        let focus = (unsafe { GetForegroundWindow() } == front).then(|| typing_window(front)).flatten();
        if still(&mut seen, focus.map(|h| h.0 as isize)) {
            return focus;
        }
        std::thread::sleep(FOCUS_POLL);
    }
    (unsafe { GetForegroundWindow() } == front).then(|| typing_window(front)).flatten()
}

/// A row of the input menu: the keyboard goes back to the app in front (`hand_back`), and the window typed in is asked to take
/// layout `id`, as Windows' own switcher asks. The wait for its focus is off the main thread, which a Ridge window needs free.
#[tauri::command]
pub async fn taskbar_input_set(app: AppHandle, id: isize) -> Result<(), String> {
    if !layouts().contains(&id) {
        return Err("not-found".into());
    }
    let (sent, front) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = sent.send(hand_back());
    }).map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let front = front.recv().ok().flatten().ok_or("not-found")?;
        let target = focus_settled(HWND(front as _)).ok_or("not-found")?;
        unsafe { PostMessageW(Some(target), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(id)) }.map_err(|e| e.message())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The front or the layout changed (tasks.rs): the primary bar hears the input language when it is another. Only the primary
/// bar draws it, as Windows draws it by the main taskbar's tray.
pub(super) fn changed(app: &AppHandle) {
    let Some(layout) = front_layout() else { return };
    let now = read(layout);
    if last().take(layout, now.clone()) {
        let _ = app.emit_to(bar::LABEL, "taskbar://input", now);
    }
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

/// The timer: a few short questions to Windows, and the language itself only when the layout is another than the last one read,
/// whoever read it. Nobody sees it on a locked screen or a bar that is away; the first tick after catches up. A bar in front
/// changes nothing, as in tasks.rs `on_event`.
pub(super) fn on_timer() {
    if sysevents::locked() || !bar::shown(bar::LABEL) || screens::is_bar(unsafe { GetForegroundWindow() }.0 as isize) {
        return;
    }
    if front_layout().is_some_and(|now| last().layout != now) {
        tasks::language_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_focus_must_stay_put_before_it_is_taken() {
        let mut seen = (0, 0);
        // The frame holds the focus for a moment, then its child.
        for _ in 1..FOCUS_STILL {
            assert!(!still(&mut seen, Some(1)));
        }
        assert!(!still(&mut seen, Some(2)), "another window starts the count again");
        assert!(!still(&mut seen, None));
        for _ in 1..FOCUS_STILL {
            assert!(!still(&mut seen, Some(2)));
        }
        assert!(still(&mut seen, Some(2)));
    }

    #[test]
    fn a_layout_is_named_by_its_key_or_its_layout_id() {
        assert_eq!(layout_key(0x0409_0409), LayoutKey::Klid(0x409));
        assert_eq!(layout_key(0x041e_041e), LayoutKey::Klid(0x41e));
        // Sign-extended, as an HKL of the second sort comes.
        assert_eq!(layout_key(0xf002_0409_u32 as i32 as isize), LayoutKey::Id(2));
        // Every Windows has the US layout.
        assert!(!keyboard_name(0x0409_0409).is_empty());
    }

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
    fn a_change_back_after_another_windows_layout_is_seen() {
        let (en, th) = (0x0409_0409, 0x041e_041e);
        let mut last = Last { layout: 0, lang: None };
        assert!(last.take(en, Some(label("eng", "us"))));
        assert!(!last.take(en, Some(label("eng", "us"))), "nothing new to tell");
        // An event read a Thai window; English again in it is another layout than the last read, whoever read that.
        assert!(last.take(th, Some(label("tha", "th"))));
        assert_ne!(last.layout, en);
        assert!(last.take(en, Some(label("eng", "us"))));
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
