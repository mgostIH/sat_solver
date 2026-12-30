//! The CDCL search engine.
//!
//! Invariants (checked by `debug_assert!`s and the differential tests):
//! - `vals[l]` is `1`/`-1`/`0` for true/false/unassigned and `vals[!l] == -vals[l]`.
//! - Every assigned variable appears exactly once on `trail`; `trail_lim[d]` is
//!   the trail length when decision level `d + 1` began.
//! - Every live clause of length ≥ 2 is watched by its literals at positions 0
//!   and 1, in the watch lists of those literals; binary clauses use binary watches.
//! - After `propagate` returns without conflict, no live clause is unit or
//!   falsified under the current assignment (watch invariant + complete queue).
//! - `reason[v]` is a live clause containing `v`'s true literal with all other
//!   literals false, or `NONE` for decisions and root-level facts.
//! - Root-level (level 0) assignments are permanent consequences of the clause
//!   database; assumptions are decisions at levels `1..=assumptions.len()`.
//! - Target and best phase snapshots contain only literals from conflict-free trail prefixes.
//!   Their assigned counts are lengths of those prefixes, not counts of set phase entries.

use crate::clause_db::{ClauseDb, ClauseRef, MAX_USED, SAVED_POSITION_MIN_LEN};
use crate::config::{Config, CutSweep, ModePolicy, RestartPolicy, TargetPhases};
use crate::heap::VarHeap;
use crate::proof::{ProofFormat, ProofWriter};
use crate::stats::Stats;
use crate::vmtf::Vmtf;
use crate::walk::Walker;
use sat_types::{Cnf, Lit, Model, Status, Var};
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

mod congruence;
mod eliminate;
mod factor;
mod kitten;
mod lucky;
mod probe;
mod substitute;
mod subsume;
mod sweep;
pub mod theory;

const BINARY_FLAG: u32 = 1 << 31;

mod vivify;

/// Entry in the watch list of literal `l`: a clause watching `l`, visited when `l` becomes false.
#[derive(Copy, Clone, Debug)]
struct Watch {
    /// Some other literal of the clause; if it is true the clause is skipped.
    /// For binary clauses this is the other literal, so the clause is never loaded.
    blocker: Lit,
    /// Clause offset; the top bit marks binary clauses.
    tagged: u32,
}

impl Watch {
    #[inline]
    fn long(blocker: Lit, cref: ClauseRef) -> Watch {
        Watch { blocker, tagged: cref.raw() }
    }

    #[inline]
    fn binary(other: Lit, cref: ClauseRef) -> Watch {
        Watch { blocker: other, tagged: cref.raw() | BINARY_FLAG }
    }

    #[inline]
    fn is_binary(self) -> bool {
        self.tagged & BINARY_FLAG != 0
    }

    #[inline]
    fn cref(self) -> ClauseRef {
        ClauseRef::from_raw(self.tagged & !BINARY_FLAG)
    }
}

/// Why a bounded load or incremental insertion stopped, with the work charged before stopping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadStop {
    TickLimit(u64),
    Interrupted(u64),
}

fn insertion_ticks(lits: &[Lit]) -> u64 {
    (lits.len() as u64).saturating_mul(2).saturating_add(1)
}

/// Outcome of one restart-bounded search episode.
enum Episode {
    Done(Status),
    Restart,
}

/// Outcome of propagating the assumptions before root preprocessing.
enum Probe {
    /// UNSAT under the assumptions (or at the root).
    Refuted,
    /// Not refuted by propagation alone.
    Open,
    /// A limit stopped the probe: the solve ends `Unknown`.
    Stopped,
}

/// Phase resets applied by rephasing (Biere & Fleury 2020).
#[derive(Copy, Clone, Debug)]
enum Rephase {
    /// Every saved phase becomes `initial_phase`.
    Original,
    /// Every saved phase becomes `!initial_phase`.
    Inverted,
    /// Saved phases become the best phases (longest conflict-free trail).
    Best,
    /// Saved phases become the best assignment found by local search.
    Walk,
}

/// After an initial `Original`, `Inverted`, rephasing cycles through these (CaDiCaL's order).
const REPHASE_CYCLE: [Rephase; 6] =
    [Rephase::Best, Rephase::Walk, Rephase::Original, Rephase::Best, Rephase::Walk, Rephase::Inverted];
const REPHASE_CYCLE_NO_WALK: [Rephase; 4] = [Rephase::Best, Rephase::Original, Rephase::Best, Rephase::Inverted];

/// Cap on the stable-mode restart interval in conflicts (Kissat's `reluctantlim`).
const RELUCTANT_LIMIT: u64 = 1 << 20;

/// Kissat's bias-corrected exponential average (`smooth.c`).
#[derive(Copy, Clone)]
struct RestartAverage {
    biased: f64,
    exp: f64,
    value: f64,
}

impl Default for RestartAverage {
    fn default() -> Self {
        Self { biased: 0.0, exp: 1.0, value: 0.0 }
    }
}

impl RestartAverage {
    fn update(&mut self, sample: f64, alpha: f64) {
        self.biased += alpha * (sample - self.biased);
        let next = self.exp * (1.0 - alpha);
        if self.exp != 0.0 && next != self.exp {
            self.exp = next;
            self.value = self.biased / (1.0 - next);
        } else {
            self.exp = 0.0;
            self.value = self.biased;
        }
    }
}

type LearnFn = dyn Fn(&[Lit]) + Send + Sync;
type LearnCallback = (usize, Arc<LearnFn>);

pub struct Solver {
    config: Config,
    ok: bool,
    // Nested insertions restoring eliminated variables share this allowance.
    insertion_budget: Option<lucky::LuckyBudget>,
    insertion_stop: Option<LoadStop>,
    /// None while external and internal variable indices coincide.
    external_to_internal: Option<Vec<u32>>,
    external_vars: u32,

    // Per literal.
    vals: Vec<i8>,
    watches: Vec<Vec<Watch>>,
    /// Lists containing watches of clauses deleted since the last cleanup.
    dirty_watches: Vec<usize>,
    representatives: Vec<Lit>,
    eliminated: Vec<bool>,
    extension: Vec<Option<eliminate::Elimination>>,
    elimination_index: Vec<usize>,

    // Per variable.
    level: Vec<u32>,
    reason: Vec<ClauseRef>,
    activity: Vec<f64>,
    phase: Vec<bool>,
    target: Vec<Option<bool>>,
    best: Vec<Option<bool>>,
    target_assigned: usize,
    best_assigned: usize,
    seen: Vec<bool>,
    heap: VarHeap,
    var_inc: f64,
    vmtf: Vmtf,
    bumped: Vec<usize>,
    bumped_mark: Vec<bool>,
    reason_delay: u32,
    reason_delay_count: u32,
    decision_rate_biased: [f64; 2],
    decision_rate_exp: [f64; 2],
    decision_rate_saved: [u64; 2],

    trail: Vec<Lit>,
    trail_lim: Vec<usize>,
    qhead: usize,

    db: ClauseDb,
    learnts: Vec<ClauseRef>,
    recent_learnts: [ClauseRef; 4],
    learnt_marks: Vec<bool>,

    // Conflict analysis scratch.
    learnt: Vec<Lit>,
    analyze_stack: Vec<Lit>,
    analyze_clear: Vec<Lit>,
    shrink_seen: Vec<bool>,
    shrink_marks: Vec<Lit>,
    level_stamp: Vec<u64>,
    stamp: u64,

    assumptions: Vec<Lit>,
    failed: Vec<Lit>,
    /// External-variable projection of the last SAT model, fixed at solve time.
    model: Option<Vec<bool>>,

    // Restarts.
    conflicts_since_restart: u64,
    luby_index: u32,
    lbd_fast: f64,
    lbd_slow: f64,
    lbd_samples: u64,
    kissat_fast: [RestartAverage; 2],
    kissat_slow: [RestartAverage; 2],
    kissat_next_restart: u64,
    kissat_learned_glue: u32,

    // Search modes (stable/focused) and rephasing.
    stable: bool,
    /// Constant decision phase of the current focused interval (`Config::focused_phase_cycle`).
    forced_phase: Option<bool>,
    stable_luby_index: u32,
    /// Ticks at the start of the current mode phase.
    mode_start_ticks: u64,
    /// Tick budget of the current mode phase; 0 during the initial focused phase.
    mode_budget: u64,
    next_rephase: u64,
    /// Position in the rephase cycle; restarts at every incremental call.
    rephase_count: u64,
    /// Rephases over the solver's lifetime; spaces them.
    rephases: u64,
    /// Ticks at the end of the last walk; the next walk's budget is relative to the search since.
    last_walk_ticks: u64,

    // Learnt clause reduction and root simplification.
    next_reduce: u64,
    next_vivify: u64,
    vivify_interval: u64,
    last_vivify_search_ticks: u64,
    next_probe: u64,
    probe_interval: u64,
    last_probe_search_ticks: u64,
    probe_cursor: usize,
    vivify_candidates: Vec<ClauseRef>,
    vivify_clause: Vec<Lit>,
    reduce_interval: u64,
    simplified_trail_len: usize,
    /// Search ticks before the search loop may scan the arena for root-satisfied clauses again.
    next_simplify_ticks: u64,
    subsume_dirty: bool,
    subsume_trail_len: usize,
    last_subsume_ticks: u64,
    /// Position in the size-ordered irredundant candidate sequence.
    subsume_cursor: usize,
    next_inprocess: u64,
    inprocess_count: u64,
    next_substitute: u64,
    substitute_count: u64,
    next_sweep: u64,
    sweep_interval: u64,
    last_sweep_search_ticks: u64,
    sweep_pending: sweep::SweepQueue,
    sweep_completed: u32,
    sweep_delay: u32,
    sweep_delay_remaining: u32,

    next_eliminate: u64,
    last_eliminate_search_ticks: u64,

    proof: Option<ProofWriter>,
    /// Root-trail prefix whose literals have been written to the proof as units.
    proof_units: usize,

    stats: Stats,
    terminate: Option<Arc<AtomicBool>>,
    deadline: Option<Instant>,
    conflict_limit: Option<u64>,
    work_limit: Option<u64>,
    /// Decision points visited in the current `solve` call; the clock is read every 64th.
    limit_polls: u64,
    /// State of Kissat-style random decision sequences.
    randec_rng: u64,
    randec_remaining: u64,
    randec_next: u64,
    rng: u64,
    terminate_callback: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    callback_latch: Option<Arc<AtomicBool>>,
    learn_callback: Option<LearnCallback>,
}

impl Default for Solver {
    fn default() -> Solver {
        Solver::new(Config::default())
    }
}

impl Solver {
    /// # Panics
    /// If `config` is invalid (see [`Config::validate`]).
    pub fn new(config: Config) -> Solver {
        if let Err(problem) = config.validate() {
            panic!("invalid solver configuration: {problem}");
        }
        let next_reduce = if config.reduce_sqrt_interval { config.reduce_base } else { config.reduce_first };
        let randec_rng = config.seed;
        let rng = config.seed ^ 0x9e37_79b9_7f4a_7c15;
        let next_vivify = config.vivify_int;
        let next_probe = config.probe_int;
        let stable = matches!(config.mode, ModePolicy::Stable);
        let next_rephase = config.rephase_int;
        let next_inprocess = config.inprocess_int;
        let next_eliminate = config.eliminate_int;
        let saved_positions = config.watch_saved_position;
        let next_sweep = config.sweep_int;
        Solver {
            config,
            ok: true,
            insertion_budget: None,
            insertion_stop: None,
            external_to_internal: None,
            external_vars: 0,
            vals: Vec::new(),
            watches: Vec::new(),
            dirty_watches: Vec::new(),
            representatives: Vec::new(),
            eliminated: Vec::new(),
            extension: Vec::new(),
            elimination_index: Vec::new(),
            level: Vec::new(),
            reason: Vec::new(),
            activity: Vec::new(),
            phase: Vec::new(),
            target: Vec::new(),
            best: Vec::new(),
            target_assigned: 0,
            best_assigned: 0,
            seen: Vec::new(),
            heap: VarHeap::default(),
            var_inc: 1.0,
            vmtf: Vmtf::default(),
            bumped: Vec::new(),
            bumped_mark: Vec::new(),
            reason_delay: 0,
            reason_delay_count: 0,
            decision_rate_biased: [0.0; 2],
            decision_rate_exp: [1.0; 2],
            decision_rate_saved: [0; 2],
            trail: Vec::new(),
            trail_lim: Vec::new(),
            qhead: 0,
            db: ClauseDb::new(saved_positions),
            learnts: Vec::new(),
            recent_learnts: [ClauseRef::NONE; 4],
            learnt_marks: Vec::new(),
            learnt: Vec::new(),
            analyze_stack: Vec::new(),
            analyze_clear: Vec::new(),
            shrink_seen: Vec::new(),
            shrink_marks: Vec::new(),
            level_stamp: vec![0],
            stamp: 0,
            assumptions: Vec::new(),
            failed: Vec::new(),
            model: None,
            conflicts_since_restart: 0,
            luby_index: 0,
            lbd_fast: 0.0,
            lbd_slow: 0.0,
            lbd_samples: 0,
            kissat_fast: [RestartAverage::default(); 2],
            kissat_slow: [RestartAverage::default(); 2],
            kissat_next_restart: 1,
            kissat_learned_glue: 0,
            stable,
            forced_phase: None,
            stable_luby_index: 0,
            mode_start_ticks: 0,
            mode_budget: 0,
            next_rephase,
            next_vivify,
            vivify_interval: next_vivify,
            last_vivify_search_ticks: 0,
            next_probe,
            probe_interval: next_probe,
            last_probe_search_ticks: 0,
            probe_cursor: 0,
            vivify_candidates: Vec::new(),
            vivify_clause: Vec::new(),
            rephase_count: 0,
            rephases: 0,
            last_walk_ticks: 0,
            next_reduce,
            reduce_interval: next_reduce,
            simplified_trail_len: 0,
            next_simplify_ticks: 0,
            subsume_dirty: false,
            subsume_trail_len: 0,
            last_subsume_ticks: 0,
            subsume_cursor: 0,
            next_inprocess,
            inprocess_count: 0,
            next_substitute: next_inprocess,
            substitute_count: 0,
            next_sweep,
            sweep_interval: next_sweep,
            last_sweep_search_ticks: 0,
            sweep_pending: sweep::SweepQueue::default(),
            sweep_completed: 0,
            sweep_delay: 0,
            sweep_delay_remaining: 0,
            next_eliminate,
            last_eliminate_search_ticks: 0,
            proof: None,
            proof_units: 0,
            stats: Stats::default(),
            terminate: None,
            deadline: None,
            conflict_limit: None,
            work_limit: None,
            randec_rng,
            randec_remaining: 0,
            randec_next: 500,
            limit_polls: 0,
            rng,
            terminate_callback: None,
            callback_latch: None,
            learn_callback: None,
        }
    }

    /// Writes a DRAT proof of every derived clause to `out`.
    ///
    /// Must be called before any clause is added. The proof refers to the
    /// clauses exactly as passed to [`Solver::add_clause`]; it certifies
    /// unsatisfiability of a single non-assumption `solve`, not of an
    /// incremental session.
    /// Restoring eliminated clauses in a later incremental session is outside
    /// this proof contract.
    pub fn set_proof(&mut self, out: Box<dyn Write + Send>, format: ProofFormat) {
        assert!(self.db.refs().next().is_none() && self.trail.is_empty() && self.ok, "set_proof after adding clauses");
        self.proof = Some(ProofWriter::new(out, format));
    }

    /// Flushes the proof; returns the first I/O error encountered while writing it.
    pub fn finish_proof(&mut self) -> std::io::Result<()> {
        match &mut self.proof {
            None => Ok(()),
            Some(p) => {
                p.flush();
                match p.error() {
                    None => Ok(()),
                    Some(e) => Err(std::io::Error::new(e.kind(), e.to_string())),
                }
            }
        }
    }

    /// Cooperative interruption: `solve` returns `Unknown` soon after the flag is set.
    pub fn set_terminate_flag(&mut self, flag: Arc<AtomicBool>) {
        self.terminate = Some(flag);
    }

    /// Sets a cooperative interruption callback, polled alongside the termination flag.
    pub fn set_terminate_callback(&mut self, callback: Option<Arc<dyn Fn() -> bool + Send + Sync>>) {
        self.callback_latch = callback.as_ref().map(|_| Arc::new(AtomicBool::new(false)));
        self.terminate_callback = callback.map(|callback| {
            let latch = self.callback_latch.as_ref().unwrap().clone();
            Arc::new(move || {
                if latch.load(Ordering::Relaxed) {
                    return true;
                }
                if callback() {
                    latch.store(true, Ordering::Relaxed);
                    return true;
                }
                false
            }) as Arc<dyn Fn() -> bool + Send + Sync>
        });
    }

    /// Exports learned clauses over external variables, omitting internal extensions.
    pub fn set_learn_callback(&mut self, callback: Option<LearnCallback>) {
        self.learn_callback = callback;
    }

    fn callback_terminated(&self) -> bool {
        self.terminate_callback.as_ref().is_some_and(|callback| callback())
    }

