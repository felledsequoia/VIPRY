//! F1's CONTROLS (`VICTORY_CONTROLS`) and MOUSE AND KEYBOARD (`VICTORY_MNK=1`): which input
//! devices the title is given.
//!
//! - AUTO (unset): every host pad, and the keyboard's stand-in pad. With MOUSE AND KEYBOARD on
//!   (the default) the title also has a keyboard and mouse, and its prompts follow which of pad
//!   and keys was used last; with it off, pads only and controller prompts.
//! - KEYBOARD: no host pad, the keyboard and mouse.
//! - GAMEPAD: host pads only, no keyboard or mouse device, no key or mouse message.
//! - DUALSENSE: as GAMEPAD, with the PlayStation pads read from HID and no XInput.
//!
//! With MOUSE AND KEYBOARD on, the mouse and keys are read as a pad by the bindings file
//! (`super::mnk`) and merged with the host pads (buttons of both, the further axis).
//!
//! Reimplemented from reading trustno1-coder/VIctory-NVIDIA's gameinput module (GPL-3.0).

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Controls {
    Auto,
    Keyboard,
    Gamepad,
    DualSense,
}

impl Controls {
    fn named(name: Option<&str>) -> Controls {
        match name {
            Some("keyboard") => Controls::Keyboard,
            Some("gamepad") => Controls::Gamepad,
            Some("dualsense") => Controls::DualSense,
            _ => Controls::Auto,
        }
    }
}

/// The mode, read once at the first use.
pub(crate) fn controls() -> Controls {
    static MODE: LazyLock<Controls> = LazyLock::new(|| Controls::named(std::env::var("VICTORY_CONTROLS").ok().as_deref()));
    *MODE
}

/// Whether the title sees pads only, with no keyboard nor mouse device, so it shows its
/// controller prompts from the start. True unless MOUSE AND KEYBOARD is on in F1 or CONTROLS is
/// KEYBOARD; GAMEPAD and DUALSENSE are pads only always.
pub(crate) fn pads_only() -> bool {
    // The device tests feed keys and a mouse whatever the switches say.
    !cfg!(test) && pads_only_for(controls(), mnk_on(), PAD_LAST.load(Relaxed))
}

/// AUTO with MOUSE AND KEYBOARD on: the title is given a keyboard and mouse as well, and shows
/// the prompts of what was used last (`pad_last`).
fn pads_only_for(controls: Controls, mnk: bool, pad_last: bool) -> bool {
    match controls {
        Controls::Gamepad | Controls::DualSense => true,
        Controls::Keyboard => false,
        Controls::Auto => !mnk || pad_last,
    }
}

/// The last input was a pad's (AUTO and MOUSE AND KEYBOARD on). Starts on the keyboard's.
static PAD_LAST: AtomicBool = AtomicBool::new(false);

/// Notes which input was used just now: a pad's buttons or sticks, or the keys and mouse.
/// Neither moves the answer; a pad's stick drift is under `ACTIVE`.
pub(crate) fn note_input(pad: bool, keyboard: bool) {
    // Both at once (a pad held while the mouse moves): what changed the answer last stays.
    if pad != keyboard {
        PAD_LAST.store(pad, Relaxed);
    }
}

/// Whether a pad reading is a deliberate push: a button, a trigger half down, a stick well out.
pub(crate) fn pad_active(buttons: u32, axes: [f32; 6]) -> bool {
    const ACTIVE: f32 = 0.5;
    buttons != 0 || axes.iter().any(|a| a.abs() > ACTIVE)
}

/// MOUSE AND KEYBOARD in F1 (on unless `VICTORY_MNK=0`).
pub(crate) fn mnk_on() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("VICTORY_MNK").is_none_or(|v| v != "0"));
    *ON
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_only_follows_controls_and_mouse_and_keyboard() {
        assert!(pads_only_for(Controls::Auto, false, false), "AUTO with MOUSE AND KEYBOARD off");
        assert!(!pads_only_for(Controls::Auto, true, false), "AUTO with MOUSE AND KEYBOARD on, keys last");
        assert!(pads_only_for(Controls::Auto, true, true), "AUTO with MOUSE AND KEYBOARD on, a pad last");
        for (mnk, last) in [(false, false), (true, false), (true, true)] {
            assert!(pads_only_for(Controls::Gamepad, mnk, last));
            assert!(pads_only_for(Controls::DualSense, mnk, last));
            assert!(!pads_only_for(Controls::Keyboard, mnk, last));
        }
    }

    #[test]
    fn names_pick_the_mode() {
        assert_eq!(Controls::named(None), Controls::Auto);
        assert_eq!(Controls::named(Some("")), Controls::Auto);
        assert_eq!(Controls::named(Some("keyboard")), Controls::Keyboard);
        assert_eq!(Controls::named(Some("dualsense")), Controls::DualSense);
    }
}
