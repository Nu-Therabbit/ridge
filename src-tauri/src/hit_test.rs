//! Click-through for the transparent notch window.
//!
//! Tauri can only make the whole window click-through, so a thread polls the
//! global cursor position and toggles `set_ignore_cursor_events` depending on
//! whether the cursor is over the hit zone reported by the frontend.
//! The `notch://hover` event replaces pointerenter/leave, because a click-through
//! WebView no longer gets mouse events.
//!
//! Focus mode (`passthrough`): the window stays click-through even over the notch,
//! so clicks reach the app below (e.g. browser tabs). Three quick clicks on the notch
//! emit `notch://focus-exit`; only the mouse button is watched for that.
//!
//! On Windows the same poll serves other windows (the bar): each takes the pointer only over the zones its page reports
//! (`track`, `set_zones`), and `taskbar://hover` tells that page when the pointer comes onto one and leaves. Focus mode
//! puts only the notch aside.


#[cfg(windows)]
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
#[cfg(windows)]
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};

/// Hit zone in CSS px, relative to the window's top-left corner.
#[derive(Clone, Copy, Default, Deserialize)]
pub struct HitRect {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) w: f64,
    pub(crate) h: f64,
}

impl HitRect {
    pub(crate) fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }

    /// Distance from the point to the zone's edge; 0 inside.
    fn distance(&self, x: f64, y: f64) -> f64 {
        let dx = (self.x - x).max(x - (self.x + self.w)).max(0.0);
        let dy = (self.y - y).max(y - (self.y + self.h)).max(0.0);
        dx.hypot(dy)
    }

    /// Larger zone while something is dragged towards the notch, so files are easier
    /// to drop onto the small closed notch (quick drop).
    /// Grows into the screen from the edge the notch hangs from (0 top, 1 bottom, 2 left, 3 right) and along it both ways.
    fn grown(&self, edge: u8) -> HitRect {
        let m = DROP_MARGIN;
        match edge {
            1 => HitRect { x: self.x - m, y: self.y - m, w: self.w + m * 2.0, h: self.h + m },
            2 => HitRect { x: self.x, y: self.y - m, w: self.w + m, h: self.h + m * 2.0 },
            3 => HitRect { x: self.x - m, y: self.y - m, w: self.w + m, h: self.h + m * 2.0 },
            _ => HitRect { x: self.x - m, y: self.y, w: self.w + m * 2.0, h: self.h + m },
        }
    }
}

/// Extra margin of the drop zone in CSS px.
const DROP_MARGIN: f64 = 48.0;
/// Movement (CSS px) after the press before it counts as a drag.
const DRAG_START: f64 = 6.0;

/// A window besides the notch that takes the pointer only over the zones its page reports (the bar).
#[cfg(windows)]
#[derive(Clone)]
struct Zoned {
    label: String,
    hwnd: isize,
    /// In the page's CSS px; see sanitize.
    zones: Vec<HitRect>,
}

#[derive(Default)]
pub struct HitState {
    rect: Mutex<HitRect>,
    /// While true (e.g. typing), the window stays clickable.
    pinned: Mutex<bool>,
    /// Set after show(): reapply click-through on the next poll.
    refresh: AtomicBool,
    /// Focus mode or pass-through: always click-through, no hover.
    passthrough: AtomicBool,
    /// Only Focus mode exits on triple-click over the notch; pass-through ignores it.
    triple_click_exit: AtomicBool,
    /// Optional Win32 VK code for a held-key pass-through (polled without registering so games keep the key).
    hold_vk: AtomicU16,
    /// When true (`panelKeyboard == false` during pass-through), `keyboard_focus(true)` is ignored and `WS_EX_NOACTIVATE` is set.
    block_keyboard: AtomicBool,
    /// Panel scale (the page's zoom) as f64 bits; 0 = 1.0.
    zoom: AtomicU64,
    /// The screen edge the notch hangs from, for the drop zone (see HitRect::grown).
    edge: AtomicU8,
    /// The windows besides the notch, one per label.
    #[cfg(windows)]
    zoned: Mutex<Vec<Zoned>>,
}

impl HitState {
    pub fn refresh(&self) {
        self.refresh.store(true, Ordering::Relaxed);
    }

