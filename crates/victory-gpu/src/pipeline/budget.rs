//! The per-frame budget a wait for a host pipeline spends, kept from moving backward.
//!
//! Recording threads sample the frame number before they take the budget's lock, so a thread
//! that arrives with an older frame than the budget's must not reset it: the newer frame would
//! then spend its budget a second time. Such a request waits for nothing.
//!
//! From mandy 233602088 (GPL-3.0).

use std::time::Duration;

/// What `frame` may wait now of `budget`, with `spent` the frame the budget belongs to and what was
/// taken of it. `own` caps the one wait; with `shared` the wait is charged at once.
pub(super) fn reserve(
    spent: &mut (u64, Duration),
    frame: u64,
    budget: Duration,
    own: Duration,
    room: Duration,
    shared: bool,
) -> Duration {
    if frame < spent.0 {
        return Duration::ZERO;
    }
    if frame > spent.0 {
        *spent = (frame, Duration::ZERO);
    }
    let left = budget.saturating_sub(spent.1).min(own).min(room);
    if shared {
        spent.1 += left;
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_frames_cannot_reopen_a_pipeline_wait_budget() {
        let budget = Duration::from_millis(500);
        for shared in [true, false] {
            let mut spent = (0, Duration::ZERO);
            let reserve = |spent: &mut _, frame| reserve(spent, frame, budget, budget, Duration::MAX, shared);
            assert_eq!(reserve(&mut spent, 0), budget);
            assert_eq!(reserve(&mut spent, 42), budget);
            if !shared {
                // Without a reservation, the wait is charged when it finishes.
                spent.1 += budget;
            }
            let delayed = reserve(&mut spent, 41);
            let same_frame = reserve(&mut spent, 42);
            assert_eq!((delayed, same_frame), (Duration::ZERO, Duration::ZERO));
            assert_eq!(reserve(&mut spent, 43), budget);
        }
    }
}