    pub fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.deadline = deadline;
    }

    /// Limit on conflicts per `solve` call.
    pub fn set_conflict_limit(&mut self, limit: Option<u64>) {
        self.conflict_limit = limit;
    }

    /// Limit on cumulative work, including work performed before this solve.
    pub fn set_tick_limit(&mut self, limit: Option<u64>) {
        self.work_limit = limit;
    }

    pub(crate) fn work_limit_reached(&self) -> bool {
        self.work_limit.is_some_and(|limit| self.stats.work_ticks() >= limit)
            || self.callback_latch.as_ref().is_some_and(|latch| latch.load(Ordering::Relaxed))
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.work_limit_reached()
            || self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
            || self.callback_terminated()
            || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    /// Number of user-visible variables (excluding internal extension variables).
    pub fn num_vars(&self) -> u32 {
        self.external_vars
    }

    fn internal_num_vars(&self) -> u32 {
        self.level.len() as u32
    }

    /// Makes user variables `0..num_vars` available.
    pub fn ensure_vars(&mut self, num_vars: u32) {
        if num_vars <= self.external_vars {
            return;
        }
        if let Some(map) = &mut self.external_to_internal {
            let start = self.level.len() as u32;
            let count = num_vars - self.external_vars;
            map.extend(start..start + count);
            self.external_vars = num_vars;
            self.ensure_internal_vars(start + count);
        } else {
            self.external_vars = num_vars;
            self.ensure_internal_vars(num_vars);
        }
    }

    fn ensure_internal_vars(&mut self, num_vars: u32) {
        let old = self.level.len();
        let n = num_vars as usize;
        if n <= old {
            return;
        }
        self.vals.resize(2 * n, 0);
        self.watches.resize_with(2 * n, Vec::new);
        if self.config.eager_subsume || self.config.binary_minimize {
            self.learnt_marks.resize(2 * n, false);
        }
        self.representatives.extend((2 * old..2 * n).map(|code| Lit::from_code(code as u32)));
        self.eliminated.resize(n, false);
        self.elimination_index.resize(n, usize::MAX);
        self.level.resize(n, 0);
        self.reason.resize(n, ClauseRef::NONE);
        self.activity.resize(n, 0.0);
        self.phase.resize(n, self.config.initial_phase);
        self.target.resize(n, None);
        self.best.resize(n, None);
        self.seen.resize(n, false);
        if self.config.focused_vmtf {
            self.vmtf.grow(n);
        }
        if self.config.focused_vmtf || self.config.bump_reasons {
            self.bumped_mark.resize(n, false);
        }
        if self.level_stamp.len() < n + 1 {
            self.level_stamp.resize(n + 1, 0);
        }
        self.heap.grow(n);
        for v in old..n {
            self.heap.insert(v as u32, &self.activity);
        }
    }

    fn internal_lit(&self, lit: Lit) -> Lit {
        match &self.external_to_internal {
            None => lit,
            Some(map) => Lit::from_code(2 * map[lit.var().index()] + u32::from(lit.is_negative())),
        }
    }

    pub fn new_var(&mut self) -> Var {
        let v = self.num_vars();
        self.ensure_vars(v + 1);
        Var::from_index(v)
    }

    pub fn add_cnf(&mut self, cnf: &Cnf) -> bool {
        if !self.ok {
            return false;
        }
        self.ensure_vars(cnf.num_vars());
        for clause in cnf.clauses() {
            self.add_clause(clause);
        }
        self.ok
    }

    /// Load a CNF into a fresh solver, charging one tick per new variable
    /// before allocation. Poll before growth, between clauses and within root
    /// propagation. A stop consumes the solver: an interrupted watch list cannot
    /// be resumed, and any proof output must be discarded. A root conflict is
    /// a successful load.
    pub fn load_cnf_bounded(mut self, cnf: &Cnf) -> Result<Self, LoadStop> {
        assert!(
            self.ok
                && self.insertion_stop.is_none()
                && self.external_vars == 0
                && self.stats.solves == 0
                && self.stats.work_ticks() == 0
        );
        let mut budget = lucky::LuckyBudget::new(&self, self.work_limit.unwrap_or(u64::MAX));
        for clause in cnf.clauses() {
            budget.reserve(insertion_ticks(clause))?;
            if let Some(max) = clause.iter().map(|lit| lit.var().index() as u32 + 1).max()
                && max > self.external_vars
            {
                budget.reserve(u64::from(max - self.external_vars))?;
                self.ensure_vars(max);
            }
            if self.insert_clause(clause) {
                self.propagate_insertion(&mut budget)?;
            }
            if !self.ok {
                break;
            }
        }
        if self.ok {
            // The declared range may extend past every literal, even in an empty CNF.
            budget.reserve(u64::from(cnf.num_vars() - self.external_vars))?;
            self.ensure_vars(cnf.num_vars());
        }
        // Carry variable initialization and watch-list moves, but not the
        // insertion and propagation ticks already counted by the solver.
        let extra = budget.spent() - self.stats.work_ticks();
        self.stats.work_extra += extra;
        Ok(self)
    }

    fn propagate_insertion(&mut self, budget: &mut lucky::LuckyBudget) -> Result<(), LoadStop> {
        let result = if self.config.retain_satisfied_watch {
            self.propagate_limited::<true>(budget)
        } else {
            self.propagate_limited::<false>(budget)
        };
        if result.map_err(|stop| budget.load_stop(stop))?.is_some() {
            self.mark_unsat();
        }
        Ok(())
    }

    /// Like `add_clause`, with a relative allowance for insertion and root
    /// propagation, independent of the search limit. On interruption watches
    /// may be incomplete: read statistics and discard the solver and proof.
    /// A root conflict is a successful insertion returning `Ok(false)`.
    pub fn add_clause_bounded(&mut self, lits: &[Lit], ticks: u64) -> Result<bool, LoadStop> {
        let before = self.stats.work_ticks();
        self.insertion_budget = Some(lucky::LuckyBudget::new(self, ticks));
        let ok = self.add_clause(lits);
        let spent = self.insertion_budget.take().unwrap().spent();
        // Include pending watch scans on interruption, without recharging
        // propagation or insertion ticks already published by the solver.
        self.stats.work_extra += spent - (self.stats.work_ticks() - before);
        if let Some(stop) = self.insertion_stop {
            self.model = None;
            self.failed.clear();
            return Err(stop);
        }
        Ok(ok)
    }

    /// Adds a permanent clause. Returns `false` once the formula is known unsatisfiable.
    ///
    /// Duplicate literals are removed, tautologies ignored, and literals false
    /// at the root level dropped.
    pub fn add_clause(&mut self, lits: &[Lit]) -> bool {
        assert!(self.insertion_stop.is_none(), "discard the interrupted solver");
        if !self.ok {
            return false;
        }
        // Reserve before scanning or remapping so oversized external clauses
        // cannot bypass the insertion budget before entering `insert_clause`.
        if let Some(budget) = &mut self.insertion_budget
            && let Err(stop) = budget.reserve(insertion_ticks(lits))
        {
            self.insertion_stop = Some(stop);
            return false;
        }
        if let Some(max) = lits.iter().map(|l| l.var().index() as u32 + 1).max() {
            if max > self.external_vars
                && let Some(budget) = &mut self.insertion_budget
                && let Err(stop) = budget.reserve(u64::from(max - self.external_vars))
            {
                self.insertion_stop = Some(stop);
                return false;
            }
            self.ensure_vars(max);
        }
        if self.external_to_internal.is_some() {
            let mapped: Vec<_> = lits.iter().map(|&lit| self.internal_lit(lit)).collect();
            self.add_internal_clause_inner(&mapped, false)
        } else {
            self.add_internal_clause_inner(lits, false)
        }
    }

    fn add_internal_clause(&mut self, lits: &[Lit]) -> bool {
        self.add_internal_clause_inner(lits, true)
    }

    fn add_internal_clause_inner(&mut self, lits: &[Lit], reserve: bool) -> bool {
        if reserve
            && let Some(budget) = &mut self.insertion_budget
            && let Err(stop) = budget.reserve(insertion_ticks(lits))
        {
            self.insertion_stop = Some(stop);
            return false;
        }
        if self.insert_clause(lits) {
            if let Some(mut budget) = self.insertion_budget.take() {
                self.insertion_stop = self.propagate_insertion(&mut budget).err();
                self.insertion_budget = Some(budget);
            } else if self.propagate().is_some() {
                self.mark_unsat();
            }
        }
        self.ok && self.insertion_stop.is_none()
    }

    /// True exactly when insertion enqueued a root unit to propagate.
    /// The caller selects the propagation policy; `ok` carries conflicts.
    fn insert_clause(&mut self, lits: &[Lit]) -> bool {
        debug_assert_eq!(self.decision_level(), 0, "add_clause only between solves");
        if !self.ok {
            return false;
        }
        self.stats.work_extra = self.stats.work_extra.saturating_add(insertion_ticks(lits));
        self.restore_literals(lits);
        if !self.ok || self.insertion_stop.is_some() {
            return false;
        }
        let mapped = lits.iter().any(|lit| self.representatives[lit.code()] != *lit);
        let mut clause: Vec<_> = lits.iter().map(|lit| self.representatives[lit.code()]).collect();
        clause.sort_unstable();
        clause.dedup();
        // Sorting puts `x` and `-x` next to each other.
        if clause.windows(2).any(|w| w[0].var() == w[1].var()) {
            return false;
        }
        if clause.iter().any(|&l| self.value(l) > 0) {
            return false;
        }
        clause.retain(|&l| self.value(l) == 0);
        // Root shortening and representative substitution produce RUP clauses.
        // An empty result is logged once by `mark_unsat`.
        if !clause.is_empty()
            && (mapped || clause.len() != lits.len())
            && let Some(p) = &mut self.proof
        {
            p.add(&clause);
        }
        match clause.len() {
            0 => self.mark_unsat(),
            1 => {
                self.assign(clause[0], ClauseRef::NONE);
                return true;
            }
            _ => {
                let cref = self.db.alloc(&clause, false, 0);
                self.subsume_dirty = true;
                self.attach(cref);
            }
        }
        false
    }

    /// Runs enabled root preprocessing without entering search.
    ///
    /// Returns a definite UNSAT or an interruption; `None` means preprocessing
    /// completed without deciding satisfiability.
    pub fn preprocess(&mut self) -> Option<Status> {
        if self.insertion_stop.is_some() {
            return Some(Status::Unknown);
        }
        if let Some(latch) = &self.callback_latch {
            latch.store(false, Ordering::Relaxed);
        }
        self.preprocess_with_assumptions(&[])
    }

    fn preprocess_with_assumptions(&mut self, assumptions: &[Lit]) -> Option<Status> {
        debug_assert_eq!(self.decision_level(), 0);
        self.model = None;
        self.failed.clear();
        if !self.ok {
            return Some(Status::Unsat);
        }
        if self.propagate().is_some() {
            self.mark_unsat();
            return Some(Status::Unsat);
        }
        self.limit_polls = 0;
        if self.limit_reached(self.stats.conflicts, true) {
            return Some(Status::Unknown);
        }
        if self.config.subsume && (self.subsume_dirty || self.trail.len() != self.subsume_trail_len) {
            self.try_simplify_round();
            if !self.ok {
                return Some(Status::Unsat);
            }
        }
        if self.work_limit_reached() {
            return Some(Status::Unknown);
        }
        if self.config.probe && self.stats.probe_rounds == 0 {
            self.probe();
            if !self.ok {
                return Some(Status::Unsat);
            }
        }
        if self.work_limit_reached() {
            return Some(Status::Unknown);
        }
        if (self.config.congruence || self.config.cut_sweep != CutSweep::Off) && self.stats.congruence_rounds == 0 {
            self.congruence();
            if !self.ok {
                return Some(Status::Unsat);
            }
        }
        if self.work_limit_reached() {
            return Some(Status::Unknown);
        }
        if self.config.substitute && self.stats.substitute_rounds == 0 {
            self.substitute();
            if !self.ok {
                return Some(Status::Unsat);
            }
        }
        if self.work_limit_reached() {
            return Some(Status::Unknown);
        }
        if self.config.sweep && self.stats.sweep_rounds == 0 {
            self.sweep();
            if !self.ok {
                return Some(Status::Unsat);
            }
        }
        if self.work_limit_reached() {
            return Some(Status::Unknown);
        }
        if self.config.factor && self.stats.factor_ticks == 0 {
            self.factor();
        }
        if self.work_limit_reached() {
            return Some(Status::Unknown);
        }
        self.assumptions = assumptions.iter().map(|lit| self.representatives[lit.code()]).collect();
        if self.config.eliminate && self.stats.eliminate_rounds == 0 {
            self.eliminate();
            if !self.ok {
                self.assumptions.clear();
                return Some(Status::Unsat);
            }
        }
        if self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
            || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
            || self.work_limit_reached()
            || self.callback_terminated()
        {
            return Some(Status::Unknown);
        }
        None
    }

    /// Exports the current root formula, preserving variable numbers. The
    /// resulting CNF is equisatisfiable, but models of eliminated variables
    /// require this solver's representative mapping to reconstruct.
    pub fn simplified_cnf(&self) -> Cnf {
        assert!(self.insertion_stop.is_none(), "discard the interrupted solver");
        debug_assert_eq!(self.decision_level(), 0);
        let mut cnf = Cnf::with_vars(self.internal_num_vars());
        let mut output_vars = vec![0; self.internal_num_vars() as usize];
        if let Some(map) = &self.external_to_internal {
            for (external, &internal) in map.iter().enumerate() {
                output_vars[internal as usize] = external as u32;
            }
            let mut next = self.external_vars;
            let mut is_external = vec![false; output_vars.len()];
            for &internal in map {
                is_external[internal as usize] = true;
            }
            for (internal, external) in output_vars.iter_mut().enumerate() {
                if !is_external[internal] {
                    *external = next;
                    next += 1;
                }
            }
        } else {
            for (v, out) in output_vars.iter_mut().enumerate() {
                *out = v as u32;
            }
        }
        let output_lit = |lit: Lit| Lit::from_code(2 * output_vars[lit.var().index()] + u32::from(lit.is_negative()));
        if !self.ok {
            cnf.add_clause(&[]);
            return cnf;
        }
        for &lit in &self.trail {
            cnf.add_clause(&[output_lit(lit)]);
        }
        for cref in self.db.refs() {
            if self.db.is_deleted(cref) || self.db.is_learnt(cref) {
                continue;
            }
            let clause = self.db.lits(cref);
            if clause.iter().any(|&lit| self.value(lit) > 0) {
                continue;
            }
            let remaining: Vec<_> =
                clause.iter().copied().filter(|&lit| self.value(lit) == 0).map(output_lit).collect();
            cnf.add_clause(&remaining);
        }
        cnf
    }

    fn failed_needs_remap(&self) -> bool {
        self.external_to_internal.is_some() || self.stats.substituted_vars > 0
    }

    pub fn solve(&mut self) -> Status {
        self.solve_with_assumptions(&[])
    }

    /// Solves under temporary `assumptions` (IPASIR semantics: they hold for this call only).
    pub fn solve_with_assumptions(&mut self, assumptions: &[Lit]) -> Status {
        if self.insertion_stop.is_some() {
            return Status::Unknown;
        }
        if let Some(latch) = &self.callback_latch {
            latch.store(false, Ordering::Relaxed);
        }
        debug_assert_eq!(self.decision_level(), 0);
        self.stats.solves += 1;
        if self.stats.solves > 1 {
            // CaDiCaL 3.1.0 restarts the rephase schedule one interval after the start of
            // every solve and keeps the phases (rephase.cpp, internal.cpp). Rephasing early in a
            // short query would overwrite the phases the previous query left
            // (docs/experiments/2026-11-24-IncrPhase.md, variant V2).
            self.rephase_count = 0;
            self.next_rephase = self.stats.conflicts.saturating_add(self.config.rephase_int);
        }
        self.model = None;
        self.failed.clear();
        if let Some(max) = assumptions.iter().map(|l| l.var().index() as u32 + 1).max() {
            self.ensure_vars(max);
        }
        if !self.ok {
            return Status::Unsat;
        }
        let internal_assumptions: Vec<_> = assumptions.iter().map(|&lit| self.internal_lit(lit)).collect();
        // Eliminated variables in the assumptions come back before any search.
        self.restore_literals(&internal_assumptions);
        if self.config.lucky
            && assumptions.is_empty()
            && self.work_limit.is_none()
            && self.qhead == self.trail.len()
            && self.stats.eliminated_vars == self.stats.eliminate_restored
            && !self.limit_reached(self.stats.conflicts, true)
            && self.try_lucky()
        {
            if let Some(p) = &mut self.proof {
                p.flush();
            }
            return Status::Sat;
        }
        if self.callback_latch.as_ref().is_some_and(|latch| latch.load(Ordering::Relaxed)) {
            return Status::Unknown;
        }
        // Root preprocessing runs once and can cost far more than a query whose
        // assumptions unit propagation alone refutes (an activation literal that guards
        // a contradiction): try that first (it polls the limits itself).
        let probe = if !internal_assumptions.is_empty() && self.root_preprocessing_pending() {
            self.probe_assumptions(&internal_assumptions)
        } else {
            Probe::Open
        };
        let status = match probe {
            Probe::Refuted => Status::Unsat,
            // A stop the probe observed stands even if the flag is cleared again.
            Probe::Stopped => {
                self.stats.learnt_live = self.learnts.iter().filter(|&&c| !self.db.is_deleted(c)).count() as u64;
                return Status::Unknown;
            }
            Probe::Open => {
                if let Some(status) = self.preprocess_with_assumptions(&internal_assumptions) {
                    self.stats.learnt_live = self.learnts.iter().filter(|&&c| !self.db.is_deleted(c)).count() as u64;
                    self.assumptions.clear();
                    return status;
                }
                let start_conflicts = self.stats.conflicts;
                loop {
                    match self.search(start_conflicts) {
                        Episode::Restart => continue,
                        Episode::Done(status) => break status,
                    }
                }
            }
        };
        self.stats.learnt_live = self.learnts.iter().filter(|&&c| !self.db.is_deleted(c)).count() as u64;
        self.cancel_until(0);
        if status == Status::Unsat && !self.failed.is_empty() && self.failed_needs_remap() {
            let mut failed = vec![false; self.vals.len()];
            for lit in self.failed.drain(..) {
                failed[lit.code()] = true;
            }
            self.failed.extend(assumptions.iter().zip(&internal_assumptions).filter_map(|(&external, &internal)| {
                failed[self.representatives[internal.code()].code()].then_some(external)
            }));
        }
        self.assumptions.clear();
        if let Some(p) = &mut self.proof {
            p.flush();
        }
        status
    }

    /// Whether some one-time root preprocessing step has yet to run.
    fn root_preprocessing_pending(&self) -> bool {
        let c = &self.config;
        let s = &self.stats;
        (c.probe && s.probe_rounds == 0)
            || ((c.congruence || c.cut_sweep != CutSweep::Off) && s.congruence_rounds == 0)
            || (c.substitute && s.substitute_rounds == 0)
            || (c.sweep && s.sweep_rounds == 0)
            || (c.factor && s.factor_ticks == 0)
            || (c.eliminate && s.eliminate_rounds == 0)
    }

    /// Decides `assumptions` in order (one level each, as search does) with unit
    /// propagation only. On a falsified assumption or a conflict, `failed` holds the
    /// assumptions involved ([`Probe::Refuted`]); the trail always returns to the root.
    /// A conflict at the root makes the formula unsatisfiable (empty `failed`). Limits
    /// are polled before each assumption and before a refutation is accepted: once one
    /// is reached the probe stops ([`Probe::Stopped`]), whatever a later poll would say.
    fn probe_assumptions(&mut self, assumptions: &[Lit]) -> Probe {
        if self.propagate().is_some() {
            self.mark_unsat();
            return Probe::Refuted;
        }
        let mut outcome = Probe::Open;
        for &lit in assumptions {
            if self.limit_reached(self.stats.conflicts, true) {
                outcome = Probe::Stopped;
                break;
            }
            let a = self.representatives[lit.code()];
            match self.value(a) {
                1 => {
                    self.new_decision_level();
                    continue;
                }
                -1 => {
                    self.analyze_final(!a);
                    outcome = Probe::Refuted;
                    break;
                }
                _ => {}
            }
            self.new_decision_level();
            self.assign(a, ClauseRef::NONE);
            if let Some(confl) = self.propagate() {
                outcome = if self.limit_reached(self.stats.conflicts, true) {
                    Probe::Stopped
                } else {
                    self.analyze_conflict_final(confl);
                    Probe::Refuted
                };
                break;
            }
        }
        self.cancel_until(0);
        outcome
    }

    /// Value of `lit` in the model of the last satisfiable `solve`.
    pub fn model_value(&self, lit: Lit) -> Option<bool> {
        self.model.as_ref()?.get(lit.var().index()).map(|&v| v != lit.is_negative())
    }

    /// The model of the last satisfiable `solve`, over variables known then.
    pub fn model(&self) -> Option<Model> {
        self.model.as_ref().map(|m| Model::from_values(m.iter().copied()))
    }

    /// Assumptions of the last unsatisfiable `solve` that suffice for unsatisfiability.
    ///
    /// Empty if the formula is unsatisfiable without assumptions. Not necessarily minimal.
    pub fn failed_assumptions(&self) -> &[Lit] {
        &self.failed
    }

    // ------------------------------------------------------------------
    // Assignment and trail

    #[inline]
    fn value(&self, lit: Lit) -> i8 {
        self.vals[lit.code()]
    }

    #[inline]
    fn decision_level(&self) -> u32 {
        self.trail_lim.len() as u32
    }

    #[inline]
    fn assign(&mut self, lit: Lit, reason: ClauseRef) {
        debug_assert_eq!(self.value(lit), 0);
        let v = lit.var().index();
        self.vals[lit.code()] = 1;
        self.vals[(!lit).code()] = -1;
        self.level[v] = self.decision_level();
        self.reason[v] = reason;
        self.trail.push(lit);
    }

    fn new_decision_level(&mut self) {
        self.trail_lim.push(self.trail.len());
        // Already-true assumptions open empty levels, so the level count can exceed
        // the variable count; LBD stamps are indexed by level.
        if self.level_stamp.len() <= self.trail_lim.len() {
            self.level_stamp.push(0);
        }
    }

    fn cancel_until(&mut self, level: u32) {
        if self.decision_level() <= level {
            return;
        }
        let lim = self.trail_lim[level as usize];
        for i in (lim..self.trail.len()).rev() {
            let lit = self.trail[i];
            let v = lit.var().index();
            self.vals[lit.code()] = 0;
            self.vals[(!lit).code()] = 0;
            self.reason[v] = ClauseRef::NONE;
            self.phase[v] = lit.is_positive();
            if self.config.focused_vmtf {
                self.vmtf.unassign(v);
            }
            if !self.heap.contains(v as u32) {
                self.heap.insert(v as u32, &self.activity);
            }
        }
        self.trail.truncate(lim);
        self.trail_lim.truncate(level as usize);
        self.qhead = lim;
    }

    fn mark_unsat(&mut self) {
        if self.ok {
            self.ok = false;
            if let Some(p) = &mut self.proof {
                p.add(&[]);
            }
        }
    }

    fn attach(&mut self, cref: ClauseRef) {
        let lits = self.db.lits(cref);
        let (a, b) = (lits[0], lits[1]);
        if lits.len() == 2 {
            self.watches[a.code()].push(Watch::binary(b, cref));
            self.watches[b.code()].push(Watch::binary(a, cref));
        } else {
            self.watches[a.code()].push(Watch::long(b, cref));
            self.watches[b.code()].push(Watch::long(a, cref));
        }
    }

    // ------------------------------------------------------------------
    // Propagation

    /// Unit propagation over the queue; returns a falsified clause on conflict.
    ///
    /// A long watch names a clause of at least three literals; its saved scan
    /// position is in `2..len`. Splitting off the first two leaves the scan
    /// positions within the remaining slice.
    fn propagate(&mut self) -> Option<ClauseRef> {
        // The unlimited specialization has neither a budget nor an error path.
        let unlimited = |_| Ok::<(), std::convert::Infallible>(());
        let Ok(conflict) = if self.config.retain_satisfied_watch {
            self.propagate_inner::<false, true, false, _>(unlimited)
        } else {
            self.propagate_inner::<false, false, false, _>(unlimited)
        };
        conflict
    }

    /// An interruption can leave watches incomplete. Restore the snapshot
    /// or discard the solver; only `Ok(Some(_))` is a conflict.
    fn propagate_limited<const RETAIN: bool>(
        &mut self,
        budget: &mut lucky::LuckyBudget,
    ) -> Result<Option<ClauseRef>, lucky::PropagationStop> {
        self.propagate_inner::<true, RETAIN, false, _>(|amount| budget.spend(amount))
    }

    fn propagate_online(&mut self) -> Result<Option<ClauseRef>, lucky::PropagationStop> {
        let before = self.stats.work_ticks();
        let mut budget = lucky::LuckyBudget::new(self, self.work_limit.unwrap().saturating_sub(before));
        let spend = |amount| budget.spend(amount);
        let result = if self.config.retain_satisfied_watch {
            self.propagate_inner::<true, true, true, _>(spend)
        } else {
            self.propagate_inner::<true, false, true, _>(spend)
        };
        // Include watch-list growth and partially scanned clauses without
        // charging ticks already published by the ordinary counters twice.
        self.stats.work_extra += budget.spent() - (self.stats.work_ticks() - before);
        result
    }

    fn propagate_inner<const LIMITED: bool, const RETAIN: bool, const RESUME: bool, Stop>(
        &mut self,
        mut spend: impl FnMut(u64) -> Result<(), Stop>,
    ) -> Result<Option<ClauseRef>, Stop> {
        let mut conflict = None;
        while self.qhead < self.trail.len() {
            if LIMITED {
                spend(1)?;
            }
            let p = self.trail[self.qhead];
            self.qhead += 1;
            self.stats.propagations += 1;
            self.stats.ticks += 1;
            let false_lit = !p;
            let mut ws = std::mem::take(&mut self.watches[false_lit.code()]);
            let n = ws.len();
            let (mut i, mut j) = (0, 0);
            let mut interrupted = None;
            'next_watch: while i < n {
                // No debit after committing a watch move: on interruption
                // the current watch must still belong to the unread suffix.
                macro_rules! watch_spend {
                    ($cost:expr) => {
                        if LIMITED && let Err(stop) = spend($cost) {
                            if !RESUME {
                                return Err(stop);
                            }
                            i -= 1;
                            interrupted = Some(stop);
                            break 'next_watch;
                        }
                    };
                }
                i += 1;
                watch_spend!(1);
                let w = ws[i - 1];
                let blocker_value = self.vals[w.blocker.code()];
                if blocker_value > 0 {
                    ws[j] = w;
                    j += 1;
                    continue;
                }
                if w.is_binary() {
                    ws[j] = w;
                    j += 1;
                    if blocker_value < 0 {
                        conflict = Some(w.cref());
                        break;
                    }
                    self.assign(w.blocker, w.cref());
                    continue;
                }
                watch_spend!(1);
                let cref = w.cref();
                self.stats.ticks += 1;
                let saved = self.config.watch_saved_position && self.db.len(cref) >= SAVED_POSITION_MIN_LEN;
                let start = if saved { self.db.saved_position(cref) } else { 2 };
                let lits = self.db.lits_mut(cref);
                // Long watches refer only to clauses with at least three literals.
                let [first, second, rest @ ..] = lits else {
                    unreachable!("long watch on a short clause");
                };
                debug_assert!(!rest.is_empty());
                let swapped = *first == false_lit;
                if swapped {
                    std::mem::swap(first, second);
                }
                debug_assert_eq!(*second, false_lit);
                let other = *first;
                let kept = Watch::long(other, cref);
                if other != w.blocker && self.vals[other.code()] > 0 {
                    ws[j] = kept;
                    j += 1;
                    continue;
                }
                // The saved cursor is always in 2..clause length, or 2 when disabled.
                let (before, after) = rest.split_at_mut(start - 2);
                let rest_len = before.len() + after.len();
                // On the default path, move the replacement directly from the scan.
                // Break out only when the optional rule can safely keep the old pair.
                let can_retain = |lit: Lit, val: i8| {
                    RETAIN && val > 0 && self.level[lit.var().index()] <= self.level[p.var().index()]
                };
                let blocked = 'scan: {
                    for (offset, slot) in after.iter_mut().enumerate() {
                        watch_spend!(1);
                        let candidate = *slot;
                        let value = self.vals[candidate.code()];
                        if value >= 0 {
                            let next = if start + offset + 1 == rest_len + 2 { 2 } else { start + offset + 1 };
                            if can_retain(candidate, value) {
                                break 'scan Some((candidate, offset + 1, next));
                            }
                            let target = &mut self.watches[candidate.code()];
                            if LIMITED && target.len() == target.capacity() {
                                watch_spend!(target.len() as u64);
                            }
                            *second = candidate;
                            *slot = false_lit;
                            self.stats.watch_replacement_probes += (offset + 1) as u64;
                            if saved {
                                self.db.set_saved_position(cref, next);
                            }
                            target.push(kept);
                            continue 'next_watch;
                        }
                    }
                    for (offset, slot) in before.iter_mut().enumerate() {
                        watch_spend!(1);
                        let candidate = *slot;
                        let value = self.vals[candidate.code()];
                        if value >= 0 {
                            let probes = rest_len + offset + 3 - start;
                            if can_retain(candidate, value) {
                                break 'scan Some((candidate, probes, offset + 3));
                            }
                            let target = &mut self.watches[candidate.code()];
                            if LIMITED && target.len() == target.capacity() {
                                watch_spend!(target.len() as u64);
                            }
                            *second = candidate;
                            *slot = false_lit;
                            self.stats.watch_replacement_probes += probes as u64;
                            self.db.set_saved_position(cref, offset + 3);
                            target.push(kept);
                            continue 'next_watch;
                        }
                    }
                    None
                };
                if let Some((blocker, probes, next)) = blocked {
                    // Backtracking below the blocker's level also undoes the falsification.
                    if swapped {
                        std::mem::swap(first, second);
                    }
                    self.stats.watch_replacement_probes += probes as u64;
                    if saved {
                        self.db.set_saved_position(cref, next);
                    }
                    ws[j] = Watch::long(blocker, cref);
                    j += 1;
                    self.stats.retained_satisfied_watches += 1;
                    continue 'next_watch;
                }
                self.stats.watch_replacement_probes += rest_len as u64;
                ws[j] = kept;
                j += 1;
                if self.vals[other.code()] < 0 {
                    conflict = Some(cref);
                    break;
                }
                self.assign(other, cref);
            }
            // Each visited watch costs one unit, including the conflicting watch.
            // On interruption the limited caller has its own running count.
            self.stats.work_extra = self.stats.work_extra.saturating_add(i as u64);
            if conflict.is_some() || (RESUME && interrupted.is_some()) {
                if RESUME {
                    // Fill holes left by moved watches from the end. Work is
                    // bounded by visits, not the size of the untouched suffix.
                    let fill = (i - j).min(n - i);
                    ws.copy_within(n - fill.., j);
                } else {
                    if LIMITED {
                        spend((n - i) as u64)?;
                    }
                    ws.copy_within(i..n, j);
                }
                j += n - i;
            }
            ws.truncate(j);
            debug_assert!(self.watches[false_lit.code()].is_empty());
            self.watches[false_lit.code()] = ws;
            if RESUME && let Some(stop) = interrupted {
                self.qhead -= 1; // Replay this literal if it survives cancellation to root.
                return Err(stop);
            }
            if conflict.is_some() {
                self.qhead = self.trail.len();
                break;
            }
        }
        Ok(conflict)
    }

    // ------------------------------------------------------------------
    // Conflict analysis

    fn bump_var(v: usize, activity: &mut [f64], var_inc: &mut f64, heap: &mut VarHeap) {
        activity[v] += *var_inc;
        if activity[v] > 1e100 {
            for a in activity.iter_mut() {
                *a *= 1e-100;
            }
            *var_inc *= 1e-100;
        }
        heap.increased(v as u32, activity);
    }

    // Kissat analyze.c:130-212: one reason edge from each learnt literal,
    // abandoning additions when they exceed ten times the analyzed set.
    fn bump_analyzed(&mut self, learnt: &[Lit]) {
        let mode = usize::from(self.stable);
        if self.config.bump_reasons {
            let decisions = self.stats.decisions - self.decision_rate_saved[mode];
            self.decision_rate_saved[mode] = self.stats.decisions;
            self.decision_rate_biased[mode] += 0.00001 * (decisions as f64 - self.decision_rate_biased[mode]);
            self.decision_rate_exp[mode] *= 0.99999;
        }
        let rate = if self.decision_rate_exp[mode] == 1.0 {
            0.0
        } else {
            self.decision_rate_biased[mode] / (1.0 - self.decision_rate_exp[mode])
        };
        if self.config.bump_reasons {
            if self.reason_delay_count > 0 {
                self.reason_delay_count -= 1;
            } else if rate < 10.0 {
                let saved = self.bumped.len();
                let limit = saved.saturating_mul(10);
                for &lit in learnt {
                    let v = lit.var().index();
                    let reason = self.reason[v];
                    if reason.is_none() {
                        continue;
                    }
                    self.stats.work_extra = self.stats.work_extra.saturating_add(self.db.len(reason) as u64);
                    for &other in self.db.lits(reason) {
                        let u = other.var().index();
                        if u != v && self.level[u] > 0 && !self.bumped_mark[u] {
                            self.bumped_mark[u] = true;
                            self.bumped.push(u);
                            if self.bumped.len() > limit {
                                break;
                            }
                        }
                    }
                    if self.bumped.len() > limit {
                        break;
                    }
                }
                if self.bumped.len() > limit {
                    for v in self.bumped.drain(saved..) {
                        self.bumped_mark[v] = false;
                    }
                    self.reason_delay = self.reason_delay.saturating_add(1);
                } else {
                    self.reason_delay /= 2;
                }
                self.reason_delay_count = self.reason_delay;
            }
        }
        if self.config.focused_vmtf && !self.stable {
            self.bumped.sort_unstable_by_key(|&v| self.vmtf.stamp(v));
            for &v in &self.bumped {
                if !self.eliminated[v] && self.representatives[2 * v].var().index() == v {
                    self.vmtf.bump(v, self.vals[2 * v] == 0);
                }
            }
        } else {
            for &v in &self.bumped {
                Self::bump_var(v, &mut self.activity, &mut self.var_inc, &mut self.heap);
            }
        }
        for v in self.bumped.drain(..) {
            self.bumped_mark[v] = false;
        }
    }

    /// First-UIP analysis. Leaves the learnt clause in `self.learnt` with the
    /// asserting literal first and a highest-level other literal second;
    /// returns `(backjump_level, lbd)`.
    fn analyze(&mut self, mut confl: ClauseRef) -> (u32, u32) {
        let mut learnt = std::mem::take(&mut self.learnt);
        learnt.clear();
        learnt.push(Lit::from_code(0)); // asserting literal, set below
        let current = self.decision_level();
        let mut path_count = 0u32;
        let mut pivot: Option<Lit> = None;
        let mut index = self.trail.len();
        loop {
            debug_assert!(!confl.is_none());
            if self.db.is_learnt(confl) {
                // Glucose-style dynamic LBD: keep the smallest LBD seen in conflicts.
                if self.db.lbd(confl) > self.config.tier1 {
                    self.stamp += 1;
                    let lbd = count_levels(&self.level, &mut self.level_stamp, self.stamp, self.db.lits(confl));
                    if lbd < self.db.lbd(confl) {
                        self.db.set_lbd(confl, lbd);
                    }
                }
                let used = if self.config.reduce_kissat_used {
                    MAX_USED
                } else if self.db.lbd(confl) <= self.config.tier2 {
                    2
                } else {
                    1
                };
                self.db.set_used(confl, used);
            }
            self.stats.work_extra = self.stats.work_extra.saturating_add(self.db.len(confl) as u64 + 1);
            for &q in self.db.lits(confl) {
                if pivot.is_some_and(|p| p.var() == q.var()) {
                    continue;
                }
                let v = q.var().index();
                if !self.seen[v] && self.level[v] > 0 {
                    debug_assert!(self.vals[q.code()] < 0);
                    self.seen[v] = true;
                    if self.config.focused_vmtf || self.config.bump_reasons {
                        if !self.bumped_mark[v] {
                            self.bumped_mark[v] = true;
                            self.bumped.push(v);
                        }
                    } else {
                        Self::bump_var(v, &mut self.activity, &mut self.var_inc, &mut self.heap);
                    }
                    if self.level[v] >= current {
                        path_count += 1;
                    } else {
                        learnt.push(q);
                    }
                }
            }
            debug_assert!(path_count > 0, "conflict without a current-level literal");
            loop {
                index -= 1;
                if self.seen[self.trail[index].var().index()] {
                    break;
                }
            }
            let p = self.trail[index];
            let v = p.var().index();
            self.seen[v] = false;
            pivot = Some(p);
            confl = self.reason[v];
            path_count -= 1;
            if path_count == 0 {
                break;
            }
        }
        learnt[0] = !pivot.expect("UIP found");
        self.stats.learnt_literals_raw += learnt.len() as u64;
        if self.config.kissat_restarts {
            // Kissat records non-UIP levels during first-UIP deduction,
            // before minimization and shrinking (deduce.c:51-67, learn.c:193).
            self.stamp += 1;
            self.kissat_learned_glue = count_levels(&self.level, &mut self.level_stamp, self.stamp, &learnt[1..]);
        }

        // Every literal in learnt[1..] has `seen` set; minimisation may mark more.
        self.analyze_clear.clear();
        self.analyze_clear.extend_from_slice(&learnt[1..]);
        if self.config.shrink && learnt.len() > 2 {
            self.shrink_clause(&mut learnt);
        }
        debug_assert_eq!(self.level[learnt[0].var().index()], current);
        debug_assert!(learnt.iter().all(|&lit| self.value(lit) < 0));
        debug_assert!(learnt[1..].iter().all(|lit| self.level[lit.var().index()] < current));
        debug_assert!(self.shrink_marks.is_empty());
        self.stats.learnt_literals_shrunk += learnt.len() as u64;
        if self.config.minimize {
            let abstract_levels = learnt[1..].iter().fold(0u32, |acc, l| acc | self.abstract_level(l.var().index()));
            let mut kept = 1;
            for i in 1..learnt.len() {
                let lit = learnt[i];
                if self.reason[lit.var().index()].is_none() || !self.lit_redundant(lit, abstract_levels) {
                    learnt[kept] = lit;
                    kept += 1;
                }
            }
            learnt.truncate(kept);
        }
        if self.config.binary_minimize {
            self.minimize_with_binaries(&mut learnt);
        }
        if self.config.focused_vmtf || self.config.bump_reasons {
            self.bump_analyzed(&learnt);
        }
        for i in 0..self.analyze_clear.len() {
            let v = self.analyze_clear[i].var().index();
            self.seen[v] = false;
        }
        self.stats.learnt_literals += learnt.len() as u64;

        let backjump = if learnt.len() == 1 {
            0
        } else {
            let mut max_i = 1;
            for i in 2..learnt.len() {
                if self.level[learnt[i].var().index()] > self.level[learnt[max_i].var().index()] {
                    max_i = i;
                }
            }
            learnt.swap(1, max_i);
            self.level[learnt[1].var().index()]
        };
        self.stamp += 1;
        let lbd = count_levels(&self.level, &mut self.level_stamp, self.stamp, &learnt);
        self.stats.learnt_lbd_sum += u64::from(lbd);
        let lbd_bucket = match lbd {
            0..=1 => 0,
            2 => 1,
            3..=6 => 2,
            7..=15 => 3,
            _ => 4,
        };
        self.stats.learnt_lbd_histogram[lbd_bucket] += 1;
        debug_assert_eq!(backjump, learnt[1..].iter().map(|lit| self.level[lit.var().index()]).max().unwrap_or(0));
        self.learnt = learnt;
        (backjump, lbd)
    }

    /// From `u ∨ x ∨ D` and the live binary `u ∨ ¬x`, resolve away `x`.
    /// All resolutions use the same asserting literal. Under negation of the
    /// final clause, the binaries imply the omitted falsities before the
    /// usual RUP check of the learnt clause.
    fn minimize_with_binaries(&mut self, learnt: &mut Vec<Lit>) {
        let watches = &self.watches[learnt[0].code()];
        if !(2..=32).contains(&learnt.len()) || watches.is_empty() || watches.len() > 128 {
            return;
        }
        self.stats.work_extra = self.stats.work_extra.saturating_add((2 * learnt.len() + watches.len()) as u64);
        for &lit in &learnt[1..] {
            self.learnt_marks[lit.code()] = true;
        }
        for w in watches {
            if w.is_binary() {
                self.learnt_marks[(!w.blocker).code()] = false;
            }
        }
        let mut kept = 1;
        for i in 1..learnt.len() {
            let lit = learnt[i];
            if std::mem::take(&mut self.learnt_marks[lit.code()]) {
                learnt[kept] = lit;
                kept += 1;
            }
        }
        self.stats.binary_minimized_literals += (learnt.len() - kept) as u64;
        learnt.truncate(kept);
    }

    #[inline]
    fn abstract_level(&self, v: usize) -> u32 {
        1 << (self.level[v] & 31)
    }

    /// Whether `lit` (false, in the learnt clause) is implied by other learnt
    /// literals through reason clauses (MiniSat's recursive minimisation).
    fn lit_redundant(&mut self, lit: Lit, abstract_levels: u32) -> bool {
        self.analyze_stack.clear();
        self.analyze_stack.push(lit);
        let top = self.analyze_clear.len();
        while let Some(q) = self.analyze_stack.pop() {
            let reason = self.reason[q.var().index()];
            debug_assert!(!reason.is_none());
            self.stats.work_extra = self.stats.work_extra.saturating_add(self.db.len(reason) as u64 + 1);
            for &l in self.db.lits(reason) {
                if l.var() == q.var() {
                    continue;
                }
                let v = l.var().index();
                if self.seen[v] || self.level[v] == 0 {
                    continue;
                }
                if !self.reason[v].is_none() && self.abstract_level(v) & abstract_levels != 0 {
                    self.seen[v] = true;
                    self.analyze_stack.push(l);
                    self.analyze_clear.push(l);
                } else {
                    for i in top..self.analyze_clear.len() {
                        let u = self.analyze_clear[i].var().index();
                        self.seen[u] = false;
                    }
                    self.analyze_clear.truncate(top);
                    return false;
                }
            }
        }
        true
    }

    /// Replace same-level blocks by a block UIP before recursive minimisation
    /// (Fleury and Biere, 2021). Lower-level reason literals must already be
    /// represented by the clause or recursively redundant with respect to it.
    fn shrink_clause(&mut self, learnt: &mut Vec<Lit>) {
        learnt[1..].sort_unstable_by_key(|lit| self.level[lit.var().index()]);
        self.shrink_seen.resize(self.seen.len(), false);
        let abstract_levels = learnt[1..].iter().fold(0u32, |acc, l| acc | self.abstract_level(l.var().index()));
        let mut start = 1;
        let mut out = 1;
        while start < learnt.len() {
            let level = self.level[learnt[start].var().index()];
            let mut end = start + 1;
            while end < learnt.len() && self.level[learnt[end].var().index()] == level {
                end += 1;
            }
            let mut replacement = None;
            if end - start > 1 {
                let mut open = end - start;
                for &lit in &learnt[start..end] {
                    self.shrink_seen[lit.var().index()] = true;
                    self.shrink_marks.push(lit);
                }
                let mut index = self.trail_lim[level as usize];
                let mut failed = false;
                while open > 0 {
                    index -= 1;
                    let p = self.trail[index];
                    let v = p.var().index();
                    if !self.shrink_seen[v] {
                        continue;
                    }
                    open -= 1;
                    if open == 0 {
                        replacement = Some(!p);
                        break;
                    }
                    let reason = self.reason[v];
                    if reason.is_none() {
                        break;
                    }
                    self.stats.work_extra = self.stats.work_extra.saturating_add(self.db.len(reason) as u64 + 1);
                    for k in 0..self.db.len(reason) {
                        let lit = self.db.lit(reason, k);
                        let u = lit.var().index();
                        if u == v || self.level[u] == 0 {
                            continue;
                        }
                        if self.level[u] == level {
                            if !self.shrink_seen[u] {
                                self.shrink_seen[u] = true;
                                self.shrink_marks.push(lit);
                                open += 1;
                            }
                        } else if !self.seen[u]
                            && (!self.config.minimize
                                || self.reason[u].is_none()
                                || !self.lit_redundant(lit, abstract_levels))
                        {
                            failed = true;
                            break;
                        }
                    }
                    if failed {
                        break;
                    }
                }
                for lit in self.shrink_marks.drain(..) {
                    self.shrink_seen[lit.var().index()] = false;
                }
            }
            if let Some(lit) = replacement {
                let v = lit.var().index();
                if !self.seen[v] {
                    self.seen[v] = true;
                    self.analyze_clear.push(lit);
                }
                if (self.config.focused_vmtf || self.config.bump_reasons) && !self.bumped_mark[v] {
                    self.bumped_mark[v] = true;
                    self.bumped.push(v);
                }
                learnt[out] = lit;
                out += 1;
                self.stats.shrunken_blocks += 1;
            } else {
                learnt.copy_within(start..end, out);
                out += end - start;
            }
            start = end;
        }
        learnt.truncate(out);
    }

    #[cold]
    #[inline(never)]
    fn export_learnt(&self, learnt: &[Lit], callback: &Arc<LearnFn>) {
        let external: Option<Vec<_>> = learnt
            .iter()
            .map(|lit| {
                let index = lit.var().index();
                let external = match &self.external_to_internal {
                    Some(map) => map.binary_search(&(index as u32)).ok()?,
                    None => index,
                };
                (external < self.external_vars as usize)
                    .then(|| Lit::from_code(2 * external as u32 + u32::from(lit.is_negative())))
            })
            .collect();
        if let Some(external) = external {
            callback(&external);
        }
    }

    /// Adds `self.learnt` (after backjumping) and assigns its asserting literal.
    fn learn(&mut self, lbd: u32) {
        let learnt = std::mem::take(&mut self.learnt);
        if let Some((max_length, callback)) = &self.learn_callback
            && learnt.len() <= *max_length
        {
            self.export_learnt(&learnt, callback);
        }
        if let Some(p) = &mut self.proof {
            p.add(&learnt);
        }
        let mut long_ref = ClauseRef::NONE;
        if learnt.len() == 1 {
            debug_assert_eq!(self.decision_level(), 0);
            self.stats.learnt_units += 1;
            self.assign(learnt[0], ClauseRef::NONE);
        } else {
            self.stats.learnt_binaries += u64::from(learnt.len() == 2);
            let cref = self.db.alloc(&learnt, true, lbd);
            if self.config.reduce_kissat_used {
                self.db.set_used(cref, MAX_USED);
            }
            self.attach(cref);
            self.learnts.push(cref);
            if learnt.len() > 2 {
                long_ref = cref;
            }
            self.stats.learnt_clauses += 1;
            self.assign(learnt[0], cref);
        }
        if self.config.eager_subsume {
            self.eagerly_subsume(&learnt);
            if !long_ref.is_none() {
                self.recent_learnts.copy_within(0..3, 1);
                self.recent_learnts[0] = long_ref;
            }
        }
        self.learnt = learnt;
    }

    fn eagerly_subsume(&mut self, learnt: &[Lit]) {
        for &lit in learnt {
            self.learnt_marks[lit.code()] = true;
        }
        let mut removed = false;
        for i in 0..self.recent_learnts.len() {
            let cref = self.recent_learnts[i];
            if cref.is_none()
                || self.db.is_deleted(cref)
                || !self.db.is_learnt(cref)
                || self.db.len(cref) <= learnt.len()
            {
                continue;
            }
            let mut needed = learnt.len();
            let mut remain = self.db.len(cref);
            for &lit in self.db.lits(cref) {
                self.stats.work_extra = self.stats.work_extra.saturating_add(1);
                if self.learnt_marks[lit.code()] {
                    needed -= 1;
                    if needed == 0 {
                        break;
                    }
                }
                remain -= 1;
                if remain < needed {
                    break;
                }
            }
            if needed == 0 && !self.is_reason(cref) {
                self.delete_clause(cref);
                self.recent_learnts[i] = ClauseRef::NONE;
                self.stats.eager_subsumed += 1;
                self.stats.deleted_learnts += 1;
                removed = true;
            }
        }
        for &lit in learnt {
            self.learnt_marks[lit.code()] = false;
        }
        if removed {
            self.remove_deleted_watches();
            let mut out = 0;
            for i in 0..self.recent_learnts.len() {
                if !self.recent_learnts[i].is_none() {
                    self.recent_learnts[out] = self.recent_learnts[i];
                    out += 1;
                }
            }
            self.recent_learnts[out..].fill(ClauseRef::NONE);
        }
    }

    /// Computes the failed assumptions given that assumption `!p` is false (`p` is true).
    fn analyze_final(&mut self, p: Lit) {
        self.failed.clear();
        self.failed.push(!p);
        if self.decision_level() == 0 {
            return;
        }
        self.seen[p.var().index()] = true;
        for i in (self.trail_lim[0]..self.trail.len()).rev() {
            let lit = self.trail[i];
            let x = lit.var().index();
            if !self.seen[x] {
                continue;
            }
            let reason = self.reason[x];
            if reason.is_none() {
                debug_assert!(self.level[x] > 0);
                // Decisions below the assumption count are assumptions.
                self.failed.push(lit);
            } else {
                for k in 0..self.db.len(reason) {
                    let l = self.db.lit(reason, k);
                    if l.var().index() != x && self.level[l.var().index()] > 0 {
                        self.seen[l.var().index()] = true;
                    }
                }
            }
            self.seen[x] = false;
        }
        self.seen[p.var().index()] = false;
    }

    /// Computes the failed assumptions of a conflict that only assumption decisions
    /// (and their propagation) reached: the decisions the conflict depends on.
    fn analyze_conflict_final(&mut self, confl: ClauseRef) {
        self.failed.clear();
        for k in 0..self.db.len(confl) {
            let v = self.db.lit(confl, k).var().index();
            if self.level[v] > 0 {
                self.seen[v] = true;
            }
        }
        for i in (self.trail_lim[0]..self.trail.len()).rev() {
            let lit = self.trail[i];
            let x = lit.var().index();
            if !self.seen[x] {
                continue;
            }
            let reason = self.reason[x];
            if reason.is_none() {
                self.failed.push(lit);
            } else {
                for k in 0..self.db.len(reason) {
                    let l = self.db.lit(reason, k);
                    if l.var().index() != x && self.level[l.var().index()] > 0 {
                        self.seen[l.var().index()] = true;
                    }
                }
            }
            self.seen[x] = false;
        }
    }

    // ------------------------------------------------------------------
    // Search

    fn search(&mut self, start_conflicts: u64) -> Episode {
        self.search_core::<false>(start_conflicts, None)
    }

    /// The ordinary specialization has neither an observer field on Solver
    /// nor a dynamic callback check in propagation, decisions or analysis.
    fn search_core<const ONLINE: bool>(
        &mut self,
        start_conflicts: u64,
        mut online: Option<&mut theory::Driver<'_>>,
    ) -> Episode {
        'search: loop {
            let mode = usize::from(self.stable);
            let propagations = self.stats.propagations;
            let propagation = if ONLINE { self.propagate_online() } else { Ok(self.propagate()) };
            self.stats.mode_propagations[mode] += self.stats.propagations - propagations;
            let Ok(mut conflict) = propagation else { return Episode::Done(Status::Unknown) };
            if ONLINE {
                // A root Boolean conflict is conclusive even if there is
                // no observation budget left.
                if conflict.is_some() && self.decision_level() == 0 {
                    self.mark_unsat();
                    return Episode::Done(Status::Unsat);
                }
                if self.limit_reached(start_conflicts, true) {
                    return Episode::Done(Status::Unknown);
                }
                match online.as_deref_mut().unwrap().step(self, conflict) {
                    Ok(theory::Step::Ready) => {}
                    Ok(theory::Step::Changed) => continue,
                    Ok(theory::Step::Conflict(c)) => conflict = Some(c),
                    Ok(theory::Step::Refuted) => return Episode::Done(Status::Unsat),
                    Err(()) => return Episode::Done(Status::Unknown),
                }
            }
            if let Some(confl) = conflict {
                self.stats.conflicts += 1;
                self.stats.conflict_trail_literals += self.trail.len() as u64;
                self.randec_remaining = self.randec_remaining.saturating_sub(1);
                self.stats.mode_conflicts[mode] += 1;
                self.conflicts_since_restart += 1;
                if self.decision_level() == 0 {
                    self.mark_unsat();
                    return Episode::Done(Status::Unsat);
                }
                let conflict_free = self.trail_lim[self.decision_level() as usize - 1];
                self.save_phase_prefix(conflict_free);
                let (backjump, lbd) = self.analyze(confl);
                self.stats.backjump_levels[mode] += u64::from(self.decision_level() - backjump);
                self.stats.backjump_literals[mode] += (self.trail.len() - self.trail_lim[backjump as usize]) as u64;
                self.cancel_until(backjump);
                if ONLINE {
                    online.as_deref_mut().unwrap().rollback(self);
                }
                self.learn(lbd);
                if !self.config.focused_vmtf || self.stable {
                    self.var_inc /= self.config.var_decay;
                }
                self.update_lbd_averages(lbd);
                if self.limit_reached(start_conflicts, true) {
                    return Episode::Done(Status::Unknown);
                }
                continue;
            }

            let scheduled = self.phase_schedule_due();
            let mut restart_due = if self.config.kissat_restarts && scheduled { false } else { self.restart_due() };
            let restart_reuse = if self.config.kissat_restarts && restart_due {
                let reuse = self.restart_reuse_level();
                restart_due = reuse.is_some();
                reuse
            } else {
                None
            };
            if restart_due || scheduled {
                if restart_due {
                    // Only a committed policy restart advances the Luby schedules; a vetoed
                    // one (no branch candidate left) must not consume an interval.
                    self.advance_restart_schedule();
                }
                let mode_switch_due = self.mode_switch_due();
                let rephase_due = self.rephase_due();
                self.stats.restarts += 1;
                self.stats.mode_restarts[mode] += 1;
                self.stats.mode_forced_restarts[mode] += u64::from(!restart_due);
                self.stats.restart_mode_switches += u64::from(mode_switch_due);
                self.stats.restart_rephases += u64::from(rephase_due);
                let reuse = if self.config.kissat_restarts && restart_due && !scheduled && !self.root_maintenance_due()
                {
                    restart_reuse.expect("policy restart has a branch candidate")
                } else {
                    0
                };
                let retained =
                    if reuse == self.decision_level() { self.trail.len() } else { self.trail_lim[reuse as usize] };
                self.stats.restart_literals[mode] += (self.trail.len() - retained) as u64;
                self.save_phase_prefix(self.trail.len());
                self.conflicts_since_restart = 0;
                if self.config.kissat_restarts && restart_due && !self.stable {
                    self.update_kissat_restart_limit();
                }
                self.cancel_until(reuse);
                if ONLINE {
                    online.as_deref_mut().unwrap().rollback(self);
                }
                if reuse == 0 {
                    self.target_assigned = 0;
                    self.on_restart();
                }
                if !self.ok {
                    return Episode::Done(Status::Unsat);
                }
                if self.work_limit_reached() {
                    return Episode::Done(Status::Unknown);
                }
                return Episode::Restart;
            }
            // A scan costs the whole arena, so a formula that keeps learning units would pay
            // it once per unit. Satisfied clauses only cost watch visits until the next scan.
            let root_units_pending = self.decision_level() == 0 && self.trail.len() > self.simplified_trail_len;
            if root_units_pending && self.stats.ticks >= self.next_simplify_ticks {
                self.simplify();
            }
            if self.stats.conflicts >= self.next_reduce {
                self.reduce_db();
            }
            // Limits are also polled before every decision so conflict-free stretches
            // (e.g. huge easy formulas) stay interruptible; the clock is read every 64th time.
            let check_clock = self.limit_polls.is_multiple_of(64);
            self.limit_polls += 1;
            if self.limit_reached(start_conflicts, check_clock) {
                return Episode::Done(Status::Unknown);
            }

            let mut next = None;
            while (self.decision_level() as usize) < self.assumptions.len() {
                let a = self.assumptions[self.decision_level() as usize];
                match self.value(a) {
                    1 => {
                        self.new_decision_level();
                        if ONLINE {
                            // Even an already-true assumption opens a level.
                            continue 'search;
                        }
                    }
                    -1 => {
                        self.analyze_final(!a);
                        return Episode::Done(Status::Unsat);
                    }
                    _ => {
                        next = Some(a);
                        break;
                    }
                }
            }
            let next = match next {
                Some(a) => a,
                None => match self.pick_branch_lit() {
                    Some(lit) => lit,
                    None => {
                        if ONLINE {
                            match online.as_deref_mut().unwrap().finish(self, start_conflicts) {
                                Ok(Some(status)) => return Episode::Done(status),
                                Ok(None) => continue,
                                Err(()) => return Episode::Done(Status::Unknown),
                            }
                        }
                        self.save_model();
                        return Episode::Done(Status::Sat);
                    }
                },
            };
            self.stats.mode_decisions[mode] += 1;
            self.new_decision_level();
            self.assign(next, ClauseRef::NONE);
        }
    }

    fn save_model(&mut self) {
        let mut model = self.extend_model();
        if let Some(map) = &self.external_to_internal {
            model = map.iter().map(|&v| model[v as usize]).collect();
        }
        self.model = Some(model);
    }

    fn limit_reached(&self, start_conflicts: u64, check_clock: bool) -> bool {
        if self.work_limit_reached() {
            return true;
        }
        if self.conflict_limit.is_some_and(|limit| self.stats.conflicts - start_conflicts >= limit) {
            return true;
        }
        if self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return true;
        }
        check_clock && (self.callback_terminated() || self.deadline.is_some_and(|deadline| Instant::now() >= deadline))
    }

    fn next_random(&mut self) -> u64 {
        // SplitMix64.
        self.rng = self.rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn start_randec(&mut self) {
        if !self.config.randec || self.stable || self.randec_remaining != 0 {
            return;
        }
        self.stats.random_sequences += 1;
        let scale = ((self.stats.random_sequences + 9) as f64).log10();
        self.randec_remaining = (10.0 * scale) as u64;
        self.randec_next = self.stats.conflicts.saturating_add((500.0 * scale) as u64);
    }

    fn pick_branch_lit(&mut self) -> Option<Lit> {
        if self.config.randec
            && !self.stable
            && (self.randec_remaining > 0 || (self.decision_level() == 0 && self.stats.conflicts >= self.randec_next))
        {
            let available = if self.config.focused_vmtf {
                self.vmtf.pick(&self.vals, &self.eliminated, &self.representatives).is_some()
            } else {
                (0..self.level.len()).any(|v| {
                    self.vals[2 * v] == 0 && !self.eliminated[v] && self.representatives[2 * v].var().index() == v
                })
            };
            if !available {
                return None;
            }
            self.start_randec();
            loop {
                self.randec_rng = self.randec_rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let v = ((self.randec_rng >> 32) as usize) % self.level.len();
                if self.vals[2 * v] == 0 && !self.eliminated[v] && self.representatives[2 * v].var().index() == v {
                    self.stats.decisions += 1;
                    self.stats.random_decisions += 1;
                    return Some(Var::from_index(v as u32).lit(self.branch_phase(v)));
                }
            }
        }
        if self.config.random_var_freq > 0.0 && self.heap.len() > 0 {
            let r = (self.next_random() >> 11) as f64 / (1u64 << 53) as f64;
            if r < self.config.random_var_freq {
                let slot = (self.next_random() % self.heap.len() as u64) as usize;
                let v = self.heap.at(slot) as usize;
                if self.vals[2 * v] == 0 && !self.eliminated[v] && self.representatives[2 * v].var().index() == v {
                    self.stats.decisions += 1;
                    self.stats.random_decisions += 1;
                    return Some(Var::from_index(v as u32).lit(self.branch_phase(v)));
                }
            }
        }
        if self.config.focused_vmtf && !self.stable {
            let candidate = self.vmtf.pick(&self.vals, &self.eliminated, &self.representatives);
            debug_assert!(
                candidate.is_some()
                    || (0..self.num_vars() as usize).all(|v| {
                        self.vals[2 * v] != 0 || self.eliminated[v] || self.representatives[2 * v].var().index() != v
                    }),
                "VMTF cursor missed an active unassigned variable"
            );
            let v = candidate?;
            self.stats.decisions += 1;
            return Some(Var::from_index(v as u32).lit(self.branch_phase(v)));
        }
        while let Some(v) = self.heap.pop_max(&self.activity) {
            let v = v as usize;
            if self.vals[2 * v] == 0 && !self.eliminated[v] && self.representatives[2 * v].var().index() == v {
                self.stats.decisions += 1;
                return Some(Var::from_index(v as u32).lit(self.branch_phase(v)));
            }
        }
        None
    }

    fn update_lbd_averages(&mut self, lbd: u32) {
        if self.config.kissat_restarts {
            let glue = f64::from(self.kissat_learned_glue);
            let mode = usize::from(self.stable);
            self.kissat_fast[mode].update(glue, 1.0 / 33.0);
            self.kissat_slow[mode].update(glue, 1.0 / 100_000.0);
        }
        if let RestartPolicy::Glucose { fast_alpha, slow_alpha, .. } = self.config.restart {
            self.lbd_samples += 1;
            // Averages with startup correction: alpha is at least 1/n for the first samples.
            let n = self.lbd_samples as f64;
            let x = f64::from(lbd);
            self.lbd_fast += fast_alpha.max(1.0 / n) * (x - self.lbd_fast);
            self.lbd_slow += slow_alpha.max(1.0 / n) * (x - self.lbd_slow);
        }
    }

    /// Records the conflict-free trail prefix `trail[..len]` as target and best phases
    /// (Biere & Fleury 2020, "Chasing Target Phases"). The target is the longest
    /// conflict-free assignment since the last restart; the best is the longest since
    /// the last `Best` rephase. Targets are only tracked while decisions use them.
    fn save_phase_prefix(&mut self, len: usize) {
        if self.uses_target_phases() && len > self.target_assigned {
            for &lit in &self.trail[..len] {
                self.target[lit.var().index()] = Some(lit.is_positive());
            }
            self.target_assigned = len;
        }
        let best_tracked = self.stable || !self.config.rephase_stable_only;
        if self.config.rephase_int > 0 && best_tracked && len > self.best_assigned {
            for &lit in &self.trail[..len] {
                self.best[lit.var().index()] = Some(lit.is_positive());
            }
            self.best_assigned = len;
        }
    }

    /// Whether decisions in the current mode prefer target phases over saved phases.
    fn uses_target_phases(&self) -> bool {
        match self.config.target_phases {
            TargetPhases::Off => false,
            TargetPhases::Stable => self.stable,
            TargetPhases::Always => true,
        }
    }

    fn branch_phase(&self, v: usize) -> bool {
        if let Some(forced) = self.forced_phase {
            return forced;
        }
        match self.target[v] {
            Some(target) if self.uses_target_phases() => target,
            _ => self.phase[v],
        }
    }

    /// Mode switches and rephases happen only at level 0, so a due one forces a restart
    /// even when the restart policy would not fire (e.g. Glucose with flat LBDs).
    /// `RestartPolicy::Never` disables both.
    fn phase_schedule_due(&self) -> bool {
        if matches!(self.config.restart, RestartPolicy::Never) {
            return false;
        }
        self.mode_switch_due() || self.rephase_due() || self.vivify_due() || self.probe_due()
    }

    /// Runs at decision level 0 after every restart.
    fn on_restart(&mut self) {
        if self.mode_switch_due() {
            self.switch_mode();
            if !self.ok {
                return;
            }
        }
        if self.rephase_due() {
            self.rephase();
            if !self.ok || self.work_limit_reached() {
                return;
            }
        }
        if self.config.subsume && self.config.inprocess_int > 0 && self.stats.conflicts >= self.next_inprocess {
            self.try_simplify_round();
            if !self.ok {
                return;
            }
            self.inprocess_count = self.inprocess_count.saturating_add(1);
            let interval = self.config.inprocess_int.saturating_mul(self.inprocess_count.saturating_add(1));
            self.next_inprocess = self.stats.conflicts.saturating_add(interval);
            if self.work_limit_reached() {
                return;
            }
        }
        if self.vivify_due() {
            self.vivify();
            if !self.ok || self.work_limit_reached() {
                return;
            }
        }
        if self.ok
            && self.config.substitute
            && self.config.inprocess_int > 0
            && self.stats.conflicts >= self.next_substitute
        {
            self.substitute();
            if !self.ok {
                return;
            }
            self.substitute_count = self.substitute_count.saturating_add(1);
            let interval = self.config.inprocess_int.saturating_mul(self.substitute_count.saturating_add(1));
            self.next_substitute = self.stats.conflicts.saturating_add(interval);
            if self.work_limit_reached() {
                return;
            }
        }
        if self.ok
            && self.config.eliminate
            && self.config.eliminate_int > 0
            && self.stats.conflicts >= self.next_eliminate
        {
            self.eliminate();
            let interval = self.config.eliminate_int.saturating_mul(self.stats.eliminate_rounds.saturating_add(1));
            self.next_eliminate = self.stats.conflicts.saturating_add(interval);
        }
        if self.work_limit_reached() {
            return;
        }
        if self.ok && self.probe_due() {
            self.probe();
        }
        if self.work_limit_reached() {
            return;
        }
        if self.ok && self.config.sweep && self.config.sweep_int > 0 && self.stats.conflicts >= self.next_sweep {
            self.sweep();
        }
    }

    fn rephase_due(&self) -> bool {
        let mode_allows = self.stable || !self.config.rephase_stable_only;
        self.config.rephase_int > 0 && mode_allows && self.stats.conflicts >= self.next_rephase
    }

    /// Propagation and watch-scan ticks attributable to search, excluding inprocessing.
    fn search_ticks(&self) -> u64 {
        self.stats
            .ticks
            .saturating_sub(self.stats.vivify_ticks)
            .saturating_sub(self.stats.probe_ticks)
            .saturating_sub(self.stats.substitute_ticks)
    }

    /// CaDiCaL-style mode switching. The first focused phase lasts `mode_init`
    /// conflicts. Every later phase gets a tick budget that starts at the ticks spent
    /// in that first phase and doubles at each switch. Budgeting in ticks rather than
    /// conflicts gives both modes comparable work, since stable mode has far fewer
    /// conflicts per second.
    fn mode_switch_due(&self) -> bool {
        let ModePolicy::Switch { mode_init } = self.config.mode else {
            return false;
        };
        if self.mode_budget == 0 {
            self.stats.conflicts >= mode_init
        } else {
            self.search_ticks() - self.mode_start_ticks >= self.mode_budget
        }
    }

    fn switch_mode(&mut self) {
        let elapsed = self.search_ticks() - self.mode_start_ticks;
        self.mode_budget = if self.mode_budget == 0 { elapsed.max(1) } else { self.mode_budget.saturating_mul(2) };
        self.mode_start_ticks = self.search_ticks();
        self.stable = !self.stable;
        self.start_randec();
        if self.config.bump_reasons {
            self.decision_rate_saved[usize::from(self.stable)] = self.stats.decisions;
        }
        if self.config.kissat_restarts && !self.stable {
            self.update_kissat_restart_limit();
        }
        if self.config.focused_vmtf && !self.stable {
            self.vmtf.reset_cursor();
        }
        self.stats.mode_switches += 1;
        // Kissat (`decide.c:178-187`): the second and fourth of every eight focused
        // intervals decide with Kissat's initial phase (`phase=1`, true) and its inverse
        // instead of saved phases. The signs are Kissat's, not `initial_phase`: with
        // ours (false first) the rule screened +1, with Kissat's +10 (screen S10).
        self.forced_phase = match (self.stats.mode_switches >> 1) & 7 {
            1 if self.config.focused_phase_cycle && !self.stable => Some(true),
            3 if self.config.focused_phase_cycle && !self.stable => Some(false),
            _ => None,
        };
    }

    /// Resets saved phases to escape a persistent assignment (Biere & Fleury 2020).
    /// Rephases are spaced arithmetically: the k-th rephase of the solver's lifetime is
    /// followed by `k + 1` intervals. Each incremental call restarts the cycle.
    fn rephase(&mut self) {
        self.stats.work_extra = self.stats.work_extra.saturating_add(self.phase.len() as u64);
        let index = self.rephase_count as usize;
        let kind = match index {
            0 => Rephase::Original,
            1 => Rephase::Inverted,
            _ if self.config.walk_enabled => REPHASE_CYCLE[(index - 2) % REPHASE_CYCLE.len()],
            _ => REPHASE_CYCLE_NO_WALK[(index - 2) % REPHASE_CYCLE_NO_WALK.len()],
        };
        match kind {
            Rephase::Original => {
                if self.config.eliminate {
                    for (phase, &eliminated) in self.phase.iter_mut().zip(&self.eliminated) {
                        if !eliminated {
                            *phase = self.config.initial_phase;
                        }
                    }
                } else {
                    self.phase.fill(self.config.initial_phase);
                }
                self.stats.rephase_original += 1;
            }
            Rephase::Inverted => {
                if self.config.eliminate {
                    for (phase, &eliminated) in self.phase.iter_mut().zip(&self.eliminated) {
                        if !eliminated {
                            *phase = !self.config.initial_phase;
                        }
                    }
                } else {
                    self.phase.fill(!self.config.initial_phase);
                }
                self.stats.rephase_inverted += 1;
            }
            Rephase::Best => {
                for ((phase, best), &eliminated) in self.phase.iter_mut().zip(&self.best).zip(&self.eliminated) {
                    if let Some(best) = *best
                        && !eliminated
                    {
                        *phase = best;
                    }
                }
                self.best_assigned = 0;
                self.stats.rephase_best += 1;
            }
            Rephase::Walk => {
                self.walk();
                self.stats.rephase_walk += 1;
            }
        }
        self.target.fill(None);
        self.target_assigned = 0;
        self.rephase_count += 1;
        self.rephases += 1;
        self.next_rephase = self.stats.conflicts + self.config.rephase_int * (self.rephases + 1);
    }

    /// Imports the best assignment that ProbSAT (Balint & Schöning 2012) finds on the
    /// irredundant clauses, starting from the saved phases, as new saved phases. The
    /// walk only produces hints: it never adds clauses or decides satisfiability, so
    /// completeness, proofs and assumptions are unaffected.
    ///
    /// The budget is a fraction of the search ticks since the last walk. A walk is
    /// skipped (and the budget keeps accumulating) while setup would eat more than
    /// half of it, so large formulas are not rebuilt for a handful of flips.
    fn walk(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        let search_ticks = self.search_ticks() - self.last_walk_ticks;
        let scaled = search_ticks.saturating_mul(self.config.walk_effort_permille) / 1000;
        let budget = self.config.walk_min_effort.max(scaled);
        let setup_ticks = 2 * self.db.irredundant_literals() as u64 + self.internal_num_vars() as u64;
        if budget < 2 * setup_ticks {
            self.stats.walks_skipped += 1;
            return;
        }
        let seed = self.next_random();
        let mut walker = Walker::new(self.internal_num_vars(), &self.vals);
        for cref in self.db.refs() {
            if !self.db.is_deleted(cref) && !self.db.is_learnt(cref) {
                walker.add_clause(self.db.lits(cref));
            }
        }
        let budget = self.work_limit.map_or(budget, |limit| budget.min(limit.saturating_sub(self.stats.work_ticks())));
        // Captures only the limit fields, so `self.phase` can be lent to the walker.
        let terminate_callback = self.terminate_callback.clone();
        let mut stop = || {
            let terminated = self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed));
            terminated
                || terminate_callback.as_ref().is_some_and(|callback| callback())
                || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
        };
        let outcome = if self.config.walk_from_decision_phases {
            // Kissat (`walk.c`): start from the phases the next decisions would use and
            // keep the saved phases unless the walk improved on that start.
            let mut start: Vec<bool> = (0..self.phase.len()).map(|v| self.branch_phase(v)).collect();
            let outcome = walker.run(&mut start, seed, budget, &mut stop);
            if outcome.best_unsat < outcome.initial_unsat {
                // Eliminated variables are not in the walker's clauses: keep their saved phases.
                for ((phase, &walked), &eliminated) in self.phase.iter_mut().zip(&start).zip(&self.eliminated) {
                    if !eliminated {
                        *phase = walked;
                    }
                }
            }
            outcome
        } else {
            walker.run(&mut self.phase, seed, budget, &mut stop)
        };
        self.last_walk_ticks = self.search_ticks();
        self.stats.walk_flips += outcome.flips;
        self.stats.walk_ticks += outcome.ticks;
        if outcome.best_unsat < outcome.initial_unsat {
            self.stats.walk_improvements += 1;
        }
    }

    /// Whether the restart policy asks for a restart now. Pure: the schedule advances in
    /// `advance_restart_schedule` once the restart is actually performed.
    fn restart_due(&self) -> bool {
        if matches!(self.config.restart, RestartPolicy::Never) {
            return false;
        }
        if self.config.kissat_restarts && !self.stable {
            return self.decision_level() > 0
                && self.stats.conflicts >= self.kissat_next_restart
                && self.kissat_fast[0].value >= 1.1 * self.kissat_slow[0].value;
        }
        if self.stable {
            // Reluctant doubling: Luby-scaled restart intervals in stable mode.
            let unit = self.config.stable_restart_unit;
            let interval = unit.saturating_mul(luby(self.stable_luby_index)).min(RELUCTANT_LIMIT);
            return self.conflicts_since_restart >= interval;
        }
        match self.config.restart {
            RestartPolicy::Never => false,
            RestartPolicy::Luby { unit } => self.conflicts_since_restart >= unit * luby(self.luby_index),
            RestartPolicy::Glucose { margin, min_conflicts, .. } => {
                self.conflicts_since_restart >= min_conflicts && self.lbd_fast > margin * self.lbd_slow
            }
        }
    }

    /// Consumes one interval of whichever Luby schedule `restart_due` consulted.
    fn advance_restart_schedule(&mut self) {
        if self.config.kissat_restarts && !self.stable {
            return;
        }
        if self.stable {
            self.stable_luby_index += 1;
        } else if matches!(self.config.restart, RestartPolicy::Luby { .. }) {
            self.luby_index += 1;
        }
    }

    fn update_kissat_restart_limit(&mut self) {
        let forced: u64 = self.stats.mode_forced_restarts.iter().sum();
        let restarts = self.stats.restarts - forced;
        // Kissat's restart.c:39-47 uses 1 + log10(restarts + 9) - 1,
        // truncated to an integer. The first interval is one conflict.
        let interval = if restarts == 0 { 1 } else { ((restarts as f64 + 9.0).log10() as u64).max(1) };
        self.kissat_next_restart = self.stats.conflicts.saturating_add(interval);
    }

    /// Root-only maintenance takes precedence over retaining a restart prefix.
    fn root_maintenance_due(&self) -> bool {
        (self.config.subsume && self.config.inprocess_int > 0 && self.stats.conflicts >= self.next_inprocess)
            || (self.config.substitute && self.config.inprocess_int > 0 && self.stats.conflicts >= self.next_substitute)
            || (self.config.eliminate && self.config.eliminate_int > 0 && self.stats.conflicts >= self.next_eliminate)
            || (self.config.sweep && self.config.sweep_int > 0 && self.stats.conflicts >= self.next_sweep)
    }

    /// Keep decisions that outrank the next unassigned variable, as in Kissat
    /// restart.c:52-106. Empty assumption levels cannot be reused as decisions.
    fn restart_reuse_level(&mut self) -> Option<u32> {
        let vmtf = self.config.focused_vmtf && !self.stable;
        let next = if vmtf {
            self.vmtf.pick(&self.vals, &self.eliminated, &self.representatives)
        } else {
            while self.heap.len() > 0 {
                let v = self.heap.at(0) as usize;
                if self.vals[2 * v] == 0 && !self.eliminated[v] && self.representatives[2 * v].var().index() == v {
                    break;
                }
                self.heap.pop_max(&self.activity);
            }
            (self.heap.len() > 0).then(|| self.heap.at(0) as usize)
        };
        let next = next?;
        let mut reuse = 0;
        for (i, &start) in self.trail_lim.iter().enumerate() {
            let Some(&decision) = self.trail.get(start) else { break };
            let v = decision.var().index();
            if self.level[v] != i as u32 + 1 || !self.reason[v].is_none() {
                break;
            }
            let outranks =
                if vmtf { self.vmtf.stamp(v) > self.vmtf.stamp(next) } else { self.activity[v] > self.activity[next] };
            if !outranks {
                break;
            }
            reuse += 1;
        }
        Some(reuse)
    }

    // ------------------------------------------------------------------
    // Clause database maintenance

    /// Deletes part of the reducible learnt clauses (high LBD, then long; not recently
    /// used, not a reason). Runs after propagation without conflict. The `reduce_*`
    /// switches in [`Config`] select kissat's rules one at a time.
    fn reduce_db(&mut self) {
        self.stats.reductions += 1;
        if self.config.reduce_sqrt_interval {
            let interval = self.config.reduce_base as f64 * (self.stats.reductions as f64).sqrt();
            self.next_reduce = self.stats.conflicts.saturating_add(interval as u64);
        } else {
            self.reduce_interval += self.config.reduce_increment;
            self.next_reduce = self.stats.conflicts + self.reduce_interval;
        }
        self.stats.work_extra = self
            .stats
            .work_extra
            .saturating_add((self.trail.len() as u64).saturating_mul(2))
            .saturating_add(self.learnts.len() as u64);

        for i in 0..self.trail.len() {
            let reason = self.reason[self.trail[i].var().index()];
            if !reason.is_none() {
                self.db.set_locked(reason, true);
            }
        }
        let mut candidates = Vec::new();
        for &cref in &self.learnts {
            if self.db.is_deleted(cref) {
                continue;
            }
            if self.config.reduce_kissat_used {
                if kissat_keeps(&mut self.db, &self.config, cref) {
                    continue;
                }
            } else {
                if self.db.is_locked(cref) || self.db.lbd(cref) <= self.config.tier1 {
                    continue;
                }
                let used = self.db.used(cref);
                if used > 0 {
                    self.db.set_used(cref, used - 1);
                    continue;
                }
            }
            candidates.push(cref);
        }
        // Worst first: higher LBD, then longer.
        let mut sort_work = 0u64;
        candidates.sort_by_key(|&c| {
            sort_work = sort_work.saturating_add(1);
            std::cmp::Reverse((self.db.lbd(c), self.db.len(c)))
        });
        self.stats.work_extra = self.stats.work_extra.saturating_add(sort_work);
        let removed = if self.config.reduce_fraction_growth {
            // Kissat `reduce.c`: reducelow 50% and reducehigh 90%; `reductions` is at least 1.
            // Same operation order as kissat, which truncates `size * (percent / 100)`.
            let percent = 90.0 - 40.0 / ((self.stats.reductions + 9) as f64).log10();
            let fraction = percent / 100.0;
            (candidates.len() as f64 * fraction) as usize
        } else {
            candidates.len() / 2
        };
        for &cref in &candidates[..removed] {
            self.delete_clause(cref);
            self.stats.deleted_learnts += 1;
        }
        for i in 0..self.trail.len() {
            let reason = self.reason[self.trail[i].var().index()];
            if !reason.is_none() {
                self.db.set_locked(reason, false);
            }
        }
        self.learnts.retain(|&c| !self.db.is_deleted(c));
        self.remove_deleted_watches();
        self.maybe_collect_garbage();
    }

    /// Removes clauses satisfied by root-level assignments. Only at level 0 after propagation.
    fn simplify(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        debug_assert_eq!(self.qhead, self.trail.len());
        self.stats.simplifications += 1;
        self.stats.work_extra = self.stats.work_extra.saturating_add(self.trail.len() as u64);
        // Root literals implied by clauses become explicit units in the proof,
        // so deleting their (satisfied) reason clauses keeps them derivable.
        if let Some(p) = &mut self.proof {
            for &lit in &self.trail[self.proof_units..] {
                if !self.reason[lit.var().index()].is_none() {
                    p.add(&[lit]);
                }
            }
        }
        self.proof_units = self.trail.len();
        for i in 0..self.trail.len() {
            let v = self.trail[i].var().index();
            self.reason[v] = ClauseRef::NONE;
            // Root assignments are permanent: the variable is never decided again.
            if self.config.focused_vmtf {
                self.vmtf.unlink(v);
            }
        }

        let mut offset = 0;
        while offset < self.db.arena_words() {
            let cref = ClauseRef::from_raw(offset as u32);
            // Deletion leaves the length intact; compaction happens after the scan.
            offset = self.db.next_offset(cref);
            self.stats.work_extra = self.stats.work_extra.saturating_add(self.db.len(cref) as u64 + 1);
            if !self.db.is_deleted(cref) && self.db.lits(cref).iter().any(|&l| self.vals[l.code()] > 0) {
                self.delete_clause(cref);
                self.stats.deleted_satisfied += 1;
            }
        }
        self.learnts.retain(|&c| !self.db.is_deleted(c));
        self.remove_deleted_watches();
        self.maybe_collect_garbage();
        self.simplified_trail_len = self.trail.len();
        // At most one scan per arena-size worth of propagation work.
        self.next_simplify_ticks = self.stats.ticks.saturating_add(self.db.arena_words() as u64);
    }

    fn delete_clause(&mut self, cref: ClauseRef) {
        if let Some(p) = &mut self.proof {
            p.delete(self.db.lits(cref));
        }
        self.dirty_watches.push(self.db.lit(cref, 0).code());
        self.dirty_watches.push(self.db.lit(cref, 1).code());
        self.db.delete(cref);
    }

    fn remove_deleted_watches(&mut self) {
        let db = &self.db;
        self.dirty_watches.sort_unstable();
        self.dirty_watches.dedup();
        for index in self.dirty_watches.drain(..) {
            self.stats.work_extra = self.stats.work_extra.saturating_add(self.watches[index].len() as u64);
            self.watches[index].retain(|w| !db.is_deleted(w.cref()));
        }
    }

    fn maybe_collect_garbage(&mut self) {
        if self.db.wasted_fraction() <= 0.2 {
            return;
        }
        self.stats.garbage_collections += 1;
        self.stats.work_extra = self.stats.work_extra.saturating_add(self.db.arena_words() as u64);
        self.learnts.retain(|&c| !self.db.is_deleted(c));
        for cref in &mut self.recent_learnts {
            if !cref.is_none() && self.db.is_deleted(*cref) {
                *cref = ClauseRef::NONE;
            }
        }
        let reloc = self.db.compact();
        for ws in &mut self.watches {
            for w in ws.iter_mut() {
                let moved = reloc.get(w.cref());
                *w = if w.is_binary() { Watch::binary(w.blocker, moved) } else { Watch::long(w.blocker, moved) };
            }
        }
        for i in 0..self.trail.len() {
            let v = self.trail[i].var().index();
            if !self.reason[v].is_none() {
                self.reason[v] = reloc.get(self.reason[v]);
            }
        }
        for cref in &mut self.learnts {
            *cref = reloc.get(*cref);
        }
        for cref in &mut self.recent_learnts {
            if !cref.is_none() {
                *cref = reloc.get(*cref);
            }
        }
    }
}

