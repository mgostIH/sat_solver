use std::fmt;

/// One completed sweep round. `skipped_assigned` counts candidates assigned
/// since scheduling; `candidates - visited` remain unvisited in this round.
#[derive(Clone, Debug)]
pub struct SweepRound {
    pub conflicts: u64,
    pub substituted_vars: u64,
    pub units: u64,
    pub budget: u64,
    pub ticks: u64,
    pub candidates: usize,
    pub visited: usize,
    pub environments: u64,
    pub skipped_assigned: usize,
    pub sat: u64,
    pub unsat: u64,
    pub unknown: u64,
    pub unknown_ticks: u64,
    pub environment_vars: u64,
    pub environment_clauses: u64,
    pub equivalences: u64,
    pub depth: usize,
    pub mini_ticks: u64,
    pub extraction_ticks: u64,
    pub rewrite_ticks: u64,
}

/// Cumulative counters over all `solve` calls of a solver.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub solves: u64,
    /// Successful lucky strategies: pure true, pure false, forward false,
    /// forward true, backward false, backward true.
    pub lucky_success: [u64; 6],
    pub decisions: u64,
    pub random_decisions: u64,
    /// Focused random-decision sequences started.
    pub random_sequences: u64,
    /// Literals dequeued by unit propagation.
    pub propagations: u64,
    /// Candidate literals inspected while searching for replacement watches.
    pub watch_replacement_probes: u64,
    /// Satisfied replacements used as blockers instead of moving the watch.
    pub retained_satisfied_watches: u64,
    pub conflicts: u64,
    pub restarts: u64,
    /// Search counters indexed by mode: focused (0), stable (1).
    pub mode_propagations: [u64; 2],
    pub mode_conflicts: [u64; 2],
    pub mode_decisions: [u64; 2],
    pub mode_restarts: [u64; 2],
    pub mode_forced_restarts: [u64; 2],
    /// Sums over non-root conflicts, before asserting the learnt clause.
    pub backjump_levels: [u64; 2],
    pub backjump_literals: [u64; 2],
    /// Sums over restart episodes, excluding root assignments.
    pub restart_literals: [u64; 2],
    pub restart_mode_switches: u64,
    pub restart_rephases: u64,
    /// Propagation ticks plus vivification watch-list scans; includes `vivify_ticks`.
    pub ticks: u64,
    /// Additional work not covered by the scheduling counters.
    pub work_extra: u64,
    /// Transitions between focused and stable search.
    pub mode_switches: u64,
    /// Rephasings to the original phase.
    pub rephase_original: u64,
    /// Rephasings to the inverted original phase.
    pub rephase_inverted: u64,
    /// Rephasings to the best phases.
    pub rephase_best: u64,
    /// Rephasings by local search, including skipped walks.
    pub rephase_walk: u64,
    /// Walks skipped because their budget would not cover twice the setup cost.
    pub walks_skipped: u64,
    /// Variable flips during local search.
    pub walk_flips: u64,
    /// Local-search effort, including setup.
    pub walk_ticks: u64,
    /// Walks that ended with fewer unsatisfied clauses than they started with.
    pub walk_improvements: u64,
    pub vivify_rounds: u64,
    pub vivify_candidates: u64,
    pub vivify_shortened: u64,
    pub vivify_literals_removed: u64,
    pub vivify_units: u64,
    /// Vivification propagation and watch-list scan ticks.
    pub vivify_ticks: u64,
    /// Root-level failed literal probing rounds, candidates, units, and effort.
    pub probe_rounds: u64,
    pub probe_candidates: u64,
    pub probe_units: u64,
    pub probe_ticks: u64,
    pub substitute_rounds: u64,
    pub substituted_vars: u64,
    pub substitute_ticks: u64,
    pub congruence_rounds: u64,
    pub congruence_and_gates: u64,
    pub congruence_xor_gates: u64,
    pub congruence_xor_merges: u64,
    pub congruence_ite_gates: u64,
    pub congruence_ite_merges: u64,
    pub congruence_merges: u64,
    /// Gate reductions to a unit or a unary equivalence.
    pub congruence_units: u64,
    pub congruence_unary: u64,
    /// Sum of distinct binary AND outputs per completed scan, before cut admission.
    pub cut_and_gates: u64,
    pub cut_rounds: u64,
    pub cut_nodes: u64,
    pub cut_merges: u64,
    pub cut_units: u64,
    pub cut_ticks: u64,
    pub cut_micros: u64,
    pub cut_proof_lines: u64,
    pub sweep_rounds: u64,
    /// Conflict count when the first sweep started.
    pub sweep_first_conflict: u64,
    pub sweep_environments: u64,
    pub sweep_environment_vars: u64,
    pub sweep_environment_clauses: u64,
    pub sweep_sat: u64,
    pub sweep_unsat: u64,
    pub sweep_unknown: u64,
    pub sweep_unknown_ticks: u64,
    pub sweep_flips: u64,
    pub sweep_units: u64,
    pub sweep_equivalences: u64,
    /// Variables merged by substitution immediately following a sweeping round.
    pub sweep_substituted_vars: u64,
    /// Mini-solver construction and search work, included in sweep ticks.
    pub sweep_setup_ticks: u64,
    pub sweep_mini_ticks: u64,
    /// Flip-pass work on first models, included in sweep ticks and charged
    /// to the round budget like mini-solver work.
    pub sweep_flip_ticks: u64,
    /// Per-environment extraction work (part of `sweep_extraction_ticks`),
    /// limited per round by an allowance the size of the round budget.
    pub sweep_gather_ticks: u64,
    /// Occurrence-index and environment extraction work included in sweep ticks.
    pub sweep_extraction_ticks: u64,
    /// Connected rewriting and its root propagation, included in sweep ticks.
    pub sweep_rewrite_ticks: u64,
    pub sweep_ticks: u64,
    pub sweep_seconds: f64,
    /// Per-round conflict count, cumulative substituted variables and swept units.
    pub sweep_timeline: Vec<SweepRound>,
    pub eliminate_rounds: u64,
    pub eliminated_vars: u64,
    pub eliminate_resolvents: u64,
    pub eliminate_removed: u64,
    pub eliminate_restored: u64,
    pub eliminate_ticks: u64,
    pub eliminate_initial_vars: u64,
    pub eliminate_initial_clauses: u64,
    pub eliminate_remaining_vars: u64,
    pub eliminate_remaining_clauses: u64,
    pub eliminate_initial_literals: u64,
    pub eliminate_remaining_literals: u64,
    /// Resolvents emitted in the engine's first elimination round. These and
    /// their literals count events across engines, not formula size snapshots.
    pub eliminate_initial_resolvents: u64,
    pub eliminate_initial_resolvent_literals: u64,
    pub eliminate_initial_resolvent_max: u64,
    pub reductions: u64,
    pub simplifications: u64,
    pub subsume_rounds: u64,
    pub subsume_skipped: u64,
    pub subsumed: u64,
    pub strengthened: u64,
    pub subsume_units: u64,
    pub subsume_ticks: u64,
    pub factor_ticks: u64,
    pub factor_variables: u64,
    pub factor_clauses_removed: u64,
    pub factor_literals_removed: u64,
    /// Wall-clock time spent in subsumption rounds.
    pub subsume_seconds: f64,
    pub garbage_collections: u64,
    pub learnt_clauses: u64,
    pub learnt_units: u64,
    pub learnt_binaries: u64,
    /// Live non-unit learnt clauses at the end of the latest solve.
    pub learnt_live: u64,
    /// Learnt LBD histogram: 1, 2, 3-6, 7-15, and 16 or more.
    pub learnt_lbd_histogram: [u64; 5],
    /// Sum of trail lengths at conflicts, including root conflicts.
    pub conflict_trail_literals: u64,
    /// Learnt literal totals before shrinking, after shrinking, and after minimisation.
    pub learnt_literals_raw: u64,
    pub learnt_literals_shrunk: u64,
    pub learnt_literals: u64,
    /// Sum of LBD values of all learnt clauses, including units.
    pub learnt_lbd_sum: u64,
    pub shrunken_blocks: u64,
    pub binary_minimized_literals: u64,
    pub deleted_learnts: u64,
    pub eager_subsumed: u64,
    pub deleted_satisfied: u64,
}

