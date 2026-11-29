//! `VICTORY_WAVE_WIDE_FALLBACK=1`: a wave64 program no other form lowers on 32-lane waves
//! is translated once more with the wave-wide form on, and only such a program.

use super::wave64_tests::program;
use super::{HostShader, emit, wide_fallback, with_test_host_wave};
use crate::{Container, ShaderError, io, ir, resource, structure};

/// Some translated program (the wave OR inside `if (t < s0)`), through `emit` as a title's
/// container is.
fn translated() -> HostShader {
    let native = program(0xBF88_0000);
    let bytes = crate::dxbc::build(&[]);
    let c = Container::parse(&bytes).unwrap();
    let p = ir::build(&native.code, native.wave64, native.vgprs).unwrap();
    let st = structure::structure(&p).unwrap();
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).unwrap();
    let io = io::raise(&p, &native).unwrap();
    with_test_host_wave(32, || emit(&c, &native, &p, &st, &io, &res)).expect("translated")
}

fn dropped() -> Result<HostShader, ShaderError> {
    Err(ShaderError::Unsupported { offset: 0, what: "no wave32 lowering for this wave64 program" })
}

/// Runs `wide_fallback::or_wide` on 32-lane waves with the switch `on`; whether the second
/// translation was asked for, and whether it was asked with the wide form on.
fn run(on: bool, first: Result<HostShader, ShaderError>, second_ok: bool) -> (Result<HostShader, ShaderError>, Option<bool>) {
    let was = wide_fallback::TEST_ON.replace(Some(on));
    let mut asked = None;
    let r = with_test_host_wave(32, || {
        wide_fallback::or_wide(first, || {
            asked = Some(wide_fallback::active());
            if second_ok { Ok(translated()) } else { dropped() }
        })
    });
    wide_fallback::TEST_ON.set(was);
    (r, asked)
}

#[test]
fn only_a_dropped_program_is_translated_again_and_only_with_the_switch() {
    // off: as before
    let (r, asked) = run(false, dropped(), true);
    assert!(r.is_err() && asked.is_none());
    // on, and refused: once more with the wide form
    let (r, asked) = run(true, dropped(), true);
    assert!(r.is_ok() && asked == Some(true));
    assert!(!wide_fallback::active());
    // still refused with it: the first answer stands
    let (r, asked) = run(true, dropped(), false);
    assert!(matches!(r, Err(ShaderError::Unsupported { what, .. }) if what.starts_with("no wave32")) && asked == Some(true));
    // a program that translates, or fails otherwise, is not asked again
    let (r, asked) = run(true, Ok(translated()), true);
    assert!(r.is_ok() && asked.is_none());
    let other = Err(ShaderError::Unsupported { offset: 0, what: "something else" });
    let (r, asked) = run(true, other, true);
    assert!(r.is_err() && asked.is_none());
}