/// Number of distinct decision levels among `lits` (the LBD / glue).
/// `stamp` must be fresh: larger than every value already in `stamps`.
fn count_levels(level: &[u32], stamps: &mut [u64], stamp: u64, lits: &[Lit]) -> u32 {
    let mut count = 0;
    for lit in lits {
        let l = level[lit.var().index()] as usize;
        if stamps[l] != stamp {
            stamps[l] = stamp;
            count += 1;
        }
    }
    count
}

/// Kissat's retention rule (`collect_reducibles` in `reduce.c`): ages the use counter of
/// learnt clause `cref` and reports whether the clause stays out of the reduction candidates.
fn kissat_keeps(db: &mut ClauseDb, config: &Config, cref: ClauseRef) -> bool {
    let used = db.used(cref);
    if used > 0 {
        db.set_used(cref, used - 1);
    }
    // Kissat keeps learnt binaries in watch lists only and never reduces them.
    if db.is_locked(cref) || db.len(cref) == 2 {
        return true;
    }
    let lbd = db.lbd(cref);
    (lbd <= config.tier1 && used > 0) || (lbd <= config.tier2 && used >= MAX_USED - 1)
}

/// The Luby sequence 1, 1, 2, 1, 1, 2, 4, ... (0-based index).
fn luby(index: u32) -> u64 {
    let mut i = u64::from(index) + 1;
    loop {
        // Find k with 2^(k-1) <= i < 2^k.
        let k = 64 - i.leading_zeros();
        if i == (1u64 << k) - 1 {
            return 1u64 << (k - 1);
        }
        i -= (1u64 << (k - 1)) - 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lits(ns: &[i32]) -> Vec<Lit> {
        ns.iter().map(|&n| Lit::from_dimacs(n).unwrap()).collect()
    }

    #[test]
    fn forced_phase_follows_the_focused_interval_index() {
        let config = Config { focused_phase_cycle: true, initial_phase: false, ..Config::baseline() };
        let mut solver = Solver::new(config);
        solver.add_clause(&lits(&[1, 2]));
        solver.phase[0] = false;
        assert!(!solver.stable);
        assert_eq!(solver.forced_phase, None);
        // Switches alternate stable, focused, ...; focused intervals are numbered 0, 1, 2, ...
        // Interval 1 (after switch 2) decides true, interval 3 (after switch 6) false,
        // whatever `initial_phase` is.
        let expected = [None, Some(true), None, None, None, Some(false), None, None];
        for (switch, &forced) in expected.iter().enumerate() {
            solver.switch_mode();
            assert_eq!(solver.forced_phase, forced, "after switch {}", switch + 1);
            if let Some(forced) = forced {
                assert!(!solver.stable);
                assert_eq!(solver.branch_phase(0), forced);
            } else {
                assert!(!solver.branch_phase(0));
            }
        }
        // Sixteen switches later the cycle repeats.
        for _ in 0..10 {
            solver.switch_mode();
        }
        assert_eq!(solver.forced_phase, Some(true));
    }

    #[test]
    fn bounded_load_polls_and_charges_declared_variables_without_clauses() {
        let cnf = Cnf::with_vars(4096);
        let mut cancelled = Solver::default();
        cancelled.set_terminate_flag(Arc::new(AtomicBool::new(true)));
        assert_eq!(cancelled.load_cnf_bounded(&cnf).err(), Some(LoadStop::Interrupted(0)));

        let mut short = Solver::default();
        short.set_tick_limit(Some(4095));
        assert_eq!(short.load_cnf_bounded(&cnf).err(), Some(LoadStop::TickLimit(0)));

        let mut exact = Solver::default();
        exact.set_tick_limit(Some(4096));
        let loaded = exact.load_cnf_bounded(&cnf).unwrap();
        assert_eq!(loaded.num_vars(), 4096);
        assert_eq!(loaded.stats().work_ticks(), 4096);
    }

    #[test]
    fn bounded_incremental_unit_stops_before_propagation_or_mid_watch_list() {
        let x = Var::from_index(0).positive();
        let fanout = 128;
        let cost = 3 + 1 + 2 * u64::from(fanout);
        for ticks in [3, 17, cost] {
            let mut s = Solver::new(Config::baseline());
            for i in 1..=fanout {
                s.add_clause(&[!x, Var::from_index(i).positive()]);
            }
            let before = s.stats().work_ticks();
            let result = s.add_clause_bounded(&[x], ticks);
            assert_eq!(s.stats().work_ticks() - before, ticks);
            if ticks == cost {
                assert_eq!(result, Ok(true));
                assert_eq!(s.solve_with_assumptions(&[!Var::from_index(fanout).positive()]), Status::Unsat);
            } else {
                assert_eq!(result, Err(LoadStop::TickLimit(ticks)));
                assert_eq!(s.stats().propagations, u64::from(ticks > 3));
                assert_eq!(s.solve(), Status::Unknown, "an incomplete watch list cannot be reused");
            }
        }
    }

    #[test]
    fn bounded_load_reserves_high_unit_growth_before_propagating() {
        let mut cnf = Cnf::with_vars(4100);
        cnf.add_clause(&lits(&[4096]));
        let mut tiny = Solver::default();
        tiny.set_tick_limit(Some(3));
        assert_eq!(tiny.load_cnf_bounded(&cnf).err(), Some(LoadStop::TickLimit(3)));

        // Allow the clause scan, then cancel before the variable allocation.
        let mut cancelled = Solver::default();
        let scanned = AtomicBool::new(false);
        cancelled.set_terminate_callback(Some(Arc::new(move || scanned.swap(true, Ordering::Relaxed))));
        assert_eq!(cancelled.load_cnf_bounded(&cnf).err(), Some(LoadStop::Interrupted(3)));

        // A lower unit reuses the allocated prefix. Only four trailing
        // variables remain to initialize after the two units propagate.
        cnf.add_clause(&lits(&[2]));
        let mut short = Solver::default();
        short.set_tick_limit(Some(4096 + 8 + 3));
        assert_eq!(short.load_cnf_bounded(&cnf).err(), Some(LoadStop::TickLimit(4096 + 8)));
        let mut exact = Solver::default();
        exact.set_tick_limit(Some(4100 + 8));
        let loaded = exact.load_cnf_bounded(&cnf).unwrap();
        assert_eq!(loaded.num_vars(), 4100);
        assert_eq!(loaded.stats().work_ticks(), 4100 + 8);
        assert_eq!(loaded.stats().propagations, 2);
    }

    #[test]
    fn one_shot_termination_in_subsumption_is_latched() {
        use std::sync::atomic::AtomicUsize;
        let mut solver = Solver::new(Config { subsume: true, lucky: false, ..Config::baseline() });
        solver.add_clause(&lits(&[1, 2]));
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        solver.set_terminate_callback(Some(Arc::new(move || counter.fetch_add(1, Ordering::Relaxed) == 1)));
        assert_eq!(solver.solve(), Status::Unknown);
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert_eq!(solver.solve(), Status::Sat);
    }

    #[test]
    fn learned_export_maps_external_variables_and_rejects_extensions() {
        let mut solver = Solver::new(Config::baseline());
        solver.ensure_vars(2);
        solver.ensure_internal_vars(3);
        solver.external_to_internal = Some(vec![0, 2]);
        let output = Arc::new(std::sync::Mutex::new(Vec::<Vec<Lit>>::new()));
        let captured = output.clone();
        let callback: Arc<LearnFn> = Arc::new(move |clause| captured.lock().unwrap().push(clause.to_vec()));
        solver.export_learnt(&lits(&[1, -3]), &callback);
        solver.export_learnt(&lits(&[1, 2]), &callback);
        assert_eq!(*output.lock().unwrap(), vec![lits(&[1, -2])]);
    }

    #[test]
    fn eager_subsumption_preserves_trail_reasons() {
        let mut s = Solver::new(Config { eager_subsume: true, ..Config::baseline() });
        s.ensure_vars(4);
        let locked = s.db.alloc(&lits(&[1, 2, 3]), true, 3);
        let unlocked = s.db.alloc(&lits(&[1, 2, 4]), true, 3);
        s.attach(locked);
        s.attach(unlocked);
        s.recent_learnts = [locked, unlocked, ClauseRef::NONE, ClauseRef::NONE];
        s.new_decision_level();
        s.assign(lits(&[-2])[0], ClauseRef::NONE);
        s.assign(lits(&[-3])[0], ClauseRef::NONE);
        s.assign(lits(&[1])[0], locked);
        s.eagerly_subsume(&lits(&[1, 2]));
        assert!(!s.db.is_deleted(locked));
        assert!(s.db.is_deleted(unlocked));
        assert_eq!(s.stats.eager_subsumed, 1);
    }

    #[test]
    fn kissat_retention_ages_tiers_by_use() {
        let config = Config::baseline();
        let mut db = ClauseDb::default();
        let tier1 = db.alloc(&lits(&[1, 2, 3]), true, 2);
        let tier2 = db.alloc(&lits(&[1, 2, 4]), true, 6);
        let tier3 = db.alloc(&lits(&[1, 2, 5]), true, 7);
        let binary = db.alloc(&lits(&[1, 6]), true, 7);
        for cref in [tier1, tier2, tier3] {
            db.set_used(cref, MAX_USED);
        }
        // Tier 3 is a candidate even right after its use; binaries are never candidates.
        assert!(!kissat_keeps(&mut db, &config, tier3));
        assert!(kissat_keeps(&mut db, &config, binary));
        // Tier 2 survives the two reductions after its last use.
        assert!(kissat_keeps(&mut db, &config, tier2));
        assert!(kissat_keeps(&mut db, &config, tier2));
        assert!(!kissat_keeps(&mut db, &config, tier2));
        // Tier 1 survives while its counter, set to 31 by the use, is nonzero.
        for _ in 0..MAX_USED {
            assert!(kissat_keeps(&mut db, &config, tier1));
        }
        assert!(!kissat_keeps(&mut db, &config, tier1));
        // A reason clause is never a candidate.
        let reason = db.alloc(&lits(&[1, 7, 8]), true, 9);
        db.set_locked(reason, true);
        assert!(kissat_keeps(&mut db, &config, reason));
    }

    #[test]
    fn kissat_interval_grows_with_square_root_of_reductions() {
        let mut s = Solver::new(Config { reduce_sqrt_interval: true, reduce_base: 100, ..Config::baseline() });
        assert_eq!(s.next_reduce, 100);
        let mut gaps = Vec::new();
        for _ in 0..4 {
            s.stats.conflicts = s.next_reduce;
            s.reduce_db();
            gaps.push(s.next_reduce - s.stats.conflicts);
        }
        assert_eq!(gaps, vec![100, 141, 173, 200]);
    }

    #[test]
    fn kissat_counter_is_set_by_learning_and_ages_while_a_reason() {
        let mut s = Solver::new(Config { reduce_kissat_used: true, ..Config::baseline() });
        s.ensure_vars(7);
        s.new_decision_level();
        for lit in lits(&[-1, -2, -3]) {
            s.assign(lit, ClauseRef::NONE);
        }
        // A tier-3 learnt clause, worse ranked than the other candidate below.
        s.learnt = lits(&[4, 1, 2, 3]);
        s.learn(9);
        let reason = *s.learnts.last().unwrap();
        assert_eq!(s.db.used(reason), MAX_USED);
        let other = s.db.alloc(&lits(&[5, 6, 7]), true, 7);
        s.attach(other);
        s.learnts.push(other);
        // With two candidates one is deleted, and it would be the reason if it were not locked.
        s.reduce_db();
        assert!(!s.db.is_deleted(reason));
        assert_eq!(s.db.used(reason), MAX_USED - 1);
    }

    #[test]
    fn kissat_fraction_truncates_like_kissat() {
        // Reduction 91 removes 90 - 40 / log10(100) = 70 percent; kissat computes
        // 90 * (70 / 100) = 62.99... and truncates to 62.
        let mut s = Solver::new(Config { reduce_fraction_growth: true, ..Config::baseline() });
        s.ensure_vars(92);
        for i in 0..90 {
            let cref = s.db.alloc(&lits(&[1, 2, 3 + i]), true, 7);
            s.attach(cref);
            s.learnts.push(cref);
        }
        s.stats.reductions = 90;
        s.reduce_db();
        assert_eq!(s.learnts.len(), 90 - 62);
    }

    /// Runs `rounds` reductions over `n` learnt clauses of one LBD, all just used, and
    /// returns how many are deleted in each round.
    fn kissat_deletions_per_round(lbd: u32, n: usize, rounds: usize) -> Vec<usize> {
        let mut s = Solver::new(Config { reduce_kissat_used: true, ..Config::baseline() });
        s.ensure_vars(n as u32 + 2);
        for i in 0..n as i32 {
            let cref = s.db.alloc(&lits(&[1, 2, 3 + i]), true, lbd);
            s.db.set_used(cref, MAX_USED);
            s.attach(cref);
            s.learnts.push(cref);
        }
        // Garbage collection relocates clauses, so count the surviving learnt list.
        let mut deleted = Vec::new();
        for _ in 0..rounds {
            let before = s.learnts.len();
            s.reduce_db();
            deleted.push(before - s.learnts.len());
        }
        deleted
    }

    #[test]
    fn kissat_tiers_expire_through_reduce_db() {
        // Tier 1 (LBD 2): kept for 31 reductions after its use, then half of the candidates go.
        let tier1 = kissat_deletions_per_round(2, 8, 33);
        assert_eq!(tier1[..31], [0; 31]);
        assert_eq!(tier1[31..], [4, 2]);
        // Tier 2 (LBD 6): kept for two reductions after its use.
        assert_eq!(kissat_deletions_per_round(6, 8, 4), vec![0, 0, 4, 2]);
        // Tier 3 (LBD 7): a candidate at once, despite the use.
        assert_eq!(kissat_deletions_per_round(7, 8, 2), vec![4, 2]);
    }

    #[test]
    fn complete_assignment_precedes_policy_restart() {
        for focused_vmtf in [false, true] {
            let mut s = Solver::new(Config {
                kissat_restarts: true,
                focused_vmtf,
                mode: ModePolicy::Focused,
                rephase_int: 0,
                ..Config::baseline()
            });
            s.ensure_vars(1);
            s.new_decision_level();
            s.assign(Var::from_index(0).positive(), ClauseRef::NONE);
            s.stats.conflicts = 1;
            assert!(matches!(s.search(0), Episode::Done(Status::Sat)));
            assert_eq!(s.stats.restarts, 0);
            assert_eq!(s.model_value(Var::from_index(0).positive()), Some(true));
        }
    }

    #[test]
    fn vetoed_restart_does_not_consume_luby_interval() {
        // A completed query re-run before adding a variable must not change the stable
        // Luby schedule: the vetoed restart (no branch candidate) used to advance it.
        let restarts = |extra_completed_query: bool| {
            let mut s = Solver::new(Config {
                kissat_restarts: true,
                mode: ModePolicy::Stable,
                stable_restart_unit: 1,
                subsume: false,
                rephase_int: 0,
                vivify_int: 0,
                ..Config::baseline()
            });
            for clause in [[1, 2], [1, -2], [-1, 2]] {
                s.add_clause(&lits(&clause));
            }
            assert_eq!(s.solve(), Status::Sat);
            if extra_completed_query {
                assert_eq!(s.solve(), Status::Sat);
            }
            s.ensure_vars(3);
            assert_eq!(s.solve(), Status::Sat);
            s.stats.restarts
        };
        assert_eq!(restarts(false), restarts(true));
    }

    #[test]
    fn each_incremental_call_restarts_the_rephase_cycle() {
        let mut s = Solver::new(Config::baseline());
        s.add_clause(&lits(&[1, 2]));
        assert_eq!(s.solve_with_assumptions(&[]), Status::Sat);
        // Pretend the first call took 37 conflicts, rephased five times and left the next
        // rephase far away.
        s.stats.conflicts = 37;
        s.rephase_count = 5;
        s.rephases = 5;
        s.next_rephase = 37 + 100 * s.config.rephase_int;
        assert_eq!(s.solve_with_assumptions(&lits(&[-1])), Status::Sat);
        assert_eq!(s.stats.conflicts, 37);
        assert_eq!(s.rephase_count, 0);
        assert_eq!(s.next_rephase, 37 + s.config.rephase_int);
        // Spacing still follows the lifetime count.
        s.rephase();
        assert_eq!(s.rephase_count, 1);
        assert_eq!(s.next_rephase, s.stats.conflicts + 7 * s.config.rephase_int);
    }

    #[test]
    fn switching_modes_resets_decision_rate_baseline() {
        let mut s = Solver::new(Config { bump_reasons: true, ..Config::baseline() });
        s.stats.decisions = 7;
        s.switch_mode();
        assert_eq!(s.decision_rate_saved[1], 7);
        s.stats.decisions = 200;
        s.switch_mode();
        assert_eq!(s.decision_rate_saved[0], 200);
        s.stats.decisions += 2;
        s.bump_analyzed(&[]);
        let rate = s.decision_rate_biased[0] / (1.0 - s.decision_rate_exp[0]);
        assert!((rate - 2.0).abs() < 1e-9);
    }

    #[test]
    fn shrinking_bumps_replacement_uip() {
        for (focused_vmtf, bump_reasons) in [(true, false), (false, true)] {
            let mut s = Solver::new(Config { focused_vmtf, bump_reasons, ..Config::baseline() });
            s.ensure_vars(4);
            let [p, a, b, current] = [0, 1, 2, 3].map(|v| Var::from_index(v).positive());
            s.new_decision_level();
            s.assign(p, ClauseRef::NONE);
            let ar = s.db.alloc(&[!p, a], false, 0);
            let br = s.db.alloc(&[!p, b], false, 0);
            s.assign(a, ar);
            s.assign(b, br);
            s.new_decision_level();
            s.assign(current, ClauseRef::NONE);
            s.seen[a.var().index()] = true;
            s.seen[b.var().index()] = true;
            let mut learnt = vec![!current, !a, !b];
            s.shrink_clause(&mut learnt);
            assert_eq!(learnt, [!current, !p]);
            assert!(s.bumped_mark[p.var().index()]);
            assert!(s.bumped.contains(&p.var().index()));
        }
    }

    #[test]
    fn restart_average_is_bias_corrected() {
        let mut avg = RestartAverage::default();
        avg.update(3.0, 1.0 / 33.0);
        assert!((avg.value - 3.0).abs() < 1e-12);
        avg.update(9.0, 1.0 / 33.0);
        assert!((avg.value - (3.0 * 32.0 + 9.0 * 33.0) / 65.0).abs() < 1e-12);
    }

    #[test]
    fn restart_reuses_only_higher_priority_decisions() {
        for vmtf in [false, true] {
            let mut s = Solver::new(Config { kissat_restarts: true, focused_vmtf: vmtf, ..Config::baseline() });
            s.ensure_vars(3);
            let decisions = if vmtf { [2, 1] } else { [0, 1] };
            if !vmtf {
                for (v, score) in [3.0, 2.0, 1.0].into_iter().enumerate() {
                    s.activity[v] = score;
                    s.heap.increased(v as u32, &s.activity);
                }
            }
            for v in decisions {
                s.new_decision_level();
                s.assign(Var::from_index(v).positive(), ClauseRef::NONE);
            }
            assert_eq!(s.restart_reuse_level(), Some(2));
            if vmtf {
                s.vmtf.bump(0, true);
            } else {
                s.activity[2] = 2.5;
                s.heap.increased(2, &s.activity);
            }
            assert_eq!(s.restart_reuse_level(), Some(if vmtf { 0 } else { 1 }));
        }
    }

    #[test]
    fn cached_model_is_fixed_before_user_variables_grow() {
        for factor in [false, true] {
            let mut s = Solver::new(Config { factor, subsume: false, ..Config::baseline() });
            if factor {
                for a in 0..3 {
                    for b in 3..6 {
                        s.add_clause(&[Var::from_index(a).positive(), Var::from_index(b).positive()]);
                    }
                }
            } else {
                s.add_clause(&lits(&[1]));
            }
            assert_eq!(s.solve(), Status::Sat);
            if factor {
                assert!(s.stats.factor_variables > 0);
            }
            let old = s.model().unwrap();
            let new = s.new_var();
            assert_eq!(s.model_value(new.positive()), None);
            assert_eq!(s.model().unwrap(), old);
            s.add_clause(&[Var::from_index(new.index() as u32 + 2).positive()]);
            assert_eq!(s.model().unwrap(), old);
        }
    }

    #[test]
    fn permanent_unsat_does_not_grow_user_variables() {
        let mut s = Solver::default();
        assert!(!s.add_clause(&[]));
        assert!(!s.add_clause(&[Var::from_index(999_999).positive()]));
        assert_eq!(s.num_vars(), 0);
        assert!(!s.add_cnf(&Cnf::with_vars(1_000_000)));
        assert_eq!(s.num_vars(), 0);
    }

    #[test]
    fn identity_failed_assumptions_skip_remap() {
        let mut s = Solver::default();
        s.ensure_vars(10_000);
        s.add_clause(&lits(&[1]));
        for _ in 0..1000 {
            assert!(!s.failed_needs_remap());
            assert_eq!(s.solve_with_assumptions(&lits(&[-1])), Status::Unsat);
            assert_eq!(s.failed_assumptions(), lits(&[-1]));
        }
        s.external_to_internal = Some((0..s.external_vars).collect());
        assert!(s.failed_needs_remap());
        assert_eq!(s.solve_with_assumptions(&lits(&[-1])), Status::Unsat);
        assert_eq!(s.failed_assumptions(), lits(&[-1]));
    }

    #[test]
    fn propagation_accounts_only_visited_watches_even_on_conflict() {
        for initial in [0, u64::MAX - 1] {
            let mut s = Solver::new(Config::baseline());
            s.ensure_vars(4);
            for clause in [&[1, 2][..], &[1, 3], &[1, 4]] {
                let cref = s.db.alloc(&lits(clause), false, 0);
                s.attach(cref);
            }
            s.assign(lits(&[-1])[0], ClauseRef::NONE);
            s.assign(lits(&[2])[0], ClauseRef::NONE);
            s.assign(lits(&[-3])[0], ClauseRef::NONE);
            s.stats.work_extra = initial;
            assert!(s.propagate().is_some());
            assert_eq!(s.stats.work_extra, initial.saturating_add(2));
        }
    }

    #[test]
    fn retained_satisfied_replacement_does_not_hide_a_unit_after_backtracking() {
        let mut s = Solver::new(Config { retain_satisfied_watch: true, ..Config::baseline() });
        let [a, b, c] = [0, 1, 2].map(|v| Var::from_index(v).positive());
        s.add_clause(&[a, b, c]);
        let cref = s.watches[a.code()][0].cref();
        s.new_decision_level();
        s.assign(c, ClauseRef::NONE);
        assert!(s.propagate().is_none());
        s.new_decision_level();
        s.assign(!a, ClauseRef::NONE);
        assert!(s.propagate().is_none());
        assert_eq!(s.stats.retained_satisfied_watches, 1);
        assert_eq!(s.db.lits(cref), &[a, b, c]);
        assert_eq!(s.watches[a.code()][0].blocker, c);
        assert!(s.watches[c.code()].is_empty());
        s.cancel_until(0);
        s.new_decision_level();
        s.assign(!c, ClauseRef::NONE);
        assert!(s.propagate().is_none());
        s.new_decision_level();
        s.assign(!a, ClauseRef::NONE);
        assert!(s.propagate().is_none());
        assert_eq!(s.value(b), 1);
        assert_eq!(s.reason[b.var().index()], cref);
    }

    #[test]
    fn retained_blocker_can_be_queued_at_the_same_level_on_a_wrapped_scan() {
        let mut s =
            Solver::new(Config { retain_satisfied_watch: true, watch_saved_position: true, ..Config::baseline() });
        let n = SAVED_POSITION_MIN_LEN as i32;
        let clause = lits(&(1..=n).collect::<Vec<_>>());
        s.add_clause(&clause);
        let cref = s.watches[clause[0].code()][0].cref();
        s.db.set_saved_position(cref, clause.len() - 1);
        s.add_clause(&lits(&[-n]));
        let d = n + 1;
        s.add_clause(&lits(&[-d, -1]));
        s.add_clause(&lits(&[-d, 3]));
        s.new_decision_level();
        s.assign(lits(&[d])[0], ClauseRef::NONE);
        assert!(s.propagate().is_none());
        assert_eq!(s.stats.retained_satisfied_watches, 1);
        assert_eq!(s.stats.watch_replacement_probes, 2);
        assert_eq!(s.db.saved_position(cref), 3);
        assert_eq!(s.db.lits(cref), clause);
    }

    #[test]
    fn conflict_after_a_move_and_retention_keeps_the_untouched_tail() {
        let mut s = Solver::new(Config { retain_satisfied_watch: true, ..Config::baseline() });
        // When a is falsified the first watch moves, the second stays, the
        // third conflicts. The last binary is still needed after rollback.
        for clause in [&[1, 2, 3][..], &[1, 4, 5], &[1, 6], &[1, 7], &[-8, -1], &[-8, -6]] {
            s.add_clause(&lits(clause));
        }
        s.new_decision_level();
        s.assign(lits(&[5])[0], ClauseRef::NONE);
        assert!(s.propagate().is_none());
        s.new_decision_level();
        s.assign(lits(&[8])[0], ClauseRef::NONE);
        assert!(s.propagate().is_some());
        assert_eq!(s.stats.retained_satisfied_watches, 1);
        s.cancel_until(0);
        s.new_decision_level();
        s.assign(lits(&[-1])[0], ClauseRef::NONE);
        assert!(s.propagate().is_none());
        assert_eq!(s.value(lits(&[7])[0]), 1);
    }

    #[test]
    fn saved_watch_position_wraps_and_advances() {
        let mut s = Solver::new(Config { watch_saved_position: true, ..Config::baseline() });
        s.ensure_vars(SAVED_POSITION_MIN_LEN as u32);
        let clause = lits(&(1..=SAVED_POSITION_MIN_LEN as i32).collect::<Vec<_>>());
        let cref = s.db.alloc(&clause, false, 0);
        s.attach(cref);
        s.db.set_saved_position(cref, SAVED_POSITION_MIN_LEN - 1);
        s.assign(lits(&[-(SAVED_POSITION_MIN_LEN as i32)])[0], ClauseRef::NONE);
        s.assign(lits(&[-1])[0], ClauseRef::NONE);
        assert!(s.propagate().is_none());
        assert!(s.db.lits(cref)[..2].contains(&lits(&[3])[0]));
        assert_eq!(s.db.saved_position(cref), 3);
        assert_eq!(s.stats.watch_replacement_probes, 2);
    }

    #[test]
    fn restart_stops_after_subsumption_conflict() {
        let config = Config { inprocess_int: 1, vivify_int: 1, ..Config::baseline() };
        let mut solver = Solver::new(config);
        for clause in [&[1, 2][..], &[-1, 2], &[1, -2], &[-1, -2]] {
            solver.add_clause(&lits(clause));
        }
        solver.stats.conflicts = 1;
        solver.on_restart();
        assert!(!solver.ok);
        assert_eq!(solver.stats.vivify_rounds, 0);
    }

    #[test]
    fn vivification_drops_implied_false_literal_with_proof() {
        use std::sync::Mutex;

        #[derive(Clone)]
        struct Buffer(Arc<Mutex<Vec<u8>>>);
        impl Write for Buffer {
            fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(data);
                Ok(data.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let mut cnf = Cnf::with_vars(5);
        for clause in [&[1, 2, 3][..], &[1, -2], &[4, 5], &[4, -5], &[-4, 5], &[-4, -5]] {
            cnf.add_clause(&lits(clause));
        }
        let output = Buffer(Arc::new(Mutex::new(Vec::new())));
        let mut s = Solver::default();
        s.set_proof(Box::new(output.clone()), ProofFormat::Text);
        s.add_cnf(&cnf);
        // A learnt copy of an input clause; like any learnt clause it must be in the
        // proof, or later deletions of both copies would delete an absent clause.
        let original = s.db.alloc(&lits(&[1, 2, 3]), true, 3);
        s.proof.as_mut().unwrap().add(&lits(&[1, 2, 3]));
        s.attach(original);
        s.learnts.push(original);
        s.vivify();
        assert_eq!(s.stats.vivify_shortened, 1);
        assert_eq!(s.db.lits(s.learnts[0]), lits(&[1, 3]));
        assert_eq!(s.solve(), Status::Unsat);
        s.finish_proof().unwrap();
        let proof = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();
        sat_testkit::rup::check_drup(&cnf, &proof).unwrap();
    }

    #[test]
    fn deleted_watch_cleanup_handles_moved_watches_and_relocates_reasons() {
        let mut s = Solver::default();
        s.ensure_vars(6);
        let moved = s.db.alloc(&lits(&[1, 2, 3]), false, 0);
        let binary = s.db.alloc(&lits(&[2, 4]), false, 0);
        let reason = s.db.alloc(&lits(&[5, 6]), false, 0);
        for cref in [moved, binary, reason] {
            s.attach(cref);
        }
        s.assign(lits(&[-1])[0], ClauseRef::NONE);
        s.assign(lits(&[-6])[0], ClauseRef::NONE);
        assert!(s.propagate().is_none());
        assert!(s.db.lits(moved)[..2].contains(&lits(&[3])[0]));
        assert_eq!(s.reason[4], reason);
        s.delete_clause(moved);
        s.delete_clause(binary);
        s.remove_deleted_watches();
        s.maybe_collect_garbage();
        assert_eq!(s.stats.garbage_collections, 1);
        let relocated = s.reason[4];
        assert_eq!(s.db.lits(relocated), lits(&[5, 6]));
        assert!(s.watches.iter().flatten().all(|w| w.cref() == relocated && w.is_binary()));
    }

    #[test]
    fn vivification_watch_scans_consume_budget_not_search_ticks() {
        let config = Config { vivify_min_effort: 1, vivify_effort_permille: 0, ..Config::baseline() };
        let mut s = Solver::new(config);
        s.ensure_vars(6);
        for clause in [&[1, 2, 3][..], &[1, 2, 4], &[1, 2, 5], &[1, 2, 6]] {
            let cref = s.db.alloc(&lits(clause), true, 3);
            s.attach(cref);
            s.learnts.push(cref);
        }
        s.mode_budget = 1;
        s.vivify();
        assert_eq!(s.stats.vivify_candidates, 1);
        assert!(s.stats.vivify_ticks >= 8);
        assert_eq!(s.search_ticks(), 0);
        assert!(!s.mode_switch_due());
        assert_eq!(s.stats.simplifications, 0);
    }

    #[test]
    fn vivification_honours_termination_before_a_round() {
        let mut s = Solver::default();
        s.ensure_vars(3);
        let cref = s.db.alloc(&lits(&[1, 2, 3]), true, 3);
        s.attach(cref);
        s.learnts.push(cref);
        s.set_terminate_flag(Arc::new(AtomicBool::new(true)));
        s.vivify();
        assert_eq!(s.stats.vivify_candidates, 0);
        assert!(!s.db.is_vivified(cref));
        assert_eq!(s.decision_level(), 0);
    }

    #[test]
    fn luby_prefix() {
        let seq: Vec<u64> = (0..15).map(luby).collect();
        assert_eq!(seq, [1, 1, 2, 1, 1, 2, 4, 1, 1, 2, 1, 1, 2, 4, 8]);
    }

    #[test]
    fn trivial_cases() {
        let mut s = Solver::default();
        assert_eq!(s.solve(), Status::Sat);
        assert!(s.add_clause(&lits(&[1, 2])));
        assert!(s.add_clause(&lits(&[-1])));
        assert_eq!(s.solve(), Status::Sat);
        assert_eq!(s.model_value(Lit::from_dimacs(2).unwrap()), Some(true));
        assert!(!s.add_clause(&lits(&[-2])));
        assert_eq!(s.solve(), Status::Unsat);
    }

    #[test]
    fn assumptions_and_failed_core() {
        let mut s = Solver::default();
        s.add_clause(&lits(&[-1, 2]));
        s.add_clause(&lits(&[-2, 3]));
        assert_eq!(s.solve_with_assumptions(&lits(&[1, -3, 4])), Status::Unsat);
        let mut failed = s.failed_assumptions().to_vec();
        failed.sort();
        assert_eq!(failed, lits(&[1, -3]));
        assert_eq!(s.solve_with_assumptions(&lits(&[1])), Status::Sat);
        assert_eq!(s.solve_with_assumptions(&lits(&[4, -4])), Status::Unsat);
        assert_eq!(s.solve(), Status::Sat);
    }

    /// The first solve tries its assumptions by unit propagation before root
    /// preprocessing. Its answers agree with brute force, and an assumption failure
    /// reports assumptions that alone contradict the formula.
    #[test]
    fn assumptions_refuted_before_preprocessing_have_sound_failed_sets() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move |n: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % n
        };
        let satisfiable = |clauses: &[Vec<i32>], units: &[i32]| {
            (0..1u32 << 8).any(|bits| {
                let holds = |l: i32| (bits >> (l.unsigned_abs() - 1) & 1 == 1) == (l > 0);
                units.iter().all(|&l| holds(l)) && clauses.iter().all(|c| c.iter().any(|&l| holds(l)))
            })
        };
        let mut early = 0;
        for _ in 0..400 {
            let lit = |next: &mut dyn FnMut(u64) -> u64| {
                let v = next(8) as i32 + 1;
                if next(2) == 0 { v } else { -v }
            };
            let clauses: Vec<Vec<i32>> = (0..14).map(|_| (0..2 + next(2)).map(|_| lit(&mut next)).collect()).collect();
            let assumptions: Vec<i32> = (0..1 + next(4)).map(|_| lit(&mut next)).collect();
            let mut s = Solver::default();
            for c in &clauses {
                s.add_clause(&lits(c));
            }
            let status = s.solve_with_assumptions(&lits(&assumptions));
            assert_ne!(status, Status::Unknown);
            assert_eq!(status == Status::Sat, satisfiable(&clauses, &assumptions), "{clauses:?} {assumptions:?}");
            if status == Status::Unsat && satisfiable(&clauses, &[]) {
                let failed: Vec<i32> = s.failed_assumptions().iter().map(|l| l.to_dimacs()).collect();
                assert!(!failed.is_empty() && failed.iter().all(|l| assumptions.contains(l)), "{failed:?}");
                assert!(!satisfiable(&clauses, &failed), "{clauses:?} {failed:?}");
                early += usize::from(s.stats.probe_rounds == 0);
            }
        }
        assert!(early > 20, "propagation refuted only {early} queries before preprocessing");
    }

    /// Review regression: the assumption probe used to answer even when a limit
    /// already stopped the solve (the solve before it returned `Unknown`).
    #[test]
    fn assumption_probe_honours_limits() {
        let mut s = Solver::default();
        s.add_clause(&lits(&[1]));
        s.set_conflict_limit(Some(0));
        assert_eq!(s.solve_with_assumptions(&lits(&[-1])), Status::Unknown);
        s.set_conflict_limit(None);
        assert_eq!(s.solve_with_assumptions(&lits(&[-1])), Status::Unsat);
    }

    /// Review regression: a probe that exhausted the work budget while propagating an
    /// assumption still went on and returned a refutation.
    #[test]
    fn assumption_probe_gives_up_once_its_propagation_exhausts_the_budget() {
        let mut s = Solver::default();
        s.add_clause(&lits(&[1]));
        for c in [[-2, 4], [-4, 5], [-5, 6], [-6, 7]] {
            s.add_clause(&lits(&c));
        }
        s.set_tick_limit(Some(s.stats().work_ticks() + 1));
        assert_eq!(s.solve_with_assumptions(&lits(&[2, 3, -1])), Status::Unknown);
        s.set_tick_limit(None);
        assert_eq!(s.solve_with_assumptions(&lits(&[2, 3, -1])), Status::Unsat);
        assert_eq!(s.failed_assumptions(), lits(&[-1]).as_slice());
    }

    /// Review regression: a root conflict the probe's propagation found was dropped
    /// (the queue had already moved past it), and search then answered `Sat` with a
    /// falsified clause.
    #[test]
    fn assumption_probe_marks_a_pending_root_conflict() {
        let mut s = Solver::new(Config {
            probe: false,
            congruence: false,
            cut_sweep: CutSweep::Off,
            sweep: false,
            factor: false,
            eliminate: false,
            subsume: false,
            lucky: false,
            substitute: true,
            ..Config::baseline()
        });
        for c in [[1, 2], [1, -2], [-1, 2], [-1, -2]] {
            s.add_clause(&lits(&c));
        }
        s.ensure_vars(3);
        // Root assignments still queued, as search leaves learnt units when a limit stops
        // it: (-1 | -2) is falsified.
        s.assign(Lit::from_dimacs(1).unwrap(), ClauseRef::NONE);
        s.assign(Lit::from_dimacs(2).unwrap(), ClauseRef::NONE);
        assert_eq!(s.solve_with_assumptions(&lits(&[3])), Status::Unsat);
        assert!(!s.ok);
        assert!(s.failed_assumptions().is_empty());
    }

    #[test]
    fn repeated_true_assumptions_open_more_levels_than_variables() {
        // Review regression: four empty levels for the repeated `1`, then a conflict at
        // level 5 with only 3 variables used to overflow the LBD stamp array.
        let mut s = Solver::default();
        s.add_clause(&lits(&[2, 3]));
        s.add_clause(&lits(&[2, -3]));
        assert_eq!(s.solve_with_assumptions(&lits(&[1, 1, 1, 1, -2])), Status::Unsat);
        assert_eq!(s.failed_assumptions(), lits(&[-2]).as_slice());
    }

    #[test]
    fn zero_conflict_budget_stops_before_branching() {
        let mut s = Solver::default();
        s.ensure_vars(100);
        s.set_conflict_limit(Some(0));
        assert_eq!(s.solve(), Status::Unknown);
        assert_eq!(s.stats().decisions, 0);
        s.set_conflict_limit(None);
        assert_eq!(s.solve(), Status::Sat);
    }

    #[test]
    fn reused_solver_honours_an_expired_deadline() {
        // Review regression: the clock was only sampled every 64 cumulative decisions.
        let mut s = Solver::default();
        s.ensure_vars(1);
        assert_eq!(s.solve(), Status::Sat);
        s.set_deadline(Some(Instant::now()));
        assert_eq!(s.solve_with_assumptions(&lits(&[1])), Status::Unknown);
        assert_eq!(s.solve(), Status::Unknown);
    }
}