    /// The notch is kept open (its pin).
    pub(crate) fn kept_open(&self) -> bool {
        *self.pinned.lock().unwrap()
    }

    pub fn blocks_keyboard(&self) -> bool {
        self.block_keyboard.load(Ordering::Relaxed)
    }

    pub fn set_edge(&self, edge: &str) {
        self.edge.store(match edge { "bottom" => 1, "left" => 2, "right" => 3, _ => 0 }, Ordering::Relaxed);
    }

    pub fn set_zoom(&self, zoom: f64) {
        self.zoom.store(zoom.to_bits(), Ordering::Relaxed);
        self.refresh();
    }

    fn zoom(&self) -> f64 {
        let z = f64::from_bits(self.zoom.load(Ordering::Relaxed));
        if z > 0.0 { z } else { 1.0 }
    }
}

fn apply_zones(_: &WebviewWindow, _: &HitState) {}

#[tauri::command]
pub fn set_hit_rect(rect: HitRect, window: WebviewWindow, state: State<'_, HitState>) {
    *state.rect.lock().unwrap() = rect;
    apply_zones(&window, &state);
}

#[tauri::command]
pub fn set_passthrough(on: bool, state: State<'_, HitState>) {
    state.passthrough.store(on, Ordering::Relaxed);
    state.triple_click_exit.store(on, Ordering::Relaxed);
}

#[cfg(windows)]
pub fn apply_no_activate(ex_style: isize, block: bool) -> isize {
    use windows::Win32::UI::WindowsAndMessaging::WS_EX_NOACTIVATE;
    let bit = WS_EX_NOACTIVATE.0 as isize;
    if block { ex_style | bit } else { ex_style & !bit }
}

#[tauri::command]
pub fn set_passthrough_config(
    active: bool,
    triple_click_exit: bool,
    hold_key: String,
    block_keyboard: bool,
    window: WebviewWindow,
    state: State<'_, HitState>,
) {
    state.passthrough.store(active, Ordering::Relaxed);
    state.triple_click_exit.store(triple_click_exit, Ordering::Relaxed);
    state.hold_vk.store(vk_from_code(&hold_key), Ordering::Relaxed);
    state.block_keyboard.store(block_keyboard, Ordering::Relaxed);
    #[cfg(windows)]
    if let Ok(hwnd) = window.hwnd() {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        };
        let hwnd = HWND(hwnd.0);
        unsafe {
            if block_keyboard && GetForegroundWindow().0 == hwnd.0 {
                let _ = crate::return_keyboard(window.app_handle());
            }
            let cur = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let next = apply_no_activate(cur, block_keyboard);
            if next != cur {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
                let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            }
        }
    }
}

/// Maps a DOM `KeyboardEvent.code` string to a Windows virtual-key code (0 when unset or unknown).
pub fn vk_from_code(code: &str) -> u16 {
    let c = code.trim();
    if let Some(ch) = c.strip_prefix("Key").filter(|s| s.len() == 1) {
        let b = ch.as_bytes()[0].to_ascii_uppercase();
        if b.is_ascii_uppercase() {
            return u16::from(b);
        }
    }
    if let Some(d) = c.strip_prefix("Digit").filter(|s| s.len() == 1) {
        let b = d.as_bytes()[0];
        if b.is_ascii_digit() {
            return u16::from(b);
        }
    }
    if let Some(d) = c.strip_prefix("Numpad").filter(|s| s.len() == 1) {
        let b = d.as_bytes()[0];
        if b.is_ascii_digit() {
            return 0x60 + u16::from(b - b'0');
        }
    }
    if let Some(f) = c.strip_prefix('F') {
        if let Ok(n) = f.parse::<u16>() {
            if (1..=24).contains(&n) {
                return 0x70 + (n - 1);
            }
        }
    }
    match c {
        "AltLeft" => 0xA4,
        "AltRight" => 0xA5,
        "Alt" => 0x12,
        "ControlLeft" => 0xA2,
        "ControlRight" => 0xA3,
        "Ctrl" | "Control" => 0x11,
        "ShiftLeft" => 0xA0,
        "ShiftRight" => 0xA1,
        "Shift" => 0x10,
        "MetaLeft" | "WinLeft" => 0x5B,
        "MetaRight" | "WinRight" => 0x5C,
        "Space" => 0x20,
        "Tab" => 0x09,
        "CapsLock" => 0x14,
        "Backquote" => 0xC0,
        "Minus" => 0xBD,
        "Equal" => 0xBB,
        "BracketLeft" => 0xDB,
        "BracketRight" => 0xDD,
        "Backslash" => 0xDC,
        "Semicolon" => 0xBA,
        "Quote" => 0xDE,
        "Comma" => 0xBC,
        "Period" => 0xBE,
        "Slash" => 0xBF,
        "Insert" => 0x2D,
        "Delete" => 0x2E,
        "Home" => 0x24,
        "End" => 0x23,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "Pause" => 0x13,
        "ScrollLock" => 0x91,
        "NumLock" => 0x90,
        "NumpadMultiply" => 0x6A,
        "NumpadAdd" => 0x6B,
        "NumpadSubtract" => 0x6D,
        "NumpadDecimal" => 0x6E,
        "NumpadDivide" => 0x6F,
        _ => 0,
    }
}

