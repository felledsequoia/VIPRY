//! `VICTORY_PLACED_STRUCTURE_VIEWS=1`: a ray-tracing structure's view made as
//! a placed view (memory without a resource object) gives shaders the
//! structure's address (`RaytracingAccelerationStructure.Location`, view words
//! 4-5), as a structure's plain shader view already does in
//! [`super::view_address`]. Off: such a view has no buffer range, the shader
//! is given 0, reads an all-zero node and every ray misses. Matters only with
//! the structure builder on. From fxceless 9a9091d18 (GPL-3.0).

use crate::descriptor::View;
use windows::Win32::Graphics::Direct3D12::D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE;

/// The structure address of placed shader view `view`, if it is a structure's
/// view, the switch is on and the address is not 0.
pub(super) fn address(view: &View) -> Option<u64> {
    if !crate::asked_for!("VICTORY_PLACED_STRUCTURE_VIEWS") {
        return None;
    }
    of(view)
}

fn of(view: &View) -> Option<u64> {
    const STRUCTURE: u32 = D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE.0 as u32;
    match view {
        View::Placed(false, _, desc) if desc[1] == STRUCTURE => {
            let at = u64::from(desc[4]) | u64::from(desc[5]) << 32;
            (at != 0).then_some(at)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placed_structure_view_gives_its_location() {
        let mut desc = [0u32; 16];
        desc[1] = D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE.0 as u32;
        desc[4] = 0x9000_0000;
        desc[5] = 0x2;
        assert_eq!(of(&View::Placed(false, [0; 14], desc)), Some(0x2_9000_0000));
        // unordered, not a structure, or no address: none
        assert_eq!(of(&View::Placed(true, [0; 14], desc)), None);
        let mut plain = desc;
        plain[1] = 1;
        assert_eq!(of(&View::Placed(false, [0; 14], plain)), None);
        let mut empty = desc;
        (empty[4], empty[5]) = (0, 0);
        assert_eq!(of(&View::Placed(false, [0; 14], empty)), None);
    }
}
