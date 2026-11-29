//! Synthetic checks for guest waves carried two lanes at a time.

use super::*;
use windows::Win32::Graphics::Direct3D12::{
    D3D12_FEATURE_D3D12_OPTIONS1, D3D12_FEATURE_DATA_D3D12_OPTIONS1,
};

/// A device that can run 32-lane waves, when one is present.
fn gpu() -> Option<Host> {
    let host = match Host::new(false) {
        Ok(host) => host,
        Err(e) => {
            eprintln!("paired GPU readback skipped: {e}");
            return None;
        }
    };
    let mut range = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
    // SAFETY: the feature, structure and size agree.
    unsafe {
        host.device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS1,
            (&raw mut range).cast(),
            size_of_val(&range) as u32,
        )
        .expect("device wave range")
    };
    if !range.WaveOps.as_bool() || !(range.WaveLaneCountMin..=range.WaveLaneCountMax).contains(&32) {
        eprintln!("paired GPU readback skipped: unsupported wave range");
        return None;
    }
    Some(host)
}

/// Translate a synthetic program with pairing and validate the result.
fn paired(native: &NativeProgram) -> HostShader {
    let p = ir::build(&native.code, native.wave64, native.vgprs).unwrap();
    let shaped = structure::structure(&p).unwrap();
    let bytes = super::super::container::build(&[]);
    let container = crate::Container::parse(&bytes).unwrap();
    let (shader, wave) = super::super::emit_paired(&container, native, &p, &shaped).expect("paired translation");
    assert_eq!(wave, Some(32));
    if let Ok(mut check) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
        check.validate(&mut shader.dxil.clone()).expect("paired DXIL validation");
    }
    shader
}

/// Run the translated program with `count` in the first root constant.
fn result(host: &Host, shader: &HostShader, count: u32, words: u32) -> Vec<u32> {
    let (root, pso) = host.compute_pipeline(shader).expect("paired compute pipeline");
    let mut constants = vec![0; shader.user_data_dwords() as usize];
    constants[0] = count;
    host.dispatch(
        &root,
        &pso,
        &Dispatch {
            roots: vec![(0, Root::Constants(constants))],
            views: &[View::RawUav(words)],
            samplers: &[],
            groups: [1, 1, 1],
        },
    )
    .expect("paired dispatch")
    .remove(0)
}

#[test]
fn a_wave_reduction_counts_one_host_bit_per_guest_pair() {
    let shader = paired(&program(0xBF88_0000));
    let _serial = super::super::valu_tests::ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let Some(host) = gpu() else { return };
    for count in [0u32, 1, 31, 32, 33, 63, 64] {
        let expected = (0..count).fold(0u32, |bits, lane| bits | (1 << (lane / 2)));
        assert_eq!(result(&host, &shader, count, 1), [expected], "{count} live lanes");
    }
    eprintln!("paired wave reduction passed GPU readback");
}

#[test]
fn pairing_changes_only_the_width_the_host_refuses() {
    let native = program(0xBF88_0000);
    let p = ir::build(&native.code, native.wave64, native.vgprs).unwrap();
    let shaped = structure::structure(&p).unwrap();
    let bytes = super::super::container::build(&[]);
    let container = crate::Container::parse(&bytes).unwrap();
    let resources = resource::track(&p, &native.layout, native.stage, Some(&shaped)).unwrap();
    let io = io::raise(&p, &native).unwrap();
    let emit = |width, on| {
        let previous = lower::TEST_HOST_WAVE.replace(Some(width));
        let made = super::super::emit_with_paired(&container, &native, &p, &shaped, &io, &resources, on);
        lower::TEST_HOST_WAVE.set(previous);
        made
    };
    let limits = |shader: &HostShader| {
        let c = crate::Container::parse(&shader.dxil).unwrap();
        let psv = c.part(crate::FourCC::PSV0).unwrap().data;
        [20, 24, 40].map(|at| u32::from_le_bytes(psv[at..at + 4].try_into().unwrap()))
    };

    // On 32-lane waves a refusal of a lane read is retried wave-wide before pairing is
    // tried (`needs_wave_wide`, on by default), so the program is no longer refused
    // unpaired, and the paired switch gives the same wave-wide form: 64 threads to a group
    // (`emit_paired` alone, used by the test above, still pairs).
    assert_eq!(limits(&emit(32, false).expect("the wave-wide retry takes this program")), [32, 32, 64]);
    assert_eq!(limits(&emit(32, true).unwrap()), [32, 32, 64]);
    let plain = emit(64, false).unwrap();
    assert_eq!(limits(&plain), [64, 64, 64]);
    assert_eq!(emit(64, true).unwrap(), plain);
}
