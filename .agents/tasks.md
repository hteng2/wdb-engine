# Optimization tasks

All profiles: exact engine, 21 unique replays, full input streams, 100 iterations,
pinned to CPU 0, `perf record -e cpu_core/cycles/u -F 4000`, bench profile with
debug symbols. Benchmarks stay separate from tests. Profile before and after
each task; report benchmarked performance every 5th task.

## Baseline profile (before task 1)

- 49,987 samples, ~28.274B core cycles, IPC ~2.88, branch-miss ~1.08%
- `step_typed` 10.99%, `DynamicTree::insert_leaf` 7.05%,
  `solve_contact_position` 6.01%, `StepBroadphase::rebuild` 6.01%,
  `detect_contacts` 5.28%, `find_new_contacts` 4.93%,
  `solve_joint_position` 4.08%, `compute_toi_pair` 4.04%,
  `__sincos_fma` 3.69%, `synchronize_body` 3.65%,
  `position_manifold` 3.05%, `distance_gjk` 2.69%

## Completed tasks

- [x] **1. Broadphase layout/tree reuse for exact-mode worlds with discs.**
    - Simple `TreeCache` eligibility for discs was rejected (topology margin
      certificate misses every tick; ~15% slower).
    - Implemented `StepBroadphase::rebuild_reusing_layout`: reuses the stable
      proxy layout, deterministic leaf ids, and tree node buffers instead of
      rebuilding layout vectors and zeroing all tree nodes each tick.
    - Fixed a cursor-allocation bug that corrupted the tree on reused leaves.
    - Parity: full `cargo test` suite passes; 200-tick 2v2 JS long-parity match.
    - A/B exact throughput: ~+2–6% most buckets (1v1 243k→256k, 1v2 211k→223k,
      2v3 168k→174k, 3v3 127k→130k; 2v2 noise). Remaining tree cost split into
      new tasks 8–9.

- [x] **2. Reduce per-tick world/state construction and buffer churn.**
    - Enabled exact-mode map-body reuse despite 1-ULP serialized static transform
      drift: reused static bodies get owned fixtures once and exact static AABBs
      recomputed at the state transform.
    - Removed both per-tick `Disc` clones; disc input processing borrows in place.
    - Parity: full `cargo test` suite + 200-tick 2v2 JS long-parity pass.
    - Exact throughput improved ~5–11% on most team-size buckets.

- [x] **3. Reduce repeated work in the position solver.**
    - Replaced `position_manifold`'s per-call `SmallVec` with a stack array/count;
      reused body centers in `solve_contact_position`; cached body trig/angles in
      the prismatic joint position solver.
    - Cycles: 26.907B → 26.030B (**−3.3%**).
    - `position_manifold`: 3.27% → 1.07%.
    - Parity: full `cargo test` + JS long-parity pass.

- [x] **4. Optimize narrowphase/TOI hot paths (first pass).**
    - Replaced `world_manifold`'s `SmallVec` result with a stack array/count and
      removed temporary manifold rebuilding in `post_impulse_for`.
    - Cycles: 26.030B → 25.171B (**−3.3%**).
    - `world_manifold`: 1.30% → below 1%.
    - Parity: full `cargo test` + JS long-parity pass.
    - Remaining TOI/GJK cost split into new task 12.

- [x] **5. Reduce trig/SafeTrig calls (first pass).**
    - Split the lpj joint trig cache so the constant map-angle endpoint is computed
      once per joint and only the body-angle-dependent local axis is recomputed.
    - Cycles: 25.171B → 25.228B (**neutral/noise**); `__sincos_fma` 3.78% → 3.68%.
    - Parity: full `cargo test` + JS long-parity pass.
    - Further trig reduction in body/geometry paths split into new task 13.

- [x] **6. Trim solver/joint velocity overhead.**
    - Cached distance-joint world anchor offsets (`r_a`/`r_b`) during velocity
      initialization so velocity iterations no longer recompute them.
    - Stopped copying full prismatic/distance joint structs during velocity
      solves; read only the needed fields.
    - Borrowed solver contacts in place and avoided copying the two
      `SolverPoint`s for two-point normal solves in `solve_contact_velocity`.
    - 20-iteration stat run: cycles 5.5697B → 5.2295B (**−6.1%**); instructions
      15.688B → 15.629B (**−0.4%**). `solve_contact_velocity` 1.98% → 1.76%;
      `solve_joint_velocity` 1.33% → below 1.5%; `init_joint_velocities` 0.81%
      → below 1.5% (residual `build_islands_into` split into new task 17).
    - Parity: full `cargo test` + `work/check_replays.sh` (all 21 replays match).

