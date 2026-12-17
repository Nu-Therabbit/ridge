//! When a window animates, and how its real window stays out of sight meanwhile (crest-design 2026-12-01, spike R1 to R3).
//!
//! - Minimize from the bar (`minimize`): the copy covers the window first, then Ridge sends the minimize, then the copy goes into
//!   the button. Windows' own animation is off (sysanim.rs), so the window is gone at once under its copy.
//! - Restore from the bar (`restoring`): the window is made transparent (R2: layered, alpha 0), restored, and its copy grows from
//!   the button onto the window's real place, which then shows.
//! - Never from elsewhere (a gesture, the app's own button, Alt+Tab): Windows reports those once done, with the window already
//!   gone or back, and a copy put over it only flashed it in sight again (2/12).
//! - Open from the bar (`expect_launch`, then the first new app window shown within 5 s): the same as a restore, once the window
//!   has drawn and holds its size (R3).
//!
//! Every hidden window is written to `window-hidden` (beside the taskbar's record) before it is hidden, shown again after its
//! animation or after the longest open at the latest (`WATCHDOG`), and shown by `show_left` at the next start or by the guard if Ridge ended meanwhile.
//! Two triggers within 150 ms are a batch (minimize all, Win+D): both are skipped. Nothing here waits on the taskbar thread.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetLayeredWindowAttributes, GetWindowLongPtrW, GetWindowPlacement, GetWindowRect, IsIconic, IsWindow, SetLayeredWindowAttributes,
    SetWindowLongPtrW, EVENT_OBJECT_SHOW, GA_ROOT, GWL_EXSTYLE, GWL_STYLE,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, LWA_COLORKEY, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED, WS_CAPTION,
    WS_EX_LAYERED, WS_MINIMIZEBOX, WS_THICKFRAME,
};

use super::motion::Kind;
use super::overlay::{self, Play};
use super::{buttons, current};
use crate::display;

/// What `decide` reads about a window and its moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Seen {
    pub look: bool,
    pub button: Option<RECT>,
    pub window: RECT,
    pub full_screen: bool,
    pub batch: bool,
    pub minimizable: bool,
    pub cloaked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reason {
    Off,
    Batch,
    FullScreen,
    Cloaked,
    ToTray,
    NoButton,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Decision {
    Play { from: RECT, to: RECT },
    Skip(Reason),
}

/// Whether and where a window animates. Pure.
pub(crate) fn decide(kind: Kind, s: &Seen) -> Decision {
    let skip = if !s.look {
        Some(Reason::Off)
    } else if s.batch {
        Some(Reason::Batch)
    } else if s.full_screen {
        Some(Reason::FullScreen)
    } else if s.cloaked {
        Some(Reason::Cloaked)
    } else if kind == Kind::Minimize && !s.minimizable {
        Some(Reason::ToTray)
    } else {
        None
    };
    match (skip, s.button) {
        (Some(reason), _) => Decision::Skip(reason),
        (None, None) => Decision::Skip(Reason::NoButton),
        (None, Some(button)) if kind == Kind::Minimize => Decision::Play { from: s.window, to: button },
        (None, Some(button)) => Decision::Play { from: button, to: s.window },
    }
}

const BATCH: Duration = Duration::from_millis(150);
static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// A trigger within `BATCH` of the one before. Pure.
fn batched(last: Option<Instant>, now: Instant) -> bool {
    last.is_some_and(|l| now.duration_since(l) < BATCH)
}

/// Marks this trigger's moment and says whether it is part of a batch, which also cancels the animation playing.
fn mark() -> bool {
    let now = Instant::now();
    let batch = batched(LAST.lock().unwrap_or_else(|e| e.into_inner()).replace(now), now);
    if batch {
        overlay::cancel();
    }
    batch
}

/// Where a minimized window was: its normal place (workspace coordinates, from the work area's top left), or, when it comes back
/// maximized, the work area with the frame's invisible `border` around it. Pure.
fn placed(normal: RECT, maximized: bool, work: RECT, monitor: RECT, border: i32) -> RECT {
    if maximized {
        RECT { left: work.left - border, top: work.top - border, right: work.right + border, bottom: work.bottom + border }
    } else {
        let (dx, dy) = (work.left - monitor.left, work.top - monitor.top);
        RECT { left: normal.left + dx, top: normal.top + dy, right: normal.right + dx, bottom: normal.bottom + dy }
    }
}

/// Whether a minimized window was a full-screen app or game, from where it was: `display::fills` sees only its minimized rect, off
/// screen. Pure.
fn full_when_down(place: RECT, monitor: RECT, work: RECT, caption: bool, maximized: bool, resizable: bool) -> bool {
    let covers = place.left <= monitor.left + 2 && place.top <= monitor.top + 2 && place.right >= monitor.right - 2 && place.bottom >= monitor.bottom - 2;
    let within = place.left >= work.left - 2 && place.top >= work.top - 2 && place.right <= work.right + 2 && place.bottom <= work.bottom + 2;
    crate::screen_policy::classify(false, covers, caption, maximized, within, resizable).is_fullscreen()
}

fn last_place(hwnd: HWND) -> Option<RECT> {
    let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe { GetWindowPlacement(hwnd, &mut wp) }.ok()?;
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool().then_some(())?;
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let border = unsafe { GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) };
    Some(placed(wp.rcNormalPosition, wp.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0, info.rcWork, info.rcMonitor, border))
}

