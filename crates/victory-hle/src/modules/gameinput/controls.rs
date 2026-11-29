//! F1's CONTROLS (`VICTORY_CONTROLS`) and MOUSE AND KEYBOARD (`VICTORY_MNK=1`): which input
//! devices the title is given.
//!
//! - AUTO (unset): every host pad, and the keyboard's stand-in pad; the title is given pads
//!   only, so it shows its controller prompts, unless MOUSE AND KEYBOARD is on.
//! - KEYBOARD: no host pad, the keyboard and mouse.
//! - GAMEPAD: host pads only, no keyboard or mouse device, no key or mouse message.
//! - DUALSENSE: as GAMEPAD, with the PlayStation pads read from HID and no XInput.
//!
//! With MOUSE AND KEYBOARD on, the mouse and keys are read as a pad by the bindings file
//! (`super::mnk`), and no host pad plays (one can still move in F1's menu).
//!
//! Reimplemented from reading trustno1-coder/VIctory-NVIDIA's gameinput module (GPL-3.0).

use std::sync::LazyLock;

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
    !cfg!(test) && pads_only_for(controls(), mnk_on())
}

fn pads_only_for(controls: Controls, mnk: bool) -> bool {
    match controls {
        Controls::Gamepad | Controls::DualSense => true,
        Controls::Keyboard => false,
        Controls::Auto => !mnk,
    }
}

/// MOUSE AND KEYBOARD in F1 (`VICTORY_MNK=1`).
pub(crate) fn mnk_on() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("VICTORY_MNK").is_some_and(|v| v == "1"));
    *ON
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_only_follows_controls_and_mouse_and_keyboard() {
        assert!(pads_only_for(Controls::Auto, false), "AUTO with MOUSE AND KEYBOARD off");
        assert!(!pads_only_for(Controls::Auto, true), "AUTO with MOUSE AND KEYBOARD on");
        for mnk in [false, true] {
            assert!(pads_only_for(Controls::Gamepad, mnk));
            assert!(pads_only_for(Controls::DualSense, mnk));
            assert!(!pads_only_for(Controls::Keyboard, mnk));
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
