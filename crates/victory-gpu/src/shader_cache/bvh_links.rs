//! The two box rehydration programs of the ray-tracing structure builder are
//! translated without their parent-link stores (`victory_shader::emit`'s
//! `bvh_links`, ported from Xeltax/VIcky a549f398b). Their translations differ
//! from what an entry without that holds, so they are cached apart; every other
//! program keeps its key.

use super::build;

/// The first 16 hex digits of the container's BLAKE3: how the log and the
/// per-program lists name a program.
fn program_hash(container: &[u8]) -> String {
    blake3::hash(container).to_hex()[..16].to_owned()
}

/// The cache key for `container`: [`build`], with the stores left out mixed in
/// for a program that has some.
pub(super) fn key(container: &[u8]) -> [u8; 32] {
    let key = build();
    let hash = program_hash(container);
    let dropped = victory_shader::emit::dropped_stores(&hash);
    if dropped.is_empty() {
        return key;
    }
    let mut h = blake3::Hasher::new();
    h.update(&key);
    h.update(b"builder parent-link stores left out");
    for offset in dropped {
        h.update(&(*offset as u64).to_le_bytes());
    }
    *h.finalize().as_bytes()
}

/// The translation of `container`, knowing which program it is.
pub(super) fn translate(container: &[u8]) -> Result<victory_shader::emit::HostShader, String> {
    victory_shader::emit::for_program(&program_hash(container), || {
        victory_shader::emit::translate(container).map_err(|e| e.to_string())
    })
}