- [x] **7. Reduce allocator churn and state copies.**
    - Cached normalized map physics JSON (`Arc<Value>`) and typed reset physics
      state on `MapFile`; `Simulation` round resets now build a lightweight
      reset state without map physics JSON and materialize the physics payload
      lazily only when `to_value` is called.
    - Replaced `LiveContact::Owned(Contact)` (embedded ~full `Contact`) with an
      index into a reusable scratch contact buffer, shrinking `ContactRecord`
      and removing large per-tick record copies.
    - 20-iteration stat run: instructions 15.350B → 14.944B (**−2.6%**); cycles
      5.1835B → 5.1043B (**−1.5%**). `memmove` 2.55% → 1.68%; reset
      IndexMap/serde clone cost mostly gone.
    - Parity: full `cargo test` + `work/check_replays.sh` (all 21 replays match).

- [x] **13. Trig rounding fast path.**
    - Rewrote `js_round` using `f64::floor()` instead of a truncating i64
      cast/adjust sequence (proven bit-identical over random and tie-edge values).
    - Derived `Trig::nsin` from the rounded sine (`js_round(-ss)` differs from
      `-js_round(ss)` only at exact half-integer ties / signed zero, handled
      explicitly), removing one third of the trig rounding work.
    - 20-iteration stat run: instructions 14.944B → 14.763B (**−1.2%**); cycles
      5.1043B → 4.8849B (**−4.3%**).
    - Parity: full `cargo test`, `work/check_replays.sh` (all 21 replays match),
      and 200-tick 2v2 JS long-parity checkpoint match.

- [x] **15. Compact `DynamicTree` node layout.**
    - Removed the cached node `center` (derived on demand with
      `BroadAabb::center()`), shrinking `TreeNode` from 80 bytes to a 64-byte
      cache-line-sized node while preserving exact tree topology/order.
    - 20-iteration stat run: instructions 14.763B → 14.709B (**−0.4%**); cycles
      4.8849B → 4.8805B (neutral/noise).
    - Parity: full `cargo test`, `work/check_replays.sh`, and 200-tick 2v2 JS
      long-parity checkpoint match.

- [x] **18. Fuse safe sin/cos evaluations.**
    - Added `safe_sin_cos` (bit-identical single sin/cos pair) and used it in
      `V2::rotated`, `LocalShape::aabb`, and `Rot::from_angle`.
    - 20-iteration stat run: instructions 14.709B → 14.691B (**−0.1%**); cycles
      4.8805B → 4.8424B (**−0.8%**).
    - Parity: full `cargo test` + `work/check_replays.sh` (all 21 replays match).

- [x] **19. Hardware floor for `js_round`.**
    - Replaced the libm `floor` call in `js_round`'s bounded finite path with
      an x86_64 `roundsd` inline-asm instruction (9 = round down), with a
      portable `f64::floor` fallback on other architectures.
    - 20-iteration stat run: instructions 14.691B → 14.333B (**−2.4%**); cycles
      4.8424B → 4.7736B (**−1.4%**).
    - Parity: full `cargo test`, `work/check_replays.sh`, and 200-tick 2v2 JS
      long-parity checkpoint match.

## Open tasks

- [x] **8. Optimize dynamic-tree rebuild/insertion (broadphase).** - Specialized `DynamicTree::insert_leaf` with const-generic margin
      tracking and a rebuild-only wrapper (no per-leaf allocate_node branch);
      reused a single GJK simplex across TOI root-find evaluations. - Instructions: 8.311B → 8.258B (**−0.6%**); cycles noisy/neutral. - Parity: full `cargo test` + 200-tick 2v2 JS long-parity pass. - Remaining broadphase cost: `insert_leaf` ~6.3%, `rebuild` ~5.0%;
      node-layout compaction added as task 15.
- [x] **9. Optimize broadphase maintenance/query paths (first pass).** - `find_new_contacts` now processes query results immediately in order,
      removing the intermediate pair buffer and second pass. - `find_new_contacts` relative share 5.39% → 4.16%; overall instructions
      neutral (8.260B → 8.266B), cycles noisy. - Parity: full `cargo test` + JS long-parity pass. - Remaining: `synchronize_body` ~4.2% and find-new pair filtering.
