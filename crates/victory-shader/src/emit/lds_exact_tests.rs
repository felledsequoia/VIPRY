//! The title's culling program 6b82bc7d22016cb5 (a group of 1,024 threads, all 32 KiB of
//! LDS its own, a reservation by `ds_add_rtn_u32`) on a host of 32-lane waves.

use super::{lds_exact, translate, with_test_host_wave};

const CULLING: &[u8] = include_bytes!("fixtures/6b82bc7d22016cb5.cdxil");

fn translated(exact: bool) -> Result<super::HostShader, crate::ShaderError> {
    let was = lds_exact::TEST_EXACT.replace(Some(exact));
    let r = with_test_host_wave(32, || translate(CULLING));
    lds_exact::TEST_EXACT.set(was);
    r
}

/// Off (the default): refused as before.
#[test]
fn culling_program_is_refused_without_the_switch() {
    let e = translated(false).err().expect("translated without VICTORY_LDS_EXACT=1");
    assert!(e.to_string().contains("no wave32 lowering"), "{e}");
}

/// `VICTORY_LDS_EXACT=1`: it translates, runs in waves of 32 and passes `dxil.dll` validation
/// where that is present.
#[test]
fn culling_program_translates_on_32_lane_waves_with_the_switch() {
    let shader = translated(true).expect("not translated");
    #[cfg(windows)]
    if let Ok(mut v) = super::validator::Validator::load(super::validator::Validator::default_path().as_deref()) {
        let mut copy = shader.dxil.clone();
        v.validate(&mut copy).expect("DXIL validation failed");
        eprintln!("dxil.dll validated the translation");
    }
    #[cfg(not(windows))]
    let _ = shader;
}
