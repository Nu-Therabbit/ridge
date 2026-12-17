//! The animation's popups: a window class of their own that lets the pointer through and never activates, made and destroyed on
//! the animation's thread (overlay.rs), and the message pump that thread runs between frames.

use std::sync::Once;
use std::time::Duration;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW, RegisterClassW, SetLayeredWindowAttributes, SetWindowDisplayAffinity,
    TranslateMessage, HTTRANSPARENT, LWA_ALPHA, MA_NOACTIVATE, MSG, PM_REMOVE, WDA_EXCLUDEFROMCAPTURE, WINDOW_EX_STYLE, WM_ERASEBKGND, WM_MOUSEACTIVATE,
    WM_NCHITTEST, WNDCLASSW, WS_POPUP,
};

const CLASS: PCWSTR = w!("RidgeGenie");
static REGISTER: Once = Once::new();
/// However the spring is set, an animation never runs longer.
pub(super) const LONGEST: Duration = Duration::from_millis(1500);

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// A popup of the animation at `at` with extended style `ex`, layered and shown at full alpha, kept out of captures; None, with
/// nothing left, when that fails.
pub(super) fn popup(at: RECT, ex: WINDOW_EX_STYLE) -> Option<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        REGISTER.call_once(|| {
            let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: CLASS, ..Default::default() };
            RegisterClassW(&class);
        });
        let (w, h) = (at.right - at.left, at.bottom - at.top);
        let hwnd = CreateWindowExW(ex, CLASS, w!(""), WS_POPUP, at.left, at.top, w, h, None, None, Some(instance.into()), None).ok()?;
        // Where the copy cannot be kept out of captures, no copy at all.
        if SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA).is_err() || SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_err() {
            let _ = DestroyWindow(hwnd);
            return None;
        }
        Some(hwnd)
    }
}

pub(super) fn pump() {
    let mut msg = MSG::default();
    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

