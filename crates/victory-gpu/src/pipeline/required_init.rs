//! A one-time initialisation pipeline is made before its first dispatch
//! (`VICTORY_REQUIRED_INIT=0` puts it back under the frame's wait budget).
//!
//! `CS_ComputeBlendshapeMappings` writes the head mappings the title keeps for
//! the whole run. When its first dispatch is dropped because the frame's
//! compile budget ran out, later head skinning reads uninitialised data for
//! good, even after the compile queue has drained. Such a pipeline is started
//! at creation (like a first-scene producer) and made on the asking thread, or
//! waited for if a worker is already compiling it, outside the wait budget.
//!
//! Ported from Spaghetih/victory-sley-fork 700fc7846 (GPL-3.0), reimplemented
//! against this tree's pipeline queue.

use std::sync::{Arc, OnceLock};

use super::Shader;

/// Whether the pipeline-must-exist rule is on (default on).
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_REQUIRED_INIT").is_none_or(|v| v != "0"))
}

/// Whether `shaders` hold the head-mapping producer.
pub(super) fn is(shaders: &[Arc<Shader>]) -> bool {
    on() && shaders.iter().any(|s| s.stage == "compute" && s.has_name(b"CS_ComputeBlendshapeMappings"))
}
