//! Skips redundant back-to-back global NULL UAV barriers when no draw,
//! dispatch, or copy ran since the previous one (`VICTORY_DEDUP_BARRIERS=1`,
//! off by default, flippable via `VICTORY_AB`).
//!
//! Ported from VIPRY pre-merge `fb9d45559^1`.

/// Whether redundant back-to-back global UAV barrier deduplication is enabled.
#[inline]
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_DEDUP_BARRIERS")
}