impl Stats {
    /// Cumulative deterministic work, independent of scheduling budgets.
    pub fn work_ticks(&self) -> u64 {
        self.ticks
            .saturating_add(self.work_extra)
            .saturating_add(self.watch_replacement_probes)
            .saturating_add(self.walk_ticks)
            .saturating_add(self.subsume_ticks)
            .saturating_add(self.factor_ticks)
            .saturating_add(self.eliminate_ticks)
            .saturating_add(self.sweep_ticks)
    }
}

// One allowlist for snapshotting, subtracting and retiring counters. In particular,
// never clone sweep_timeline, sum an initial/remaining size, or subtract a clock.
macro_rules! counters {
    ($($scalar:ident),*; $($array:ident: $n:literal),*) => {
        /// Deterministic additive part of [`Stats`], either absolute or a delta.
        /// Excludes clocks, histories, high-water marks and current-state gauges.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct Counters {
            /// Inclusive [`Stats::work_ticks`]; the breakdown below is not additional work.
            pub work_ticks: u64,
            $(pub $scalar: u64,)*
            $(pub $array: [u64; $n],)*
        }

        impl Stats {
            /// Allocation-free snapshot. Take one on each side of the measured interval.
            pub fn counters(&self) -> Counters {
                Counters {
                    work_ticks: self.work_ticks(),
                    $($scalar: self.$scalar,)*
                    $($array: self.$array,)*
                }
            }
        }

        impl Counters {
            fn combine(&self, other: &Self, op: impl Fn(u64, u64) -> u64) -> Self {
                Self {
                    work_ticks: op(self.work_ticks, other.work_ticks),
                    $($scalar: op(self.$scalar, other.$scalar),)*
                    $($array: std::array::from_fn(|i| op(self.$array[i], other.$array[i])),)*
                }
            }

            /// Difference of two snapshots from the same cumulative stream.
            pub fn delta_since(&self, before: &Self) -> Self {
                self.combine(before, u64::saturating_sub)
            }

            /// Combine disjoint intervals or engines.
            pub fn saturating_add(&self, other: &Self) -> Self {
                self.combine(other, u64::saturating_add)
            }
        }
    };
}

