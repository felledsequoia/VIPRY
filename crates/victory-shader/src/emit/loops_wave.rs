//! `VICTORY_LOOPS_WAVE`: a program that comes out depending on the host's waves is translated
//! once more with the per-lane branches that close or leave its loops taken by each host wave
//! together ([`structure::structure_wide_host`]), and that translation is the one given if it
//! needs no wider waves.
//!
//! Why: the lowering turns the console's wave loops into loops each lane leaves on its own,
//! and takes the code behind a loop as code the whole wave runs together. On NVIDIA the lanes
//! that left a loop early run on as a wave of their own, so a ballot, a first-lane read or an
//! exchange between the halves of a console wave behind the loop saw a part of the wave. Seen in
//! `water_shading:CS_TransmissionVolumetrics_GenerateTiles`: the tiles with local lights never
//! counted themselves in, their list stayed empty and those tiles of the water kept no light.
//! Also `CS_ScreenProbes_ActivateRays` and `CS_SortRayTiles`.
//!
//! From trustno1-coder 2be0a9f68 (GPL-3.0), behind a switch that is off by default. The
//! shader cache keys on every `VICTORY_*` this crate reads (`build.rs`); read once.

use super::*;

/// Which programs get the loop branches taken by each host wave together:
/// - `1`: console wave64 compute programs on a host of 32-lane waves;
/// - `2`: every compute program;
/// - unset or anything else: none.
fn loops_wave(native: &NativeProgram) -> bool {
    if native.stage != HwStage::Cs {
        return false;
    }
    #[cfg(test)]
    if let Some(on) = TEST_LOOPS_WAVE.get() {
        return on && native.wave64 && lower::host_max_wave() == 32;
    }
    static MODE: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    let mode = *MODE.get_or_init(|| {
        match std::env::var("VICTORY_LOOPS_WAVE").ok().as_deref().map(str::trim) {
            Some("1") => 1,
            Some("2") => 2,
            Some("0") => 0,
            // On by default for wave64 programs on a 32-wide host.
            _ => 1,
        }
    });
    match mode {
        2 => true,
        1 => native.wave64 && lower::host_max_wave() == 32,
        _ => false,
    }
}

#[cfg(test)]
thread_local! {
    /// A test's choice for [`loops_wave`] (mode 1), for its thread only.
    pub(crate) static TEST_LOOPS_WAVE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// The translated program, and the wave size it requires of the host
/// ([`emit_program_plain`], and the retry described above).
pub(super) fn emit_program(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<(HostShader, Option<u32>), ShaderError> {
    let first = emit_program_plain(c, native, p, st, io, res);
    let Ok((_, Some(wave))) = &first else {
        return first;
    };
    if !loops_wave(native) || !st.host_wide.is_empty() {
        return first;
    }
    let loops = lower::loop_branches(p, st);
    if loops.is_empty() {
        return first;
    }
    let needs = lower::take_needs();
    let again = structure::structure_wide_host(p, &st.wide, &loops).and_then(|st| {
        let res = resource::track(p, &native.layout, native.stage, Some(&st))?;
        emit_program_plain(c, native, p, &st, io, &res)
    });
    let why = std::env::var_os("VICTORY_WAVE_WHY").is_some();
    match again {
        Ok((shader, Some(w))) if w <= *wave => {
            if why {
                eprintln!("WAVE-LOOPS {} loop branches taken by each host wave together", loops.len());
            }
            lower::take_needs();
            Ok((shader, Some(w)))
        }
        other => {
            if why {
                let what = match &other {
                    Ok((_, w)) => format!("wave {w:?}"),
                    Err(e) => e.to_string(),
                };
                eprintln!("WAVE-LOOPS not taken ({} loop branches): {what}", loops.len());
            }
            lower::set_needs(needs);
            first
        }
    }
}