fn rect_of(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r) }.ok().map(|_| r)
}

/// Whether the window is, or was before it went down, a full-screen app or game.
fn full_screen(hwnd: HWND) -> bool {
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if !unsafe { IsIconic(hwnd) }.as_bool() {
        return display::fills(hwnd, monitor, false);
    }
    let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if unsafe { GetWindowPlacement(hwnd, &mut wp) }.is_err() || !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return false;
    }
    let maximized = wp.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0;
    let place = last_place(hwnd).unwrap_or(wp.rcNormalPosition);
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    full_when_down(place, info.rcMonitor, info.rcWork, style & WS_CAPTION.0 == WS_CAPTION.0, maximized, style & WS_THICKFRAME.0 != 0)
}

fn seen(hwnd: HWND, window: RECT, button: Option<RECT>) -> Seen {
    Seen {
        look: current().is_some(),
        button,
        window,
        full_screen: full_screen(hwnd),
        batch: mark(),
        minimizable: unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32 & WS_MINIMIZEBOX.0 != 0,
        cloaked: super::super::tasks::cloaked(hwnd),
    }
}

/// A minimize from the bar: true when Ridge animates it and runs `then` (the minimize itself) once the copy covers the window;
/// false, `then` not run, when the caller minimizes as before. The window is made transparent before Windows minimizes it, so
/// Windows' own animation plays out of sight under the copy (#146), and shown again, minimized, once the genie has played. A
/// window that refuses the transparency (one run as administrator) shows both.
pub(crate) fn minimize(hwnd: HWND, then: Box<dyn FnOnce() + Send>) -> bool {
    let Some(window) = rect_of(hwnd) else { return false };
    let Decision::Play { from, to } = decide(Kind::Minimize, &seen(hwnd, window, buttons::button_for(hwnd))) else { return false };
    let h = hwnd.0 as isize;
    let start: Box<dyn FnOnce() + Send> = Box::new(move || {
        conceal(HWND(h as _));
        then();
    });
    overlay::play(Play { source: h, from, to, kind: Kind::Minimize, start: Some(start) }, Box::new(move |_| show(HWND(h as _))));
    true
}

