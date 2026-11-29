//! What a console program stores to, found in one decode pass.
//!
//! `stores` and `stores_by_address` each decoded the whole program, so a
//! program paid the decode twice. Now it is decoded once and both answers
//! are given, stopping as soon as both are known. Port of trustno1 f5fec6bfa.

use victory_shader::NativeProgram;
use victory_shader::gfx10::{Encoding, decode};

/// `(stores, stores_by_address)` of the programs (both true for none).
///
/// `stores`: a program can store to buffer memory: a buffer, typed-buffer,
/// scalar-memory, flat or global store or atomic, or code that is not all
/// known (an instruction outside our table, an indirect jump, code that does
/// not decode). Stores to textures and to scratch do not count.
///
/// `stores_by_address`: a program can store through raw addresses
/// (`crate::memory`): a flat or global store or atomic, or code that does not
/// decode. Programs that only walk ray-tracing structures do not.
pub(super) fn of_all(programs: &[NativeProgram]) -> (bool, bool) {
    if programs.is_empty() {
        return (true, true);
    }
    programs.iter().fold((false, false), |(s, a), program| {
        let (ps, pa) = classify(program);
        (s || ps, a || pa)
    })
}

fn classify(program: &NativeProgram) -> (bool, bool) {
    let Ok(code) = decode(&program.code) else {
        return (true, true);
    };
    let writes = |name: Option<&str>| name.is_none_or(|n| (n.contains("store") || n.contains("atomic")) && !n.contains("scratch"));
    let (mut stores, mut by_address) = (false, false);
    for i in code.iter() {
        let name = i.name();
        match i.encoding {
            Encoding::Mubuf | Encoding::Mtbuf | Encoding::Smem => stores |= writes(name),
            Encoding::Flat | Encoding::Global => {
                if writes(name) {
                    stores = true;
                    by_address = true;
                }
            }
            Encoding::Sop1 => stores |= name.is_none_or(|n| matches!(n, "s_setpc_b64" | "s_swappc_b64")),
            _ => {}
        }
        if stores && by_address {
            break;
        }
    }
    (stores, by_address)
}
