//! A pin on the texture an alias copy reads (`VICTORY_ALIAS_PIN=1`, off by
//! default).
//!
//! The texture a placed view aliases is looked up under a table lock, but
//! the copy that uses it is recorded after the lock is gone. The title can
//! release its last reference in between; without a pin the lookup's pointer
//! then names a freed object. With the switch on, a new reference is taken
//! under the lock and held until the copy has been recorded.

use crate::object::This;

/// A texture found by [`super::alias_of`], held alive when asked.
pub(crate) struct Held {
    this: This,
    pinned: bool,
}

impl Held {
    /// Keeps `this` alive when the switch is on and it is still referenced.
    /// A texture being released is not returned.
    pub(crate) fn pin(this: This) -> Option<Self> {
        let pinned = on() && crate::object::add_ref_alive(this);
        if on() && !pinned {
            return None;
        }
        Some(Self { this, pinned })
    }

    /// The texture the handle names.
    pub(crate) fn get(&self) -> This {
        self.this
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if self.pinned {
            crate::object::release_boxed::<super::Resource>(self.this);
        }
    }
}

fn on() -> bool {
    std::env::var("VICTORY_ALIAS_PIN").is_ok_and(|v| v.trim() == "1")
}