counters! {
    solves, decisions, random_decisions, random_sequences, propagations, watch_replacement_probes,
    retained_satisfied_watches, conflicts, restarts, restart_mode_switches, restart_rephases, ticks, work_extra,
    mode_switches, rephase_original, rephase_inverted, rephase_best, rephase_walk, walks_skipped, walk_flips,
    walk_ticks, walk_improvements,
    vivify_rounds, vivify_candidates, vivify_shortened, vivify_literals_removed, vivify_units, vivify_ticks,
    probe_rounds, probe_candidates, probe_units, probe_ticks,
    substitute_rounds, substituted_vars, substitute_ticks,
    congruence_rounds, congruence_and_gates, congruence_xor_gates, congruence_xor_merges, congruence_ite_gates,
    congruence_ite_merges, congruence_merges, congruence_units, congruence_unary,
    cut_and_gates, cut_rounds, cut_nodes, cut_merges, cut_units, cut_ticks, cut_proof_lines,
    sweep_rounds, sweep_environments, sweep_environment_vars, sweep_environment_clauses, sweep_sat, sweep_unsat,
    sweep_unknown, sweep_unknown_ticks, sweep_flips, sweep_units, sweep_equivalences, sweep_substituted_vars,
    sweep_setup_ticks, sweep_mini_ticks, sweep_flip_ticks, sweep_gather_ticks, sweep_extraction_ticks,
    sweep_rewrite_ticks, sweep_ticks,
    eliminate_rounds, eliminated_vars, eliminate_resolvents, eliminate_removed, eliminate_restored, eliminate_ticks,
    eliminate_initial_resolvents, eliminate_initial_resolvent_literals, reductions, simplifications,
    subsume_rounds, subsume_skipped, subsumed, strengthened, subsume_units, subsume_ticks,
    factor_ticks, factor_variables, factor_clauses_removed, factor_literals_removed,
    garbage_collections, learnt_clauses, learnt_units, learnt_binaries, conflict_trail_literals,
    learnt_literals_raw, learnt_literals_shrunk, learnt_literals, learnt_lbd_sum, shrunken_blocks,
    binary_minimized_literals, deleted_learnts, eager_subsumed, deleted_satisfied;
    lucky_success: 6, mode_propagations: 2, mode_conflicts: 2, mode_decisions: 2, mode_restarts: 2,
    mode_forced_restarts: 2, backjump_levels: 2, backjump_literals: 2, restart_literals: 2, learnt_lbd_histogram: 5
}

