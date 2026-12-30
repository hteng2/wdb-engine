# Optimization tasks

Profiles use 21 unique replays with full input streams, 100 iterations, pinned
to CPU 0, `perf record -e cpu_core/cycles/u -F 4000`, bench profile with debug
symbols. Benchmarks stay separate from tests. Profile before and after each
task; report benchmarked performance every 5th task.

## Open tasks

### Exact engine

- [ ] **11. Remaining game-state/world integration.** `step_typed` 13.0% +
      `step_with_begin` closure 3.0% (~16%); split per-tick setup, joint
      setup, post-solve work, and state readback/writeback.
- [ ] **12. TOI/GJK follow-up.** `compute_toi_pair` 4.0% + `distance_gjk`
      3.4% (~7.4%); root-find/separation evaluation and GJK simplex work.
      (Inlining simplex/support helpers + single-vertex support fast path was
      neutral in instructions; reverted.)
- [ ] **14. Position solver follow-up.** `solve_contact_position` 6.2% +
      `solve_joint_position` 4.5% (~10.7%); inline/equalized-mass micro-pass
      done, further solver reductions remain.
- [ ] **22. Further dynamic-tree rebuild/insertion.** `insert_leaf_impl`
      `<false,true>` ~7.9% + `<false,false>` ~1.7% + `rebuild` ~3.8%;
      reduce tree build traversal/update cost while preserving exact topology
      and query order.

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