/// A restore from the bar: `restore` brings the window back as before; when it animates, the window is out of sight until its copy
/// lands on it.
pub(crate) fn restoring(hwnd: HWND, restore: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    if !unsafe { IsIconic(hwnd) }.as_bool() {
        return restore();
    }
    let button = buttons::button_for(hwnd);
    if !matches!(decide(Kind::Restore, &seen(hwnd, RECT::default(), button)), Decision::Play { .. }) || !conceal(hwnd) {
        return restore();
    }
    let done = restore();
    if done.is_err() {
        show(hwnd);
        return done;
    }
    grow(hwnd, button, Kind::Restore, Duration::ZERO);
    done
}

/// The pin a launch from the bar starts, with its button, for the first new app window that shows within 5 s.
static EXPECT: Mutex<Option<(RECT, Instant)>> = Mutex::new(None);

/// The monitor a launch from `monitor` expects its window on; None when it brings an open app forward (`reuse`). Pure.
pub(crate) fn expects_from(monitor: Option<isize>, reuse: bool) -> Option<isize> {
    monitor.filter(|_| !reuse)
}

/// A window shown that may be the launched app's: a top-level window that gets a button, never a child of another. Pure.
fn opens_window(top_level: bool, listable: bool) -> bool {
    top_level && listable
}

pub(crate) fn expect_launch(key: &str, monitor: isize) {
    if current().is_some() {
        if let Some(button) = buttons::button_of_key(key, monitor) {
            *EXPECT.lock().unwrap_or_else(|e| e.into_inner()) = Some((button, Instant::now()));
        }
    }
}

/// From the taskbar thread's WinEvents (mod.rs), for windows of other processes; never waits: a hide, which writes a file and
/// sets another process's window style, runs on a thread of its own.
pub(crate) fn on_event(event: u32, hwnd: HWND, listable: impl FnOnce() -> bool) {
    if current().is_none() || event != EVENT_OBJECT_SHOW {
        return;
    }
    let expected = {
        let mut e = EXPECT.lock().unwrap_or_else(|e| e.into_inner());
        match *e {
            Some((_, at)) if at.elapsed() > Duration::from_secs(5) => {
                *e = None;
                None
            }
            Some((button, _)) if opens_window(unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd, listable()) => e.take().map(|_| button),
            _ => None,
        }
    };
    if let Some(button) = expected {
        let h = hwnd.0 as isize;
        std::thread::spawn(move || {
            let hwnd = HWND(h as _);
            if matches!(decide(Kind::Open, &seen(hwnd, RECT::default(), Some(button))), Decision::Play { .. }) && conceal(hwnd) {
                grow_here(hwnd, Some(button), Kind::Open, OPEN_SETTLE);
            }
        });
    }
}

/// R3: a new window draws after about 65 ms, and a Store app first shows a placeholder size.
const OPEN_SETTLE: Duration = Duration::from_millis(80);
/// How long a hidden window may take to come up and hold its size.
const GROW_WAIT: Duration = Duration::from_secs(1);

/// Off the calling thread: `grow_here`.
fn grow(hwnd: HWND, button: Option<RECT>, kind: Kind, settle: Duration) {
    let h = hwnd.0 as isize;
    std::thread::spawn(move || grow_here(HWND(h as _), button, kind, settle));
}

/// Waits until the hidden window is up and holds its size (`GROW_WAIT` at most), then grows its copy from the button onto it, and
/// shows it.
fn grow_here(hwnd: HWND, button: Option<RECT>, kind: Kind, settle: Duration) {
    let h = hwnd.0 as isize;
    let start = Instant::now();
    std::thread::sleep(settle);
    let mut last = None;
    let window = loop {
        let now = (!unsafe { IsIconic(hwnd) }.as_bool()).then(|| rect_of(hwnd)).flatten();
        if now.is_some() && now == last {
            break now;
        }
        if start.elapsed() > settle + GROW_WAIT {
            break None;
        }
        last = now;
        std::thread::sleep(Duration::from_millis(16));
    };
    match (window, button) {
        (Some(to), Some(from)) => overlay::play(Play { source: h, from, to, kind, start: None }, Box::new(move |_| show(HWND(h as _)))),
        _ => show(hwnd),
    }
}

