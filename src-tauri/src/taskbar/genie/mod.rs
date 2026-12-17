//! Windows going into and out of their app's button on Ridge's bar, as in macOS's Dock (crest-design 2026-12-01): minimized,
//! restored and opened from the bar, played on a copy of the window in an overlay while the real window is out of sight.

pub(crate) mod buttons;
pub(crate) mod d3d;
pub(crate) mod mesh;
pub(crate) mod motion;
pub(crate) mod overlay;
pub(crate) mod popup;
pub(crate) mod sysanim;
pub(crate) mod triggers;

use std::sync::atomic::{AtomicU8, Ordering};

/// How windows animate: the option's choice (Settings, Taskbar); off when None. Genie only: Scale was tried and dropped (1/12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Genie,
}

static LOOK: AtomicU8 = AtomicU8::new(0);

pub(crate) fn set_look(look: Option<Look>) {
    LOOK.store(
        match look {
            None => 0,
            Some(Look::Genie) => 2,
        },
        Ordering::SeqCst,
    );
}

/// The setting's value (settings taskbar.windowAnimation) as a look; anything else is off.
fn look(kind: &str) -> Option<Look> {
    match kind {
        // A Scale saved before it was dropped plays as Genie.
        "genie" | "scale" => Some(Look::Genie),
        _ => None,
    }
}

/// The notch, after each bar change: the chosen look, "off" while the bar is off. Windows' own animation stays on (#146): a window's
/// own minimize button keeps it, and under the genie it plays on a window made transparent first (triggers.rs). What an older
/// version turned off is given back.
#[tauri::command]
pub fn taskbar_window_animation(kind: String) {
    set_look(look(&kind));
    sysanim::give_back();
}

/// The pointer reached a bar (hit_test.rs): Genie's device gets ready for the click that may follow, unless no look is chosen.
pub(crate) fn ready() {
    if current().is_some() {
        overlay::warm();
    }
}

pub(crate) fn current() -> Option<Look> {
    match LOOK.load(Ordering::SeqCst) {
        2 => Some(Look::Genie),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_names_a_look_or_none() {
        assert_eq!(look("genie"), Some(Look::Genie));
        // Scale is gone: a saved Scale plays as Genie.
        assert_eq!(look("scale"), Some(Look::Genie));
        assert_eq!(look("off"), None);
        assert_eq!(look("x"), None);
    }
}
