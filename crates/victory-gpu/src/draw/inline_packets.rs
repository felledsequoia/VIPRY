//! What the draw state needs to take the title's inline packets
//! (`crate::list::packets`, `VICTORY_LAYER_PACKETS`): what a packet does not carry, made from what the title
//! put in its place.

use super::{IndexView, State, VertexView};
use crate::object::This;

impl State {
    /// The handle of a descriptor table written inline: the packet holds the low 32 bits of the handle. The
    /// high half is the one that puts the handle in a bound heap (a heap lies inside 4 GiB); `None` if no
    /// bound heap has a descriptor with these low bits. A null table is 0.
    pub(crate) fn table_from_low(&self, low: u32) -> Option<u64> {
        if low == 0 {
            return Some(0);
        }
        for &h in self.heaps.iter().filter(|&&h| h != 0) {
            let heap = crate::descriptor::heap(h as This);
            let high = heap.start & !0xffff_ffff;
            for candidate in [
                high | u64::from(low),
                high.wrapping_add(1 << 32) | u64::from(low),
                high.wrapping_sub(1 << 32) | u64::from(low),
            ] {
                if heap.index(candidate).is_some() {
                    return Some(candidate);
                }
            }
        }
        None
    }
}

/// Bytes from `address` to the end of the title buffer it lies in (0 if it lies in none known). The title's
/// own views of these buffers hold exactly this: the size of the buffer less the offset of the view
/// (`0x32520`: `size = buffer size - offset`), which the inline packets leave out.
fn left(address: u64) -> u32 {
    crate::shadow::find(address, 1).map_or(0, |s| u32::try_from(s.left(address)).unwrap_or(u32::MAX))
}

/// The index buffer view of an inline packet, and whether its size was found: the title's view has the
/// buffer's whole size.
pub(crate) fn index_view(address: u64, format: u32) -> (IndexView, bool) {
    let size = left(address);
    (IndexView { address, size, format }, size != 0)
}

/// The vertex buffer view of an inline packet slot, and whether its size was found.
pub(crate) fn vertex_view(address: u64, stride: u32) -> (VertexView, bool) {
    let size = left(address);
    (VertexView { address, size, stride }, size != 0)
}
