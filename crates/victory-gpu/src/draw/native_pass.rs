//! `VICTORY_PASS_NATIVE` (on; `0` off): whole passes the title runs as
//! compute programs that only clear or only copy, found by reading their
//! code ([`victory_shader::pass_kind`]), for replacement by the host's own
//! `ClearUnorderedAccessView*` / `CopyBufferRegion` / `CopyTextureRegion`
//! (rhi plan step 5, `docs/passes.md`).
//!
//! **State: recognition only, no replacement.** Of the 4,459 compute programs
//! in the book of earlier runs, 19 are proven pure zero clears and 18 pure
//! copies ([`KNOWN`], made with `crates/victory-shader/examples/pass_scan.rs`).
//! Replacing a dispatch of one needs the host's own view of the same bytes:
//! the host keeps buffers as shadow copies of title memory in windows, with
//! twin slots, strides and views it may refuse or clamp
//! (`descriptor/host.rs`), so the region a dispatch writes is the *host's*
//! view, which a `Clear...` call cannot be shown to cover exactly without
//! reading it back out of that machinery. Typed copies also need source and
//! destination formats to agree, which only the bound views say. Until a run
//! shows which of these hashes are dispatched and how big (the log line
//! below), none is replaced: a wrong clear or copy is a wrong picture.
//! Every program with a bounds test or any arithmetic is left alone by the
//! recognizer (`None`), so the set only holds what the code proves.
//!
//! Run must show: `VICTORY_PASS_NATIVE: <hash> ...` once per recognized
//! program that the title dispatches, then with growing counts.

use std::sync::atomic::{AtomicU64, Ordering};

use victory_shader::pass_kind::{PassKind, classify_code};

use crate::pipeline::host::HostPipeline;

/// Hashes of the containers whose program the recognizer proves, sorted.
const KNOWN: [&str; 37] = [
    "14bebd164d6d99e3",
    "1580e5a72e54fcdf",
    "1674f1c286402b92",
    "19b170273f54a47e",
    "1f32b2302bce7ce4",
    "2818f3c910f74e70",
    "2cab2d57fe43ec0a",
    "2f0101814913d7df",
    "3ae51cc2b30eae9f",
    "4703408f4696cfb4",
    "496086475dc599b0",
    "4c74235c25adcb46",
    "51ebb961b4b0a7b3",
    "61987b954d3ef789",
    "703ecabadace5613",
    "84c6f4ea5aeb0dde",
    "8697c31d3c830af5",
    "899f64092bf8442a",
    "91a2a69f10bd3d4b",
    "9ad0d85d14319fb9",
    "a71d3614a8cd62e0",
    "b4a08f79669b9393",
    "b67ea04e2ad62d1c",
    "b6f96675c747d36a",
    "c728fdf9bc48d874",
    "cd17bdaf45969d7f",
    "cdbfaf0cdd55fdcd",
    "d101b70715dbf2ce",
    "d45605a5d90e5ab7",
    "dc33a831d92addd1",
    "dff23b06e1a65b77",
    "e3060eb595e4972e",
    "e6e2cc350fd853c8",
    "ee255d3da39ab673",
    "ee829cccf8062061",
    "ef727a14dda32b9d",
    "f65c5d533661c96e",
];

static SEEN: [AtomicU64; KNOWN.len()] = [const { AtomicU64::new(0) }; KNOWN.len()];

/// Notes a dispatch of `p` if it is a recognized clear or copy program.
/// Changes nothing about the dispatch. A binary search of 37 hashes for a
/// compute dispatch; the code is read only on the first sight of one.
pub(super) fn observe(p: &HostPipeline, groups: [u32; 3]) {
    if !crate::toggled!("VICTORY_PASS_NATIVE") {
        return;
    }
    let Some(stage) = p.stages.first() else { return };
    let Ok(at) = KNOWN.binary_search(&stage.shader.hash.as_str()) else { return };
    let n = SEEN[at].fetch_add(1, Ordering::Relaxed) + 1;
    if n != 1 && !(n.is_power_of_two() && n >= 1024) {
        return;
    }
    let kind = stage
        .shader
        .programs()
        .and_then(|all| all.iter().find_map(|prog| classify_code(&prog.patched_code(), prog.wave64)));
    let threads = stage.translated().threads;
    tracing::info!(
        hash = %stage.shader.hash,
        ?kind,
        ?threads,
        groups = ?groups,
        dispatched = n,
        "VICTORY_PASS_NATIVE: a program that only {} (recognized from its code, not replaced)",
        match kind {
            Some(PassKind::Copy { .. }) => "copies",
            _ => "clears to zero",
        }
    );
}

#[cfg(test)]
mod tests {
    use super::KNOWN;

    #[test]
    fn known_is_sorted_and_unique() {
        assert!(KNOWN.windows(2).all(|w| w[0] < w[1]));
    }
}
