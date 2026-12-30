# Optimization tasks

Profiles use 21 unique replays with full input streams, 100 iterations, pinned
to CPU 0, `perf record -e cpu_core/cycles/u -F 4000`, bench profile with debug
symbols. Benchmarks stay separate from tests. Profile before and after each
task; report benchmarked performance every 5th task.

## Open tasks

### Exact engine

- [ ] **11. Remaining game-state/world integration.** `step_typed` 13.4% +
      `step_with_begin` closure 2.9% (~16%); split per-tick setup, joint
      setup, post-solve work, and state readback/writeback. (Contact callback
      manifold geometry skip done; further state/world setup reductions remain.)
- [ ] **12. TOI/GJK follow-up.** `compute_toi_pair` 3.7% + `distance_gjk`
      3.5% (~7.2%); root-find/separation evaluation and GJK simplex work.
      (Inlining simplex/support helpers + single-vertex support fast path was
      neutral in instructions; reverted.)
- [ ] **14. Position solver follow-up.** `solve_contact_position` 6.5% +
      `solve_joint_position` 4.1% (~10.6%); inline/equalized-mass micro-pass
      done, further solver reductions remain.

### V2 engine

V2 is bit-identical to exact. Optimize only with changes verified against exact
equality on every replay frame. Profile with callgrind on one 1v2 replay
(`valgrind --tool=callgrind`, release + debuginfo) and benchmark with pinned
`replay_throughput --engine v2 --iters 10`.

- [x] **V2-1. Conservative TOI prune.** Run the swept-distance reject after
      the mandatory sweep-advance side effect in `solve_toi`. Reduces
      `compute_toi_pair` instructions ~13%; total callgrind instructions
      54.52M -> 54.38M; all 21 replays bit-identical.
- [x] **V2-2. TreeNode center cache (reverted).** Caching `lo+hi` per tree node
      increased total instructions 54.38M -> 54.66M (extra writes/copies), so
      reverted.
- [x] **V2-3. Cache typed reset state.** Build reset output from
      `create_new_state_core` and reuse a cached `PhysicsState` template
      instead of reparsing normalized map physics JSON every reset. 1v2
      replay ~298–305k -> ~316k ticks/s (+5–6%); callgrind instructions
      54.38M -> 51.27M; all 21 replays bit-identical.
- [x] **V2-4. Conservative rotating-box TOI reject.** Extend the circle-vs-box
      `fast_toi_swept_reject` path to non-static boxes with orientation drift
      by inflating the box with a proven projection-error bound instead of
      requiring bitwise-equal sweep angles. Floors were previously falling
      through to full GJK TOI because of tiny angle drift. Replay 393347:
      `compute_toi_pair` 2.70M -> 2.03M instructions (-24.6%); step loop
      29.49M -> 29.03M (-1.54%); total 51.27M -> 50.81M; all 21 replays
      bit-identical.
- [x] **V2-5. Bound-checked skip of no-op proxy moves.** In
      `StepBroadphase::synchronize_body`, bound the fixture AABB motion from the
      body transform delta (translation + rotation radius bound) and skip the
      new AABB computation/combine/`move_proxy` when the existing fat leaf AABB
      provably still contains it. This avoids recollecting jittering dynamic
      floor box AABBs and redundant tree work. Replay 393347:
      `synchronize_body` 3.09M -> 2.63M instructions (-14.9%); step loop
      29.03M -> 28.57M (-1.58%); total 50.81M -> 50.35M; all 21 replays
      bit-identical.
- [x] **V2-6. Remove box AABB vertex bounds checks.** `LocalShape::Box`
      shapes are always built with exactly four vertices, so the hot box AABB
      vertex loop reads them through a raw pointer instead of bounds-checked
      slice indexing. Replay 393347: rebuild 7.00M -> 6.88M instructions;
      step loop 28.57M -> 28.50M; total 50.35M -> 50.27M; all 21 replays
      bit-identical.
- [x] **V2-7. Skip redundant map-body state sync on steady ticks.** Track
      when the persistent world map-body tail already matches the written-back
      typed `state.physics.bodies` tail (cleared on engine reset/restart). On
      steady reused ticks, skip reading/rewriting every map body transform,
      cached static AABB, and fixture vector, while still applying constant
      forces and mapping slots. Replay 393347: `step_typed` 34.64M -> 33.91M
      instructions (-2.1%); total 50.27M -> 49.54M (-1.45%); all 21 replays
      bit-identical.
- [x] **V2-8. SSE2 dynamic-tree insertion center math.** Keep doubled
      AABB centers (`lo + hi`) packed as two f64 lanes on x86_64 and compute
      the L1 insertion norms with packed add/sub/abs while preserving the
      scalar operation order. Replay 393347: `insert_leaf_impl::<false, true>`
      3.35M -> 3.14M instructions (-6.3%); step loop 28.50M -> 28.24M
      (-0.89%); total 49.54M -> 49.28M (-0.51%); all 21 replays bit-identical.
- [x] **V2-9. Cache map-layout validation across layout-stable rebuilds.**
      Mark when `StepBroadphase::rebuild` reuses the previous proxy/fixture
      layout, and cache the contiguous map-body block, proxy start, and
      validation result for `detect_contacts` while `map_fixed` proxy counts
      match. Replay 393347: `detect_contacts` 11.37M -> 10.47M instructions
      (-7.9%); step loop 28.24M -> 27.56M (-2.44%); total 49.28M -> 48.59M
      (-1.40%); all 21 replays bit-identical.
- [ ] Remove remaining duplicate map-descriptor/state work between
      `CompiledMap`, `MapRuntime`, and `V2State` where it is not observable.
- [ ] Optimize dynamic-tree rebuild/query while preserving exact DFS discovery
      order and reference fat-AABB behavior.
- [ ] Reduce per-contact/per-joint solver indexing and redundant trig work
      without changing arithmetic order.
- [ ] Evaluate compiled-map static candidate tables and no-op elision only
      when bitwise-equivalent.

### Fast engine

- No open tasks currently. Current profile hotspots remain `step_typed` ~18%,
  `solve_contact_position` ~8%, `solve_joint_position` ~6%,
  `detect_contacts` ~4%, `synchronize_body` ~4%, `__sincos_fma` ~4%,
  `distance_gjk` ~3.7%.

## Validation checklist per task

- [ ] `cargo build --release --offline --all-targets`
- [ ] `cargo test --offline` (tests, including parity checks)
- [ ] Replay parity: `work/check_replays.sh` (every unique replay, exact vs
      generic reference; must end with all replays matching)
- [ ] Fast accuracy: synthetic 10 px tolerance tests pass; replay 60-tick
      rewind/presence metrics do not regress
- [ ] 200-tick 2v2 JS long-parity checkpoint match when physics/broadphase
      changes
- [ ] Throughput before/after on `replay_throughput --engine exact|fast`
      (benchmarks separate from tests)
- [ ] Profile again with `perf record -e cpu_core/cycles/u -F 4000`
- [ ] Commit after every task (one commit per task)
