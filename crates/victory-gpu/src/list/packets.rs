//! Step 4 of `docs/rhi-replacement-plan.md`: the title's inline command packets, taken in batches
//! (`VICTORY_LAYER_PACKETS`: unset or `1` on, `0` off, `check` on, with a warning for everything the decoder
//! placed by derivation and could not place; no old path runs beside it, the title writes either packets or
//! calls).
//!
//! The title writes packets at a list's put pointer while it is below the list's draw limit (draws and
//! dispatches) or API limit (state, root arguments, pipelines), and calls the list's method otherwise. A list
//! with room has a buffer of its own for the packets, and those limits just below its end. What was written is
//! decoded ([`super::packet_decode`]) and run through the same methods the title's calls reach, in the same
//! order: **before every method of the list that reaches the host list** (`host_list_held` drains first), at
//! Close, and not later than the buffer's end (past it the title calls the method again, which drains). A
//! list without room (the switch off, a thin list, no host GPU) is as before: both limits are 0 and every
//! command is a call.
//!
//! What a packet does not hold is made from what the title put in its place (see `packet_decode`): the
//! pipeline objects hold a packet that names them, the list's root argument header tables are filled when the
//! title sets a root signature (the console runtime does that) with headers that name each root parameter's
//! type, and buffer sizes are what is left of the title's buffer (the title's own views hold that).
//!
//! **Never guessed.** A list whose root signature is not one of ours, or whose description cannot be read,
//! loses its room at that call (nothing before it is lost: it was drained first), and goes on as calls. A
//! packet the decoder cannot place is an error: the packets before it are run, the rest of that drain is lost
//! (the title will not write it again), one line says what and where, and the layer is off for every list from
//! then on (`KILLED`).

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use super::packet_decode::{self as decode, Packet};
use super::{List, This};

/// The bytes of packets a list holds, and what is kept free at the end for the packet that crosses the limit
/// (the title tests the put pointer before a packet, not after: the longest is 4 + 4 x 64 bytes).
const ROOM: usize = 64 * 1024;
const SLACK: usize = 2048;

/// `VICTORY_LAYER_PACKETS`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mode {
    Off,
    On,
    Check,
}

impl Mode {
    pub(crate) fn parse(value: Option<&str>) -> Mode {
        match value {
            Some("0") => Mode::Off,
            Some("check") => Mode::Check,
            _ => Mode::On,
        }
    }
}

fn mode() -> Mode {
    static MODE: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| Mode::parse(std::env::var("VICTORY_LAYER_PACKETS").ok().as_deref()))
}

/// Set by the first packet that could not be placed: no list is given room after that.
static KILLED: AtomicBool = AtomicBool::new(false);

/// Whether a new or reset list gets room.
fn enabled() -> bool {
    mode() != Mode::Off && !KILLED.load(Ordering::Relaxed)
}

/// The room of one list.
pub(super) struct Room {
    /// The packets' memory (empty: this list never has room).
    buf: Box<[u64]>,
    /// Whether the limits are set now.
    armed: AtomicBool,
    /// The root signatures whose headers fill the compute and the graphics table (0: none).
    roots: [AtomicUsize; 2],
}

impl Room {
    /// A list's room: `allowed` is false for lists that are not recorded onto a host list.
    pub(super) fn new(allowed: bool) -> Room {
        let buf: Box<[u64]> = if allowed && cfg!(windows) && mode() != Mode::Off {
            vec![0u64; ROOM / 8].into()
        } else {
            Box::default()
        };
        Room { buf, armed: AtomicBool::new(false), roots: [AtomicUsize::new(0), AtomicUsize::new(0)] }
    }

    fn base(&self) -> u64 {
        self.buf.as_ptr() as u64
    }

    fn limit(&self) -> u64 {
        self.base() + (ROOM - SLACK) as u64
    }
}

