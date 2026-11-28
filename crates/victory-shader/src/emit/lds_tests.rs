//! Translation checks for the LDS switches taken from trustno1-coder 2be0a9f68 (GPL-3.0):
//! each changes the DXIL with the switch on and leaves it as it was with it off.

use super::*;

/// 32 threads, a console of 32-lane waves, with LDS: each thread writes its number at
/// `4 * v0` and reads it back, then stores the read.
fn lds_program() -> NativeProgram {
    let mut native = native_of(
        &[
            0x3402_0082, // v_lshlrev_b32 v1, 2, v0
            0xD834_0000,
            0x0000_0001, // ds_write_b32 v1, v0
            0xBF8A_0000, // s_barrier
            0xD8D8_0000,
            0x0300_0001, // ds_read_b32 v3, v1
            0xE070_1000,
            0x8002_0301, // buffer_store_dword v3, v1, s[8:11], 0 offen
        ],
        false,
        32,
    );
    let StageIo::Cs(ref mut cs) = native.io else { unreachable!() };
    cs.rsrc2 |= 1 << 15;
    native
}

fn translate(native: &NativeProgram) -> HostShader {
    let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let shader = lowered(native, &p, &HashSet::new()).expect("lower");
    if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
        v.validate(&mut shader.dxil.clone()).expect("DXIL validation failed");
    }
    shader
}

/// `VICTORY_LDS_BOUNDS=1`: accesses past the title's shared memory read 0 and drop writes.
#[test]
fn lds_bounds_changes_the_translation_only_when_on() {
    let native = lds_program();
    let with = |on| {
        lower::TEST_LDS_BOUNDS.set(Some(on));
        let shader = translate(&native);
        lower::TEST_LDS_BOUNDS.set(None);
        shader
    };
    let (off, on) = (with(false), with(true));
    assert_ne!(off.dxil, on.dxil);
    assert_eq!(off.dxil, translate(&native).dxil, "unset is the same as off");
}

/// `VICTORY_LDS_FIRST_INIT=1`: the group's first thread sets shared memory up even when its
/// lane is off at the write (the constants to a constant address under
/// `v_cmpx_eq_u32 exec, 0, v0`).
#[test]
fn lds_first_init_changes_the_translation_only_when_on() {
    let mut native = native_of(
        &[
            0x7DA4_0080, // v_cmpx_eq_u32 exec, 0, v0
            0x7E02_0280, // v_mov_b32 v1, 0
            0x7E04_0285, // v_mov_b32 v2, 5
            0xD834_0000,
            0x0000_0201, // ds_write_b32 v1, v2
        ],
        false,
        32,
    );
    let StageIo::Cs(ref mut cs) = native.io else { unreachable!() };
    cs.rsrc2 |= 1 << 15;
    let with = |on| {
        lower::TEST_LDS_FIRST_INIT.set(Some(on));
        let shader = translate(&native);
        lower::TEST_LDS_FIRST_INIT.set(None);
        shader
    };
    let (off, on) = (with(false), with(true));
    assert_ne!(off.dxil, on.dxil);
    assert_eq!(off.dxil, translate(&native).dxil, "unset is the same as off");
}
