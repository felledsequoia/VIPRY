//! A second epoch for textures the title never writes (on by default; `VICTORY_RO_TEX_EPOCH=0` turns it off).
//!
//! Reimplemented from a public description. The list's epoch ([`crate::host::HostList::epoch`]) moves whenever a
//! render target, depth texture or its twin changes state in the list. A view of a streamed world texture, which no
//! pass ever writes, was brought up to date once and then asked again after each such change, tens of thousands of
//! times a frame. The read-only epoch moves only on what can change what such a view reads: a state change of a
//! texture that is not a target, depth or unordered-access texture, work deferred into title memory, a reset.
//!
//! A cached "ready" stamp holds one number: the read-only epoch for a texture that qualifies ([`immutable`]), the
//! list epoch for every other view. The two come from one counter, so a stamp of one kind never equals the other
//! kind's current number.

/// Whether the epoch is used: on unless `VICTORY_RO_TEX_EPOCH=0`.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_RO_TEX_EPOCH").is_none_or(|v| v != "0"))
}

/// The flags of a host texture that mean a pass writes it: target, depth, unordered access.
const WRITTEN: u32 = 0x7;

/// Whether a texture with these creation flags can only be written by the title's own copies (which move the
/// read-only epoch themselves).
pub(crate) fn unwritten(flags: u32) -> bool {
    flags & WRITTEN == 0
}

/// Whether a stamp taken earlier still holds: it is the list epoch now, or it is the read-only epoch now and
/// `qualifies`.
pub(crate) fn holds(stamp: u64, epoch: u64, ro_epoch: u64, qualifies: bool) -> bool {
    stamp == epoch || (qualifies && stamp == ro_epoch)
}

/// The number a new stamp holds for a view: the read-only epoch when the switch is on and the view qualifies.
pub(crate) fn stamp(epoch: u64, ro_epoch: u64, qualifies: bool) -> u64 {
    if qualifies { ro_epoch } else { epoch }
}

/// Whether a shader view reads a texture nothing on the card writes: not a target, depth or unordered-access
/// texture, not placed over other memory, not an alias of a texture the host writes.
#[cfg(windows)]
pub(crate) fn immutable(view: &crate::descriptor::View) -> bool {
    use crate::descriptor::View;
    if !on() {
        return false;
    }
    let View::Shader(resource, _) = view else {
        return false;
    };
    let this = *resource as crate::object::This;
    crate::resource::alias_of(this).is_none()
        && crate::resource::host_copy(this).is_some_and(|t| unwritten(t.flags()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_flags_do_not_qualify() {
        assert!(unwritten(0));
        assert!(!unwritten(0x1));
        assert!(!unwritten(0x2));
        assert!(!unwritten(0x4));
        assert!(unwritten(0x8));
    }

    #[test]
    fn stamp_follows_the_kind_of_view() {
        assert_eq!(stamp(10, 20, true), 20);
        assert_eq!(stamp(10, 20, false), 10);
    }

    #[test]
    fn render_only_change_keeps_immutable_stamps() {
        // list epoch 10, read-only epoch 20; a target changes state: list epoch moves to 30.
        let ro = stamp(10, 20, true);
        let mutable = stamp(10, 20, false);
        assert!(holds(ro, 30, 20, true));
        assert!(!holds(mutable, 30, 20, false));
        // A view that does not qualify never trusts the read-only epoch.
        assert!(!holds(ro, 30, 20, false));
        // The texture itself changes: both move, the stamp is stale.
        assert!(!holds(ro, 40, 41, true));
    }
}