pub fn should_emit_focus_exit(passthrough: bool, triple_click_exit: bool, clicked_in_rect: bool, triple_hit: bool) -> bool {
    passthrough && triple_click_exit && clicked_in_rect && triple_hit
}

/// The pointer anywhere on the desktop in the page's CSS px, as the poll below reads it, for the eyes in the closed notch (#91):
/// the page asks about 16 times a second, only while they show. Physical px from the window's corner over this window's
/// scale, so on another monitor at another scale the distance is off but the direction holds, which is all the eyes use.
/// None while the window is hidden.
#[tauri::command(async)]
pub fn notch_pointer(window: WebviewWindow, app: AppHandle) -> Option<(f64, f64)> {
    if crate::display::is_hidden(&app) {
        return None;
    }
    #[cfg(windows)]
    let geometry = geometry(window.hwnd().ok()?.0 as isize);
    let (dx, dy, scale) = geometry?;
    Some(to_page(dx, dy, scale, app.state::<HitState>().zoom(), crate::text_scale::get()))
}

/// Kept open (the pin in the notch's header); with Behind on, kept open it rests under the windows again (display.rs `restack`).
#[tauri::command]
pub fn set_pinned(pinned: bool, window: WebviewWindow, state: State<'_, HitState>, app: AppHandle) {
    *state.pinned.lock().unwrap() = pinned;
    apply_zones(&window, &state);
    crate::display::restack(&app);
}

/// Lets the pointer through `label`'s window except over the zones its page reports, none until it reports. The caller
/// takes `hwnd`: the poll must not ask the main thread for it (see geometry). A window built again under the label
/// replaces the old one.
#[cfg(windows)]
pub(crate) fn track(state: &HitState, label: &str, hwnd: isize) {
    let mut zoned = state.zoned.lock().unwrap();
    zoned.retain(|z| z.label != label);
    zoned.push(Zoned { label: label.to_owned(), hwnd, zones: Vec::new() });
}

#[cfg(windows)]
pub(crate) fn untrack(state: &HitState, label: &str) {
    state.zoned.lock().unwrap().retain(|z| z.label != label);
}

/// The zones `label`'s page reports, and how many of them it keeps (see sanitize); 0, and ignored, for a window not tracked
/// (a page still reporting as it closes).
#[cfg(windows)]
pub(crate) fn set_zones(state: &HitState, label: &str, rects: Vec<HitRect>) -> usize {
    let mut zoned = state.zoned.lock().unwrap();
    let Some(z) = zoned.iter_mut().find(|z| z.label == label) else { return 0 };
    z.zones = sanitize(rects);
    z.zones.len()
}

/// A page's report as the poll uses it: at most 8 zones, each with finite values and a positive size.
#[cfg(windows)]
fn sanitize(rects: Vec<HitRect>) -> Vec<HitRect> {
    let valid = |r: &HitRect| [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) && r.w > 0.0 && r.h > 0.0;
    rects.into_iter().filter(valid).take(8).collect()
}

/// Whether the point is in any of the zones, edges included, and its distance to the nearest one (infinite with none).
#[cfg(windows)]
fn over(zones: &[HitRect], x: f64, y: f64) -> (bool, f64) {
    let near = zones.iter().map(|z| z.distance(x, y)).fold(f64::INFINITY, f64::min);
    (zones.iter().any(|z| z.contains(x, y)), near)
}

