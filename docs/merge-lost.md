# Switches dropped by merge `fb9d45559`

Merge `fb9d45559` ("Merge vipry-next into main") kept parent 2 and dropped parent 1 (`fb9d45559^1`).
The 35 `VICTORY_*` switches below exist in `fb9d45559^1` and in `linux/VIPRY.env` / `~/Games/victory/env/VIPRY.env`,
but are read by no code on `vipry/main`.

Pre-merge bench check (`results.tsv` before `2026-11-27T13:11`): 0 rows predate the merge.

| Switch | Files in `fb9d45559^1` | Code commit | Commit summary / claim |
|---|---|---|---|
| `VICTORY_AFFINITY` | `crates/victory-hle/src/modules/affinity.rs` | `17161c751` | Perf, visuals, Agility SDK, and frame pacing (Pass 46-49) |
| `VICTORY_LAND_ASIDE` | `crates/victory-gpu/src/host.rs` | `78a3f84ae` | hybrid-v2 batch 3B: av#98 AVX2 streaming stores, GUARDS RwLock (Vertex 0e4c78c), VICTORY_LAND_ASIDE (fx#1146), VICTORY_UM_COALESCE_KB (Neptune 7efb355), av#4/#18/#81 wave32, av#114 table d16 faces, mv#3037 kernel_writing before dstorage |
| `VICTORY_SKIP_WC_BACK` | `crates/victory-gpu/src/census.rs, crates/victory-gpu/src/shadow.rs` | `f3c8a1f3f` | victory-gpu: gate WC compare/back skip by VICTORY_SKIP_WC_MIN_KB (default 1024 KiB) |
| `VICTORY_SKIP_WC_COMPARE` | `crates/victory-gpu/src/census.rs` | `f3c8a1f3f` | victory-gpu: gate WC compare/back skip by VICTORY_SKIP_WC_MIN_KB (default 1024 KiB) |
| `VICTORY_SMART_BARRIERS` | `crates/victory-gpu/src/list.rs` | `6fc2c52af` | Batch 6: early-depth glass fix (fx#907), GPU list timing (av#106), Smart GPU Barriers + dedup |
| `VICTORY_DEDUP_BARRIERS` | `crates/victory-gpu/src/draw.rs` | `6fc2c52af` | Batch 6: early-depth glass fix (fx#907), GPU list timing (av#106), Smart GPU Barriers + dedup |
| `VICTORY_MAP_LOCK_FINE` | `crates/victory-gpu/src/copystat.rs, crates/victory-gpu/src/texback.rs` | `a1a826ba9` | Port trustno1-coder/VIctory-NVIDIA#7 (Indy2l, 2d1dc38): texture read-backs written by a thread of their own |
| `VICTORY_PARTIAL_DELTA` | `crates/victory-gpu/src/texture.rs, crates/victory-gpu/src/texture/delta.rs` | `f53aa2b7c` | Batch 14b: gate split-compare WDDM submit, fx#1320/#1324 slot fixes, Port 7 sharded journal, MAP_LOCK_FINE, PARTIAL_DELTA, BAKE_DELTA |
| `VICTORY_BAKE_DELTA` | `crates/victory-gpu/src/texture.rs` | `f53aa2b7c` | Batch 14b: gate split-compare WDDM submit, fx#1320/#1324 slot fixes, Port 7 sharded journal, MAP_LOCK_FINE, PARTIAL_DELTA, BAKE_DELTA |
| `VICTORY_ASK_TEXTURES` | `crates/victory-gpu/src/host.rs, crates/victory-gpu/src/watch.rs` | `bf285c59f` | Batch 14: D3D12 validation fixes + 5 CPU-side perf ports (SET_CACHE, FIND_BUCKETS, COPY_COMPARE, REFRESH_ONCE, ASK_QUIET/TEXTURES) |
| `VICTORY_REFRESH_ONCE` | `crates/victory-gpu/src/host.rs` | `17161c751` | Perf, visuals, Agility SDK, and frame pacing (Pass 46-49) |
| `VICTORY_WINDOW_REUSE` | `crates/victory-gpu/src/shadow.rs` | `17161c751` | Perf, visuals, Agility SDK, and frame pacing (Pass 46-49) |
| `VICTORY_LAZY_COPYBACK` | `crates/victory-gpu/src/shadow/lazy.rs` | `f42d67be5` | Batch 13: port klbf-lab#59 opt-in lazy GPU-resident copy-back (VICTORY_LAZY_COPYBACK=1, default OFF) |
| `VICTORY_DISK_CORES` | `crates/victory-gpu/src/cores.rs` | `926f11323` | dstorage: VICTORY_DISK_CORES=adaptive widens a worker to any core while a burst of reads waits (off by default) |
| `VICTORY_UM_COALESCE_KB` | `crates/victory-gpu/src/coalesce.rs, crates/victory-gpu/src/shadow.rs` | `78a3f84ae` | hybrid-v2 batch 3B: av#98 AVX2 streaming stores, GUARDS RwLock (Vertex 0e4c78c), VICTORY_LAND_ASIDE (fx#1146), VICTORY_UM_COALESCE_KB (Neptune 7efb355), av#4/#18/#81 wave32, av#114 table d16 faces, mv#3037 kernel_writing before dstorage |
| `VICTORY_SAMPLERS_MADE` | `crates/victory-gpu/src/pipeline/library.rs` | `17161c751` | Perf, visuals, Agility SDK, and frame pacing (Pass 46-49) |
| `VICTORY_PORT_JOURNAL` | `crates/victory-gpu/src/port_journal.rs, crates/victory-gpu/src/watch.rs` | `f53aa2b7c` | Batch 14b: gate split-compare WDDM submit, fx#1320/#1324 slot fixes, Port 7 sharded journal, MAP_LOCK_FINE, PARTIAL_DELTA, BAKE_DELTA |
| `VICTORY_KEEP_PAGES` | `crates/victory-hle/src/modules/xmem.rs` | `17161c751` | Perf, visuals, Agility SDK, and frame pacing (Pass 46-49) |
| `VICTORY_PRECISE_PACE` | `crates/victory-gpu/src/frame.rs` | `17161c751` | Perf, visuals, Agility SDK, and frame pacing (Pass 46-49) |
| `VICTORY_PLANE_NOW` | `crates/victory-gpu/src/draw.rs, crates/victory-gpu/src/host.rs` | `17161c751` | Perf, visuals, Agility SDK, and frame pacing (Pass 46-49) |
| `VICTORY_LIST_ALIAS_EXACT` | `crates/victory-gpu/src/draw.rs` | `17161c751` | Perf, visuals, Agility SDK, and frame pacing (Pass 46-49) |
| `VICTORY_E5_TARGETS` | `crates/victory-gpu/src/resource.rs` | `17161c751` | Perf, visuals, Agility SDK, and frame pacing (Pass 46-49) |
| `VICTORY_SECTION_MB` | `crates/victory-hle/src/modules/xmem.rs` | `989e5c61a` | Batch 12: port fxceless#1274 (VICTORY_SECTION_MB), #1276 (HostHeap::drop), and #1184 (VICTORY_HOIST_CLAMPS + VICTORY_VIDEO_BUDGET_MB) |
| `VICTORY_AMBIENT_MOST` | `crates/victory-gpu/src/ambient.rs` | `77e13a974` | Faces move, ray tracing mostly off, intro video fix, picture fixes |
| `VICTORY_AMBIENT_LEFTOVER` | `crates/victory-gpu/src/ambient.rs` | `17161c751` | Perf, visuals, Agility SDK, and frame pacing (Pass 46-49) |
| `VICTORY_AMBIENT_REFLECT` | `crates/victory-gpu/src/ambient.rs` | `ae861b4ca` | hybrid: patch SSE4a extrq/insertq, add ambient reflection clamp, enable release VICTORY_AUTO_A |
| `VICTORY_AMBIENT_SETTLE` | `crates/victory-gpu/src/ambient.rs` | `17161c751` | Perf, visuals, Agility SDK, and frame pacing (Pass 46-49) |
| `VICTORY_AMBIENT_MARCH` | `crates/victory-gpu/src/ambient.rs, crates/victory-gpu/src/draw.rs` | `17161c751` | Perf, visuals, Agility SDK, and frame pacing (Pass 46-49) |
| `VICTORY_NV_FLOAT` | `crates/victory-gpu/src/shader_cache.rs, crates/victory-shader/src/emit/mod.rs` | `160b1468b` | Batch 9: port cool_fox Wave32 transmission/window shader recovery, 256MiB DirectStorage, WaitOnAddress fences, immediate table release, XMA audio & LDS atomic-only fix |
| `VICTORY_SPLIT_LDS_COALESCE` | `crates/victory-gpu/src/shader_cache.rs, crates/victory-shader/src/emit/lower.rs` | `160b1468b` | Batch 9: port cool_fox Wave32 transmission/window shader recovery, 256MiB DirectStorage, WaitOnAddress fences, immediate table release, XMA audio & LDS atomic-only fix |
| `VICTORY_LDS_WRITE_ONLY_OK` | `crates/victory-gpu/src/shader_cache.rs, crates/victory-shader/src/emit/lds.rs` | `160b1468b` | Batch 9: port cool_fox Wave32 transmission/window shader recovery, 256MiB DirectStorage, WaitOnAddress fences, immediate table release, XMA audio & LDS atomic-only fix |
| `VICTORY_OWN_UPSCALER` | `crates/victory-loader/src/hooks.rs, crates/victory-loader/src/lib.rs` | `afd84de12` | Loader: render scale, own upscaler and watchdog title patches |
| `VICTORY_COMPOSE` | `crates/victory-gpu/src/compose.rs, crates/victory-gpu/src/lib.rs` | `7997a2036` | NVIDIA: more dynamic descriptor slots; Series S interface plane (compose) |
| `VICTORY_NO_WATCHDOG` | `crates/victory-loader/src/hooks.rs, crates/victory-loader/src/lib.rs` | `afd84de12` | Loader: render scale, own upscaler and watchdog title patches |
| `VICTORY_SKIP_SYNC` | `crates/victory-gpu/src/list.rs` | `6fc2c52af` | Batch 6: early-depth glass fix (fx#907), GPU list timing (av#106), Smart GPU Barriers + dedup |
