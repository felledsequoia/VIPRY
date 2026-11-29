# Whole passes: PC-native replacements (rhi plan step 5)

Sources: rhi `docs/rhi-map.md` section 7.1 (frame structure: phases are numbers, names do not survive in
the retail binary), our logs in `~/Games/victory/logs/*-VIPRY.log` (no per-pass GPU time is logged; the
frame lines show draws, dropped draws and CPU preparing, not pass cost), `docs/fork-ray-tracing.md`
(timing run light-13: card time per program).

## Done (on by default)

- **Builder copy onto itself** (`CopyForBVHUpdate`, hash `c42a31951201f9a0`, 32-thread groups, 57-63
  dispatches a frame, 13.3 ms of card time in light-13). With source view = destination view and constant 1
  unset, the program writes back the bytes it read: an identity. Not recorded at all
  (`draw/bvh_self_copy.rs`). Switch `VICTORY_PASS_BVH_SELF_COPY` (`0` = recorded). It was in the tree
  behind `=1`; now on. Only fires with the structure builder running.
  Run must show: the log line `VICTORY_PASS_BVH_SELF_COPY: structure copies onto themselves not recorded`
  with a growing count, fewer dispatches a frame, no change in the picture.

## Recognized, not replaced: pure clear and copy programs (`VICTORY_PASS_NATIVE`)

`victory_shader::pass_kind` reads a program's GFX10 code and names it only when the text proves it: a
**zero clear** (every store writes registers only `v_mov_b32 vN, 0` wrote; no loads, branches, exec masks
or arithmetic on data) or a **copy** (every store writes registers a load put there, at the load's own
unchanged address registers). `crates/victory-shader/examples/pass_scan.rs <known-shaders.bin>` lists them.
Over the book of earlier runs (4,459 compute programs): **19 zero clears, 18 copies**; the rest have a bounds
test, arithmetic or other work, and are `None`. Most of the clears are 1-thread (one 16-byte store) or
8x8/16x16 groups over a typed buffer with no bounds test; the copies are 8x8/16x16 `image_load` -> `image_store`.
Their hashes are in `draw/native_pass.rs` (`KNOWN`); a dispatch of one logs
`VICTORY_PASS_NATIVE: a program that only ... (recognized from its code, not replaced)` with its group count,
once, then at 1024, 2048, ... dispatches. Switch on by default; `=0` off. The hook changes nothing.

Why nothing is replaced yet: (1) the set is 37 programs, mostly one-group clears, a dispatch that costs
about what a `ClearUnorderedAccessView` does on this card; (2) the region a dispatch writes is the host's
view of title memory (shadow buffers in windows, twin slots, refused or clamped views,
`descriptor/host.rs`), and a clear must cover exactly that, so it has to be read out of that machinery per
dispatch, together with the writeback bookkeeping `bind` does; (3) a typed copy is a copy only when the
source and destination formats agree, which only the bound views show; (4) no run says which of the 37 are
dispatched, how often and at what size. A run with the log line gives (4); then a replacement for the
largest dispatched ones (`CopyTextureRegion` for same-format 2D copies) is worth its risk.

## Candidates, ranked (not done)

1. Stochastic reflections upscale (phases 88-111, `0x1258AE0`, `0x2622EB0`): a console-side upscale of a
   reduced-resolution reflection; could be a plain bilinear/bicubic stretch. Needs shader dumps to show it is
   only a resample (it filters by depth/normal, so likely not a pure stretch). Unsafe without that.
2. Clear/copy compute programs in the main scene (phases 62-80): recognized above (37 programs); replacement
   waits for the dispatch log lines.
3. Resolve for RT (`CS_RaytracingResolve`, `CS_ScreenProbes_ActivateRays`): left out without builder;
   behaviour, not a copy; out of scope.

Reason nothing else landed: no log or dump in this tree gives a pass's GPU cost or proves a shader only
copies, clears or downsamples.
