//! Tests of `bvh_links` (test program shape from Xeltax/VIcky a549f398b).

use super::bvh_links::{BVH_LINK_STORES, TEST_LINKS};
use super::*;
use crate::native::{ComputeIo, NativeProgram, RootParam, StageIo};
use crate::{ResourceType, RootType, UsedResource};

/// A wave64 compute program: `body`, then a store of v1 to a UAV at byte `12 + 4 * body.len() + 4`.
fn stores_v1_shader(body: &[u32]) -> Result<HostShader, ShaderError> {
    // s_mov_b32 s1, 0; s_load_dwordx4 s[8:11], s[0:1], 0
    let mut words = vec![0xBE81_0380, 0xF408_0200, 0xFA00_0000];
    words.extend_from_slice(body);
    // v_lshlrev_b32 v3, 2, v0; buffer_store_dword v1, v3, s[8:11], 0 offen; s_endpgm
    words.extend_from_slice(&[0x3406_0082, 0xE070_1000, 0x8002_0103, 0xBF81_0000]);
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: true,
        vgprs: 4,
        layout: vec![RootParam {
            root: RootType::Table,
            table_offset_dwords: 0,
            sgprs: 1,
            base_register: 0,
            user_data: 0,
            slot: 0,
        }],
        used: vec![UsedResource {
            kind: ResourceType::Uav,
            root: RootType::Table,
            table_offset_dwords: 0,
            lower_bound: 0,
            stride: 0,
            dwords: 4,
            user_data: 0,
            slot: 0,
        }],
        io: StageIo::Cs(ComputeIo { rsrc2: 2, threads: [64, 1, 1] }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    };
    let p = ir::build(&native.patched_code(), native.wave64, native.vgprs).unwrap();
    let res = resource::track(&p, &native.layout, native.stage, None).unwrap();
    let io = io::raise(&p, &native).unwrap();
    let st = structure::structure(&p).unwrap();
    let container = crate::dxbc::build(&[]);
    let c = Container::parse(&container).unwrap();
    emit(&c, &native, &p, &st, &io, &res)
}

/// The parent-link stores are left out of the two programs' translations by default, and only
/// there; `VICTORY_BVH_LINK_STORES=keep` keeps them.
#[test]
fn the_builders_parent_link_stores_are_left_out_by_default() {
    for (hash, offsets) in BVH_LINK_STORES {
        for at in [offsets[0], offsets[7]] {
            // s_nop up to the store's offset
            let body = vec![0xBF80_0000; (at - 16) / 4];
            let was = TEST_LINKS.replace(Some(None));
            let plain = stores_v1_shader(&body).unwrap();
            let other = for_program("0123456789abcdef", || stores_v1_shader(&body)).unwrap();
            let dropped = for_program(hash, || stores_v1_shader(&body)).unwrap();
            TEST_LINKS.set(Some(Some("keep")));
            let kept = for_program(hash, || stores_v1_shader(&body)).unwrap();
            TEST_LINKS.set(was);
            assert_eq!(other.dxil, plain.dxil, "#{hash} {at:#x}: another program keeps its store");
            assert!(dropped.dxil.len() < plain.dxil.len(), "#{hash} {at:#x}: left out by default");
            assert_eq!(kept.dxil, plain.dxil, "#{hash} {at:#x}: kept with `keep`");
        }
    }
}

#[test]
fn only_the_two_programs_have_stores_to_drop() {
    let was = TEST_LINKS.replace(Some(None));
    assert_eq!(dropped_stores("caa78b8ca62bc3d6").len(), 8);
    assert_eq!(dropped_stores("28918b7150a7aad5").len(), 8);
    assert!(dropped_stores("0123456789abcdef").is_empty());
    TEST_LINKS.set(Some(Some("keep")));
    assert!(dropped_stores("caa78b8ca62bc3d6").is_empty());
    TEST_LINKS.set(was);
}