#[test]
fn pass_deltas_are_additive_but_ticks_are_inclusive() {
    let mut stats = Stats { ticks: 100, sweep_ticks: 10, learnt_live: 12, ..Stats::default() };
    let before = stats.counters();
    stats.learnt_live = 1;
    stats.eliminate_remaining_vars = 44;
    stats.sweep_first_conflict = 33;
    stats.cut_micros = 200;
    stats.subsume_seconds = 1.0;
    stats.sweep_seconds = 2.0;
    assert_eq!(stats.counters(), before);

    stats.ticks += 10;
    stats.vivify_ticks += 6;
    stats.probe_units += 1;
    stats.substituted_vars += 2;
    stats.congruence_merges += 3;
    stats.cut_ticks += 4;
    stats.sweep_ticks += 20;
    stats.sweep_mini_ticks += 8;
    stats.eliminate_ticks += 30;
    stats.subsume_ticks += 40;
    stats.factor_ticks += 50;
    stats.mode_conflicts[1] += 7;
    let after = stats.counters();
    let delta = after.delta_since(&before);
    assert_eq!(
        delta,
        Counters {
            work_ticks: 150,
            ticks: 10,
            vivify_ticks: 6,
            probe_units: 1,
            substituted_vars: 2,
            congruence_merges: 3,
            cut_ticks: 4,
            sweep_ticks: 20,
            sweep_mini_ticks: 8,
            eliminate_ticks: 30,
            subsume_ticks: 40,
            factor_ticks: 50,
            mode_conflicts: [0, 7],
            ..Counters::default()
        }
    );
    assert_eq!(before.saturating_add(&delta), after);
}