/// ~60 Hz is plenty: hover delays are 180–220 ms anyway.
const POLL: Duration = Duration::from_millis(16);
/// Cursor far away from the notch (and no button held): poll slower. Reaching the
/// notch from `FAR` px away within one slow poll would take a very fast flick, and
/// the next poll near the notch is fast again.
const POLL_FAR: Duration = Duration::from_millis(50);
const FAR: f64 = 160.0;
/// Leaving focus mode: this many clicks on the notch, each within the double-click time of the one before, as the page counts the
/// clicks that enter it. Windows' own setting; elsewhere the usual default.
const EXIT_CLICKS: u32 = 3;

fn double_click_gap() -> Duration {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
        Duration::from_millis(u64::from(unsafe { GetDoubleClickTime() }))
    }
}

/// Counts the clicks that leave focus mode: true on the `EXIT_CLICKS`th, each at most `gap` after the one before, then it starts over.
/// A slower click starts a new count.
struct Clicks {
    count: u32,
    last: Option<Instant>,
    gap: Duration,
}

impl Clicks {
    fn new(gap: Duration) -> Self {
        Self { count: 0, last: None, gap }
    }

    fn click(&mut self, at: Instant) -> bool {
        let quick = self.last.is_some_and(|last| at.saturating_duration_since(last) <= self.gap);
        self.count = if quick { self.count + 1 } else { 1 };
        self.last = Some(at);
        if self.count < EXIT_CLICKS {
            return false;
        }
        self.count = 0;
        true
    }
}

/// The cursor relative to the window's top-left corner in physical px, and the window's scale.
///
/// On Windows straight from the system, as tao reads them: Tauri's getters wait for the main thread, and a drag out of
/// the Shelf holds that thread in the modal OLE loop until the drop. The poll stood still, the window kept the pointer
/// over its whole area and swallowed drops meant for the app below the panel (issue #22).
#[cfg(windows)]
fn geometry(hwnd: isize) -> Option<(f64, f64, f64)> {
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect};
    let hwnd = HWND(hwnd as _);
    let (mut cursor, mut rect) = (POINT::default(), RECT::default());
    unsafe {
        GetCursorPos(&mut cursor).ok()?;
        GetWindowRect(hwnd, &mut rect).ok()?;
        let dpi = GetDpiForWindow(hwnd);
        (dpi > 0).then(|| ((cursor.x - rect.left) as f64, (cursor.y - rect.top) as f64, dpi as f64 / 96.0))
    }
}

/// The click-through bits tao sets for `set_ignore_cursor_events`, written from here. tao posts that change to the main
/// thread too, and the modal OLE loop of a drag out doesn't run it until the drop; a style set from another thread only
/// waits for the window thread to take WM_STYLECHANGING, which that loop does deliver. tao's own call still follows, so
/// its flags stay in step and its next style write keeps the same bits.
#[cfg(windows)]
fn set_click_through(hwnd: isize, on: bool) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_TRANSPARENT};
    let hwnd = HWND(hwnd as _);
    let bits = (WS_EX_TRANSPARENT | WS_EX_LAYERED).0 as isize;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let next = if on { style | bits } else { style & !bits };
        if next != style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
        }
    }
}

/// The window under the pointer, and whether it is one of Ridge's own. Whose it is comes from the window it sits in: the
/// WebView inside the notch, the timer or a copy of the notch is another process's window. While Ridge lets the pointer
/// through, WindowFromPoint skips its click-through window and answers with the one below.
#[cfg(windows)]
fn under_pointer() -> Option<(isize, bool)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetCursorPos, GetWindowThreadProcessId, WindowFromPoint, GA_ROOT};
    let (mut cursor, mut pid) = (POINT::default(), 0);
    unsafe {
        GetCursorPos(&mut cursor).ok()?;
        let at = WindowFromPoint(cursor);
        GetWindowThreadProcessId(GetAncestor(at, GA_ROOT), Some(&mut pid));
        (pid != 0).then_some((at.0 as isize, pid == std::process::id()))
    }
}

