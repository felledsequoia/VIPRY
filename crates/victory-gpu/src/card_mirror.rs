//! `VICTORY_MEMORY_CARD_BIG=1` (off by default): 8 GiB of title memory seen by
//! address goes on the card when the PC has 32 GiB of RAM or less and the card's
//! budget is 12 GiB or more.
//!
//! Without it the most is 4 GiB, or a quarter of the card's budget where that is
//! more (about 5.7 GiB on a 24 GB card); the rest of the mirror is in the PC's
//! memory, which fills and swaps. Ported from coolfox fc4ab99a3 (GPL-3.0): on a
//! 16 GB card with 32 GB of RAM, 30 GB resident and 10 GB of swap became 15 GB,
//! 4-6 fps became 11-12. `VICTORY_MEMORY_CARD_MB` still overrides. Each placement
//! still checks the card's room (97% of the budget).

const GIB: u64 = 1 << 30;

/// Whether the switch is on.
pub(crate) fn on() -> bool {
    std::env::var_os("VICTORY_MEMORY_CARD_BIG").is_some_and(|v| v == "1")
}

/// The most, in bytes, when `VICTORY_MEMORY_CARD_MB` is unset: `usual` (what the
/// code chose before), or 8 GiB where the switch is on and RAM is short and the
/// card big.
pub(crate) fn most(usual: u64, limited_host_ram: bool, card_budget: u64) -> u64 {
    let chosen = pick(on(), usual, limited_host_ram, card_budget);
    if chosen != usual {
        tracing::info!(mb = chosen >> 20, budget_mb = card_budget >> 20, "title memory by address: 8 GiB on the card (VICTORY_MEMORY_CARD_BIG)");
    }
    chosen
}

fn pick(on: bool, usual: u64, limited_host_ram: bool, card_budget: u64) -> u64 {
    if on && limited_host_ram && card_budget >= 12 * GIB {
        usual.max(8 * GIB)
    } else {
        usual
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_gib_only_with_the_switch_short_ram_and_a_big_card() {
        assert_eq!(pick(true, 5 * GIB, true, 24 * GIB), 8 * GIB);
        assert_eq!(pick(true, 5 * GIB, true, 12 * GIB), 8 * GIB);
        assert_eq!(pick(false, 5 * GIB, true, 24 * GIB), 5 * GIB);
        assert_eq!(pick(true, 5 * GIB, false, 24 * GIB), 5 * GIB);
        assert_eq!(pick(true, 4 * GIB, true, 10 * GIB), 4 * GIB);
        // A larger usual value is never lowered.
        assert_eq!(pick(true, 10 * GIB, true, 40 * GIB), 10 * GIB);
    }
}