/// A window Ridge made transparent: its extended style and, when it was layered already, its own alpha, to put back; its process,
/// so a handle reused after a reboot is never touched; the hide's number, so only its own watchdog shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Hidden {
    pub hwnd: isize,
    pub ex: isize,
    pub alpha: Option<u8>,
    pub pid: u32,
    pub gen: u64,
}

fn format_hidden(list: &[Hidden]) -> String {
    list.iter().map(|h| format!("{} {} {} {} {}\n", h.hwnd, h.ex, h.alpha.map_or(-1, i32::from), h.pid, h.gen)).collect()
}

fn parse_hidden(text: &str) -> Vec<Hidden> {
    text.lines()
        .filter_map(|line| {
            let v: Vec<i64> = line.split_whitespace().map(str::parse::<i64>).collect::<Result<_, _>>().ok()?;
            let &[hwnd, ex, alpha, pid, gen] = v.as_slice() else { return None };
            Some(Hidden { hwnd: hwnd as isize, ex: ex as isize, alpha: u8::try_from(alpha).ok(), pid: u32::try_from(pid).ok()?, gen: u64::try_from(gen).ok()? })
        })
        .collect()
}

/// The extended style to put back: the app's current one, with the layered bit as it was before Ridge set it. Pure.
fn restored_ex(current: isize, saved: isize) -> isize {
    let layered = WS_EX_LAYERED.0 as isize;
    (current & !layered) | (saved & layered)
}

/// Whether a window can be hidden by an alpha and put back for sure: not layered, or layered with an alpha of its own and no colour
/// key, which an alpha would drop. Pure.
fn can_hide(layered: bool, attributes_read: bool, flags: u32) -> bool {
    !layered || (attributes_read && flags & LWA_ALPHA.0 != 0 && flags & LWA_COLORKEY.0 == 0)
}

/// Whether a recorded window is still the one Ridge hid: the same process, and still transparent. Pure.
fn trusted(recorded_pid: u32, pid_now: Option<u32>, alpha_now: Option<u8>) -> bool {
    pid_now == Some(recorded_pid) && alpha_now == Some(0)
}

/// Whether a watchdog shows the window: only while the record still holds its own hide. Pure.
fn watchdog_shows(recorded_gen: Option<u64>, mine: u64) -> bool {
    recorded_gen == Some(mine)
}

/// A hidden window shows at the latest after the longest open: its settle, its wait and its animation, and a margin.
const WATCHDOG: Duration = Duration::from_millis(80 + 1000 + 1500 + 500);
static GEN: AtomicU64 = AtomicU64::new(0);

static HIDDEN: Mutex<()> = Mutex::new(());

fn hidden_path() -> Option<PathBuf> {
    super::super::explorer::record_path().map(|p| p.with_file_name("window-hidden"))
}

fn read_hidden() -> Vec<Hidden> {
    hidden_path().and_then(|p| fs::read_to_string(p).ok()).map(|t| parse_hidden(&t)).unwrap_or_default()
}

fn write_hidden(list: &[Hidden]) -> bool {
    let Some(path) = hidden_path() else { return false };
    if list.is_empty() {
        let _ = fs::remove_file(path);
        true
    } else {
        fs::write(path, format_hidden(list)).is_ok()
    }
}