/// Whether any mouse button is held: the app under the pointer may be following a drag with any of them.
#[cfg(windows)]
fn button_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|key| unsafe { GetAsyncKeyState(key.0 as i32) } as u16 & 0x8000 != 0)
}

/// Whether a window is being moved or sized: dragged to the top edge, Windows shows its Snap Layouts there, under the notch (#143).
#[cfg(windows)]
fn window_moving() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetGUIThreadInfo, GUITHREADINFO, GUI_INMOVESIZE};
    let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // Thread 0 is the foreground one, which runs the move.
    unsafe { GetGUIThreadInfo(0, &mut info) }.is_ok() && info.flags.contains(GUI_INMOVESIZE)
}

/// Tells the window Ridge took the pointer from that the mouse left it, as Windows does when the pointer moves onto
/// another window. Windows only tells a window that asked, and a Chromium browser (Edge, Chrome) stops asking once it has
/// read such a notice with the pointer back over itself, which happens when Ridge takes the pointer and lets it go within
/// a few milliseconds. From then on it kept a favourite's tooltip on screen for as long as Ridge held the pointer (issue #40).
#[cfg(windows)]
fn tell_mouse_left(hwnd: isize) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
    const WM_MOUSELEAVE: u32 = 0x02A3;
    // Refused for a window of an app that runs as administrator, which then keeps what it shows.
    let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_MOUSELEAVE, WPARAM(0), LPARAM(0)) };
}

/// Lets the pointer through the window (`ignore`) or has it take the pointer, after `last` (None: not known). Taking it
/// with the pointer over what the window draws (`on_surface`, not only pinned) takes it from the app below.
#[cfg(windows)]
fn let_through(window: &WebviewWindow, hwnd: isize, ignore: bool, last: Option<bool>, on_surface: bool) {
    // Asked before the window takes the pointer, since after that the point is Ridge's own. Only when Ridge takes
    // it from an app (not at the first pass or after a refresh), and not with a button held, which that app may be
    // following as a drag.
    let below = if last == Some(true) && !ignore && !button_down() && on_surface {
        under_pointer().filter(|&(_, ours)| !ours).map(|(below, _)| below)
    } else {
        None
    };
    set_click_through(hwnd, ignore);
    let _ = window.set_ignore_cursor_events(ignore);
    // Sent once the window holds the pointer: the app below looks at what is under the pointer when it reads this.
    // Only if Ridge holds it now: under a window that covers Ridge (Task View, a game bar) that app keeps the pointer.
    if let Some(below) = below {
        if under_pointer().is_some_and(|(_, ours)| ours) {
            tell_mouse_left(below);
        }
    }
}

/// One pass over the windows besides the notch; `last` holds whether the pointer was on a zone of each, by hwnd. Returns
/// the distance to the nearest zone of any of them, in CSS px.
#[cfg(windows)]
fn poll_zoned(app: &AppHandle, state: &HitState, last: &mut HashMap<isize, bool>) -> f64 {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    // A copy, so no Win32 call runs under the lock: set_zones takes it on the main thread, and a style change from here
    // waits for that thread (set_click_through).
    let zoned = state.zoned.lock().unwrap().clone();
    last.retain(|hwnd, _| zoned.iter().any(|z| z.hwnd == *hwnd));
    let mut near = f64::INFINITY;
    for z in zoned {
        let hwnd = HWND(z.hwnd as _);
        // Hidden, or gone with its handle now another process's: forgotten, so a window shown again with the pointer
        // resting on it takes the pointer at once, as the notch does after `refresh`.
        if crate::display::window_pid(hwnd) != std::process::id() || !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            last.remove(&z.hwnd);
            continue;
        }
        let Some((dx, dy, scale)) = geometry(z.hwnd) else { continue };
        // The bars' pages are drawn at Windows' Text size too: without it a bottom bar took no click above 100 %.
        let (x, y) = to_page(dx, dy, scale, 1.0, crate::text_scale::get());
        let (inside, distance) = over(&z.zones, x, y);
        near = near.min(distance);
        let was = last.get(&z.hwnd).copied();
        // Only on a change: every call goes through the event loop.
        if was != Some(inside) {
            let Some(window) = app.get_webview_window(&z.label) else { continue };
            let_through(&window, z.hwnd, !inside, was.map(|w| !w), inside);
            let _ = app.emit_to(&z.label, "taskbar://hover", inside);
            last.insert(z.hwnd, inside);
        }
    }
    near
}

