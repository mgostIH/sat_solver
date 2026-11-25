/// Search parameters. Defaults follow MiniSat/Glucose-era practice; they are
/// a starting point for experiments, not tuned values.
#[derive(Clone, Debug)]
pub struct Config {
    /// Try bounded, reversible trivial assignments before preprocessing.
    pub lucky: bool,
    /// Use Kissat's focused random-decision sequences.
    pub randec: bool,
    /// VSIDS decay factor applied after every conflict.
    pub var_decay: f64,
    /// Use a move-to-front variable queue in focused mode.
    pub focused_vmtf: bool,
    /// Include reason-side literals in conflict heuristic bumps.
    pub bump_reasons: bool,
    /// Use Kissat's focused restart trigger and reuse the decision trail.
    pub kissat_restarts: bool,
    pub restart: RestartPolicy,
    /// Search mode and optional alternation.
    pub mode: ModePolicy,
    /// When to prefer target phases over saved phases.
    pub target_phases: TargetPhases,
    /// Conflicts per stable-mode restart unit.
    pub stable_restart_unit: u64,
    /// Rephase interval in conflicts; zero disables rephasing.
    pub rephase_int: u64,
    /// Rephase, and record best phases, in stable mode only (Kissat's behaviour).
    pub rephase_stable_only: bool,
    /// In the second and fourth of every eight focused intervals decide true, then false,
    /// instead of saved phases (Kissat's initial phase and its inverse; Kissat's behaviour).
    pub focused_phase_cycle: bool,
    /// Start the walk from the decision phases (target, then saved) and import its result
    /// only when it improved on that start (Kissat's behaviour).
    pub walk_from_decision_phases: bool,
    /// Enable local search during rephasing.
    pub walk_enabled: bool,
    /// Minimum local-search effort.
    pub walk_min_effort: u64,
    /// Local-search effort as permille of search ticks.
    pub walk_effort_permille: u64,
    /// Enable root-level backward subsumption and self-subsuming resolution.
    pub subsume: bool,
    /// Eagerly subsume the four most recently learned long clauses.
    pub eager_subsume: bool,
    /// Conflict interval between inprocessing rounds; zero disables inprocessing.
    pub inprocess_int: u64,
    /// Minimum occurrence-list entries visited per round.
    pub subsume_min_effort: u64,
    /// Effort as permille of search ticks since the previous round.
    pub subsume_effort_permille: u64,
    /// Enable bounded structured variable addition.
    pub factor: bool,
    /// Enable root-level failed literal probing.
    pub probe: bool,
    /// Initial interval between probing rounds in conflicts.
    pub probe_int: u64,
    /// Minimum probing budget in ticks.
    pub probe_min_effort: u64,
    /// Probing effort in permille of search ticks.
    pub probe_effort_permille: u64,
    /// Enable equivalent-literal substitution.
    pub substitute: bool,
    /// Enable proof-producing congruence closure over extracted gates.
    pub congruence: bool,
    /// One root pass over two-input AND gates. Non-off modes imply congruence closure.
    pub cut_sweep: CutSweep,
    /// Enable proof-producing semantic SAT sweeping.
    pub sweep: bool,
    /// Record per-round sweeping progress in solver statistics.
    pub sweep_trace: bool,
    /// Initial interval between sweeping rounds in conflicts.
    pub sweep_int: u64,
    /// Minimum sweeping budget in ticks.
    pub sweep_min_effort: u64,
    /// Sweeping effort in permille of search ticks.
    pub sweep_effort_permille: u64,
    /// Initial maximum environment expansion depth.
    pub sweep_depth: usize,
    /// Initial maximum number of variables in an environment.
    pub sweep_vars: usize,
    /// Initial maximum number of clauses in an environment.
    pub sweep_clauses: usize,
    /// Maximum conflicts per mini-solver query.
    pub sweep_query_conflicts: u64,
    /// Draw new mini-solver decision phases before every sweeping query.
    pub sweep_random_phases: bool,
    /// Enable bounded variable elimination.
    pub eliminate: bool,
    /// Initial conflict interval between elimination rounds; zero disables later rounds.
    pub eliminate_int: u64,
    /// Maximum combined occurrences of a non-pure pivot, or occurrences of a pure pivot.
    pub eliminate_occ_limit: usize,
    /// Maximum length of a generated resolvent.
    pub eliminate_clause_limit: usize,
    /// Initial permitted increase in clause count.
    pub eliminate_bound: usize,
    /// Minimum elimination budget and fraction of search ticks, in permille.
    pub eliminate_min_effort: u64,
    pub eliminate_effort_permille: u64,
    /// Vivification interval in conflicts; zero disables it.
    pub vivify_int: u64,
    /// Maximum LBD of vivification candidates.
    pub vivify_lbd: u32,
    /// Minimum propagation-tick budget per vivification round.
    pub vivify_min_effort: u64,
    /// Vivification effort as permille of search propagation ticks.
    pub vivify_effort_permille: u64,
    /// Conflicts before the first learnt-clause reduction.
    pub reduce_first: u64,
    /// Growth of the reduction interval after each reduction.
    pub reduce_increment: u64,
    /// Learnt clauses at or below this LBD are permanently retained.
    pub tier1: u32,
    /// Learnt clauses at or below this LBD receive longer use protection.
    pub tier2: u32,
    /// Kissat's use counter for learnt clauses (`reduce.c`, `deduce.c`): a clause gets
    /// `MAX_USED` when learnt or used in analysis and loses one per reduction; tier 1 is
    /// kept only while the counter is nonzero, tier 2 only for two reductions after its
    /// last use, tier 3 is always a candidate, and learnt binaries are never reduced.
    pub reduce_kissat_used: bool,
    /// Kissat's reduction interval: first reduction after `reduce_base` conflicts, then
    /// `reduce_base * sqrt(reductions)` conflicts apart (instead of `reduce_first` plus an
    /// arithmetic increase).
    pub reduce_sqrt_interval: bool,
    /// Conflict scale of `reduce_sqrt_interval` (kissat `reduceinit` and `reduceint`).
    pub reduce_base: u64,
    /// Kissat's removed fraction: `90 - 40 / log10(reductions + 9)` percent of the
    /// candidates (50% at the first reduction, growing towards 90%) instead of half.
    pub reduce_fraction_growth: bool,
    /// Enable block-UIP learnt-clause shrinking (Fleury and Biere, 2021).
    pub shrink: bool,
    /// Minimize short learnt clauses by resolution with binaries on their asserting literal.
    pub binary_minimize: bool,
    /// Resume long-clause replacement scans at their previous position (changes search trajectory).
    pub watch_saved_position: bool,
    /// Cache a satisfied replacement as blocker instead of moving the watch (CaDiCaL).
    pub retain_satisfied_watch: bool,
    /// Probability of *attempting* a random decision (MiniSat semantics): a heap
    /// slot is drawn uniformly, and if that variable is already assigned the
    /// decision falls back to VSIDS. 0 disables random decisions.
    pub random_var_freq: f64,
    pub seed: u64,
    /// Value tried first for variables without a saved phase.
    pub initial_phase: bool,
    /// Recursive learnt-clause minimisation.
    pub minimize: bool,
}

