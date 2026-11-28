//! `VICTORY_BVH_USER_NODES=1`: what a ray-node test answers for an instance or
//! a procedural node (kinds 6 and 7). Off: a triangle miss ([`crate::bvh::MISS`]),
//! as before. On: `0xFFFFFFFF` in all four dwords, as the hardware does (AMD
//! GPURT IntersectCommon.hlsl: "User defined node. HW returns -1"); the
//! title's traversal tells such a node by that answer and handles it itself
//! (an instance: the ray goes into the object's structure). Only matters with
//! the structure builder on, when instances are walked.
//! From fxceless/check 9a9091d18 (GPL-3.0), behind a switch here.

use crate::bvh::MISS;

/// The four dwords answered for a node of kind 6 or 7.
pub fn answer() -> [u32; 4] {
    if on() {
        [u32::MAX; 4]
    } else {
        MISS.map(f32::to_bits)
    }
}

fn on() -> bool {
    #[cfg(test)]
    if let Some(v) = TEST_ON.get() {
        return v;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_BVH_USER_NODES").is_some_and(|v| v == "1"))
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_ON: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_nodes_answer_all_ones_only_when_asked() {
        TEST_ON.set(Some(false));
        assert_eq!(answer(), MISS.map(f32::to_bits));
        TEST_ON.set(Some(true));
        assert_eq!(answer(), [u32::MAX; 4]);
        TEST_ON.set(None);
    }
}
