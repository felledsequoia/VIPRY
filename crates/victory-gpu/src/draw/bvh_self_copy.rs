//! `VICTORY_PASS_BVH_SELF_COPY` (on; `0` records them, as does the old
//! `VICTORY_BVH_SELF_COPY=0`): the structure builder's copies onto
//! themselves are not recorded.
//!
//! The title refits its ray-tracing structures in place. Its copy program
//! (`CopyForBVHUpdate`, hash [`HASH`]) is then dispatched with the source and
//! the destination views (two root views) at one title address and
//! constant 1 unset: it writes back, at the same offsets, the bytes it has
//! just read, so nothing changes. About 57-63 such dispatches a frame. Not
//! recording one also spares the per-access notes and page marks that have
//! the host copy those pages back.
//!
//! After xel 7f78f843e (`VICTORY_BVH_COPY=skip`, GPL-3.0), reimplemented
//! without xel's own copy pass.

use std::sync::atomic::{AtomicU64, Ordering};

use victory_shader::{ResourceType, RootType, UsedResource};

use super::{Root, State};
use crate::pipeline::host::HostPipeline;

/// The builder's copy program.
const HASH: &str = "c42a31951201f9a0";

/// Copies onto themselves not recorded, over the run.
static SKIPPED: AtomicU64 = AtomicU64::new(0);

/// The source view, destination view and constants slots of the copy
/// program, if it has one of each and groups of 32 threads.
fn slots(used: &[UsedResource], threads: Option<[u32; 3]>) -> Option<(u8, u8, u8)> {
    if threads != Some([32, 1, 1]) {
        return None;
    }
    let one = |kind: ResourceType| {
        let mut found = used
            .iter()
            .filter(|u| u.kind == kind && u.root == RootType::Descriptor);
        match (found.next(), found.next()) {
            (Some(u), None) => Some(u.slot),
            _ => None,
        }
    };
    let constants = used.iter().find(|u| u.root == RootType::Constants)?.slot;
    Some((one(ResourceType::Srv)?, one(ResourceType::Uav)?, constants))
}

/// Whether a copy goes onto itself: two slots, one address, constant 1
/// unset (no bounds written).
fn onto_itself((src_slot, dst_slot): (u8, u8), src: u64, dst: u64, c1: u32) -> bool {
    src_slot != dst_slot && src == dst && c1 == 0
}

impl State {
    /// Before a dispatch is bound: true if the switch is on and it is the
    /// builder's copy of a structure onto itself. The caller records nothing.
    /// `whole` is false for a dispatch counted in threads that ends inside a
    /// group.
    pub(super) fn bvh_self_copy_skips(&self, p: &HostPipeline, whole: bool) -> bool {
        if !whole
            || !crate::toggled!("VICTORY_PASS_BVH_SELF_COPY")
            || !crate::toggled!("VICTORY_BVH_SELF_COPY")
        {
            return false;
        }
        let Some(stage) = p.stages.first() else {
            return false;
        };
        if stage.shader.hash != HASH {
            return false;
        }
        let t = stage.translated();
        let Some((src_slot, dst_slot, constants)) = slots(&t.used, t.threads) else {
            return false;
        };
        let roots = self.roots_ref(true);
        let view = |slot: u8| match roots.get(usize::from(slot)) {
            Some(&Root::View(address)) => Some(address),
            _ => None,
        };
        let (Some(src), Some(dst)) = (view(src_slot), view(dst_slot)) else {
            return false;
        };
        let Some(Root::Constants(words)) = roots.get(usize::from(constants)) else {
            return false;
        };
        if !onto_itself(
            (src_slot, dst_slot),
            src,
            dst,
            words.get(1).copied().unwrap_or(0),
        ) {
            return false;
        }
        let n = SKIPPED.fetch_add(1, Ordering::Relaxed) + 1;
        if n == 1 || n.is_power_of_two() && n >= 1024 {
            tracing::info!(
                skipped = n,
                address = format_args!("{src:#x}"),
                "VICTORY_PASS_BVH_SELF_COPY: structure copies onto themselves not recorded (they write back the bytes they read)"
            );
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onto_itself_needs_two_slots_one_address_and_no_bounds() {
        assert!(onto_itself((1, 2), 0x1000, 0x1000, 0));
        assert!(!onto_itself((1, 2), 0x1000, 0x2000, 0));
        assert!(!onto_itself((1, 2), 0x1000, 0x1000, 1));
        assert!(!onto_itself((2, 2), 0x1000, 0x1000, 0));
    }

    fn used(kind: ResourceType, root: RootType, slot: u8) -> UsedResource {
        UsedResource {
            kind,
            root,
            table_offset_dwords: 0,
            lower_bound: 0,
            stride: 0,
            dwords: 8,
            user_data: 0,
            slot,
        }
    }

    #[test]
    fn slots_want_one_source_one_destination_and_constants_in_groups_of_32() {
        let u = [
            used(ResourceType::Srv, RootType::Descriptor, 1),
            used(ResourceType::Uav, RootType::Descriptor, 2),
            used(ResourceType::Srv, RootType::Constants, 0),
        ];
        assert_eq!(slots(&u, Some([32, 1, 1])), Some((1, 2, 0)));
        assert_eq!(slots(&u, Some([64, 1, 1])), None);
        assert_eq!(slots(&u[..2], Some([32, 1, 1])), None);
        let two = [u[0], u[0], u[1], u[2]];
        assert_eq!(slots(&two, Some([32, 1, 1])), None);
    }
}
