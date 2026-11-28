//! Reading an identically empty lane mask inside a lane branch.
//!
//! A mask written as the XOR of EXEC with itself has no bits on any lane, so
//! no host wave has to exchange it. Programs that write such a mask can be
//! translated on a 32-lane host without widening the branch around the read.
//! `VICTORY_WAVE_ZERO_MASK=0` keeps the old refusal.

#[cfg(test)]
pub(super) thread_local! {
    pub(super) static TEST_ZERO_MASK: std::cell::Cell<Option<bool>> =
        const { std::cell::Cell::new(None) };
}

pub(super) fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ZERO_MASK.with(|c| c.get()) {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_WAVE_ZERO_MASK").is_some_and(|v| v == "1"))
}