/// The window's layered alpha and flags now; None when it has none to read.
fn alpha_of(hwnd: HWND) -> (Option<u8>, u32) {
    let (mut a, mut flags) = (0u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
    match unsafe { GetLayeredWindowAttributes(hwnd, None, Some(&mut a), Some(&mut flags)) } {
        Ok(()) => (Some(a), flags.0),
        Err(_) => (None, 0),
    }
}

/// Makes the window transparent, recorded first; false (nothing changed) when it cannot be put back for sure (`can_hide`). A
/// watchdog shows it after `WATCHDOG` if this hide is still the window's. Never on the taskbar thread: it writes a file and sets
/// another process's style, which waits on that process.
fn conceal(hwnd: HWND) -> bool {
    let _lock = HIDDEN.lock().unwrap_or_else(|e| e.into_inner());
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    let layered = ex & WS_EX_LAYERED.0 as isize != 0;
    let (alpha, flags) = if layered { alpha_of(hwnd) } else { (None, 0) };
    if !can_hide(layered, alpha.is_some(), flags) {
        return false;
    }
    let mut list = read_hidden();
    if list.iter().any(|h| h.hwnd == hwnd.0 as isize) {
        return false;
    }
    let gen = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    list.push(Hidden { hwnd: hwnd.0 as isize, ex, alpha, pid: display::window_pid(hwnd), gen });
    if !write_hidden(&list) {
        return false;
    }
    unsafe {
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as isize);
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
    }
    // A window of a higher integrity (Task Manager, an app run as administrator) refuses another process's style and stays in
    // sight: not animated, and nothing of it recorded.
    if alpha_of(hwnd).0 != Some(0) {
        unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex) };
        list.retain(|h| h.gen != gen);
        write_hidden(&list);
        return false;
    }
    let h = hwnd.0 as isize;
    std::thread::spawn(move || {
        std::thread::sleep(WATCHDOG);
        let recorded = read_hidden().iter().find(|r| r.hwnd == h).map(|r| r.gen);
        if watchdog_shows(recorded, gen) {
            show(HWND(h as _));
        }
    });
    true
}

/// Puts a recorded window back, only while it is still the one Ridge hid (`trusted`): its alpha, then its current style with the
/// layered bit as it was.
fn put_back(h: &Hidden) {
    let hwnd = HWND(h.hwnd as _);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() || !trusted(h.pid, Some(display::window_pid(hwnd)), alpha_of(hwnd).0) {
        return;
    }
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), h.alpha.unwrap_or(255), LWA_ALPHA);
        let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, restored_ex(current, h.ex));
    }
}

/// Shows a window `conceal` made transparent, as it was; nothing for one it did not.
fn show(hwnd: HWND) {
    let _lock = HIDDEN.lock().unwrap_or_else(|e| e.into_inner());
    let mut list = read_hidden();
    let Some(i) = list.iter().position(|h| h.hwnd == hwnd.0 as isize) else { return };
    put_back(&list.remove(i));
    write_hidden(&list);
}