/// Counters, for the log lines.
struct Counts {
    packets: [AtomicU64; 11],
    drains: AtomicU64,
    unplaced_tables: AtomicU64,
    unplaced_sizes: AtomicU64,
}

static COUNTS: Counts = Counts {
    packets: [const { AtomicU64::new(0) }; 11],
    drains: AtomicU64::new(0),
    unplaced_tables: AtomicU64::new(0),
    unplaced_sizes: AtomicU64::new(0),
};

const KINDS: [&str; 11] = [
    "draw", "draw indexed", "dispatch", "topology", "stencil reference", "index buffer", "vertex buffers", "pipeline",
    "table", "constants", "view",
];

fn kind_of(p: &Packet) -> usize {
    match p {
        Packet::Draw { .. } => 0,
        Packet::DrawIndexed { .. } => 1,
        Packet::Dispatch { .. } => 2,
        Packet::Topology(_) => 3,
        Packet::StencilRef(_) => 4,
        Packet::IndexBuffer { .. } => 5,
        Packet::VertexBuffers(_) => 6,
        Packet::Pipeline(_) => 7,
        Packet::Table { .. } => 8,
        Packet::Constants { .. } => 9,
        Packet::View { .. } => 10,
    }
}

/// One line at the first batch and at each power of ten of packets after 1000.
#[cfg(windows)]
fn count(packets: &[Packet]) {
    let before: u64 = COUNTS.packets.iter().map(|c| c.load(Ordering::Relaxed)).sum();
    for p in packets {
        COUNTS.packets[kind_of(p)].fetch_add(1, Ordering::Relaxed);
    }
    let drains = COUNTS.drains.fetch_add(1, Ordering::Relaxed);
    let after = before + packets.len() as u64;
    let decade = |n: u64| n.checked_ilog10().unwrap_or(0);
    if (before == 0 && after > 0) || (after >= 1000 && decade(after) > decade(before)) {
        let kinds: Vec<String> = KINDS
            .iter()
            .zip(&COUNTS.packets)
            .map(|(k, c)| format!("{k} {}", c.load(Ordering::Relaxed)))
            .collect();
        tracing::info!(
            mode = ?mode(),
            drains = drains + 1,
            packets = after,
            unplaced_tables = COUNTS.unplaced_tables.load(Ordering::Relaxed),
            unplaced_sizes = COUNTS.unplaced_sizes.load(Ordering::Relaxed),
            "layer 4, inline packets (VICTORY_LAYER_PACKETS): {}",
            kinds.join(", ")
        );
    }
}

/// Gives a new or reset list its room, or none.
pub(super) fn arm(list: &mut List) {
    list.room.armed.store(false, Ordering::Relaxed);
    list.room.roots[0].store(0, Ordering::Relaxed);
    list.room.roots[1].store(0, Ordering::Relaxed);
    // What the title reads of a root signature it did not set again is nothing: headers of 0, which no writer
    // makes (an error that is seen, not a stale header of another root signature).
    list.compute_root_headers = [0; 128];
    list.graphics_root_headers = [0; 128];
    if list.room.buf.is_empty() || !enabled() {
        list.put = [0; 5];
        return;
    }
    let (base, limit) = (list.room.base(), list.room.limit());
    // The put pointer, the plain limit (0: those packets are calls), the draw and API limits, and the unbiased
    // API limit (0).
    list.put = [base, 0, limit, limit, 0];
    list.room.armed.store(true, Ordering::Release);
}

/// Takes the room away from `this` until its next reset: what the title writes from now on is calls.
fn disarm(this: This) {
    // SAFETY: the title passes one of our lists; the limits are plain words of it.
    let list = unsafe { &*this.cast::<List>() };
    if list.room.armed.swap(false, Ordering::AcqRel) {
        // SAFETY: as above, written the way the title reads them.
        unsafe {
            let at = this.cast::<u8>().cast_mut().add(0x20).cast::<u64>();
            for i in 0..4 {
                at.add(i).write_volatile(0);
            }
        }
    }
}