impl fmt::Display for Stats {
    /// One `name value` pair per line, ready to be prefixed with `c ` by a CLI.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reduced = if self.learnt_literals_raw == 0 {
            0.0
        } else {
            100.0 * (1.0 - self.learnt_literals as f64 / self.learnt_literals_raw as f64)
        };
        let rows = [
            ("solves", self.solves.to_string()),
            ("lucky_pure_true", self.lucky_success[0].to_string()),
            ("lucky_pure_false", self.lucky_success[1].to_string()),
            ("lucky_forward_false", self.lucky_success[2].to_string()),
            ("lucky_forward_true", self.lucky_success[3].to_string()),
            ("lucky_backward_false", self.lucky_success[4].to_string()),
            ("lucky_backward_true", self.lucky_success[5].to_string()),
            ("decisions", self.decisions.to_string()),
            ("random_decisions", self.random_decisions.to_string()),
            ("random_sequences", self.random_sequences.to_string()),
            ("propagations", self.propagations.to_string()),
            ("watch_replacement_probes", self.watch_replacement_probes.to_string()),
            ("retained_satisfied_watches", self.retained_satisfied_watches.to_string()),
            ("conflicts", self.conflicts.to_string()),
            ("restarts", self.restarts.to_string()),
            ("ticks", self.ticks.to_string()),
            ("factor_ticks", self.factor_ticks.to_string()),
            ("factor_variables", self.factor_variables.to_string()),
            ("factor_clauses_removed", self.factor_clauses_removed.to_string()),
            ("factor_literals_removed", self.factor_literals_removed.to_string()),
            ("mode_switches", self.mode_switches.to_string()),
            ("rephase_original", self.rephase_original.to_string()),
            ("rephase_inverted", self.rephase_inverted.to_string()),
            ("rephase_best", self.rephase_best.to_string()),
            ("rephase_walk", self.rephase_walk.to_string()),
            ("walks_skipped", self.walks_skipped.to_string()),
            ("walk_flips", self.walk_flips.to_string()),
            ("walk_ticks", self.walk_ticks.to_string()),
            ("walk_improvements", self.walk_improvements.to_string()),
            ("vivify_rounds", self.vivify_rounds.to_string()),
            ("vivify_candidates", self.vivify_candidates.to_string()),
            ("vivify_shortened", self.vivify_shortened.to_string()),
            ("vivify_literals_removed", self.vivify_literals_removed.to_string()),
            ("vivify_units", self.vivify_units.to_string()),
            ("vivify_ticks", self.vivify_ticks.to_string()),
            ("probe_rounds", self.probe_rounds.to_string()),
            ("probe_candidates", self.probe_candidates.to_string()),
            ("probe_units", self.probe_units.to_string()),
            ("probe_ticks", self.probe_ticks.to_string()),
            ("substitute_rounds", self.substitute_rounds.to_string()),
            ("substituted_vars", self.substituted_vars.to_string()),
            ("substitute_ticks", self.substitute_ticks.to_string()),
            ("congruence_rounds", self.congruence_rounds.to_string()),
            ("congruence_and_gates", self.congruence_and_gates.to_string()),
            ("congruence_xor_gates", self.congruence_xor_gates.to_string()),
            ("congruence_xor_merges", self.congruence_xor_merges.to_string()),
            ("congruence_ite_gates", self.congruence_ite_gates.to_string()),
            ("congruence_ite_merges", self.congruence_ite_merges.to_string()),
            ("congruence_merges", self.congruence_merges.to_string()),
            ("congruence_units", self.congruence_units.to_string()),
            ("congruence_unary", self.congruence_unary.to_string()),
            ("cut_and_gates", self.cut_and_gates.to_string()),
            ("cut_rounds", self.cut_rounds.to_string()),
            ("cut_nodes", self.cut_nodes.to_string()),
            ("cut_merges", self.cut_merges.to_string()),
            ("cut_units", self.cut_units.to_string()),
            ("cut_ticks", self.cut_ticks.to_string()),
            ("cut_micros", self.cut_micros.to_string()),
            ("cut_proof_lines", self.cut_proof_lines.to_string()),
            ("sweep_rounds", self.sweep_rounds.to_string()),
            ("sweep_first_conflict", self.sweep_first_conflict.to_string()),
            ("sweep_environments", self.sweep_environments.to_string()),
            ("sweep_environment_vars", self.sweep_environment_vars.to_string()),
            ("sweep_environment_clauses", self.sweep_environment_clauses.to_string()),
            ("sweep_sat", self.sweep_sat.to_string()),
            ("sweep_unsat", self.sweep_unsat.to_string()),
            ("sweep_unknown", self.sweep_unknown.to_string()),
            ("sweep_unknown_ticks", self.sweep_unknown_ticks.to_string()),
            ("sweep_flips", self.sweep_flips.to_string()),
            ("sweep_units", self.sweep_units.to_string()),
            ("sweep_equivalences", self.sweep_equivalences.to_string()),
            ("sweep_substituted_vars", self.sweep_substituted_vars.to_string()),
            ("sweep_setup_ticks", self.sweep_setup_ticks.to_string()),
            ("sweep_mini_ticks", self.sweep_mini_ticks.to_string()),
            ("sweep_flip_ticks", self.sweep_flip_ticks.to_string()),
            ("sweep_gather_ticks", self.sweep_gather_ticks.to_string()),
            ("sweep_ticks", self.sweep_ticks.to_string()),
            ("sweep_extraction_ticks", self.sweep_extraction_ticks.to_string()),
            ("sweep_rewrite_ticks", self.sweep_rewrite_ticks.to_string()),
            ("sweep_seconds", format!("{:.6}", self.sweep_seconds)),
            (
                "sweep_queries_per_second",
                format!(
                    "{:.2}",
                    (self.sweep_sat + self.sweep_unsat + self.sweep_unknown) as f64
                        / self.sweep_seconds.max(f64::MIN_POSITIVE)
                ),
            ),
            ("eliminate_rounds", self.eliminate_rounds.to_string()),
            ("eliminated_vars", self.eliminated_vars.to_string()),
            ("eliminate_resolvents", self.eliminate_resolvents.to_string()),
            ("eliminate_removed", self.eliminate_removed.to_string()),
            ("eliminate_restored", self.eliminate_restored.to_string()),
            ("eliminate_ticks", self.eliminate_ticks.to_string()),
            ("eliminate_initial_vars", self.eliminate_initial_vars.to_string()),
            ("eliminate_initial_clauses", self.eliminate_initial_clauses.to_string()),
            ("eliminate_remaining_vars", self.eliminate_remaining_vars.to_string()),
            ("eliminate_remaining_clauses", self.eliminate_remaining_clauses.to_string()),
            ("eliminate_initial_literals", self.eliminate_initial_literals.to_string()),
            ("eliminate_remaining_literals", self.eliminate_remaining_literals.to_string()),
            ("eliminate_initial_resolvents", self.eliminate_initial_resolvents.to_string()),
            ("eliminate_initial_resolvent_literals", self.eliminate_initial_resolvent_literals.to_string()),
            ("eliminate_initial_resolvent_max", self.eliminate_initial_resolvent_max.to_string()),
            ("reductions", self.reductions.to_string()),
            ("simplifications", self.simplifications.to_string()),
            ("subsume_rounds", self.subsume_rounds.to_string()),
            ("subsume_skipped", self.subsume_skipped.to_string()),
            ("subsumed", self.subsumed.to_string()),
            ("strengthened", self.strengthened.to_string()),
            ("subsume_units", self.subsume_units.to_string()),
            ("subsume_ticks", self.subsume_ticks.to_string()),
            ("subsume_seconds", format!("{:.6}", self.subsume_seconds)),
            ("garbage_collections", self.garbage_collections.to_string()),
            ("learnt_clauses", self.learnt_clauses.to_string()),
            ("learnt_units", self.learnt_units.to_string()),
            ("learnt_binaries", self.learnt_binaries.to_string()),
            ("learnt_live", self.learnt_live.to_string()),
            ("conflict_trail_literals", self.conflict_trail_literals.to_string()),
            ("learnt_lbd_1", self.learnt_lbd_histogram[0].to_string()),
            ("learnt_lbd_2", self.learnt_lbd_histogram[1].to_string()),
            ("learnt_lbd_3_6", self.learnt_lbd_histogram[2].to_string()),
            ("learnt_lbd_7_15", self.learnt_lbd_histogram[3].to_string()),
            ("learnt_lbd_16_plus", self.learnt_lbd_histogram[4].to_string()),
            ("learnt_literals_raw", self.learnt_literals_raw.to_string()),
            ("learnt_literals_shrunk", self.learnt_literals_shrunk.to_string()),
            ("learnt_literals", self.learnt_literals.to_string()),
            ("learnt_lbd_sum", self.learnt_lbd_sum.to_string()),
            ("shrunken_blocks", self.shrunken_blocks.to_string()),
            ("binary_minimized_literals", self.binary_minimized_literals.to_string()),
            ("reduced_percent", format!("{reduced:.1}")),
            ("deleted_learnts", self.deleted_learnts.to_string()),
            ("eager_subsumed", self.eager_subsumed.to_string()),
            ("deleted_satisfied", self.deleted_satisfied.to_string()),
        ];
        for (name, value) in rows {
            writeln!(f, "{name:<20} {value}")?;
        }
        for round in &self.sweep_timeline {
            writeln!(
                f,
                "sweep_timeline {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
                round.conflicts,
                round.substituted_vars,
                round.units,
                round.budget,
                round.ticks,
                round.candidates,
                round.visited,
                round.environments,
                round.skipped_assigned,
                round.sat,
                round.unsat,
                round.unknown,
                round.unknown_ticks,
                round.environment_vars,
                round.environment_clauses,
                round.equivalences,
                round.depth,
                round.mini_ticks,
                round.extraction_ticks,
                round.rewrite_ticks
            )?;
        }
        for (i, mode) in ["focused", "stable"].iter().enumerate() {
            for (name, values) in [
                ("propagations", &self.mode_propagations),
                ("conflicts", &self.mode_conflicts),
                ("decisions", &self.mode_decisions),
                ("restarts", &self.mode_restarts),
                ("forced_restarts", &self.mode_forced_restarts),
                ("backjump_levels", &self.backjump_levels),
                ("backjump_literals", &self.backjump_literals),
                ("restart_literals", &self.restart_literals),
            ] {
                writeln!(f, "{mode}_{name} {}", values[i])?;
            }
        }
        writeln!(f, "restart_mode_switches {}", self.restart_mode_switches)?;
        writeln!(f, "restart_rephases {}", self.restart_rephases)?;
        Ok(())
    }
}
