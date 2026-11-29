//! Keying and first use of a pipeline whose pixel shader is translated for
//! draws under the console's sample mask. Reimplemented from mandy 0807f9cbac
//! (SAMPLE_MASK, GPL-3.0).

use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::super::host::HostPipeline;
use super::{Pending, REQUESTED, start};
use crate::pipeline::Shader;

/// A masked twin has its title shader's hash: add its form to the key so it
/// never shares a key with the plain pipeline.
pub(super) fn update_key(key: &mut blake3::Hasher, shader: &Shader) {
    if let Some(mask) = shader.mask {
        key.update(b"masked");
        key.update(&mask.position_row.map_or(u64::MAX, u64::from).to_le_bytes());
    }
}

/// The host pipeline if it is made; otherwise queue it on first use and give
/// `None` at once. The first masked draw uses the title's pipeline, which
/// draws every pixel, while a worker makes the twin.
pub(crate) fn masked_ready(p: &Arc<Pending>) -> Option<&HostPipeline> {
    if p.left_out.is_some() {
        return None;
    }
    if !p.used.load(Ordering::Relaxed) && !p.used.swap(true, Ordering::Relaxed) {
        super::super::library::note_used(&p.key);
    }
    match p.made.get() {
        Some(made) => made.as_ref(),
        None => {
            start(p, REQUESTED);
            None
        }
    }
}
