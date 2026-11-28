//! `VICTORY_SETTLE_ROOM=1|alt`: give flights more room before the flights
//! are settled (`=alt`: twenty seconds on, twenty seconds off).
//!
//! Reimplemented from fxceless/victory-fork `06702fe86` (GPL-3.0-or-later):
//! twice as many host lists in the air, eight times as many changed runs
//! merged under shaders' writes. Both caps are kept as they are when the
//! switch is off. The source commit measured 11.5 ms less work for the
//! submitting thread on its hardware. Nothing here reads title bytes or
//! changes what is sent to the card; a wider cap only postpones a settle.

use std::sync::OnceLock;
use std::time::Instant;

/// The cap on changed runs cannot go past this.
const RUNS_MAX: usize = 1 << 16;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Off,
    On,
    Alt,
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("VICTORY_SETTLE_ROOM").ok().as_deref().map(str::trim) {
        Some("1") => Mode::On,
        Some("alt") => Mode::Alt,
        _ => Mode::Off,
    })
}

/// Whether the wider caps are in effect now.
pub(super) fn on() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_SETTLE_ROOM") {
        return on;
    }
    match mode() {
        Mode::Off => false,
        Mode::On => true,
        Mode::Alt => {
            static START: OnceLock<Instant> = OnceLock::new();
            (START.get_or_init(Instant::now).elapsed().as_secs() / 20) % 2 == 1
        }
    }
}

/// The most host lists in the air before a settle.
pub(super) fn lists(most: usize) -> usize {
    lists_with(on(), most)
}

fn lists_with(on: bool, most: usize) -> usize {
    if on { most * 2 } else { most }
}

/// The most changed runs merged under shaders' writes before a settle.
pub(super) fn runs(n: usize) -> usize {
    runs_with(on(), n)
}

fn runs_with(on: bool, n: usize) -> usize {
    if on { (n * 8).min(RUNS_MAX) } else { n }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_caps_are_kept_when_the_switch_is_off() {
        assert_eq!(lists_with(false, 256), 256);
        assert_eq!(runs_with(false, 512), 512);
        assert_eq!(runs_with(false, 4096), 4096);
    }

    #[test]
    fn a_wider_cap_is_bounded() {
        assert_eq!(lists_with(true, 256), 512);
        assert_eq!(runs_with(true, 512), 4096);
        assert_eq!(runs_with(true, 1_usize << 16), RUNS_MAX);
    }
}
