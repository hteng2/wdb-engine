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

## Open tasks

- [ ] **6. Trim solver/island overhead.** `build_islands_into`,
      `solve_contact_velocity`, `solve_joint_velocity`, joint velocity init
      (~6–7% total). - Attempted: rewrote `solve_contact_velocity` around local point copies;
      regressed ~2% cycles and was reverted (kept `Copy` on solver/manifold
      points). Remaining work: `build_islands_into` ~2.0%,
      `solve_contact_velocity` ~1.8%, joint velocity paths ~1–2%.
- [ ] **7. Reduce allocator churn and state copies.** `memmove` ~2.4%,
      malloc/free ~2%, remaining state/world copies.
- [x] **8. Optimize dynamic-tree rebuild/insertion (broadphase).** - Specialized `DynamicTree::insert_leaf` with const-generic margin
      tracking and a rebuild-only wrapper (no per-leaf allocate_node branch);
      reused a single GJK simplex across TOI root-find evaluations. - Instructions: 8.311B → 8.258B (**−0.6%**); cycles noisy/neutral. - Parity: full `cargo test` + 200-tick 2v2 JS long-parity pass. - Remaining broadphase cost: `insert_leaf` ~6.3%, `rebuild` ~5.0%;
      node-layout compaction added as task 15.
- [x] **9. Optimize broadphase maintenance/query paths (first pass).** - `find_new_contacts` now processes query results immediately in order,
      removing the intermediate pair buffer and second pass. - `find_new_contacts` relative share 5.39% → 4.16%; overall instructions
      neutral (8.260B → 8.266B), cycles noisy. - Parity: full `cargo test` + JS long-parity pass. - Remaining: `synchronize_body` ~4.2% and find-new pair filtering.
- [ ] **10. Optimize fixed-map contact detection.** `detect_contacts` 5.94%;
      reduce per-tick map-fixed layout validation and option/pair processing.
- [ ] **11. Remaining game-state/world integration.** `step_typed` 11.32% +
      `step_with_begin` closure 3.05% (~14.4%); split per-tick setup, joint
      setup, post-solve work, and state readback/writeback.
- [ ] **12. TOI/GJK follow-up.** `compute_toi_pair` 4.39% +
      `distance_gjk` 2.82% (~7.2%); root-find/separation evaluation and GJK
      simplex work.
- [ ] **13. Trig follow-up.** `__sincos_fma` 3.68% plus remaining sin/cos;
      identify exact callers (body sync/TOI/geometry) and cache/hoist only
      bitwise-identical angle evaluations.
- [ ] **14. Position solver follow-up.** `solve_contact_position` 6.28% +
      `solve_joint_position` 4.66% (~10.9%) after the first-pass cleanup.
- [ ] **15. Compact `DynamicTree` node layout.** Current `TreeNode` is 80 bytes
      (aabb 32 + center 16 + four `usize` 32), making traversal/update index
      arithmetic expensive. Try u32 indices or removing cached center for a
      64-byte node while preserving exact tree topology.
- [ ] **16. Investigate `step_typed` hot loop details.** `step_typed` is still
      ~11.9% with `step_with_begin` closure ~3.3%; use line-level attribution to
      split per-disc parsing, joint setup, contact callbacks, and state writeback.

## Latest profile snapshot (after task 9)

- 23,633 samples, ~~8.266B instructions for 10-iteration stat run; cycles are
  noisy (~~±2%) between runs, use instructions and relative symbol shares.
- Cumulative instructions: 8.311B (after task 5) → 8.266B.
- Top symbols: `step_typed` 11.90%, `solve_contact_position` 6.28%,
  `insert_leaf::<false,true>` 6.14%, `detect_contacts` 5.57%,
  `rebuild` 5.19%, `solve_joint_position` 4.66%,
  `synchronize_body` 4.19%, `find_new_contacts` 4.16%,
  `compute_toi_pair` 4.11%, `__sincos_fma` 3.77%,
  `step_with_begin` closure 3.31%, `distance_gjk` 2.54%,
  `memmove` 2.47%, `build_islands_into` 2.23%,
  `solve_contact_velocity` 1.89%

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