/// Policy for focused and stable search modes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ModePolicy {
    /// Use focused search throughout.
    Focused,
    /// Use stable search throughout.
    Stable,
    /// Alternate modes, starting in focused mode with this initial conflict budget.
    Switch { mode_init: u64 },
}

/// When target phases are used for decisions.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TargetPhases {
    /// Do not use target phases.
    Off,
    /// Use target phases only in stable mode.
    Stable,
    /// Use target phases in both modes.
    Always,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum RestartPolicy {
    /// Luby sequence scaled by `unit` conflicts.
    Luby {
        unit: u64,
    },
    /// Glucose-style: restart when the fast LBD average exceeds `margin`
    /// times the slow average, at least `min_conflicts` after the last restart.
    Glucose {
        fast_alpha: f64,
        slow_alpha: f64,
        margin: f64,
        min_conflicts: u64,
    },
    Never,
}

impl RestartPolicy {
    pub fn luby() -> RestartPolicy {
        RestartPolicy::Luby { unit: 100 }
    }

    pub fn glucose() -> RestartPolicy {
        RestartPolicy::Glucose { fast_alpha: 1.0 / 32.0, slow_alpha: 1.0 / 4096.0, margin: 1.25, min_conflicts: 50 }
    }
}

/// Policy for the bounded proof-producing AIG cut pass.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum CutSweep {
    #[default]
    Off,
    Always,
    Auto,
}

impl Default for Config {
    /// The recommended configuration: [`Config::baseline`] plus the techniques that passed
    /// a promotion gate (`docs/experiments/2026-11-23-default-promotion.md`; congruence
    /// closure: `docs/experiments/2026-11-23-congruence-default.md`; kissat's learnt-clause
    /// reduction rules: `docs/experiments/2026-11-24-director-log.md`, gate G2).
    fn default() -> Config {
        Config {
            lucky: true,
            focused_vmtf: true,
            kissat_restarts: true,
            eager_subsume: true,
            factor: true,
            probe: true,
            substitute: true,
            congruence: true,
            cut_sweep: CutSweep::Auto,
            eliminate: true,
            reduce_kissat_used: true,
            reduce_sqrt_interval: true,
            reduce_fraction_growth: true,
            ..Config::baseline()
        }
    }
}

