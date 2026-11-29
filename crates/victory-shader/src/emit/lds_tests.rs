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

/// `VICTORY_LDS_BOUNDS` (on unless 0): accesses past the title's shared memory read 0 and drop writes.
#[test]
fn lds_bounds_changes_the_translation_when_on_or_unset() {
    let native = lds_program();
    let with = |on| {
        lower::TEST_LDS_BOUNDS.set(Some(on));
        let shader = translate(&native);
        lower::TEST_LDS_BOUNDS.set(None);
        shader
    };
    let (off, on) = (with(false), with(true));
    assert_ne!(off.dxil, on.dxil);
    assert_eq!(on.dxil, translate(&native).dxil, "unset is the same as on");
}

/// `VICTORY_LDS_FIRST_INIT=1`: the group's first thread sets shared memory up even when its
/// lane is off at the write (the constants to a constant address under
/// `v_cmpx_eq_u32 exec, 0, v0`).
#[test]
fn lds_first_init_changes_the_translation_when_on_or_unset() {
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

/// A group of 64 threads (one console wave, two host waves) whose waves loop over `ds_add_u32` only,
/// then read the sum back.
fn lds_atomic_loop() -> NativeProgram {
    let mut native = native_of(
        &[
            0x3402_0082, // v_lshlrev_b32 v1, 2, v0
            0x7E04_0281, // v_mov_b32 v2, 1
            0xBE86_0383, // s_mov_b32 s6, 3
            0xD800_0000,
            0x0000_0201, // loop: ds_add_u32 v1, v2
            0x8086_8106, // s_sub_u32 s6, s6, 1
            0xBF07_8006, // s_cmp_lg_u32 s6, 0
            0xBF85_FFFB, // s_cbranch_scc1 loop
            0xBF8A_0000, // s_barrier
            0xD8D8_0000,
            0x0300_0001, // ds_read_b32 v3, v1
            0xE070_1000,
            0x8002_0301, // buffer_store_dword v3, v1, s[8:11], 0 offen
        ],
        true,
        64,
    );
    let StageIo::Cs(ref mut cs) = native.io else { unreachable!() };
    cs.rsrc2 |= 1 << 15;
    native
}

/// `VICTORY_LDS_LOOP_ATOMICS` (on unless =0): LDS atomics in a loop of atomics only are found
/// ([`lower::LdsOrder::looped`]) and get a fence instead of a meeting of the host waves.
#[test]
fn lds_loop_atomics_are_found_and_change_the_translation_when_on_or_unset() {
    let native = lds_atomic_loop();
    let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = structure::structure(&p).expect("structure");
    assert!(!lower::lds_order(&p, &st).looped.is_empty(), "the loop's atomic is found");
    let with = |on| {
        lower::TEST_LDS_LOOP_ATOMICS.set(Some(on));
        let shader = lowered(&native, &p, &HashSet::new()).expect("lower");
        lower::TEST_LDS_LOOP_ATOMICS.set(None);
        shader
    };
    let (off, on) = (with(false), with(true));
    assert_ne!(off.dxil, on.dxil);
    assert_eq!(on.dxil, lowered(&native, &p, &HashSet::new()).unwrap().dxil, "unset is the same as on");
}

/// A console wave of 64 whose lanes loop `(v0 & 3) + 1` times (EXEC narrows as they leave),
/// then OR their bits over the wave behind the loop and store it.
fn loop_then_wave_or() -> NativeProgram {
    let mut words = vec![
        0x360E_0083, // v_and_b32 v7, 3, v0
        0x4A0E_0E81, // v_add_nc_u32 v7, 1, v7: rounds (t & 3) + 1
        0x7E0A_0280, // v_mov_b32 v5, 0
        0xBE8E_047E, // s_mov_b64 s[14:15], exec
        0x4A0A_0A81, // loop: v_add_nc_u32 v5, 1, v5
        0x7DA8_0B07, // v_cmpx_gt_u32 exec, v7, v5: the lanes with rounds left
        0xBF89_FFFD, // s_cbranch_execnz loop
        0xBEFE_040E, // s_mov_b64 exec, s[14:15]
        0x7E0A_0281, // v_mov_b32 v5, 1
        0x2C0C_0081, // v_lshrrev_b32 v6, 1, v0
        0x340E_0B06, // v_lshlrev_b32 v7, v6, v5
    ];
    words.extend_from_slice(&super::super::wave::WAVE_OR_V7_TO_S7);
    words.extend_from_slice(&[
        0x7E00_0207, // v_mov_b32 v0, s7
        0x38 << 26 | 0x1C << 18,
        0x80 << 24 | 2 << 16, // buffer_store_dword v0, off, s[8:11], 0
    ]);
    native(&words)
}

/// `VICTORY_LOOPS_WAVE` (on unless =0): the branches that close the loop are taken by each host wave
/// together, and the translation differs from the one without.
#[test]
fn loops_wave_takes_the_loop_branches_per_host_wave_when_on_or_unset() {
    let native = loop_then_wave_or();
    let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = structure::structure(&p).expect("structure");
    assert!(!lower::loop_branches(&p, &st).is_empty(), "the loop's closing branch is found");
    let bytes = super::super::container::build(&[]);
    let c = crate::Container::parse(&bytes).unwrap();
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).unwrap();
    let io = io::raise(&p, &native).unwrap();
    let with = |on: Option<bool>| {
        super::super::loops_wave::TEST_LOOPS_WAVE.set(on);
        let was = lower::TEST_HOST_WAVE.replace(Some(32));
        let r = super::super::emit_program(&c, &native, &p, &st, &io, &res);
        lower::TEST_HOST_WAVE.set(was);
        super::super::loops_wave::TEST_LOOPS_WAVE.set(None);
        r
    };
    let off = with(Some(false)).expect("translates off");
    let on = with(Some(true)).expect("translates on");
    assert_eq!(off.1, Some(32));
    assert_eq!(on.1, Some(32));
    assert_ne!(off.0.dxil, on.0.dxil);
    assert_eq!(on.0.dxil, with(None).unwrap().0.dxil, "unset is the same as on");
}
