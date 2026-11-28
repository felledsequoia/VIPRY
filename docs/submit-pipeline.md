# Submission Pipeline Design: Overlapping N+1 Prep with N Send

## Context

Today, command list submission runs through `victory-submit` (`crates/victory-gpu/src/queue/behind.rs` -> `Host::submit` in `crates/victory-gpu/src/host.rs`):

1. **Gather & Plan (`Batch::refresh_front`, `front_plan`)**: Walk deferred steps across the submission's lists, fold refresh spans and shader writes per shadow copy, and collect due texture stagings.
2. **Freeze & Copy (`send::take`, `lean::spread`)**: Poll write-watch / dirty state, copy modified title buffer ranges into host shadow copies, and detile due textures into staging buffers.
3. **Prelude (`HostList::prelude`)**: Compute texture state transitions and depth-twin syncs against each texture's current real state, and record prelude command lists.
4. **Reserve & Send (`send_thread::Job::run`)**: Reserve the submission's fence value, register the `Flight` in `line()`, call `ExecuteCommandLists`, and `Signal` the fence.

With `VICTORY_SEND_THREAD=1` (`crates/victory-gpu/src/host/send_thread.rs`), step 4's `ExecuteCommandLists` + `Signal` tail is handed to `victory-send`, letting `victory-submit` return early. However, `victory-submit` still executes steps 1-3 strictly serially for submission N, and does not begin any work for submission N+1 until N has finished step 3 and been handed off.

## Goal

Pipeline submission N+1 preparation on helper threads while submission N is being finalized and sent, reducing critical-path latency on `victory-submit` without changing the command order observed by the GPU.

## Pipeline Stages

Split each submission into two explicit stages:

- **Stage A — Parallelizable Prep (N+1)**:
  - `front_plan::spans`: per-list step folding and span joining.
  - `copy_spans`: shadow copy range discovery.
  - Read-only texture staging / detiling for textures not written by submission N on the GPU.
  - Write-watch range collection (`watch::ask_ahead`).
- **Stage B — Ordered Commit & Send (N)**:
  - `HostList::prelude`: mutates `HostTexture::state` and `Twin::behind` in strict submission order.
  - `send::take` finalization for ranges that depend on N's GPU writes or shared upload arenas.
  - Fence reservation, `Flight` insertion into `line()`, and hand-off to `victory-send` (`ExecuteCommandLists` + `Signal`).

While `victory-submit` (or `victory-send`) is in Stage B for submission N, helper threads execute Stage A for submission N+1 as soon as N+1's closed command lists are queued.

## Ordering and Synchronization Invariants

1. **Strict fence and `Flight` order**: Fence values and `line()` entries are assigned only in Stage B on `victory-submit`. Submission N+1 never reserves a fence or enters `line()` before N.
2. **Sequential resource state transitions**: `HostList::prelude` reads and mutates `HostTexture::state` and `Twin::behind`. Stage A must never mutate these fields; Stage B runs `prelude` for N completely before N+1 enters Stage B.
3. **Title memory freeze boundary**: Title threads may continue writing memory after N is submitted. Stage A for N+1 must only snapshot or copy ranges after N+1's lists are closed by the title, and must not clear dirty/write-watch bits that submission N has not yet consumed.
   - Safe rule: Stage A for N+1 may run `front_plan` and `copy_spans` immediately, and may run write-watch polling / shadow copies only after N has finished its own `send::take` (which happens before N's `prelude` and `ExecuteCommandLists`).
4. **Synchronous barriers (`Host::card_before`)**: Any path that injects a synchronous command list onto the host queue must drain both in-flight Stage A prep (if it depends on prior submissions) and `send_thread::wait_idle()` before executing.
5. **Double-buffered `Batch` state**: `Batch` currently reuses `self.touches`, `self.spans`, `self.ahead`, and `self.due` across submissions. Pipelining requires a 2-slot `PrepSlot` (or owned `PrepResult` struct) so N+1's Stage A writes into its own buffers while N's Stage B reads N's buffers.

## Rollout Plan

1. **Lower parallelism thresholds first (`VICTORY_FRONT_PLAN_LOW=1`)**: Validate that smaller submissions benefit from existing `front_plan` and `lean::spread` worker threads before adding cross-submission pipelining.
2. **Extract `PrepResult` from `Batch`**: Move the outputs of `refresh_front` (`due`, `spans`, `ahead`) into a self-contained struct so Stage A has no `&mut Batch` borrow.
3. **Add `victory-prep` overlap (`VICTORY_SUBMIT_PIPELINE=1`, off by default)**: When the queue already holds submission N+1 while N enters `prelude` + `send_thread::hand_over`, dispatch N+1's Stage A (`front_plan` + `copy_spans` + due texture prep) onto the worker pool and join it when N+1 enters Stage B.
4. **Verify**: Compare with `VICTORY_AB` in a diagnostics build, checking frame time, `victory-submit` busy time, and `send_thread` wait stats, and verify zero rendering or ordering regressions.