/// Drops what `this` holds unrun (its list is reset).
pub(super) fn discard(this: This) {
    // SAFETY: the title passes one of our lists.
    let list = unsafe { &*this.cast::<List>() };
    if list.room.armed.load(Ordering::Acquire) {
        // SAFETY: the put pointer is a plain word of the list.
        unsafe { this.cast::<u8>().cast_mut().add(0x18).cast::<u64>().write_volatile(list.room.base()) };
    }
}

/// The packets `this` holds, run now. Cheap when there are none.
#[cfg(windows)]
pub(super) fn drain(this: This) {
    if this.is_null() {
        return;
    }
    // SAFETY: the title passes one of our lists.
    let list = unsafe { &*this.cast::<List>() };
    if !list.room.armed.load(Ordering::Acquire) {
        return;
    }
    let put_at = this.cast::<u8>().cast_mut().wrapping_add(0x18).cast::<u64>();
    // SAFETY: the put pointer is a plain word of the list.
    let put = unsafe { put_at.read_volatile() };
    let (base, limit) = (list.room.base(), list.room.limit());
    if put == base {
        return;
    }
    if put < base || put > limit + SLACK as u64 {
        tracing::error!(
            put = format_args!("{put:#x}"),
            base = format_args!("{base:#x}"),
            "layer 4: the put pointer is outside the list's room; the layer is off from here on"
        );
        kill(this);
        // SAFETY: as above.
        unsafe { put_at.write_volatile(base) };
        return;
    }
    thread_local! {
        static BYTES: std::cell::Cell<Vec<u8>> = const { std::cell::Cell::new(Vec::new()) };
    }
    let mut bytes = BYTES.take();
    bytes.clear();
    // SAFETY: `[base, put)` is inside the list's buffer, written by the title before this call.
    bytes.extend_from_slice(unsafe { std::slice::from_raw_parts(base as *const u8, (put - base) as usize) });
    // The pointer goes back first: running a packet reaches methods that drain again, and they find nothing.
    // SAFETY: as above.
    unsafe { put_at.write_volatile(base) };
    let (packets, error) = decode::decode(&bytes);
    count(&packets);
    for p in &packets {
        apply(this, p);
    }
    if let Some(e) = error {
        tracing::error!(
            offset = e.offset,
            header = format_args!("{:#x}", e.header),
            bytes = bytes.len(),
            "layer 4: a packet the decoder cannot place ({}); the layer is off from here on, and the commands after it in this batch are lost",
            e.what
        );
        kill(this);
    }
    BYTES.set(bytes);
}

#[cfg(not(windows))]
pub(super) fn drain(_: This) {}

/// The layer is off for every list from now on, and for this one.
#[cfg(windows)]
fn kill(this: This) {
    KILLED.store(true, Ordering::Relaxed);
    disarm(this);
}

/// A derivation that failed, said in `check` mode (the first few).
#[cfg(windows)]
fn unplaced(what: &str, value: u64) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if mode() == Mode::Check && SAID.fetch_add(1, Ordering::Relaxed) < 32 {
        tracing::warn!(value = format_args!("{value:#x}"), "layer 4 (check): {what}");
    }
}

