//! The animation's thread: one animation at a time, each played to its end or cancelled by the next `play` or by `cancel`, with
//! the renderer of the chosen look (`super::current`). Started on first use; idle, it holds no window and waits on its channel.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::Duration;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::RECT;

use super::motion::Kind;
use super::{d3d, Look};

/// One animation: the window to copy (its handle as a number, so it can cross threads), from where to where, which way.
pub(crate) struct Play {
    pub source: isize,
    pub from: RECT,
    pub to: RECT,
    pub kind: Kind,
    /// Run once the copy's first frame is on screen: a minimize sends its command then, so the window goes under its copy.
    pub start: Option<Box<dyn FnOnce() + Send>>,
}

/// Called once with true when the animation reached its end, false when it was cancelled or could not start.
pub(crate) type Done = Box<dyn FnOnce(bool) + Send>;

/// Every play and cancel moves it on; an animation runs while it still holds the value it started with.
static GEN: AtomicU64 = AtomicU64::new(0);
static QUEUE: OnceLock<Mutex<Sender<Msg>>> = OnceLock::new();
/// Without an animation or a hover on a bar this long, Genie's device goes (d3d::release); the next hover readies it again.
const IDLE: Duration = Duration::from_secs(60);

enum Msg {
    Play(Play, Done, u64),
    /// Ready the device now (a hover on a bar): cold it took about 0.3 s, which the time to the click covers.
    Warm,
}

fn queue() -> &'static Mutex<Sender<Msg>> {
    QUEUE.get_or_init(|| {
        let (tx, rx) = channel::<Msg>();
        let _ = std::thread::Builder::new().name("genie".into()).spawn(move || loop {
            match rx.recv_timeout(IDLE) {
                Ok(Msg::Warm) if super::current() == Some(Look::Genie) => d3d::warm(),
                Ok(Msg::Warm) => {}
                Ok(Msg::Play(play, done, gen)) => {
                    let live = || GEN.load(Ordering::SeqCst) == gen;
                    run_one(play, done, live(), |play| match super::current() {
                        // No Genie (no frame of the window, no GPU): no animation, but the minimize waiting on `start` still goes.
                        Some(Look::Genie) => d3d::animate(play, || !live()).unwrap_or_else(|mut play| {
                            if let Some(start) = play.start.take() {
                                start();
                            }
                            false
                        }),
                        None => false,
                    });
                }
                Err(RecvTimeoutError::Timeout) => d3d::release(),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        });
        Mutex::new(tx)
    })
}

/// One queued play: animated while still `live`; otherwise skipped, but its `start` still runs (a minimize from the bar waits on
/// it), then `done(false)`.
fn run_one(mut play: Play, done: Done, live: bool, animate: impl FnOnce(Play) -> bool) {
    if !live {
        if let Some(start) = play.start.take() {
            start();
        }
        return done(false);
    }
    done(animate(play));
}

/// Plays `p`, cancelling the one playing; `done` runs on the animation's thread.
pub(crate) fn play(p: Play, done: Done) {
    let gen = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    if let Err(e) = queue().lock().unwrap_or_else(|e| e.into_inner()).send(Msg::Play(p, done, gen)) {
        let Msg::Play(play, done, _) = e.0 else { return };
        if let Some(start) = play.start {
            start();
        }
        done(false);
    }
}

/// Readies Genie's device on the animation's thread, started if need be, when Genie is chosen (`d3d::warm`).
pub(crate) fn warm() {
    let _ = queue().lock().unwrap_or_else(|e| e.into_inner()).send(Msg::Warm);
}

/// Ends the animation playing, if any, before its end.
pub(crate) fn cancel() {
    GEN.fetch_add(1, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_is_readied_at_the_bar_and_let_go_when_idle() {
        // Kept from the start, Genie's device cost ridge.exe 20 to 43 MB (3/12): readied when the pointer reaches a bar, dropped after
        // a minute without an animation.
        assert_eq!(IDLE, std::time::Duration::from_secs(60));
        let module = include_str!("mod.rs");
        let command = &module[module.find("pub fn taskbar_window_animation").unwrap()..module.find("pub(crate) fn ready").unwrap()];
        assert!(!command.contains("overlay::warm()"), "no device at the start");
        assert!(include_str!("../../hit_test.rs").contains("genie::ready()"), "the bar's hover readies it");
        let src = include_str!("overlay.rs");
        assert!(src.contains("recv_timeout(IDLE)") && src.contains("d3d::release()"), "idle, the thread lets it go");
    }

    #[test]
    fn a_play_no_longer_live_still_runs_its_start() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        let (started, finished) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(true)));
        let (s, f) = (started.clone(), finished.clone());
        let play = Play { source: 0, from: RECT::default(), to: RECT::default(), kind: Kind::Minimize, start: Some(Box::new(move || s.store(true, Ordering::SeqCst))) };
        run_one(play, Box::new(move |done| f.store(done, Ordering::SeqCst)), false, |_| panic!("not animated"));
        assert!(started.load(Ordering::SeqCst), "the bar's minimize must still be sent");
        assert!(!finished.load(Ordering::SeqCst));
    }
}