- [x] **10. Optimize broadphase queries / fixed-map contact detection.**
    - Replaced per-query `Vec` stack push/pop with a capacity-checked raw stack
      buffer in `DynamicTree::query` (same traversal order, no bounds/capacity
      checks in the hot DFS loop).
    - Combined the map-body layout scan and arrow-presence scan in
      `detect_contacts` into one pass.
    - 20-iteration stat run: instructions 15.629B → 15.350B (**−1.8%**); cycles
      5.2295B → 5.1835B (**−0.9%**). `detect_contacts` 6.03% → 5.22%;
      `find_new_contacts` 4.31% → 3.86%.
    - Parity: full `cargo test` + `work/check_replays.sh` (all 21 replays match).
    - Milestone (task 10) exact throughput, 5 iters, pinned CPU 0: 1v1 281,879;
      1v2 239,490; 2v2 211,271; 2v3 181,027; 3v3 136,386 ticks/s.
- [ ] **11. Remaining game-state/world integration.** `step_typed` 11.32% +
      `step_with_begin` closure 3.05% (~14.4%); split per-tick setup, joint
      setup, post-solve work, and state readback/writeback.
- [ ] **12. TOI/GJK follow-up.** `compute_toi_pair` 4.39% +
      `distance_gjk` 2.82% (~7.2%); root-find/separation evaluation and GJK
      simplex work.

- [ ] **14. Position solver follow-up.** `solve_contact_position` 6.28% +
      `solve_joint_position` 4.66% (~10.9%) after the first-pass cleanup.

- [ ] **16. Investigate `step_typed` hot loop details.** `step_typed` is still
      ~11.9% with `step_with_begin` closure ~3.3%; use line-level attribution to
      split per-disc parsing, joint setup, contact callbacks, and state writeback.
- [ ] **17. Optimize island building.** `build_islands_into` ~2.2%; reduce
      adjacency/vector-push overhead while preserving expansion order.
      (Attempted flat CSR adjacency: regressed ~0.7% instructions / 1.2% cycles;
      reverted.)

## Latest profile snapshot (after task 19)

- 20-iteration stat run: 4.7736B cycles, 14.333B instructions (task 6 baseline:
  5.2295B / 15.629B); cycles fluctuate, prefer instructions and relative
  symbol shares.
- Top symbols: `step_typed` 11.96%, `insert_leaf::<false,true>` 7.37%,
  `detect_contacts` 6.02%, `solve_contact_position` 5.98%,
  `synchronize_body` 4.26%, `rebuild` 4.12%, `find_new_contacts` 4.08%,
  `__sincos_fma` 3.89%, `solve_joint_position` 3.53%, `compute_toi_pair` 3.37%,
  `step_with_begin` closure 3.07%, `distance_gjk` 2.98%,
  `build_islands_into` 2.66%, `solve_contact_velocity` 1.99%, `memmove` 1.87%,
  `floor` 1.84% (profile taken after task 13; layout change is incremental)

## Fast engine optimization tasks

Profile/benchmark setup: fast engine, 21 unique replays, full input streams,
pinned to CPU 0. Baseline 20-iteration stat run:
`taskset -c 0 perf stat -e cpu_core/cycles/u,instructions -- replay_throughput --engine fast --iters 20`:

- **3.513B cycles, 11.067B instructions**
- Fast throughput (10 iters): 1v1 489,466; 1v2 442,704; 2v2 366,271;
  2v3 282,129; 3v3 213,161 ticks/s
- Fast profile (`perf record -e cpu_core/cycles/u -F 4000`): `step_typed`
  17.7%, `solve_contact_position` 8.2%, `solve_joint_position` 5.7%,
  `synchronize_body` 4.1%, `detect_contacts` 4.2%, `step_with_begin` closure
  4.0%, `__sincos_fma` 3.6%, `distance_gjk` 3.5%, `rebuild` 3.3%,
  `build_islands_into` 3.0%, `solve_contact_velocity` 2.9%, `memmove` 2.9%,
  `solve_fast_toi` 2.5%, `find_new_contacts` 2.6%,
  `solve_joint_velocity` 2.0%, `compute_toi_pair_fast` 1.9%
- Fast accuracy baseline (21 replays, `replay_bench`): synthetic tolerance
  tests pass at 10 px; replay 60-tick rewind windows are within 10 px on 20/21
  replays (393009: 434/450, worst 47.7 px; 393851: 8 windows with presence
  mismatch). Full-trajectory deviation can exceed 10 px after death/reset
  divergence; gate on not regressing rewind/presence metrics and synthetic
  tolerance.

