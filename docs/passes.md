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

## Candidates, ranked (not done)

1. Stochastic reflections upscale (phases 88-111, `0x1258AE0`, `0x2622EB0`): a console-side upscale of a
   reduced-resolution reflection; could be a plain bilinear/bicubic stretch. Needs shader dumps to show it is
   only a resample (it filters by depth/normal, so likely not a pure stretch). Unsafe without that.
2. Clear/copy compute programs in the main scene (phases 62-80): no names, no shader dumps of the
   translator in this tree to prove "only copies"; use `VICTORY_TRANSLATE_DUMP`-style output on a run, then
   replace with `ClearUnorderedAccessView`/`CopyBufferRegion`.
3. Resolve for RT (`CS_RaytracingResolve`, `CS_ScreenProbes_ActivateRays`): left out without builder;
   behaviour, not a copy; out of scope.

Reason nothing else landed: no log or dump in this tree gives a pass's GPU cost or proves a shader only
copies, clears or downsamples.
