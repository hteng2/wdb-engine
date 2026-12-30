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