impl Config {
    /// The plain engine: mode switching, target phases, rephasing, subsumption, vivification,
    /// shrinking and reason bumping, with every later technique off. Tests build on this so
    /// each one exercises a known set of passes.
    pub fn baseline() -> Config {
        Config {
            lucky: false,
            randec: false,
            var_decay: 0.95,
            focused_vmtf: false,
            bump_reasons: true,
            kissat_restarts: false,
            restart: RestartPolicy::glucose(),
            mode: ModePolicy::Switch { mode_init: 1000 },
            target_phases: TargetPhases::Stable,
            stable_restart_unit: 1024,
            rephase_int: 1000,
            rephase_stable_only: false,
            focused_phase_cycle: false,
            walk_from_decision_phases: false,
            walk_enabled: true,
            walk_min_effort: 1000,
            walk_effort_permille: 50,
            subsume: true,
            eager_subsume: false,
            inprocess_int: 10_000,
            subsume_min_effort: 10_000,
            subsume_effort_permille: 20,
            factor: false,
            probe: false,
            probe_int: 2000,
            probe_min_effort: 1000,
            probe_effort_permille: 100,
            substitute: false,
            congruence: false,
            cut_sweep: CutSweep::Off,
            sweep: false,
            sweep_trace: false,
            sweep_int: 100,
            sweep_min_effort: 1_000_000,
            sweep_effort_permille: 100,
            sweep_depth: 2,
            sweep_vars: 256,
            sweep_clauses: 1024,
            sweep_query_conflicts: 1000,
            sweep_random_phases: true,
            eliminate: false,
            eliminate_int: 10_000,
            eliminate_occ_limit: 2000,
            eliminate_clause_limit: 100,
            eliminate_bound: 0,
            eliminate_min_effort: 10_000,
            eliminate_effort_permille: 20,
            vivify_int: 2000,
            vivify_lbd: 6,
            vivify_min_effort: 1000,
            vivify_effort_permille: 100,
            reduce_first: 2000,
            reduce_increment: 300,
            tier1: 2,
            tier2: 6,
            reduce_kissat_used: false,
            reduce_sqrt_interval: false,
            reduce_base: 1000,
            reduce_fraction_growth: false,
            shrink: true,
            binary_minimize: false,
            watch_saved_position: false,
            retain_satisfied_watch: false,
            random_var_freq: 0.0,
            seed: 0,
            initial_phase: false,
            minimize: true,
        }
    }
}

impl Config {
    /// Rejects parameter values that would make search loop forever or misbehave.
    pub fn validate(&self) -> Result<(), String> {
        if !(self.var_decay > 0.0 && self.var_decay < 1.0) {
            return Err(format!("var_decay must be in (0, 1), got {}", self.var_decay));
        }
        if !(0.0..=1.0).contains(&self.random_var_freq) {
            return Err(format!("random_var_freq must be in [0, 1], got {}", self.random_var_freq));
        }
        if matches!(self.mode, ModePolicy::Switch { mode_init: 0 }) {
            return Err("mode_init must be at least 1 conflict".into());
        }
        if self.stable_restart_unit == 0 {
            return Err("stable_restart_unit must be at least 1 conflict".into());
        }
        if self.subsume && self.subsume_min_effort == 0 && self.subsume_effort_permille == 0 {
            return Err("subsume effort must be nonzero when enabled".into());
        }
        if self.probe && self.probe_min_effort == 0 && self.probe_effort_permille == 0 {
            return Err("enabled probing needs a nonzero effort budget".into());
        }
        if self.sweep && self.sweep_min_effort == 0 && self.sweep_effort_permille == 0 {
            return Err("enabled sweeping needs a nonzero effort budget".into());
        }
        if self.sweep && (self.sweep_vars == 0 || self.sweep_clauses == 0) {
            return Err("enabled sweeping needs nonzero environment limits".into());
        }
        if self.eliminate && self.eliminate_min_effort == 0 && self.eliminate_effort_permille == 0 {
            return Err("enabled elimination needs a nonzero effort budget".into());
        }
        if self.vivify_int > 0 && self.vivify_min_effort == 0 && self.vivify_effort_permille == 0 {
            return Err("enabled vivification needs a nonzero effort budget".into());
        }
        if self.tier2 < self.tier1 {
            return Err("tier2 must be at least tier1".into());
        }
        // A saturated LBD would otherwise count as within the tier.
        if self.tier2 >= crate::clause_db::LBD_MAX {
            return Err(format!("tier2 must be below {}", crate::clause_db::LBD_MAX));
        }
        if self.reduce_sqrt_interval && self.reduce_base == 0 {
            return Err("reduce_base must be at least 1 conflict".into());
        }
        match self.restart {
            RestartPolicy::Luby { unit: 0 } => return Err("Luby unit must be at least 1 conflict".into()),
            RestartPolicy::Glucose { fast_alpha, slow_alpha, margin, min_conflicts } => {
                // With min_conflicts = 0 the averages never change between restarts,
                // so a satisfied restart condition would repeat forever.
                if min_conflicts == 0 {
                    return Err("Glucose min_conflicts must be at least 1".into());
                }
                let valid_alpha = |a: f64| a > 0.0 && a <= 1.0;
                if !valid_alpha(fast_alpha) || !valid_alpha(slow_alpha) || !margin.is_finite() {
                    return Err("Glucose alphas must be in (0, 1] and the margin finite".into());
                }
            }
            _ => {}
        }
        Ok(())
    }
}