/// Runs one packet as the call the title would have made.
#[cfg(windows)]
fn apply(this: This, packet: &Packet) {
    use super::state;
    use crate::draw::inline_packets::{index_view, vertex_view};
    match *packet {
        Packet::Draw { vertices, instances, first, first_instance } => {
            state::draw(this, vertices, instances, first, first_instance)
        }
        Packet::DrawIndexed { indices, instances, first, base, first_instance } => {
            state::draw_indexed(this, indices, instances, first, base, first_instance)
        }
        Packet::Dispatch { x, y, z } => state::dispatch(this, x, y, z),
        Packet::Topology(t) => state::topology(this, t),
        Packet::StencilRef(r) => state::stencil_ref(this, r),
        Packet::IndexBuffer { format, address } => {
            let (view, placed) = index_view(address, format);
            if !placed {
                COUNTS.unplaced_sizes.fetch_add(1, Ordering::Relaxed);
                unplaced("an index buffer outside every title buffer", address);
            }
            state::index_buffer(this, &view)
        }
        Packet::VertexBuffers(ref slots) => {
            let mut views = Vec::with_capacity(slots.len());
            for &(address, stride) in slots {
                let (view, placed) = vertex_view(address, stride);
                if !placed {
                    COUNTS.unplaced_sizes.fetch_add(1, Ordering::Relaxed);
                    unplaced("a vertex buffer outside every title buffer", address);
                }
                views.push(view);
            }
            state::vertex_buffers(this, 0, views.len() as u32, views.as_ptr())
        }
        Packet::Pipeline(object) => super::set_pipeline(this, object as This),
        Packet::Table { compute, index, low } => {
            let mut placed = true;
            super::with_binding(this, |s| {
                let handle = s.table_from_low(low).unwrap_or_else(|| {
                    placed = false;
                    u64::from(low)
                });
                s.set_table(compute, u32::from(index), handle);
            });
            if !placed {
                COUNTS.unplaced_tables.fetch_add(1, Ordering::Relaxed);
                unplaced("a descriptor table in no bound heap", u64::from(low));
            }
        }
        Packet::Constants { compute, index, ref values } => {
            let f = if compute { state::compute_constants } else { state::graphics_constants };
            f(this, u32::from(index), values.len() as u32, values.as_ptr(), 0)
        }
        Packet::View { compute, index, address } => {
            let f = if compute { state::compute_view } else { state::graphics_view };
            f(this, u32::from(index), address)
        }
    }
}

/// SetComputeRootSignature (`0x108`) and SetGraphicsRootSignature (`0x110`): the root argument headers of the
/// list's table (what the console runtime fills there), or the list's room is gone.
pub(super) extern "system" fn compute_root(this: This, root: This) {
    set_root(this, root, true);
}

pub(super) extern "system" fn graphics_root(this: This, root: This) {
    set_root(this, root, false);
}

fn set_root(this: This, root: This, compute: bool) {
    drain(this);
    if this.is_null() {
        return;
    }
    // SAFETY: the title passes one of our lists, and records into it from this thread.
    let list = unsafe { &mut *this.cast_mut().cast::<List>() };
    if !list.room.armed.load(Ordering::Acquire) {
        return;
    }
    let side = usize::from(!compute);
    if !root.is_null() && list.room.roots[side].load(Ordering::Relaxed) == root as usize {
        return;
    }
    #[cfg(windows)]
    let kinds = crate::root::parameter_kinds(root);
    #[cfg(not(windows))]
    let kinds: Option<std::sync::Arc<[u8]>> = None;
    let Some(kinds) = kinds else {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                compute,
                root = ?root,
                "layer 4: a root signature whose parameters are not known; its list goes on as calls"
            )
        });
        disarm(this);
        return;
    };
    let table = if compute { &mut list.compute_root_headers } else { &mut list.graphics_root_headers };
    *table = [0; 128];
    for (i, &kind) in kinds.iter().enumerate() {
        table[i] = decode::root_header(compute, kind, i as u8);
    }
    list.room.roots[side].store(root as usize, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_is_on_unless_zero() {
        assert_eq!(Mode::parse(None), Mode::On);
        assert_eq!(Mode::parse(Some("1")), Mode::On);
        assert_eq!(Mode::parse(Some("0")), Mode::Off);
        assert_eq!(Mode::parse(Some("check")), Mode::Check);
    }

    #[test]
    fn room_keeps_slack_for_the_longest_packet() {
        // 4 bytes of header and up to 64 dwords of constants, and a draw's 24.
        assert!(SLACK >= 4 + 4 * 64 + 24);
        assert_eq!(ROOM % 8, 0);
    }
}