/// At the start and from the guard: every window an earlier run left transparent, shown again.
pub(crate) fn show_left() {
    let _lock = HIDDEN.lock().unwrap_or_else(|e| e.into_inner());
    read_hidden().iter().for_each(put_back);
    write_hidden(&[]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    fn seen() -> Seen {
        Seen { look: true, button: Some(r(900, 1720, 980, 1790)), window: r(0, 0, 2000, 1400), full_screen: false, batch: false, minimizable: true, cloaked: false }
    }

    #[test]
    fn a_window_on_a_monitor_without_a_visible_button_is_skipped() {
        assert_eq!(decide(Kind::Minimize, &Seen { button: None, ..seen() }), Decision::Skip(Reason::NoButton));
        assert_eq!(decide(Kind::Minimize, &Seen { look: false, ..seen() }), Decision::Skip(Reason::Off));
    }

    #[test]
    fn a_full_screen_window_is_skipped() {
        assert_eq!(decide(Kind::Restore, &Seen { full_screen: true, ..seen() }), Decision::Skip(Reason::FullScreen));
        assert_eq!(decide(Kind::Open, &Seen { cloaked: true, ..seen() }), Decision::Skip(Reason::Cloaked));
    }

    #[test]
    fn a_second_trigger_within_150_ms_skips_both() {
        let now = Instant::now();
        assert!(!batched(None, now));
        assert!(batched(Some(now - Duration::from_millis(100)), now));
        assert!(!batched(Some(now - Duration::from_millis(400)), now));
        assert_eq!(decide(Kind::Minimize, &Seen { batch: true, ..seen() }), Decision::Skip(Reason::Batch));
    }

    #[test]
    fn a_window_that_minimizes_to_the_tray_is_skipped() {
        assert_eq!(decide(Kind::Minimize, &Seen { minimizable: false, ..seen() }), Decision::Skip(Reason::ToTray));
        // Restoring one that has no minimize box still animates.
        assert!(matches!(decide(Kind::Restore, &Seen { minimizable: false, ..seen() }), Decision::Play { .. }));
    }

    #[test]
    fn minimize_goes_to_the_button_and_restore_comes_from_it() {
        let s = seen();
        assert_eq!(decide(Kind::Minimize, &s), Decision::Play { from: s.window, to: s.button.unwrap() });
        assert_eq!(decide(Kind::Restore, &s), Decision::Play { from: s.button.unwrap(), to: s.window });
        assert_eq!(decide(Kind::Open, &s), Decision::Play { from: s.button.unwrap(), to: s.window });
    }

    #[test]
    fn a_minimized_window_was_where_its_placement_says() {
        let monitor = r(0, 0, 2880, 1800);
        // Normal: the placement is in workspace coordinates, from the work area's top left (a bar reserving the top 80 px).
        let work = r(0, 80, 2880, 1800);
        assert_eq!(placed(r(100, 100, 1100, 900), false, work, monitor, 14), r(100, 180, 1100, 980));
        // Maximized: the work area, with the frame's invisible border around it.
        assert_eq!(placed(r(100, 100, 1100, 900), true, work, monitor, 14), r(-14, 66, 2894, 1814));
    }

    #[test]
    fn the_hidden_record_round_trips() {
        let list = vec![Hidden { hwnd: 0x1a2b, ex: 0x100, alpha: None, pid: 4, gen: 1 }, Hidden { hwnd: 77, ex: 0x80100, alpha: Some(200), pid: 5, gen: 2 }];
        assert_eq!(parse_hidden(&format_hidden(&list)), list);
        assert_eq!(parse_hidden("garbage\n12 x 3\n"), vec![]);
    }

    #[test]
    fn a_minimized_full_screen_game_counts_as_full_screen() {
        let monitor = r(0, 0, 2880, 1800);
        // A borderless game: no caption, the whole monitor.
        assert!(full_when_down(monitor, monitor, monitor, false, false, false));
        // A maximized app with its title bar, inside the work area: not full screen.
        assert!(!full_when_down(r(-14, -14, 2894, 1814), monitor, monitor, true, true, true));
        assert!(!full_when_down(r(100, 100, 1100, 900), monitor, monitor, true, false, true));
    }

    #[test]
    fn the_taskbar_thread_never_hides_a_window_itself() {
        let src = include_str!("triggers.rs");
        let body = &src[src.find("pub(crate) fn on_event").unwrap()..src.find("fn grow(").unwrap()];
        // conceal() writes a file and sets another process's style: in on_event only inside a thread of its own.
        let calls: Vec<usize> = body.match_indices("conceal(").map(|(i, _)| i).collect();
        assert!(!calls.is_empty());
        for i in calls {
            let spawn = body[..i].rfind("std::thread::spawn(move ||").expect("conceal outside a spawn");
            assert!(body[spawn..i].matches('{').count() > body[spawn..i].matches('}').count(), "conceal outside its spawn");
        }
    }

    #[test]
    fn only_the_bar_minimizes_and_restores_with_the_genie() {
        // A minimize or restore from elsewhere (gesture, the app's own button, Alt+Tab) is reported once Windows has done it: the
        // window had gone or was back already, and its copy flashed it in sight again (recording of 2/12, Andrea: bar only).
        let src = include_str!("triggers.rs");
        let body = &src[src.find("pub(crate) fn on_event").unwrap()..src.find("/// R3:").unwrap()];
        assert!(!body.contains("EVENT_SYSTEM_MINIMIZESTART") && !body.contains("EVENT_SYSTEM_MINIMIZEEND"));
    }

    #[test]
    fn windows_animation_stays_on_and_plays_unseen_under_the_genie() {
        // #146: a window's own minimize button gets Windows' animation again, so it is never turned off for the whole system;
        // a minimize from the bar hides the window before Windows minimizes it and shows it again once the genie has played.
        let module = include_str!("mod.rs");
        assert!(!module.contains("sysanim::hold()"));
        let src = include_str!("triggers.rs");
        let body = &src[src.find("pub(crate) fn minimize(").unwrap()..src.find("pub(crate) fn restoring(").unwrap()];
        let hide = body.find("conceal(").expect("the window is hidden first");
        assert!(body[hide..].contains("then()"), "then Windows minimizes it");
        assert!(body.contains("show("), "and it is shown again after the genie");
    }

    #[test]
    fn a_window_that_refuses_the_alpha_is_not_hidden() {
        // Task Manager and apps run as administrator refuse another process's style (access denied, recording of 2/12): conceal
        // must read the alpha back and give up, or the window comes back in sight under its own animation.
        let src = include_str!("triggers.rs");
        let body = &src[src.find("fn conceal(").unwrap()..src.find("fn put_back(").unwrap()];
        let set = body.find("SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA)").unwrap();
        let check = body[set..].find("alpha_of(hwnd)").expect("the alpha is read back after it is set");
        assert!(body[set + check..].contains("return false"), "a refused alpha gives up");
    }

    #[test]
    fn only_a_top_level_window_of_a_fresh_launch_opens() {
        assert!(opens_window(true, true));
        assert!(!opens_window(false, true));
        assert!(!opens_window(true, false));
        assert_eq!(expects_from(Some(7), false), Some(7));
        assert_eq!(expects_from(Some(7), true), None);
        assert_eq!(expects_from(None, false), None);
    }

    #[test]
    fn putting_a_window_back_keeps_what_the_app_changed_meanwhile() {
        let layered = WS_EX_LAYERED.0 as isize;
        // Not layered before: only the bit Ridge added goes, the app's new 0x8 stays.
        assert_eq!(restored_ex(0x100 | layered | 0x8, 0x100), 0x100 | 0x8);
        // Layered before: the bit stays.
        assert_eq!(restored_ex(0x100 | layered, 0x100 | layered), 0x100 | layered);
        // A colour key cannot be put back after an alpha: never hidden.
        assert!(can_hide(false, true, 0));
        assert!(can_hide(true, true, LWA_ALPHA.0));
        assert!(!can_hide(true, true, LWA_ALPHA.0 | LWA_COLORKEY.0));
        assert!(!can_hide(true, false, 0));
        // A record from another run is trusted only for the same process, still transparent.
        assert!(trusted(42, Some(42), Some(0)));
        assert!(!trusted(42, Some(43), Some(0)));
        assert!(!trusted(42, Some(42), Some(255)));
    }

    #[test]
    fn a_watchdog_shows_only_its_own_hide_and_waits_out_the_longest_animation() {
        assert!(watchdog_shows(Some(3), 3));
        assert!(!watchdog_shows(Some(4), 3));
        assert!(!watchdog_shows(None, 3));
        assert!(WATCHDOG >= OPEN_SETTLE + GROW_WAIT + super::super::popup::LONGEST);
        let list = vec![Hidden { hwnd: 5, ex: 0x100, alpha: None, pid: 9, gen: 2 }];
        assert_eq!(parse_hidden(&format_hidden(&list)), list);
    }
}
