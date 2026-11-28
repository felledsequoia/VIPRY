//! Wait for a list's heap view pass at its submission
//! (`VICTORY_HEAP_PASS_AT_SUBMIT=1`, off by default).
//!
//! Ported from a GPL-3.0 fork's change. The pass is begun on a thread of
//! ours while the title records; its results are refreshes to put among the
//! list's steps and descriptors the card reads when the list runs. Both are
//! needed before the list goes to the card, but by default a translating
//! thread waits for them at the list's close. That close waits 7-12 ms a
//! frame on that thread. With the switch the submitting thread waits for
//! the same results instead, at the point where they are needed.
//!
//! The pass's results are taken at most once: taking them at submission
//! leaves none for the close, and taking them at the close leaves none for
//! the submission.

/// Whether the submitting thread waits for the pass's results.
pub(crate) fn at_submit() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_HEAP_PASS_AT_SUBMIT").is_some_and(|v| v == "1"))
}
