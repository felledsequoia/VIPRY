//! `VICTORY_RT_ON` (on by default; `=0` turns it off), the host side of the master switch
//! for the title's own ray tracing (`victory_shader::emit::rt_on` has the
//! translation side: nodes are read, the NaN scrub runs). What it sets here:
//!
//! - the structure builder is asked for, as with `VICTORY_BVH_BUILDER=1`
//!   (it still runs only while every one of its pipelines has a host
//!   pipeline, all or none: `pipeline::builder_runs`);
//! - the resolve and ray-activation passes run (they are left out only when
//!   the builder is off), unless their own switches say `0`;
//! - the lists of ray-only passes the live settings name in
//!   `VICTORY_LEAVE_OUT_FILE` (`scripts/rt_off_hashes.txt`,
//!   `scripts/rt_work_off_hashes.txt`) are not applied: they cut the very
//!   passes this switch wants. Other lists stay.
//!
//! With `VICTORY_RT_ON=0` nothing here changes a run.

use std::path::Path;

/// Whether ray tracing is on (not `VICTORY_RT_ON=0`).
pub(super) fn on() -> bool {
    victory_shader::emit::rt_on()
}

/// Whether a hash list at `path` is applied: with `rt_on`, a list whose file
/// name starts with `rt_` (the lists of ray-only passes) is not.
pub(super) fn applies(path: &str, rt_on: bool) -> bool {
    !(rt_on
        && Path::new(path.trim())
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("rt_")))
}

#[cfg(test)]
mod tests {
    use super::applies;

    #[test]
    fn rt_lists_are_dropped_only_with_the_switch() {
        for p in ["Z:/x/scripts/rt_off_hashes.txt", "/a/rt_work_off_hashes.txt", " rt_x.txt "] {
            assert!(applies(p, false), "{p}");
            assert!(!applies(p, true), "{p}");
        }
        for p in ["/a/water_off.txt", "/a/part_rt.txt", "Z:\\a\\other.txt"] {
            assert!(applies(p, true), "{p}");
        }
        // a windows path is read by its last component on windows only; here
        // the list is only judged by a `/`-separated name, which the live
        // settings use (`Z:$_rt/...`)
        assert!(!applies("Z:/home/pry/rt_off_hashes.txt", true));
    }
}