- [x] **F1. Skip feedback-only world output geometry in fast mode.**
      `ContactInfo` and `PostImpulse` normal/point geometry are only used by
      exact-mode contact/shake effects; fast mode skips shake and only reads
      contact ids and `normal_impulse`. - 20-iteration stat run: cycles 3.513B → 3.429B (**−2.4%**); instructions
      11.067B → 10.870B (**−1.8%**). - Fast throughput (10 iters): 1v1 514,467; 1v2 478,171; 2v2 407,209;
      2v3 296,034; 3v3 225,670 ticks/s. - Accuracy metrics unchanged; full tests and all 21 exact replay parity
      checks match.
- [x] **F2. Fast-mode TOI rotation reuse.** - `compute_toi_pair_fast` reuses cached body trig for sweep starts whose
      angle drifted < `1e-3` rad instead of evaluating `Rot::from_angle` per
      pair (exact path unchanged). - 20-iteration stat run: cycles 3.429B → 3.422B (**−0.2%**); instructions
      10.870B → 10.828B (**−0.4%**). - Accuracy metrics unchanged; full tests and all 21 exact replay parity
      checks match.
- [x] **F3. Fast-mode per-tick setup skips** (step_initial copy, fixture index
      rebuild when layout unchanged, fresh-joint reset). - Added `fixture_layout_valid` to skip `rebuild_fixture_index` when fast
      body/fixture layout is unchanged; skipped `step_initial` snapshot and
      fresh-joint `reset_joints` in fast mode; fast `synchronize_body` reuses
      the rebuild's tight AABBs directly. - 20-iteration stat run: cycles 3.422B → 3.335B (**−2.5%**); instructions
      10.828B → 10.721B (**−1.0%**). - Accuracy metrics unchanged; full tests and all 21 exact replay parity
      checks match.
- [x] **F4. Fast flat broadphase query/rebuild optimization.** - Used current body pose/trig in the flat rebuild (fast mode has no
      step_initial snapshot), slice-based flat query scanning, and fast
      `synchronize_body` tests `a2` against the fat AABB before computing the
      union (node already contains `a1`). - Rejected `fixture_layout_valid` shortcut for skipping the broadphase
      layout scan: stale `flat_dynamic` entries after resets panicked tests. - 20-iteration stat run: cycles 3.335B → 3.337B (neutral); instructions
      10.721B → 10.645B (**−0.7%**). - Accuracy metrics unchanged; full tests and all 21 exact replay parity
      checks match.
- [x] **F5. Fast-mode cached trig reuse for small angle drift.** - Map-body state refresh and cached `lpj` joint local-axis reuse the
      cached trig when the angle changed < `1e-6` rad in fast mode
      (same fast tolerance as `Body::sync_from_center`; exact unchanged). - 20-iteration stat run: cycles 3.337B → 3.322B (**−0.5%**); instructions
      10.645B → 10.591B (**−0.5%**). - Accuracy metrics unchanged; full tests and all 21 exact replay parity
      checks match.

### Milestone F1–F5

- **Cycles (20-iter stat run):** 3.513B → 3.322B (**−5.4%**)
- **Instructions:** 11.067B → 10.591B (**−4.3%**)
- **Fast throughput (mean ticks/s, 10–20 iters):**

| Team | Baseline | After F1–F5 | Change |
| ---- | -------: | ----------: | -----: |
| 1v1  |  489,466 |     545,245 | +11.4% |
| 1v2  |  442,704 |     476,411 |  +7.6% |
| 2v2  |  366,271 |     430,403 | +17.5% |
| 2v3  |  282,129 |     297,677 |  +5.5% |
| 3v3  |  213,161 |     226,339 |  +6.2% |

- **Accuracy:** synthetic 10 px tolerance tests pass; replay 60-tick rewind
  metrics unchanged (8808/8824 within 10 px, worst 47.707 px on 393009,
  29 presence-mismatch windows on 393009/393851).
- **Profile after F5:** top symbols remain `step_typed` ~19%,
  `solve_contact_position` ~8%, `solve_joint_position` ~6%,
  `synchronize_body` ~4%, `__sincos_fma` ~4%, `distance_gjk` ~3.5%.

## Validation checklist per task

- [ ] `cargo build --release --offline --all-targets`
- [ ] `cargo test --offline` (tests, including parity checks)
- [ ] Replay parity: `work/check_replays.sh` (every unique replay, exact vs
      generic reference; must end with all replays matching)
- [ ] 200-tick 2v2 JS long-parity checkpoint match when physics/broadphase
      changes
- [ ] Throughput before/after on `replay_throughput --engine exact`
      (benchmarks separate from tests)
- [ ] Profile again with `perf record -e cpu_core/cycles/u -F 4000`
- [ ] Commit after every task (one commit per task)