/// The pointer, `dx` and `dy` device px from the window's top-left corner, in the page's CSS px: the monitor's scale, the
/// panel scale and Windows' Text size all make a CSS px bigger (text_scale.rs).
fn to_page(dx: f64, dy: f64, device: f64, zoom: f64, text: f64) -> (f64, f64) {
    let scale = device * zoom * text;
    (dx / scale, dy / scale)
}

pub fn spawn(app: AppHandle, window: WebviewWindow) {
    // Taken here on the main thread; the poll must not ask it again (see geometry).
    #[cfg(windows)]
    let Ok(hwnd) = window.hwnd().map(|h| h.0 as isize) else { return };
    thread::spawn(move || {
        // `None` forces a defined state on the first pass.
        let mut last_inside: Option<bool> = None;
        let mut last_ignore: Option<bool> = None;
        let mut last_held = false;
        let mut was_down = false;
        // Where the current press started; None = button up or the press began near the notch.
        let mut drag_from: Option<(f64, f64)> = None;
        let mut drag_active = false;
        let mut clicks = Clicks::new(double_click_gap());
        let mut far = false;
        #[cfg(windows)]
        let mut zoned_inside = HashMap::new();

        loop {
            thread::sleep(if far { POLL_FAR } else { POLL });
            far = false;
            let state = app.state::<HitState>();
            if state.refresh.swap(false, Ordering::Relaxed) {
                last_ignore = None;
            }
            // The screen is off (standby.rs): nothing to hit.
            if crate::standby::asleep() {
                if last_held {
                    last_held = false;
                    let _ = window.emit("notch://passthrough-hold", false);
                }
                far = true;
                continue;
            }
            let hold_vk = state.hold_vk.load(Ordering::Relaxed);
            #[cfg(windows)]
            let held = hold_vk != 0 && unsafe { GetAsyncKeyState(i32::from(hold_vk)) as u16 & 0x8000 != 0 };
            #[cfg(not(windows))]
            let held = false;
            if held != last_held {
                last_held = held;
                let _ = window.emit("notch://passthrough-hold", held);
            }
            // The other windows before the notch, whose pass below ends early in places.
            #[cfg(windows)]
            let zoned_near = poll_zoned(&app, &state, &mut zoned_inside);
            // Hidden by a rule or the hotkey: no notch to hit; show() sets `refresh` again.
            if crate::display::is_hidden(&app) {
                far = zoned_near > FAR;
                continue;
            }
            #[cfg(windows)]
            let geometry = geometry(hwnd);
            let Some((dx, dy, scale)) = geometry else { continue };

            // The hit rect is in the zoomed page's CSS px.
            let (x, y) = to_page(dx, dy, scale, state.zoom(), crate::text_scale::get());
            let rect = *state.rect.lock().unwrap();
            // GetAsyncKeyState reads the physical buttons: a left-handed mouse has its primary button on the right.
            #[cfg(windows)]
            let dragging = unsafe {
                let primary = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
                GetAsyncKeyState(primary.0 as i32) as u16 & 0x8000 != 0
            };
            let passthrough = state.passthrough.load(Ordering::Relaxed);
            // Edge distance to the nearest hit zone, the other windows' too; a held button keeps the fast poll (drags,
            // triple click in focus mode).
            let near = rect.distance(x, y).min(zoned_near);
            far = !dragging && !was_down && near > FAR;

            if passthrough {
                // Only count clicks (button edges) in Focus mode, never swallow them; pass-through ignores triple-click exit.
                let triple_exit = state.triple_click_exit.load(Ordering::Relaxed);
                let clicked_in_rect = dragging && !was_down && rect.contains(x, y);
                let triple_hit = triple_exit && clicked_in_rect && clicks.click(Instant::now());
                if should_emit_focus_exit(passthrough, triple_exit, clicked_in_rect, triple_hit) {
                    let _ = window.emit("notch://focus-exit", ());
                }
                was_down = dragging;
                if last_ignore != Some(true) {
                    #[cfg(windows)]
                    set_click_through(hwnd, true);
                    let _ = window.set_ignore_cursor_events(true);
                    last_ignore = Some(true);
                }
                if last_inside != Some(false) {
                    let _ = window.emit("notch://hover", false);
                    last_inside = Some(false);
                }
                continue;
            }
            // Grow the zone only for a real drag that started away from the notch (a file
            // from Explorer). A plain click right below the notch must reach the app
            // underneath; growing on every press swallowed those clicks (issue #7).
            if dragging && !was_down {
                drag_from = (!rect.grown(state.edge.load(Ordering::Relaxed)).contains(x, y)).then_some((x, y));
                drag_active = false;
            } else if !dragging {
                drag_from = None;
                drag_active = false;
            }
            if let Some((fx, fy)) = drag_from {
                drag_active |= (x - fx).hypot(y - fy) > DRAG_START;
            }
            was_down = dragging;

            let inside = if drag_active { rect.grown(state.edge.load(Ordering::Relaxed)) } else { rect }.contains(x, y);
            // Resting under the other windows (Behind), a window over the notch takes the pointer: no hover opens it beneath.
            // Nor does a window being dragged or sized, which counts as a drag from away and would grow the zone (#143).
            #[cfg(windows)]
            let inside = inside && !(crate::display::covered(hwnd) || (dragging && window_moving()));
            let ignore = !inside && !*state.pinned.lock().unwrap();
            if inside && last_inside != Some(true) {
                crate::remember_foreground(&window);
            }

            // Only call on change: every call goes through the event loop.
            if last_ignore != Some(ignore) {
                #[cfg(windows)]
                let_through(&window, hwnd, ignore, last_ignore, inside);
                last_ignore = Some(ignore);
            }
            if last_inside != Some(inside) {
                // Where the pointer came in, in the page's px: the page saw no pointermove while the window let it through,
                // and the part under it decides the tool the hover opens (Notch.tsx).
                if inside {
                    let _ = window.emit("notch://hover-at", (x, y));
                }
                let _ = window.emit("notch://hover", inside);
                last_inside = Some(inside);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: HitRect = HitRect { x: 10.0, y: 0.0, w: 100.0, h: 30.0 };

    #[test]
    fn the_leaving_clicks_take_the_double_click_time() {
        // Clicks 480 ms apart enter focus mode under Windows' default 500 ms, so they must leave it too.
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut c = Clicks::new(Duration::from_millis(500));
        assert!(!c.click(ms(0)) && !c.click(ms(480)) && c.click(ms(960)));
    }

    #[test]
    fn three_quick_clicks_leave_focus_mode() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut c = Clicks::new(Duration::from_millis(450));
        assert!(!c.click(ms(0)) && !c.click(ms(300)) && c.click(ms(600)));
        // A slow click starts the count again.
        assert!(!c.click(ms(2000)) && !c.click(ms(2500)) && !c.click(ms(3200)));
    }

    #[test]
    fn contains_includes_the_edges() {
        assert!(R.contains(10.0, 0.0) && R.contains(110.0, 30.0) && R.contains(50.0, 15.0));
        assert!(!R.contains(9.9, 15.0) && !R.contains(50.0, 30.1));
    }

    #[test]
    fn empty_rect_holds_only_its_point() {
        let r = HitRect::default();
        assert!(r.contains(0.0, 0.0) && !r.contains(0.1, 0.0));
    }

    #[test]
    fn the_dock_and_the_pin_take_the_pointer_at_text_size_125() {
        // Issue #61: the Media tool (520 x 232 CSS px) hangs from the top of the 760 px wide page, centred, with the hit zone's
        // 16 px at the sides and 12 px below. At 200 % with Windows' Text size at 125 % a CSS px is 2.5 device px.
        let rect = HitRect { x: 104.0, y: 0.0, w: 552.0, h: 244.0 };
        let (x, y) = to_page(2.5 * 380.0, 2.5 * 220.0, 2.0, 1.0, 1.25);
        assert!(rect.contains(x, y), "the Dock, 12 px above the panel's bottom: {x}, {y}");
        let (x, y) = to_page(2.5 * 614.0, 2.5 * 30.0, 2.0, 1.0, 1.25);
        assert!(rect.contains(x, y), "the pin, 26 px in from the panel's right edge: {x}, {y}");
    }

    #[test]
    fn the_panel_scale_and_the_text_size_both_divide_the_pointer() {
        assert_eq!(to_page(300.0, 150.0, 1.5, 1.0, 1.0), (200.0, 100.0));
        assert_eq!(to_page(300.0, 150.0, 1.0, 1.25, 1.2), (200.0, 100.0));
    }

    #[test]
    fn distance_is_zero_inside_and_euclidean_outside_the_corner() {
        assert_eq!(R.distance(50.0, 15.0), 0.0);
        assert_eq!(R.distance(0.0, 15.0), 10.0);
        assert_eq!(R.distance(113.0, 34.0), 5.0);
    }

    #[cfg(windows)]
    #[test]
    fn a_window_takes_the_pointer_only_over_its_zones() {
        let bar = HitRect { x: 8.0, y: 568.0, w: 1904.0, h: 64.0 };
        let menu = HitRect { x: 300.0, y: 380.0, w: 220.0, h: 170.0 };
        assert!(over(&[bar, menu], 400.0, 450.0).0); // in the menu
        let (inside, d) = over(&[bar, menu], 600.0, 450.0);
        assert!(!inside && (d - 80.0).abs() < 1e-9); // right of the menu
        assert!(over(&[bar, menu], 400.0, 600.0).0); // on the bar
        let (inside, d) = over(&[], 1.0, 1.0);
        assert!(!inside && d.is_infinite()); // no zones: never takes the pointer, never keeps the fast poll
    }

    #[cfg(windows)]
    #[test]
    fn a_page_reports_few_finite_zones() {
        let r = |w: f64| HitRect { x: 0.0, y: 0.0, w, h: 10.0 };
        assert_eq!(sanitize(vec![r(1.0); 10]).len(), 8);
        assert_eq!(sanitize(vec![r(f64::NAN), r(f64::INFINITY), r(-5.0), r(0.0), r(2.0)]).len(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn only_a_tracked_window_keeps_its_zones() {
        let state = HitState::default();
        let bar = HitRect { x: 0.0, y: 0.0, w: 100.0, h: 40.0 };
        assert_eq!(set_zones(&state, "taskbar", vec![bar]), 0);
        track(&state, "taskbar", 1);
        track(&state, "taskbar", 2); // a new window under the same label replaces the old one
        assert_eq!(set_zones(&state, "taskbar", vec![HitRect::default()]), 0); // nothing drawn: not the bar's first draw
        assert_eq!(set_zones(&state, "taskbar", vec![bar, HitRect::default()]), 1);
        let zoned = state.zoned.lock().unwrap().clone();
        assert!(zoned.len() == 1 && zoned[0].hwnd == 2 && zoned[0].zones.len() == 1);
        untrack(&state, "taskbar");
        assert_eq!(set_zones(&state, "taskbar", vec![bar]), 0); // a late report from a page that closed
    }

    #[test]
    fn vk_from_code_maps_single_keys_and_ignores_unknown() {
        assert_eq!(vk_from_code("KeyG"), u16::from(b'G'));
        assert_eq!(vk_from_code("Digit4"), u16::from(b'4'));
        assert_eq!(vk_from_code("F12"), 0x7B);
        assert_eq!(vk_from_code("AltLeft"), 0xA4);
        assert_eq!(vk_from_code("Space"), 0x20);
        assert_eq!(vk_from_code(""), 0);
        assert_eq!(vk_from_code("UnknownKey"), 0);
    }

    #[test]
    fn triple_click_exits_focus_mode_only_when_allowed() {
        assert!(should_emit_focus_exit(true, true, true, true));
        assert!(!should_emit_focus_exit(true, false, true, true));
        assert!(!should_emit_focus_exit(false, true, true, true));
        assert!(!should_emit_focus_exit(true, true, false, true));
        assert!(!should_emit_focus_exit(true, true, true, false));
    }

    #[cfg(windows)]
    #[test]
    fn apply_no_activate_toggles_ws_ex_noactivate_bit() {
        use windows::Win32::UI::WindowsAndMessaging::{WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW};
        let base = WS_EX_TOOLWINDOW.0 as isize;
        let blocked = apply_no_activate(base, true);
        assert_ne!(blocked & (WS_EX_NOACTIVATE.0 as isize), 0);
        assert_eq!(apply_no_activate(blocked, false), base);
    }
}
