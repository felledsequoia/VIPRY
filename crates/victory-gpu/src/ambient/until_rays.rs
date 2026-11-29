//! `VICTORY_AMBIENT_UNTIL_RAYS=1` (off by default): the stand-in for the
//! indirect light stays on while the structure builder runs, as long as the
//! screen probes' rays are left out.
//!
//! Without it the stand-in goes off as soon as the builder runs
//! ([`super::on`]). With `VICTORY_BVH_BUILDER=1` and
//! `VICTORY_ACTIVATE_RAYS=0` (the first step of turning ray tracing on:
//! structures built, the passes that use them still left out) no probe is
//! then given rays: the probes' resolve puts back what their memory held, and
//! the magenta/violet leftovers the stand-in filters reach the picture. Row
//! L4-rt-bvh, RT-bc6e5e00: 18.8% of the paper right of the window magenta,
//! 0% in every row without the builder, and the wall a third darker.

/// Whether the switch is on and the probes' rays are left out although the
/// builder runs (`VICTORY_ACTIVATE_RAYS=0`, as `pipeline/make.rs` reads it).
pub(super) fn keeps_stand_in() -> bool {
    crate::asked_for!("VICTORY_AMBIENT_UNTIL_RAYS")
        && probe_rays_left_out(std::env::var_os("VICTORY_ACTIVATE_RAYS").as_deref())
}

/// With the builder asked for, `CS_ScreenProbes_ActivateRays` is left out
/// only when `VICTORY_ACTIVATE_RAYS=0`.
fn probe_rays_left_out(activate: Option<&std::ffi::OsStr>) -> bool {
    activate.is_some_and(|v| v == "0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_activate_rays_0_leaves_the_probe_rays_out_with_the_builder() {
        assert!(probe_rays_left_out(Some("0".as_ref())));
        assert!(!probe_rays_left_out(Some("1".as_ref())));
        assert!(!probe_rays_left_out(None));
    }
}
