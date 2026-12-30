# Optimization tasks

Profiles use 21 unique replays with full input streams, 100 iterations, pinned
to CPU 0, `perf record -e cpu_core/cycles/u -F 4000`, bench profile with debug
symbols. Benchmarks stay separate from tests. Profile before and after each
task; report benchmarked performance every 5th task.

## Open tasks

### Exact engine

- [ ] **11. Remaining game-state/world integration.** `step_typed` 11.32% +
      `step_with_begin` closure 3.05% (~14.4%); split per-tick setup, joint
      setup, post-solve work, and state readback/writeback.
- [ ] **12. TOI/GJK follow-up.** `compute_toi_pair` 4.39% +
      `distance_gjk` 2.82% (~7.2%); root-find/separation evaluation and GJK
      simplex work.
- [ ] **14. Position solver follow-up.** `solve_contact_position` 6.28% +
      `solve_joint_position` 4.66% (~10.9%) after the first-pass cleanup.
- [x] **16. Investigate `step_typed` hot loop details.** - Line-level profiling confirmed setup/output overhead in `step_typed`;
      removed the per-tick `engine_to_map` mapping (only needed on grapple
      attach), generalized fixture-layout rebuild skipping to exact mode,
      skipped `reset_joints` for freshly built joints, and hoisted the
      out-of-bounds center constant. - 20-iteration stat run: instructions 13.815B → 13.734B (**−0.6%**); cycles
      4.581B → 4.585B (neutral). - Parity: full `cargo test` + all 21 exact replays match.
- [x] **20. Reduce dynamic-tree insertion center math.** - Replaced per-node `/2` center math with doubled center sums; TRACK
      margins scaled back by `0.5` so cached topology margins are unchanged. - 20-iteration stat run: instructions 14.348B → 14.268B (**−0.56%**);
      cycles 4.849B → 4.868B (noise). - Parity: full `cargo test` + all 21 exact replays match.
- [x] **21. Reuse disc bodies across exact ticks (bit-exact mass recompute).** - Extended persistent disc-body reuse to the exact engine; exact calls
      `recompute_mass` when density changes while fast keeps the ratio
      shortcut. - 20-iteration stat run: instructions 14.268B → 13.815B (**−3.2%**); cycles
      4.868B → 4.581B (**−5.9%**). - Parity: full `cargo test` + all 21 exact replays match (every frame).
- [x] **17. Optimize island building.** - Skip redundant `joint_order` completeness scans when the ordered list
      already covers all joints; build newest-first joint adjacency directly
      (reverse iteration) instead of reversing each body's adjacency list. - 20-iteration stat run: instructions 13.734B → 13.708B (**−0.2%**);
      cycles noisy (4.585B → 4.629B); `build_islands_into` 2.55% → 2.30%. - Parity: full `cargo test` + all 21 exact replays match.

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
