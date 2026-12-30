//! The incremental solver: assertion stack, word-level preprocessing, exhaustive
//! evaluation and propagation probing, bit-blasting with lazy theory refinement,
//! and model validation.
//!
//! Soundness contract:
//! - `Unsat` comes from the rewriter folding an assertion to false, a checked
//!   linear contradiction on a relaxation, an exhaustive search of a sound
//!   over-approximation, or CDCL on a definitional encoding plus valid theory lemmas.
//! - `Sat` is reported only after the model satisfies every original assertion and
//!   assumption under the reference evaluator ([`Model::eval`]).
//! - Any exhausted budget (ticks, refinements, gates, terms) is `Unknown`.
//!   Exhausting the propagation probe only falls through to bit-blasting.

use crate::affine::Anchors;
use crate::array::{self, ForwardConfig, RamDiffOutcome, RamDiffStats, SolveForwardStats, VisibleDiffFormula};
use crate::blast::{Blaster, CdclSink, CnfSink, GateLimit, Sink};
use crate::bv::{BvVal, mask64};
use crate::domain::{self, Domain};
use crate::gf2;
use crate::gf2_linear::assignable;
use crate::gf2_packed::{self, Gf2PackedDecline, Gf2PackedOptions, HardStop};
use crate::linear_bridge::{Basis, BridgeOptions, Scope};
use crate::model::{ArrayModel, Model, Value};
use crate::obligation::{self, ObligationBudget, ObligationContext, ObligationTelemetry};
use crate::online::{self, FreshWitness, OnlineSink, OnlineStats, TheoryLemmaLedger};
use crate::prop;
use crate::term::{FxMap, Kind, Sort, Term, Terms};
use crate::theory::{Assignment, Theory, TheoryStats, word_value};
use crate::word_eval::{CpuWordEvaluator, ProgramCache, WordEvaluator, WordSearch, input_domain};
use sat_types::{Cnf, Lit, Status};
use std::collections::BTreeMap;
use std::collections::hash_map::Entry;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

mod embedded;
mod linear;
pub use linear::LinearFallback;

/// Solver parameters. All limits are deterministic.
#[derive(Clone, Debug)]
pub struct Config {
    /// Work per check: linear work, CDCL ticks and four ticks per new gate.
    pub tick_limit: Option<u64>,
    /// Independent hard caps on optional linear preprocessing. `None` disables
    /// it. Hitting a sub-cap leaves the original residual for ordinary search.
    pub linear: Option<BridgeOptions>,
    /// Optional packed fallback at sparse GF(2) equality caps. Independent of
    /// system factorization; its work shares the check's tick allowance.
    pub gf2_packed: Gf2PackedOptions,
    /// Theory refinement rounds per `check_sat` call.
    pub max_refinements: u64,
    /// Gates over the solver's lifetime.
    pub gate_limit: u64,
    /// Terms the solver's store may hold over its lifetime, the caller's included.
    /// Past it, rewrites that rebuild operands stop (each construction then adds a
    /// bounded number of terms, except that a read through ROM-array overlays still
    /// lowers to one table read per overlay level) and checks return
    /// [`Reason::TermLimit`].
    pub term_limit: u64,
    /// Largest input-domain product the exhaustive evaluator may search; 0 disables it.
    pub exhaustive_limit: u128,
    /// Propagation-based SAT probe steps per check (default 64; 0 disables it).
    /// This budget does not affect the CDCL work limit or the certified CNF.
    pub prop_steps: u64,
    /// ROM reads with at most this many possible addresses are encoded as muxes.
    pub rom_inline_limit: u64,
    /// Lazy refinements of one ROM read before it switches to a value-grouped encoding.
    pub rom_group_after: u32,
    /// Largest address domain for the value-grouped encoding.
    pub rom_group_domain: u64,
    /// Enable model-reconstructing projection of linear pivots and replacement
    /// of operations with a single-use unconstrained operand by fresh variables.
    pub eliminate_unconstrained: bool,
    /// Division and remainder terms at least this wide with a non-constant divisor start
    /// as fresh bits in the incremental engine: congruent pairs get lemmas, then valid
    /// division facts the candidate model violates (`d != 0 => a % d < d`, the
    /// zero-, one- and minus-one-divisor results, remainder signs and magnitudes, the
    /// Euclidean identity), and the divider is encoded only once a candidate model
    /// satisfies those and still contradicts the term. The certified CNF always encodes
    /// dividers eagerly. `u32::MAX` disables it.
    pub lazy_division_width: u32,
    /// Multiplications at least this wide with two non-constant operands start as
    /// fresh bits in the incremental engine: congruent pairs (operands equal in either
    /// order) get lemmas first. Wide products then get bounded guarded facts
    /// and increasing exact low prefixes, finally the complete multiplier.
    /// The certified CNF always encodes multipliers eagerly.
    /// `u32::MAX` disables it. The default equals `lazy_division_width`'s, so the
    /// product of a Euclidean fact is never an eager multiplier.
    pub lazy_mul_width: u32,
    /// Demand-slice narrow `extract(hi, lo, shift(src, sh))` cones in the bit-blaster
    /// instead of blasting the entire barrel shifter.
    pub slice_shifts: bool,
    /// Configuration of the CDCL core.
    pub cdcl: sat_cdcl::Config,
}

impl Config {
    fn builder_term_limit(&self) -> Option<usize> {
        usize::try_from(self.term_limit).ok().filter(|&n| n != usize::MAX)
    }
}

impl Default for Config {
    fn default() -> Config {
        Config {
            tick_limit: None,
            linear: Some(BridgeOptions::default()),
            gf2_packed: Gf2PackedOptions::default(),
            max_refinements: 10_000,
            gate_limit: 5_000_000,
            term_limit: 4_000_000,
            exhaustive_limit: 65_536,
            prop_steps: 64,
            rom_inline_limit: 16,
            rom_group_after: 32,
            rom_group_domain: 512,
            eliminate_unconstrained: true,
            lazy_division_width: 8,
            lazy_mul_width: 8,
            slice_shifts: true,
            cdcl: sat_cdcl::Config::default(),
        }
    }
}

/// How an UNSAT answer was established.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnsatCert {
    /// Trusted SMT verdict from rewriting, verified linear reasoning or CDCL
    /// with theory lemmas. Not an independently replayable CNF refutation.
    SmtUnsat,
    /// Every point of a sound over-approximation of the input domain was evaluated.
    Exhaustive { domain_size: u128 },
}

/// Why a check returned `Unknown`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    TickLimit,
    RefinementLimit,
    GateLimit,
    /// The term store outgrew [`Config::term_limit`].
    TermLimit,
    /// The procedure cannot decide this input (the message says why).
    Incomplete(String),
    /// A candidate model failed validation: an internal error, never an answer.
    Internal(String),
}

impl From<GateLimit> for Reason {
    fn from(limit: GateLimit) -> Self {
        match limit {
            GateLimit::Lifetime => Reason::GateLimit,
            GateLimit::Ticks => Reason::TickLimit,
            GateLimit::Interrupted => Reason::Incomplete("cancelled".into()),
        }
    }
}

impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Reason::TickLimit => f.write_str("tick limit"),
            Reason::RefinementLimit => f.write_str("refinement limit"),
            Reason::GateLimit => f.write_str("gate limit"),
            Reason::TermLimit => f.write_str("term limit"),
            Reason::Incomplete(why) => write!(f, "incomplete: {why}"),
            Reason::Internal(why) => write!(f, "internal error: {why}"),
        }
    }
}

#[derive(Clone, Debug)]
pub enum SolveResult {
    Sat(Model),
    Unsat(UnsatCert),
    Unknown(Reason),
}

impl SolveResult {
    pub fn status(&self) -> Status {
        match self {
            SolveResult::Sat(_) => Status::Sat,
            SolveResult::Unsat(_) => Status::Unsat,
            SolveResult::Unknown(_) => Status::Unknown,
        }
    }

    pub fn model(&self) -> Option<&Model> {
        match self {
            SolveResult::Sat(m) => Some(m),
            SolveResult::Unsat(_) | SolveResult::Unknown(_) => None,
        }
    }
}

/// Last completed check, without retaining its model. SAT follows validation
/// against the original assertions and temporary assumptions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueryOutcome {
    Sat,
    Unsat(UnsatCert),
    Unknown(Reason),
}

/// Solver-lifetime counters, including work on interrupted checks and retired
/// engines. The two `last_*` decline fields retain the most recent decline.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub checks: u64,
    pub rewriter_unsat: u64,
    /// Cumulative solve preparation, not explicit visible-RAM difference calls.
    pub solve_forward: SolveForwardStats,
    /// Scoped equality and difference reasoning during preparation; included in `linear_work`.
    pub bounds_work: u64,
    pub bounds_discharged: u64,
    pub bounds_alias_collapsed: u64,
    pub bounds_cap_exits: u64,
    /// Proper operand occurrences replaced in committed residual rewrites.
    pub embedded_substitutions: u64,
    /// Optional signed-anchor transactions declined at a local cap.
    pub embedded_cap_exits: u64,
    /// Packed equality attempts, including declines.
    pub gf2_packed_attempts: u64,
    /// Exact identities or words with at least one provably different bit.
    pub gf2_packed_proofs: u64,
    /// Packed traversal, word and speculative validation ticks, included in `linear_work`.
    pub gf2_packed_work: u64,
    /// Last packed decline over the solver's lifetime.
    pub gf2_packed_last_decline: Option<Gf2PackedDecline>,
    /// Linear counters accumulate across all checks, including rejected passes.
    pub linear_rounds: u64,
    /// Deterministic ticks: term/normalizer visits, merges, packed words, pivot
    /// scans, modular limbs and bridge/projection work. Not included in CDCL ticks.
    pub linear_work: u64,
    pub linear_row_ops: u64,
    pub linear_col_ops: u64,
    pub linear_fill_in: u64,
    pub linear_limb_work: u64,
    pub linear_exchanges: u64,
    pub linear_basis_builds: u64,
    pub linear_basis_reuses: u64,
    pub linear_eliminated_words: u64,
    pub linear_eliminated_bits: u64,
    pub linear_unsat: u64,
    pub linear_sat: u64,
    pub linear_fallbacks: u64,
    /// Last decline over the solver's lifetime, not reset on a successful check.
    pub linear_last_fallback: Option<LinearFallback>,
    pub exhaustive_checks: u64,
    pub exhaustive_points: u128,
    /// Checks that ran the propagation probe.
    pub prop_runs: u64,
    /// Local moves attempted, including paths that could not change a variable.
    pub prop_steps: u64,
    /// Checks solved by the probe whose model passed validation.
    pub prop_sat: u64,
    pub sat_calls: u64,
    pub refinements: u64,
    pub gates: u64,
    /// Deterministic lifetime counters, including every retired session.
    pub cdcl: crate::CdclCounters,
    /// Alias of `cdcl.work_ticks`, not an additional charge.
    pub cdcl_ticks: u64,
    pub conflicts: u64,
    /// CDCL decisions, excluding the word-level propagation probe.
    pub decisions: u64,
    pub eliminated: u64,
    /// Lazy division terms whose divider was encoded after a contradicting model.
    pub div_refinements: u64,
    /// Congruence lemmas between lazy division terms.
    pub div_congruence_lemmas: u64,
    /// Division facts added for lazy division terms a candidate model contradicted.
    pub div_axiom_lemmas: u64,
    /// Lazy multiplications whose multiplier was encoded after a contradicting model.
    pub mul_refinements: u64,
    /// Congruence lemmas between lazy multiplications.
    pub mul_congruence_lemmas: u64,
    /// Guarded product facts and exact partial products installed.
    pub mul_axiom_lemmas: u64,
    pub mul_prefix_refinements: u64,
    /// Euclidean uniqueness lemmas added from quotient/remainder identities.
    pub euclid_lemmas: u64,
    /// Narrow extracted shifts encoded via demand-sliced mux cones.
    pub sliced_shifts: u64,
    pub theory: TheoryStats,
}

/// Deterministic per-check telemetry (and cumulative counters with latest gauges).
///
/// Work counters are per-check deltas (summed across checks in
/// [`Solver::telemetry`]). `historical_terms` counts the lifetime arena;
/// `historical_selects` and `historical_uapps` count only the current engine.
/// `active_*` describes the original assertions and assumptions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckTelemetry {
    /// One-based solver-local check number, zero before the first check.
    pub query_index: u64,
    pub proof_mode: bool,
    pub outcome: Option<QueryOutcome>,
    pub active_assertions: usize,
    pub active_assumptions: usize,
    pub fresh_terms: usize,
    pub prepared_roots: u64,
    /// Store forwarding during preparation, including family probes.
    pub solve_forward: SolveForwardStats,
    /// B1 traversal, path and affine ticks, included in `linear_work`.
    pub bounds_work: u64,
    /// Contradictory conjunctions and decided non-premise comparisons.
    pub bounds_discharged: u64,
    /// May-alias store reads resolved to a definite hit or miss in committed contextual rewrites.
    pub bounds_alias_collapsed: u64,
    /// Optional bounds transactions declined at a local cap.
    pub bounds_cap_exits: u64,
    /// Replaced operand slots, once per shared DAG parent, after domain and definition propagation.
    pub embedded_substitutions: u64,
    /// Optional signed-anchor transactions declined at a local cap.
    pub embedded_cap_exits: u64,
    pub obligation_rewrites: u64,
    pub obligation_budget_exits: u64,
    pub affine_attempts: u64,
    pub affine_proved: u64,
    pub affine_cap_exits: u64,
    pub gf2_attempts: u64,
    pub gf2_proved: u64,
    pub gf2_cap_exits: u64,
    pub gf2_packed_attempts: u64,
    pub gf2_packed_proofs: u64,
    /// Subset of `linear_work`, not additional ticks.
    pub gf2_packed_work: u64,
    /// Last decline in this check (over the solver's lifetime for cumulative telemetry).
    pub gf2_packed_last_decline: Option<Gf2PackedDecline>,
    /// Per-check delta of [`Stats::linear_work`].
    pub linear_work: u64,
    pub prop_runs: u64,
    pub prop_steps: u64,
    pub prop_sat: u64,
    pub fresh_gates: u64,
    pub cdcl_calls: u64,
    /// Deterministic pass and search counters; ticks overlap by design.
    pub cdcl: crate::CdclCounters,
    /// Inclusive `cdcl.work_ticks`. Never sum this and the breakdown.
    pub cdcl_ticks: u64,
    pub refinements_array: u64,
    pub refinements_rom: u64,
    pub refinements_uf: u64,
    pub refinements_arith: u64,
    pub exhaustive_points: u64,
    /// Static instruction count per executed exhaustive or propagation run, including cache hits.
    pub word_program_ops: u64,
    pub active_terms: usize,
    pub historical_terms: usize,
    pub active_selects: usize,
    pub historical_selects: usize,
    pub active_uapps: usize,
    pub historical_uapps: usize,
    pub family_active: bool,
}

/// Per-check accounting. Neither public telemetry view is a budget or a watermark.
#[derive(Default)]
struct CheckWork {
    tick_limit: Option<u64>,
    proof_mode: bool,
    embedded: embedded::Budget,
    gf2_packed_work: u64,
    other_linear_work: u64,
    packed_attempts: u64,
    packed_proofs: u64,
    packed_last_decline: Option<Gf2PackedDecline>,
}

impl CheckWork {
    fn total_linear(&self) -> u64 {
        self.gf2_packed_work + self.other_linear_work
    }

    /// Even without a tick limit, all linear meters share one representable total.
    fn remaining_ticks(&self) -> u64 {
        self.tick_limit.unwrap_or(u64::MAX).saturating_sub(self.total_linear())
    }

    fn cdcl_budget(&self) -> Option<u64> {
        self.tick_limit.map(|_| self.remaining_ticks())
    }

    /// Base, probe and validation may all share one pass. Drain each delta
    /// exactly once, including work spent before an interruption.
    fn account_packed<T>(
        &mut self,
        pass: &mut gf2_packed::Pass,
        result: Result<T, HardStop>,
    ) -> Result<T, SolveResult> {
        self.gf2_packed_work += pass.take_work();
        self.packed_attempts = pass.attempts;
        self.packed_proofs = pass.proofs;
        self.packed_last_decline = pass.last_decline();
        result.map_err(|stop| match stop {
            HardStop::Cancelled => Solver::interrupted(),
            HardStop::TickLimit => SolveResult::Unknown(Reason::TickLimit),
        })
    }
}

/// Assertions stay fixed on the solver. Temporary assumptions and the
/// preflight snapshot belong to this call only, including early exits.
struct QueryScope<'a> {
    assumptions: &'a [Term],
    before: TelemetrySnapshot,
    family_active: bool,
    preflight_over_limit: bool,
}

struct TelemetrySnapshot {
    terms: usize,
    prop_runs: u64,
    prop_steps: u64,
    prop_sat: u64,
    gates: u64,
    sat_calls: u64,
    cdcl: crate::CdclCounters,
    exhaustive_points: u128,
    theory: TheoryStats,
    extensionality_exclusions: u64,
    arith: u64,
}

/// Only counters owned by the engine need an offset at retirement. All other
/// lifetime counters (including arithmetic refinements) are incremented in place.
#[derive(Default)]
struct Retired {
    gates: u64,
    cdcl: crate::CdclCounters,
    sliced_shifts: u64,
    theory: TheoryStats,
    extensionality_exclusions: u64,
}

/// Policy boundary, outside the propagation hot path. Both engines use
/// identical candidate checks, arithmetic refinement and model construction.
pub(crate) trait SearchSink: Sink {
    fn solver(&self) -> &sat_cdcl::Solver;
    fn solve(&mut self, assumptions: &[Lit], remaining: Option<u64>) -> Status;

    fn deferred(&self, _eq: Term) -> bool {
        false
    }

    fn pending(&mut self) -> Option<(Term, FreshWitness)> {
        None
    }
}

impl SearchSink for CdclSink {
    fn solver(&self) -> &sat_cdcl::Solver {
        &self.solver
    }

    fn solve(&mut self, assumptions: &[Lit], remaining: Option<u64>) -> Status {
        let now = self.work_ticks();
        self.solver.set_tick_limit(remaining.map(|ticks| now.saturating_add(ticks)));
        self.solver.solve_with_assumptions(assumptions)
    }
}

/// Incremental resources shared across checks until `reset_engine`. An
/// online instance instead retires with its frozen atom view after one query.
struct SearchSession<S = CdclSink> {
    blaster: Blaster<S>,
    theory: Theory,
    /// Lazy term pairs that already have a congruence lemma (see [`refine_lazy`]).
    congruent: FxMap<(Term, Term, bool), ()>,
    /// Arithmetic facts already installed for this engine.
    axioms: FxMap<Term, ()>,
    /// Candidate-specific guards cannot postpone the exact circuit forever.
    mul_rounds: FxMap<Term, u8>,
}

impl<S: SearchSink> SearchSession<S> {
    fn new(sink: S, config: &Config, lifetime_gates: u64) -> Self {
        let mut blaster = Blaster::new(sink, lifetime_gates, config.rom_inline_limit);
        blaster.lazy_div_width = usize::try_from(config.lazy_division_width).unwrap_or(usize::MAX);
        blaster.lazy_mul_width = usize::try_from(config.lazy_mul_width).unwrap_or(usize::MAX);
        blaster.slice_shifts = config.slice_shifts;
        Self {
            blaster,
            theory: Theory::new(config.rom_group_after, config.rom_group_domain),
            congruent: FxMap::default(),
            axioms: FxMap::default(),
            mul_rounds: FxMap::default(),
        }
    }
}

/// Reconstruct a linear projection simultaneously, or one single-use variable.
enum Recover {
    LinearBridge(Vec<(Term, Term)>),
    /// `fresh = var + other`.
    Add {
        var: Term,
        fresh: Term,
        other: Term,
    },
    /// `fresh = var - other` (`var_first`) or `other - var`.
    Sub {
        var: Term,
        fresh: Term,
        other: Term,
        var_first: bool,
    },
    /// `fresh = var ^ other`.
    Xor {
        var: Term,
        fresh: Term,
        other: Term,
    },
    /// `fresh = ~var`.
    Not {
        var: Term,
        fresh: Term,
    },
    /// `fresh = -var`.
    Neg {
        var: Term,
        fresh: Term,
    },
    /// `fresh = (var = other)` (a Boolean).
    Eq {
        var: Term,
        fresh: Term,
        other: Term,
    },
}

/// The prepared form of one check.
struct PreparedQuery {
    /// Equivalent to the original roots; this is what gets encoded.
    roots: Vec<Term>,
    /// Domains of declared constants implied by the roots.
    domains: FxMap<Term, Domain>,
    /// Roots that the exhaustive evaluator must still evaluate (the rest are exactly
    /// captured by `domains`).
    evaluate: Vec<Term>,
    /// Eliminations per round, in the order they were found.
    recover: Vec<Vec<Recover>>,
}

#[derive(Default)]
struct Context {
    /// Base-implied substitutions and their memoized applications only.
    memo: FxMap<Term, Term>,
    anchors: Anchors,
    gf2_anchors: gf2::Anchors,
    /// Immutable, unprojected base. Probe rows/facts live only on the stack
    /// of the current solve; no probe recovery ever enters this context.
    linear: Option<Box<Basis>>,
    /// Options under which base demands completed, independent of basis install.
    base_demands_options: Option<crate::linear_bridge::BridgeOptions>,
}

/// Cached active-formula cone counts for a [`Family`]'s immutable assertions.
struct BaseCone {
    seen: FxMap<Term, ()>,
    active_terms: usize,
    active_selects: usize,
    active_uapps: usize,
}

/// Only the assertion prefix survives a check. `lits` may be shorter than
/// `roots` when word-level reasoning sufficed or a gate limit interrupted it.
struct Family {
    original: Vec<Term>,
    base: Option<(PreparedQuery, Context)>,
    lits: Vec<Lit>,
    cone: Option<BaseCone>,
}

/// The solver must recover its immutable assertion prefix even when a caller
/// callback unwinds through search. No probe terms may enter the next check.
struct FamilyScope<'a> {
    solver: &'a mut Solver,
    family: Option<Box<Family>>,
}

impl Drop for FamilyScope<'_> {
    fn drop(&mut self) {
        if let Some(mut family) = self.family.take() {
            family.original.truncate(self.solver.assertions.len());
            self.solver.family = Some(family);
        }
    }
}

struct ProbeScope<'a> {
    base: &'a mut PreparedQuery,
    lits: &'a mut Vec<Lit>,
    roots: usize,
    evaluate: usize,
}

impl Drop for ProbeScope<'_> {
    fn drop(&mut self) {
        self.base.roots.truncate(self.roots);
        self.base.evaluate.truncate(self.evaluate);
        self.lits.truncate(self.roots);
    }
}

pub struct Solver {
    terms: Terms,
    config: Config,
    assertions: Vec<Term>,
    scopes: Vec<usize>,
    engine: Option<SearchSession>,
    retired: Retired,
    online: bool,
    online_stats: OnlineStats,
    online_ledger: Option<TheoryLemmaLedger>,
    family: Option<Box<Family>>,
    evaluator: Box<dyn WordEvaluator>,
    programs: ProgramCache,
    terminate: Option<Arc<AtomicBool>>,
    stats: Stats,
    work: CheckWork,
    last_telemetry: CheckTelemetry,
    cumulative_telemetry: CheckTelemetry,
    last_ram_diff: RamDiffStats,
    cumulative_ram_diff: RamDiffStats,
}

impl Default for Solver {
    fn default() -> Solver {
        Solver::new()
    }
}

impl Deref for Solver {
    type Target = Terms;

    fn deref(&self) -> &Terms {
        &self.terms
    }
}

impl DerefMut for Solver {
    fn deref_mut(&mut self) -> &mut Terms {
        &mut self.terms
    }
}

impl Solver {
    pub fn new() -> Solver {
        Solver::with_config(Config::default())
    }

    pub fn with_config(config: Config) -> Solver {
        let mut terms = Terms::new();
        terms.set_limit(config.builder_term_limit());
        Solver {
            terms,
            config,
            assertions: Vec::new(),
            scopes: Vec::new(),
            engine: None,
            retired: Retired::default(),
            online: false,
            online_stats: OnlineStats::default(),
            online_ledger: None,
            family: None,
            evaluator: Box::new(CpuWordEvaluator),
            programs: ProgramCache::default(),
            terminate: None,
            stats: Stats::default(),
            work: CheckWork::default(),
            last_telemetry: CheckTelemetry::default(),
            cumulative_telemetry: CheckTelemetry::default(),
            last_ram_diff: RamDiffStats::default(),
            cumulative_ram_diff: RamDiffStats::default(),
        }
    }

    pub fn terms(&self) -> &Terms {
        &self.terms
    }

    pub fn terms_mut(&mut self) -> &mut Terms {
        &mut self.terms
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Apply builder limits on return or unwind, including partial changes made by `f`.
    pub fn update_config<R>(&mut self, f: impl FnOnce(&mut Config) -> R) -> R {
        struct SyncLimits<'a>(&'a mut Solver);

        impl Drop for SyncLimits<'_> {
            fn drop(&mut self) {
                self.0.terms.set_limit(self.0.config.builder_term_limit());
            }
        }

        let guard = SyncLimits(self);
        f(&mut guard.0.config)
    }

    /// Set the lifetime term allowance immediately. `None` means unlimited.
    pub fn set_term_limit(&mut self, limit: Option<u64>) {
        self.update_config(|config| config.term_limit = limit.unwrap_or(u64::MAX));
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    /// Snapshot of the last check, unchanged by [`Self::reset_engine`].
    pub fn last_check_telemetry(&self) -> &CheckTelemetry {
        &self.last_telemetry
    }

    pub(crate) fn disjoint_linear_work(&self) -> (u64, u64) {
        (self.work.other_linear_work, self.work.gf2_packed_work)
    }

    /// Lifetime work counters and most recent gauges. Retiring the engine
    /// zeros its two historical gauges, not the last check's snapshot.
    pub fn telemetry(&self) -> &CheckTelemetry {
        &self.cumulative_telemetry
    }

    /// Telemetry from the most recent finite-support visible-RAM difference call.
    pub fn last_ram_diff_stats(&self) -> &RamDiffStats {
        &self.last_ram_diff
    }

    /// Cumulative telemetry across finite-support visible-RAM difference calls.
    pub fn ram_diff_stats(&self) -> &RamDiffStats {
        &self.cumulative_ram_diff
    }

    /// Builds an exact finite-support visible-memory-difference formula for `a` and `b`
    /// using [`ForwardConfig::default`], recording telemetry on this solver.
    pub fn visible_ram_diff(
        &mut self,
        a: Term,
        b: Term,
        visible: impl FnMut(&mut Terms, Term) -> Term,
    ) -> RamDiffOutcome {
        self.visible_ram_diff_with_config(a, b, &ForwardConfig::default(), visible)
    }

    /// Builds an exact finite-support visible-memory-difference formula for `a` and `b`
    /// under `config`, recording telemetry on this solver.
    pub fn visible_ram_diff_with_config(
        &mut self,
        a: Term,
        b: Term,
        config: &ForwardConfig,
        visible: impl FnMut(&mut Terms, Term) -> Term,
    ) -> RamDiffOutcome {
        let outcome = array::visible_ram_diff_with_config(&mut self.terms, a, b, config, visible);
        let stats = match &outcome {
            RamDiffOutcome::Finite { stats, .. } | RamDiffOutcome::Fallback { stats, .. } => stats,
        };
        self.last_ram_diff = stats.clone();
        self.cumulative_ram_diff.accumulate(stats);
        outcome
    }

    /// Like [`Solver::visible_ram_diff_with_config`], falling back cleanly to a
    /// positive-polarity-only Skolem witness on decline.
    ///
    /// Check [`VisibleDiffFormula`] before negating: only [`VisibleDiffFormula::Exact`]
    /// is valid in negative polarity. `visible` must be an extensional predicate of the
    /// index value.
    pub fn visible_ram_diff_or_witness(
        &mut self,
        a: Term,
        b: Term,
        witness_name: &str,
        config: &ForwardConfig,
        visible: impl FnMut(&mut Terms, Term) -> Term,
    ) -> VisibleDiffFormula {
        let formula = array::visible_ram_diff_or_witness(&mut self.terms, a, b, witness_name, config, visible);
        self.last_ram_diff = formula.stats().clone();
        self.cumulative_ram_diff.accumulate(formula.stats());
        formula
    }

    /// Publish absolute totals, never add an active engine's counters twice.
    /// This also covers partially blasted roots and unfinished lemma batches.
    fn publish_engine_stats(&mut self) {
        let Some(engine) = &self.engine else { return };
        let cdcl = engine.blaster.sink.solver.stats().counters();
        let retired = &self.retired;
        self.stats.gates = retired.gates.saturating_add(engine.blaster.gate_count);
        self.stats.cdcl = retired.cdcl.saturating_add(&cdcl);
        self.stats.cdcl_ticks = self.stats.cdcl.work_ticks;
        self.stats.conflicts = self.stats.cdcl.conflicts;
        self.stats.decisions = self.stats.cdcl.decisions;
        self.stats.sliced_shifts = retired.sliced_shifts.saturating_add(engine.blaster.sliced_shifts);
        self.stats.theory = retired.theory.saturating_add(engine.theory.stats);
    }

    fn extensionality_exclusions(&self) -> u64 {
        self.retired
            .extensionality_exclusions
            .saturating_add(self.engine.as_ref().map_or(0, |e| e.theory.extensionality_exclusions))
    }

    fn telemetry_snapshot(&self) -> TelemetrySnapshot {
        let arith = self
            .stats
            .div_refinements
            .saturating_add(self.stats.div_congruence_lemmas)
            .saturating_add(self.stats.div_axiom_lemmas)
            .saturating_add(self.stats.mul_refinements)
            .saturating_add(self.stats.mul_congruence_lemmas)
            .saturating_add(self.stats.mul_axiom_lemmas)
            .saturating_add(self.stats.mul_prefix_refinements)
            .saturating_add(self.stats.euclid_lemmas);
        TelemetrySnapshot {
            terms: self.terms.len(),
            prop_runs: self.stats.prop_runs,
            prop_steps: self.stats.prop_steps,
            prop_sat: self.stats.prop_sat,
            gates: self.stats.gates,
            sat_calls: self.stats.sat_calls,
            cdcl: self.stats.cdcl,
            exhaustive_points: self.stats.exhaustive_points,
            theory: self.stats.theory,
            extensionality_exclusions: self.extensionality_exclusions(),
            arith,
        }
    }

    fn finalize_query(&mut self, scope: QueryScope<'_>, result: &SolveResult) {
        let QueryScope { before, assumptions, family_active, preflight_over_limit } = scope;
        self.publish_engine_stats();
        let after = self.telemetry_snapshot();
        let (active_terms, active_selects, active_uapps) = if preflight_over_limit {
            (0, 0, 0)
        } else if let Some(family) = self.family.as_deref_mut() {
            debug_assert_eq!(family.original.len(), self.assertions.len());
            let cone = family.cone.get_or_insert_with(|| build_base_cone(&self.terms, &self.assertions));
            count_probe_delta(&self.terms, cone, assumptions)
        } else {
            count_active(&self.terms, &self.assertions, assumptions)
        };
        let (historical_selects, historical_uapps) = match &self.engine {
            Some(engine) => (engine.blaster.selects.len(), engine.blaster.applies.len()),
            None => (0, 0),
        };
        let array_before = before
            .theory
            .row_lemmas
            .saturating_add(before.theory.congruence_lemmas)
            .saturating_add(before.theory.extensionality_lemmas)
            .saturating_add(before.extensionality_exclusions);
        let array_after = after
            .theory
            .row_lemmas
            .saturating_add(after.theory.congruence_lemmas)
            .saturating_add(after.theory.extensionality_lemmas)
            .saturating_add(after.extensionality_exclusions);
        let exh_delta = after.exhaustive_points.saturating_sub(before.exhaustive_points);

        let last = &mut self.last_telemetry;
        last.query_index = self.stats.checks;
        last.proof_mode = self.work.proof_mode;
        last.outcome = Some(match result {
            SolveResult::Sat(_) => QueryOutcome::Sat,
            SolveResult::Unsat(cert) => QueryOutcome::Unsat(cert.clone()),
            SolveResult::Unknown(reason) => QueryOutcome::Unknown(reason.clone()),
        });
        last.active_assertions = self.assertions.len();
        last.active_assumptions = assumptions.len();
        last.fresh_terms = after.terms.saturating_sub(before.terms);
        last.prop_runs = after.prop_runs.saturating_sub(before.prop_runs);
        last.prop_steps = after.prop_steps.saturating_sub(before.prop_steps);
        last.prop_sat = after.prop_sat.saturating_sub(before.prop_sat);
        last.linear_work = self.work.total_linear();
        last.gf2_packed_work = self.work.gf2_packed_work;
        last.gf2_packed_attempts = self.work.packed_attempts;
        last.gf2_packed_proofs = self.work.packed_proofs;
        last.gf2_packed_last_decline = self.work.packed_last_decline;
        last.fresh_gates = after.gates.saturating_sub(before.gates);
        last.cdcl_calls = after.sat_calls.saturating_sub(before.sat_calls);
        last.cdcl = after.cdcl.delta_since(&before.cdcl);
        last.cdcl_ticks = last.cdcl.work_ticks;
        last.refinements_array = array_after.saturating_sub(array_before);
        last.refinements_rom = after.theory.rom_lemmas.saturating_sub(before.theory.rom_lemmas);
        last.refinements_uf = after.theory.ackermann_lemmas.saturating_sub(before.theory.ackermann_lemmas);
        last.refinements_arith = after.arith.saturating_sub(before.arith);
        last.exhaustive_points = u64::try_from(exh_delta).unwrap_or(u64::MAX);
        last.active_terms = active_terms;
        last.historical_terms = self.terms.len();
        last.active_selects = active_selects;
        last.historical_selects = historical_selects;
        last.active_uapps = active_uapps;
        last.historical_uapps = historical_uapps;
        last.family_active = family_active;

        let total = &mut self.cumulative_telemetry;
        total.query_index = last.query_index;
        total.proof_mode = last.proof_mode;
        total.outcome.clone_from(&last.outcome);
        total.active_assertions = last.active_assertions;
        total.active_assumptions = last.active_assumptions;
        total.fresh_terms = total.fresh_terms.saturating_add(last.fresh_terms);
        total.prop_runs = after.prop_runs;
        total.prop_steps = after.prop_steps;
        total.prop_sat = after.prop_sat;
        total.prepared_roots = total.prepared_roots.saturating_add(last.prepared_roots);
        total.solve_forward.accumulate(last.solve_forward);
        self.stats.solve_forward = total.solve_forward;
        total.bounds_work = total.bounds_work.saturating_add(last.bounds_work);
        total.bounds_discharged = total.bounds_discharged.saturating_add(last.bounds_discharged);
        total.bounds_alias_collapsed = total.bounds_alias_collapsed.saturating_add(last.bounds_alias_collapsed);
        total.bounds_cap_exits = total.bounds_cap_exits.saturating_add(last.bounds_cap_exits);
        self.stats.bounds_work = total.bounds_work;
        self.stats.bounds_discharged = total.bounds_discharged;
        self.stats.bounds_alias_collapsed = total.bounds_alias_collapsed;
        self.stats.bounds_cap_exits = total.bounds_cap_exits;
        total.embedded_substitutions = total.embedded_substitutions.saturating_add(last.embedded_substitutions);
        total.embedded_cap_exits = total.embedded_cap_exits.saturating_add(last.embedded_cap_exits);
        self.stats.embedded_substitutions = total.embedded_substitutions;
        self.stats.embedded_cap_exits = total.embedded_cap_exits;
        total.obligation_rewrites = total.obligation_rewrites.saturating_add(last.obligation_rewrites);
        total.obligation_budget_exits = total.obligation_budget_exits.saturating_add(last.obligation_budget_exits);
        total.affine_attempts = total.affine_attempts.saturating_add(last.affine_attempts);
        total.affine_proved = total.affine_proved.saturating_add(last.affine_proved);
        total.affine_cap_exits = total.affine_cap_exits.saturating_add(last.affine_cap_exits);
        total.gf2_attempts = total.gf2_attempts.saturating_add(last.gf2_attempts);
        total.gf2_proved = total.gf2_proved.saturating_add(last.gf2_proved);
        total.gf2_cap_exits = total.gf2_cap_exits.saturating_add(last.gf2_cap_exits);
        total.gf2_packed_attempts = total.gf2_packed_attempts.saturating_add(last.gf2_packed_attempts);
        total.gf2_packed_proofs = total.gf2_packed_proofs.saturating_add(last.gf2_packed_proofs);
        total.gf2_packed_work = total.gf2_packed_work.saturating_add(last.gf2_packed_work);
        total.gf2_packed_last_decline = last.gf2_packed_last_decline.or(total.gf2_packed_last_decline);
        self.stats.gf2_packed_attempts = total.gf2_packed_attempts;
        self.stats.gf2_packed_proofs = total.gf2_packed_proofs;
        self.stats.gf2_packed_work = total.gf2_packed_work;
        self.stats.gf2_packed_last_decline = total.gf2_packed_last_decline;
        total.linear_work = total.linear_work.saturating_add(last.linear_work);
        self.stats.linear_work = total.linear_work;
        total.fresh_gates = total.fresh_gates.saturating_add(last.fresh_gates);
        total.cdcl_calls = total.cdcl_calls.saturating_add(last.cdcl_calls);
        total.cdcl = after.cdcl;
        total.cdcl_ticks = total.cdcl.work_ticks;
        total.refinements_array = total.refinements_array.saturating_add(last.refinements_array);
        total.refinements_rom = total.refinements_rom.saturating_add(last.refinements_rom);
        total.refinements_uf = total.refinements_uf.saturating_add(last.refinements_uf);
        total.refinements_arith = total.refinements_arith.saturating_add(last.refinements_arith);
        total.exhaustive_points = total.exhaustive_points.saturating_add(last.exhaustive_points);
        total.word_program_ops = total.word_program_ops.saturating_add(last.word_program_ops);
        total.active_terms = last.active_terms;
        total.historical_terms = last.historical_terms;
        total.active_selects = last.active_selects;
        total.historical_selects = last.historical_selects;
        total.active_uapps = last.active_uapps;
        total.historical_uapps = last.historical_uapps;
        total.family_active = last.family_active;
    }

    /// Work per `check_sat` call; `None` is unlimited.
    pub fn set_tick_limit(&mut self, limit: Option<u64>) {
        self.config.tick_limit = limit;
    }

    /// Interrupt algebraic work, exhaustive evaluation and the underlying SAT search.
    /// Clear the flag before retrying. Cancellation reports `Incomplete("cancelled")`.
    pub fn set_terminate_flag(&mut self, flag: Arc<AtomicBool>) {
        if let Some(engine) = &mut self.engine {
            engine.blaster.sink.solver.set_terminate_flag(flag.clone());
        }
        self.terminate = Some(flag);
    }

    fn cancelled(&self) -> bool {
        self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
    }

    fn interrupted() -> SolveResult {
        SolveResult::Unknown(Reason::Incomplete("cancelled".into()))
    }

    pub fn set_max_refinements(&mut self, limit: u64) {
        self.config.max_refinements = limit;
    }

    pub fn set_exhaustive_limit(&mut self, limit: u128) {
        self.config.exhaustive_limit = limit;
    }

    /// Replaces the exhaustive back end (the CPU evaluator by default).
    pub fn set_word_evaluator(&mut self, evaluator: Box<dyn WordEvaluator>) {
        self.evaluator = evaluator;
    }

    pub fn assert(&mut self, t: Term) {
        assert!(self.terms.sort(t).is_bool(), "assertions are Boolean");
        self.end_family();
        self.assertions.push(t);
    }

    pub fn assertions(&self) -> &[Term] {
        &self.assertions
    }

    pub(crate) fn proof_context(&self) -> (&[usize], Option<&Arc<AtomicBool>>) {
        (&self.scopes, self.terminate.as_ref())
    }

    pub fn push(&mut self) {
        self.scopes.push(self.assertions.len());
    }

    /// Drops the assertions of the innermost `n` scopes.
    pub fn pop(&mut self, n: usize) {
        for _ in 0..n {
            if let Some(len) = self.scopes.pop() {
                self.end_family();
                self.assertions.truncate(len);
            }
        }
    }

    pub fn scope_depth(&self) -> usize {
        self.scopes.len()
    }

    /// Removes every assertion and scope (terms and learnt lemmas stay valid).
    pub fn reset_assertions(&mut self) {
        self.end_family();
        self.assertions.clear();
        self.scopes.clear();
    }

    /// Retire the incremental SAT solver, its bit-blaster and all theory state.
    /// The next check that needs SAT creates a fresh engine with the remaining
    /// lifetime gate allowance. Terms, scopes, assertions, the word-level family
    /// base, limits, cancellation flag and accumulated work are preserved.
    pub fn reset_engine(&mut self) {
        self.publish_engine_stats();
        self.retired = Retired {
            gates: self.stats.gates,
            cdcl: self.stats.cdcl,
            sliced_shifts: self.stats.sliced_shifts,
            theory: self.stats.theory,
            extensionality_exclusions: self.extensionality_exclusions(),
        };
        if let Some(family) = &mut self.family {
            family.lits.clear();
        }
        // Unfinished lemmas and the registries that marked them seen die together.
        self.engine = None;
        self.cumulative_telemetry.historical_selects = 0;
        self.cumulative_telemetry.historical_uapps = 0;
    }

    /// Prepare the current assertions once, lazily, for sibling calls to
    /// [`Self::check_sat_assuming`]. Use this when probes share a large cone.
    /// Variables stay visible to later probes: there is no single-use variable
    /// elimination or probe-dependent rewriting of the base. The engine reuses
    /// its blasted literals as temporary CDCL assumptions, not permanent units.
    /// Each check retains its own tick limit and validates the original formula.
    /// Adding or removing assertions ends the family, as does popping a scope.
    pub fn begin_family(&mut self) {
        self.family.get_or_insert_with(|| {
            Box::new(Family { original: self.assertions.clone(), base: None, lits: Vec::new(), cone: None })
        });
    }

    /// Return to joint preprocessing of assertions and assumptions.
    pub fn end_family(&mut self) {
        self.family = None;
    }

    /// Opt in to query-local online reasoning over the asserted terms. This
    /// route keeps the original atoms instead of projecting variables, caching
    /// family clauses, or solving with the word-level probes. Off by default.
    pub fn set_online(&mut self, enabled: bool) {
        if self.online != enabled {
            self.reset_engine();
            self.online = enabled;
        }
    }

    pub fn last_online_stats(&self) -> &OnlineStats {
        &self.online_stats
    }

    /// The last check only. No raw identity is inferred from optimized terms.
    pub fn theory_lemma_ledger(&self) -> Option<&TheoryLemmaLedger> {
        self.online_ledger.as_ref()
    }

    pub(crate) fn take_online_ledger(&mut self) -> Option<TheoryLemmaLedger> {
        self.online_ledger.take()
    }

    pub fn check_sat(&mut self) -> SolveResult {
        self.check_sat_assuming(&[])
    }

    /// Checks the assertions together with `assumptions`, which hold for this call only.
    /// A store over [`Config::term_limit`] at any point of the check makes it `Unknown`.
    pub fn check_sat_assuming(&mut self, assumptions: &[Term]) -> SolveResult {
        self.check_sat_assuming_mode(assumptions, false)
    }

    fn begin_query<'a>(&mut self, assumptions: &'a [Term], proof_mode: bool) -> QueryScope<'a> {
        self.stats.checks += 1;
        let before = self.telemetry_snapshot();
        let family_active = self.family.is_some();
        // Never reuse unlogged preparation (including its assumption literals)
        // across a switch to or from a proof-producing check.
        if self.work.proof_mode != proof_mode
            && let Some(family) = &mut self.family
        {
            family.base = None;
            family.lits.clear();
        }
        self.work = CheckWork { tick_limit: self.config.tick_limit, proof_mode, ..CheckWork::default() };
        self.last_telemetry = CheckTelemetry::default();
        self.online_stats = OnlineStats::default();
        self.online_ledger = None;
        // Restore solver policy if the low-level Terms::set_limit was used directly.
        self.terms.set_limit(self.config.builder_term_limit());
        QueryScope { assumptions, before, family_active, preflight_over_limit: self.terms.over_limit() }
    }

    pub(crate) fn check_sat_assuming_mode(&mut self, assumptions: &[Term], proof_mode: bool) -> SolveResult {
        let scope = self.begin_query(assumptions, proof_mode);
        let result = if scope.preflight_over_limit {
            SolveResult::Unknown(Reason::TermLimit)
        } else if self.cancelled() {
            self.stats.linear_declined(LinearFallback::Cancelled);
            Self::interrupted()
        } else {
            let result = self.check_within_limit(assumptions);
            // Preprocessing, theory lemmas and refinement build terms too: past the limit
            // no answer stands, whichever phase crossed it.
            if self.terms.over_limit() {
                SolveResult::Unknown(Reason::TermLimit)
            } else if self.cancelled() {
                Self::interrupted()
            } else {
                result
            }
        };
        self.finalize_query(scope, &result);
        result
    }

    // B1 runs before creating the packed pass, so its tick snapshot includes
    // all bounds work. No relational rule is supported by proof replay yet.
    fn bounds(&mut self, base: &[Term], targets: &[Term]) -> Result<Option<Vec<Term>>, SolveResult> {
        if self.work.proof_mode || self.config.tick_limit == Some(0) {
            return Ok(None);
        }
        let before = self.last_telemetry.bounds_work;
        let result = crate::bounds::simplify(
            &mut self.terms,
            base,
            targets,
            self.work.remaining_ticks(),
            self.terminate.as_ref(),
            &mut self.last_telemetry,
        );
        self.work.other_linear_work += self.last_telemetry.bounds_work - before;
        result.map_err(|stop| match stop {
            HardStop::Cancelled => Self::interrupted(),
            HardStop::TickLimit => SolveResult::Unknown(Reason::TickLimit),
        })
    }

    fn obligation_budget<'q>(&self, original: &'q [Term]) -> ObligationBudget<'q> {
        ObligationBudget {
            packed: gf2_packed::Pass::new(
                self.config.gf2_packed,
                Some(self.work.remaining_ticks()),
                self.terminate.clone(),
                original,
            ),
            ..ObligationBudget::default()
        }
    }

    fn check_within_limit(&mut self, assumptions: &[Term]) -> SolveResult {
        for &a in assumptions {
            assert!(self.terms.sort(a).is_bool(), "assumptions are Boolean");
        }
        if self.online {
            return self.check_online(assumptions);
        }
        if let Some(family) = self.family.take() {
            let mut scope = FamilyScope { solver: self, family: Some(family) };
            let family = scope.family.as_deref_mut().expect("active family");
            family.original.extend_from_slice(assumptions);
            return scope.solver.check_family(family);
        }
        let mut original = Vec::with_capacity(self.assertions.len() + assumptions.len());
        original.extend_from_slice(&self.assertions);
        original.extend_from_slice(assumptions);
        let bounded = match self.bounds(&[], &original) {
            Ok(roots) => roots,
            Err(stop) => return stop,
        };
        let mut ob_budget = self.obligation_budget(&original);
        let prepared = match self.prepare(&original, bounded.as_deref(), None, &mut ob_budget) {
            Ok(p) => p,
            Err(result) => return result,
        };
        self.search(&original, &prepared, None)
    }

    fn check_online(&mut self, assumptions: &[Term]) -> SolveResult {
        let prepared = PreparedQuery {
            roots: self.assertions.iter().chain(assumptions).copied().collect(),
            domains: FxMap::default(),
            evaluate: Vec::new(),
            recover: Vec::new(),
        };
        self.last_telemetry.prepared_roots = prepared.roots.len() as u64;
        let mut remaining = self.work.remaining_ticks();
        let Some(gates) = self.config.gate_limit.checked_sub(self.retired.gates) else {
            return SolveResult::Unknown(Reason::GateLimit);
        };
        let sink = OnlineSink::new(
            &mut self.terms,
            &prepared.roots,
            assumptions,
            &self.config,
            self.terminate.as_ref(),
            &mut remaining,
        );
        self.online_stats.setup_ticks = self.work.remaining_ticks() - remaining;
        let sink = match sink {
            Ok(sink) => sink,
            Err(stop) => return SolveResult::Unknown(stop.into()),
        };
        if self.terms.over_limit() {
            self.online_stats = sink.finish().0;
            return SolveResult::Unknown(Reason::TermLimit);
        }
        // Blaster::new inserts the truth unit (3 ticks) and dequeues it
        // from the empty watch list (1). begin_check counts both from zero.
        if remaining < 4 {
            self.online_stats = sink.finish().0;
            return SolveResult::Unknown(Reason::TickLimit);
        }
        let mut engine = SearchSession::new(sink, &self.config, gates);
        engine.blaster.begin_check(0, self.work.cdcl_budget().map(|_| remaining));
        let result = (|| {
            let b = &mut engine.blaster;
            OnlineSink::bind(&self.terms, b)?;
            let mut lits = Vec::with_capacity(prepared.roots.len());
            for &r in &prepared.roots {
                b.blast(&self.terms, r)?;
                lits.push(b.lit(r));
            }
            Self::refine_session(
                &mut self.terms,
                &mut self.stats,
                &mut engine,
                &prepared,
                &lits,
                self.config.max_refinements,
            )
        })();
        // Retire even an interrupted definition batch. No atom, assumption
        // literal or partially initialized witness survives to a sibling.
        self.stats.gates = self.retired.gates.saturating_add(engine.blaster.gate_count);
        self.stats.cdcl = self.retired.cdcl.saturating_add(&engine.blaster.sink.solver().stats().counters());
        self.stats.cdcl_ticks = self.stats.cdcl.work_ticks;
        self.stats.conflicts = self.stats.cdcl.conflicts;
        self.stats.decisions = self.stats.cdcl.decisions;
        self.stats.sliced_shifts = self.retired.sliced_shifts.saturating_add(engine.blaster.sliced_shifts);
        self.stats.theory = self.retired.theory.saturating_add(engine.theory.stats);
        self.retired.extensionality_exclusions =
            self.retired.extensionality_exclusions.saturating_add(engine.theory.extensionality_exclusions);
        let (stats, ledger) = engine.blaster.sink.finish();
        self.online_stats = stats;
        self.online_ledger = Some(ledger);
        self.reset_engine();
        match result {
            Ok(SolveResult::Sat(model)) => self.finish_model(model, &prepared.roots, &prepared.recover),
            Ok(other) => other,
            Err(stop) => SolveResult::Unknown(stop.into()),
        }
    }

    fn check_family(&mut self, f: &mut Family) -> SolveResult {
        let (assertions, raw_assumptions) = f.original.split_at(self.assertions.len());
        if raw_assumptions.iter().any(|&a| self.terms.bool_value(a) == Some(false)) {
            self.stats.rewriter_unsat += 1;
            return SolveResult::Unsat(UnsatCert::SmtUnsat);
        }
        // B1: a probe may depend on the retained base, never vice versa.
        let bounded_base = if f.base.is_none() {
            match self.bounds(&[], assertions) {
                Ok(roots) => roots,
                Err(stop) => return stop,
            }
        } else {
            None
        };
        let bounded_probe = match self.bounds(assertions, raw_assumptions) {
            Ok(roots) => roots,
            Err(stop) => return stop,
        };
        let assumptions = bounded_probe.as_deref().unwrap_or(raw_assumptions);
        let ob_budget = &mut self.obligation_budget(&f.original);
        let (base, context) = match &mut f.base {
            Some(pair) => pair,
            None => {
                let mut context = Context::default();
                match self.prepare(assertions, bounded_base.as_deref(), Some(&mut context), ob_budget) {
                    Ok(p) => f.base.insert((p, context)),
                    Err(result) => return result,
                }
            }
        };
        let mut probes = std::borrow::Cow::Borrowed(assumptions);
        if !assumptions.is_empty() {
            let ob_ctx = ObligationContext { affine: &context.anchors, gf2: &context.gf2_anchors };
            // A definition can expand a short probe past the affine work bound.
            // Its original form is just as valid under the retained base.
            let simplified = match self.simplify_roots(assumptions, ob_ctx, ob_budget, true) {
                Ok(roots) => roots,
                Err(result) => return result,
            };
            if simplified != assumptions {
                probes = std::borrow::Cow::Owned(simplified);
            }
            let mut changed_after_raw = false;
            if !context.memo.is_empty() && !probes.is_empty() {
                // Even intermediate applications of base substitutions to probe
                // terms belong to this check, not to the retained family.
                let Some(substituted) = self.terms.substitute_bounded(&probes, &context.memo) else {
                    return SolveResult::Unknown(Reason::TermLimit);
                };
                if substituted != probes.as_ref() {
                    changed_after_raw = true;
                    probes = std::borrow::Cow::Owned(substituted);
                }
            }
            if !base.domains.is_empty() && !probes.is_empty() {
                let narrowed = self.simplify_in_context(&probes, &base.domains);
                if narrowed != probes.as_ref() {
                    changed_after_raw = true;
                    probes = std::borrow::Cow::Owned(narrowed);
                }
            }
            match self.embedded(&base.roots, &probes) {
                Ok(Some(rewritten)) => {
                    changed_after_raw = true;
                    probes = std::borrow::Cow::Owned(rewritten);
                }
                Ok(None) => {}
                Err(stop) => return stop,
            }
            match self.forward_roots(&probes) {
                Ok(Some(forwarded)) => {
                    changed_after_raw = true;
                    probes = std::borrow::Cow::Owned(forwarded);
                }
                Ok(None) => {}
                Err(stop) => return stop,
            }
            if changed_after_raw {
                if probes.iter().any(|&a| self.terms.bool_value(a) == Some(false)) {
                    self.stats.rewriter_unsat += 1;
                    return SolveResult::Unsat(UnsatCert::SmtUnsat);
                }
                probes = match self.simplify_roots(&probes, ob_ctx, ob_budget, true) {
                    Ok(roots) => std::borrow::Cow::Owned(roots),
                    Err(result) => return result,
                };
            }
        }
        if context.linear.as_ref().is_some_and(|b| Some(b.options) != self.config.linear) {
            context.linear = None;
            context.base_demands_options = None;
        }
        // Check the prefix with its own demand allowance independently of basis
        // installation. Even an oversized first probe, option bump, or declined
        // base rewrite cannot hide a base refutation on this or a later check.
        if context.base_demands_options != self.config.linear && !base.roots.is_empty() {
            match self.gf2_obligations(&base.roots, &[], true) {
                Ok(check) if check.completed => context.base_demands_options = self.config.linear,
                Ok(_) => {}
                Err(stop) => return stop,
            }
        }
        // Only the suffix may change. New premises can still force base goals.
        let mut probe_rows = Some(false);
        if !probes.is_empty() {
            let check = match self.gf2_obligations(&base.roots, &probes, false) {
                Ok(check) => check,
                Err(stop) => return stop,
            };
            probe_rows = check.has_rows;
            if let Some(rewritten) = check.rewritten {
                probes = std::borrow::Cow::Owned(rewritten);
            }
        }
        // Build only on the first funded check. A zero-tick probe may have
        // prepared the word-level base without funding either factorization.
        if !self.work.proof_mode && !base.roots.is_empty() && context.linear.is_none() {
            let mut basis = None;
            if let Err(result) = self.linear(base, assertions, Scope::Base(&mut basis)) {
                return result;
            }
            context.linear = basis;
        }
        // A declined closure still permits a direct joint refutation, but
        // don't refactor the same prefix for purely residual assumptions.
        let try_delta = if self.work.proof_mode || context.linear.is_some() {
            true
        } else {
            // Match linear()'s choice of pre-narrowing roots.
            let (prefix, delta, scanned) = if base.domains.values().any(|d| d.value().is_none()) {
                let same = bounded_probe.is_none() && matches!(probes, std::borrow::Cow::Borrowed(_));
                (assertions.len(), raw_assumptions, if same { probe_rows } else { None })
            } else {
                (base.roots.len(), probes.as_ref(), probe_rows)
            };
            match self.uncached_delta(prefix, delta, scanned) {
                Ok(found) => found,
                Err(stop) => return stop,
            }
        };
        let scope = ProbeScope { roots: base.roots.len(), evaluate: base.evaluate.len(), base, lits: &mut f.lits };
        scope.base.roots.extend_from_slice(&probes);
        scope.base.evaluate.extend_from_slice(&probes);
        if let Some(result) = self.packed_candidate(&mut ob_budget.packed) {
            return result;
        }
        if try_delta && let Err(result) = self.linear(scope.base, &f.original, Scope::Probe(context.linear.as_deref()))
        {
            return result;
        }
        self.search(&f.original, scope.base, Some(&mut *scope.lits))
    }

    fn search(&mut self, original: &[Term], prepared: &PreparedQuery, family: Option<&mut Vec<Lit>>) -> SolveResult {
        if self.terms.over_limit() {
            return SolveResult::Unknown(Reason::TermLimit);
        }
        if let Some(result) = self.try_exhaustive(original, prepared) {
            return result;
        }
        if self.config.prop_steps != 0
            && let Some(probe) =
                prop::run(&self.terms, &prepared.roots, &prepared.domains, self.config.prop_steps, &mut self.programs)
        {
            self.stats.prop_runs += 1;
            self.stats.prop_steps += probe.steps;
            self.last_telemetry.word_program_ops =
                self.last_telemetry.word_program_ops.saturating_add(probe.program_ops);
            if let Some(model) = probe.model
                && let result @ SolveResult::Sat(_) = self.finish_model(model, original, &prepared.recover)
            {
                self.stats.prop_sat += 1;
                return result;
            }
        }
        let mut family = family;
        match self.solve_engine(prepared, family.as_deref_mut()) {
            Ok(SolveResult::Sat(model)) => self.finish_model(model, original, &prepared.recover),
            Ok(other) => other,
            Err(stop) => {
                // A theory may have marked an unfinished lemma seen. Retire the
                // whole session, including the detached FamilyScope's literals.
                if let Some(lits) = family {
                    lits.clear();
                }
                self.reset_engine();
                SolveResult::Unknown(stop.into())
            }
        }
    }

    // ------------------------------------------------------------------
    // Preprocessing

    fn conjuncts(&self, roots: &[Term]) -> Vec<Term> {
        let mut out = Vec::new();
        // Nested conjunctions can be shared: each is split once.
        let mut split: FxMap<Term, ()> = FxMap::default();
        let mut stack: Vec<Term> = roots.iter().rev().copied().collect();
        while let Some(t) = stack.pop() {
            if self.terms.kind(t) != Kind::And {
                out.push(t);
            } else if split.insert(t, ()).is_none() {
                stack.extend(self.terms.args(t).iter().rev().copied());
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// A declared bit-vector constant of at most 64 bits, possibly zero-extended.
    fn small_var(&self, t: Term) -> Option<Term> {
        let t = match self.terms.kind(t) {
            Kind::Concat if self.terms.bv_value(self.terms.arg(t, 0)).is_some_and(BvVal::is_zero) => {
                self.terms.arg(t, 1)
            }
            _ => t,
        };
        (assignable(&self.terms, t) && self.terms.sort(t).is_bv() && self.terms.width(t) <= 64).then_some(t)
    }

    /// The domain a conjunct exactly imposes on one declared constant, if it has that shape.
    fn defining(&self, c: Term) -> Option<(Term, Domain)> {
        let terms = &self.terms;
        let k = |t: Term| terms.bv_value(t).and_then(BvVal::to_u64);
        let (atom, positive) = if terms.kind(c) == Kind::Not { (terms.arg(c, 0), false) } else { (c, true) };
        match terms.kind(atom) {
            Kind::Var(_) if assignable(terms, atom) && terms.sort(atom).is_bool() => {
                Some((atom, Domain::constant(u64::from(positive)).meet(Domain::top(1), 1)))
            }
            Kind::Eq if positive => {
                let (a, b) = (terms.arg(atom, 0), terms.arg(atom, 1));
                let value = k(b)?;
                if let Some(x) = self.small_var(a)
                    && terms.width(a) <= 64
                {
                    let w = terms.width(x);
                    return (value <= mask64(w)).then(|| (x, Domain::constant(value).meet(Domain::top(w), w)));
                }
                match terms.kind(a) {
                    Kind::Extract { hi, lo } => {
                        let x = terms.arg(a, 0);
                        let w = terms.width(x);
                        if !assignable(terms, x) || w > 64 {
                            return None;
                        }
                        let mask = mask64(hi - lo + 1) << lo;
                        let bits = value << lo;
                        let d = Domain { zeros: mask & !bits, ones: bits & mask, lo: 0, hi: mask64(w) };
                        Some((x, d.normalize(w)))
                    }
                    Kind::BvAnd => {
                        let (x, m) = (terms.arg(a, 0), terms.arg(a, 1));
                        let m = k(m)?;
                        let w = terms.width(x);
                        if !assignable(terms, x) || w > 64 || value & !m != 0 {
                            return None;
                        }
                        let d = Domain { zeros: m & !value, ones: value, lo: 0, hi: mask64(w) };
                        Some((x, d.normalize(w)))
                    }
                    _ => None,
                }
            }
            Kind::BvUlt => {
                let (a, b) = (terms.arg(atom, 0), terms.arg(atom, 1));
                if let (Some(x), Some(c)) = (self.small_var(a), k(b)) {
                    // x < c, or x >= c when negated.
                    let w = terms.width(x);
                    let m = mask64(w);
                    return Some(if positive {
                        (x, Domain { zeros: 0, ones: 0, lo: 0, hi: c.checked_sub(1)?.min(m) }.normalize(w))
                    } else {
                        if c > m {
                            return Some((x, Domain { zeros: 0, ones: 0, lo: 1, hi: 0 }));
                        }
                        (x, Domain { zeros: 0, ones: 0, lo: c, hi: m }.normalize(w))
                    });
                }
                if let (Some(c), Some(x)) = (k(a), self.small_var(b)) {
                    // c < x, or x <= c when negated.
                    let w = terms.width(x);
                    let m = mask64(w);
                    return Some(if positive {
                        let lo = c.checked_add(1)?;
                        if lo > m {
                            return Some((x, Domain { zeros: 0, ones: 0, lo: 1, hi: 0 }));
                        }
                        (x, Domain { zeros: 0, ones: 0, lo, hi: m }.normalize(w))
                    } else {
                        (x, Domain { zeros: 0, ones: 0, lo: 0, hi: c.min(m) }.normalize(w))
                    });
                }
                None
            }
            _ => None,
        }
    }

    fn collect_domains(&self, roots: &mut Vec<Term>, domains: &mut FxMap<Term, Domain>, defining: &mut Vec<Term>) {
        roots.retain(|&c| {
            if self.terms.bool_value(c) == Some(true) {
                return false;
            }
            if let Some((x, d)) = self.defining(c) {
                let w = self.terms.width(x);
                let entry = domains.entry(x).or_insert_with(|| Domain::top(w));
                *entry = entry.meet(d, w);
                defining.push(c);
                false
            } else {
                true
            }
        });
    }

    fn domain_constant(&mut self, x: Term, value: u64) -> Term {
        if self.terms.sort(x).is_bool() {
            self.terms.bool_val(value == 1)
        } else {
            self.terms.bv_u64(value, self.terms.width(x))
        }
    }

    fn packed_candidate(&mut self, pass: &mut gf2_packed::Pass) -> Option<SolveResult> {
        let validated = pass.candidate(&self.terms, self.work.remaining_ticks());
        match self.work.account_packed(pass, validated) {
            Ok(model) => model.map(SolveResult::Sat),
            Err(stop) => Some(stop),
        }
    }

    fn forward_roots(&mut self, roots: &[Term]) -> Result<Option<Vec<Term>>, SolveResult> {
        let result = array::forward_roots(
            &mut self.terms,
            roots,
            self.terminate.as_ref(),
            &mut self.last_telemetry.solve_forward,
        );
        if self.cancelled() { Err(Self::interrupted()) } else { Ok(result) }
    }

    fn simplify_roots(
        &mut self,
        roots: &[Term],
        ctx: ObligationContext<'_>,
        budget: &mut ObligationBudget,
        check_contradiction: bool,
    ) -> Result<Vec<Term>, SolveResult> {
        let result = simplify_obligation_roots(
            &mut self.terms,
            roots,
            ctx,
            budget,
            &mut self.last_telemetry,
            check_contradiction,
        );
        let (roots, contradiction) = self.work.account_packed(&mut budget.packed, result)?;
        if self.terms.over_limit() {
            return Err(SolveResult::Unknown(Reason::TermLimit));
        }
        if contradiction {
            self.stats.rewriter_unsat += 1;
            return Err(SolveResult::Unsat(UnsatCert::SmtUnsat));
        }
        Ok(roots)
    }

    fn prepare(
        &mut self,
        original: &[Term],
        bounded: Option<&[Term]>,
        mut context: Option<&mut Context>,
        ob_budget: &mut ObligationBudget,
    ) -> Result<PreparedQuery, SolveResult> {
        let mut rest = self.conjuncts(bounded.unwrap_or(original));
        if rest.iter().any(|&c| self.terms.bool_value(c) == Some(false)) {
            self.stats.rewriter_unsat += 1;
            return Err(SolveResult::Unsat(UnsatCert::SmtUnsat));
        }
        let mut domains: FxMap<Term, Domain> = FxMap::default();
        let mut defining = Vec::new();
        self.collect_domains(&mut rest, &mut domains, &mut defining);
        // A contradiction needs no singleton constants (interning one could hit the
        // term limit and turn the answer into `unknown`).
        if domains.values().any(Domain::is_empty) {
            self.stats.rewriter_unsat += 1;
            return Err(SolveResult::Unsat(UnsatCert::SmtUnsat));
        }
        // A singleton can make another root defining too (e.g. by fixing its mask).
        // Take one more domain pass after propagating the singleton values.
        let mut subst: FxMap<Term, Term> = FxMap::default();
        for (&x, d) in &domains {
            if self.terms.over_limit() {
                return Err(SolveResult::Unknown(Reason::TermLimit));
            }
            if let Some(v) = d.value() {
                subst.insert(x, self.domain_constant(x, v));
            }
        }
        if !subst.is_empty() {
            let rewritten =
                self.terms.substitute_bounded(&rest, &subst).ok_or(SolveResult::Unknown(Reason::TermLimit))?;
            if rewritten != rest {
                rest = self.conjuncts(&rewritten);
                self.collect_domains(&mut rest, &mut domains, &mut defining);
            }
            subst.clear();
        }
        if domains.values().any(Domain::is_empty) {
            self.stats.rewriter_unsat += 1;
            return Err(SolveResult::Unsat(UnsatCert::SmtUnsat));
        }
        // Keep defining roots for model recovery. In the other roots, expose the
        // constant leading and trailing runs, leaving the middle as a slice of x.
        for (&x, d) in &domains {
            if self.terms.over_limit() {
                return Err(SolveResult::Unknown(Reason::TermLimit));
            }
            let w = self.terms.width(x);
            if let Some(v) = d.value() {
                subst.insert(x, self.domain_constant(x, v));
            } else if self.terms.sort(x).is_bv() {
                let hi = u64::BITS - (d.lo ^ d.hi).leading_zeros();
                let lo = (d.zeros | d.ones).trailing_ones().min(w);
                if lo < hi && (lo != 0 || hi < w) {
                    let mut replacement = self.terms.extract(x, hi - 1, lo);
                    if lo != 0 {
                        let suffix = self.terms.bv_u64(d.ones & mask64(lo), lo);
                        replacement = self.terms.concat(replacement, suffix);
                    }
                    if hi < w {
                        let prefix = self.terms.bv_u64(d.lo >> hi, w - hi);
                        replacement = self.terms.concat(prefix, replacement);
                    }
                    subst.insert(x, replacement);
                }
            }
        }
        if self.terms.over_limit() {
            return Err(SolveResult::Unknown(Reason::TermLimit));
        }
        if !subst.is_empty() {
            rest = self.terms.substitute_bounded(&rest, &subst).ok_or(SolveResult::Unknown(Reason::TermLimit))?;
        }
        if !domains.is_empty() {
            rest = self.simplify_in_context(&rest, &domains);
        }
        let (rest, definitions) = self.substitute_definitions(rest);
        let rest = self.embedded(&[], &rest)?.unwrap_or(rest);
        let rest = self.forward_roots(&rest)?.unwrap_or(rest);
        let empty_affine = Anchors::default();
        let empty_gf2 = gf2::Anchors::default();
        let ob_ctx = ObligationContext { affine: &empty_affine, gf2: &empty_gf2 };
        let rest = self.simplify_roots(&rest, ob_ctx, ob_budget, context.is_none())?;
        let mut rest = self.cancel_context_sums(rest)?;
        if context.is_none()
            && let Some(rewritten) = self.gf2_obligations(&defining, &rest, false)?.rewritten
        {
            rest = rewritten;
        }
        let mut undecided = Vec::with_capacity(rest.len());
        for t in rest {
            match self.terms.bool_value(t) {
                Some(true) => {}
                Some(false) => {
                    self.stats.rewriter_unsat += 1;
                    return Err(SolveResult::Unsat(UnsatCert::SmtUnsat));
                }
                None => undecided.push(t),
            }
        }
        // One split for all roots: rewritten roots can share nested conjunctions.
        let evaluate = self.conjuncts(&undecided);
        let fixed = defining.len();
        defining.extend_from_slice(&evaluate);
        let mut prepared = PreparedQuery { roots: defining, domains, evaluate, recover: Vec::new() };
        if let Some(context) = context.as_deref_mut() {
            // Both maps are justified by retained base constraints. Never
            // eliminate a variable a future probe could still reference.
            subst.extend(definitions);
            context.memo = subst;
        } else {
            if let Some(result) = self.packed_candidate(&mut ob_budget.packed) {
                return Err(result);
            }
            self.linear(&mut prepared, original, Scope::Single)?;
            if self.config.eliminate_unconstrained {
                let protected: Vec<Term> = prepared.domains.keys().copied().collect();
                prepared.evaluate = self.eliminate_unconstrained(&prepared.evaluate, &protected, &mut prepared.recover);
                prepared.roots.truncate(fixed);
                prepared.roots.extend_from_slice(&prepared.evaluate);
            }
        }
        let lemmas = euclidean_uniqueness(&mut self.terms, &prepared.evaluate);
        self.stats.euclid_lemmas += lemmas.len() as u64;
        let roots = &mut prepared.roots;
        roots.extend(lemmas);
        // Cancellation can expose new equalities between residuals. Cache the
        // actual family roots, not the pre-cancellation forms.
        if let Some(context) = context {
            let contradiction = if empty_affine.contradiction(&self.terms, roots, Some(&mut context.anchors)) {
                Ok(true)
            } else {
                empty_gf2.contradiction(&self.terms, roots, Some(&mut context.gf2_anchors), &mut ob_budget.packed)
            };
            if self.work.account_packed(&mut ob_budget.packed, contradiction)? {
                self.stats.rewriter_unsat += 1;
                return Err(SolveResult::Unsat(UnsatCert::SmtUnsat));
            }
        }
        Ok(prepared)
    }

    /// Under an asserted `n = a + b`, another test of `n` against a sum that
    /// includes `a` can compare the residuals instead, even below a negation.
    /// Keep the asserted equality itself; word addition is cancellative modulo 2^w.
    fn cancel_context_sums(&mut self, roots: Vec<Term>) -> Result<Vec<Term>, SolveResult> {
        let terms = &mut self.terms;
        let mut sums = FxMap::default();
        for &root in &roots {
            if terms.kind(root) != Kind::Eq {
                continue;
            }
            let (a, b) = (terms.arg(root, 0), terms.arg(root, 1));
            match (terms.kind(a) == Kind::BvAdd, terms.kind(b) == Kind::BvAdd) {
                (true, false) => {
                    sums.entry(b).or_insert((a, root));
                }
                (false, true) => {
                    sums.entry(a).or_insert((b, root));
                }
                _ => {}
            }
        }
        if sums.is_empty() {
            return Ok(roots);
        }
        // Seed the substitution memo with the anchors themselves. Merely skipping
        // them as rewrite targets would still rewrite their descendants, possibly
        // changing an assertion using an equivalence that assumes it unchanged.
        let mut subst: FxMap<_, _> = sums.values().map(|&(_, root)| (root, root)).collect();
        let anchor_count = subst.len();
        let mut pending: Vec<_> = roots.iter().rev().copied().filter(|t| !subst.contains_key(t)).collect();
        if pending.is_empty() {
            return Ok(roots);
        }
        let mut seen = vec![false; terms.len()];
        'reachable: while let Some(t) = pending.pop() {
            if subst.contains_key(&t) || std::mem::replace(&mut seen[t.index()], true) {
                continue;
            }
            if terms.over_limit() {
                return Err(SolveResult::Unknown(Reason::TermLimit));
            }
            if terms.kind(t) == Kind::Eq {
                let (a, b) = (terms.arg(t, 0), terms.arg(t, 1));
                for (n, sum) in [(a, b), (b, a)] {
                    let Some(&(anchor_sum, _)) = sums.get(&n) else { continue };
                    let (x, y) = (terms.arg(anchor_sum, 0), terms.arg(anchor_sum, 1));
                    for (shared, other) in [(x, y), (y, x)] {
                        if let Some(remainder) = terms.remove_summand(sum, shared, &mut 16) {
                            subst.insert(t, terms.eq(other, remainder));
                            continue 'reachable;
                        }
                    }
                }
            }
            // Substitution does not descend into an anchor or a replacement.
            pending.extend(terms.args(t).iter().rev().copied());
        }
        if subst.len() == anchor_count {
            Ok(roots)
        } else {
            terms.substitute_bounded(&roots, &subst).ok_or(SolveResult::Unknown(Reason::TermLimit))
        }
    }

    /// Definitions `x = t` of declared bit-vector constants by non-constant terms: every
    /// other root uses `t` (with the other definitions applied) for `x`, so circuits built
    /// on `x` and on `t` share their gates. Each definition stays a root (it constrains
    /// `x`'s model value). Equisatisfiable: the definitions hold. (Constant values are the
    /// domains' job.) Prefer a non-extract RHS to a bare slice so users see the
    /// defining expression rather than an opaque transport word. Ties keep input
    /// order. At most `MAX_DEFINITIONS` candidates are taken in order unless their values would
    /// mention their own constant through the taken ones, then resolved dependencies
    /// first, so each value is walked twice whatever the number of definitions.
    fn substitute_definitions(&mut self, rest: Vec<Term>) -> (Vec<Term>, FxMap<Term, Term>) {
        const MAX_DEFINITIONS: usize = 256;
        let rest = self.conjuncts(&rest);
        let mut candidates: Vec<(Term, Term, Term)> = Vec::new();
        let mut index: FxMap<Term, usize> = FxMap::default();
        let mut others = Vec::with_capacity(rest.len());
        let mut out = Vec::new();
        for c in rest {
            let Some((x, t)) = self.definition(c, &index) else {
                others.push(c);
                continue;
            };
            match index.entry(x) {
                Entry::Vacant(slot) if candidates.len() < MAX_DEFINITIONS => {
                    slot.insert(candidates.len());
                    candidates.push((x, t, c));
                }
                Entry::Occupied(slot) => {
                    // Choose before building dependencies; a replacement must
                    // pass exactly the same self-reference and cycle checks.
                    let candidate = &mut candidates[*slot.get()];
                    let slice = |t| matches!(self.terms.kind(t), Kind::Extract { .. });
                    match (slice(candidate.1), slice(t)) {
                        (true, false) => {
                            out.push(candidate.2);
                            *candidate = (x, t, c);
                        }
                        (false, true) => out.push(c),
                        _ => others.push(c),
                    }
                }
                Entry::Vacant(_) => others.push(c),
            }
        }
        if candidates.is_empty() {
            return (others, FxMap::default());
        }
        // The candidates each value mentions; one mentioning its own constant is out.
        let mut deps = vec![Vec::new(); candidates.len()];
        let mut viable = vec![true; candidates.len()];
        for (i, &(x, t, _)) in candidates.iter().enumerate() {
            let mut stack = vec![t];
            let mut seen: FxMap<Term, ()> = FxMap::default();
            while let Some(u) = stack.pop() {
                if seen.insert(u, ()).is_some() {
                    continue;
                }
                if u == x {
                    viable[i] = false;
                }
                if let Some(&j) = index.get(&u) {
                    deps[i].push(j);
                }
                stack.extend_from_slice(self.terms.args(u));
            }
        }
        // Take candidates in order unless one closes a cycle through the taken ones.
        let mut taken = vec![false; candidates.len()];
        for i in 0..candidates.len() {
            if !viable[i] {
                continue;
            }
            taken[i] = true;
            let mut seen = vec![false; candidates.len()];
            let mut stack = deps[i].clone();
            while let Some(j) = stack.pop() {
                if !taken[j] || std::mem::replace(&mut seen[j], true) {
                    continue;
                }
                if j == i {
                    taken[i] = false;
                    break;
                }
                stack.extend_from_slice(&deps[j]);
            }
        }
        // Resolve the taken definitions, each after the ones its value mentions.
        let mut resolved: FxMap<Term, Term> = FxMap::default();
        let mut done = vec![false; candidates.len()];
        for root in 0..candidates.len() {
            if !taken[root] || done[root] {
                continue;
            }
            let mut stack = vec![(root, false)];
            while let Some((i, ready)) = stack.pop() {
                if done[i] {
                    continue;
                }
                if ready {
                    done[i] = true;
                    let (x, t, _) = candidates[i];
                    let value = if resolved.is_empty() { t } else { self.terms.substitute(&[t], &resolved)[0] };
                    resolved.insert(x, value);
                    continue;
                }
                stack.push((i, true));
                stack.extend(deps[i].iter().filter(|&&j| taken[j] && !done[j]).map(|&j| (j, false)));
            }
        }
        // Displaced slices are already in `out`, unchanged. Retain the
        // selected equations too, substituting only into the remaining roots.
        out.reserve(candidates.len() + others.len());
        for (i, &(_, _, c)) in candidates.iter().enumerate() {
            if taken[i] { out.push(c) } else { others.push(c) }
        }
        out.extend(self.terms.substitute(&others, &resolved));
        (out, resolved)
    }

    /// `c` as a definition `(x, t)` by a non-constant term. Orient aliases
    /// toward an unclaimed variable before considering competing expressions.
    fn definition(&self, c: Term, index: &FxMap<Term, usize>) -> Option<(Term, Term)> {
        if self.terms.kind(c) != Kind::Eq {
            return None;
        }
        let (a, b) = (self.terms.arg(c, 0), self.terms.arg(c, 1));
        if !self.terms.sort(a).is_bv() {
            return None;
        }
        let (x, t) = match (assignable(&self.terms, a), assignable(&self.terms, b)) {
            (true, false) => (a, b),
            (false, true) => (b, a),
            (true, true) if !index.contains_key(&a) => (a, b),
            (true, true) if !index.contains_key(&b) => (b, a),
            _ => return None,
        };
        (!matches!(self.terms.kind(t), Kind::Const(_))).then_some((x, t))
    }

    /// Domains of every term below `roots` given the constants' domains.
    fn context_domain(&self, t: Term, vars: &FxMap<Term, Domain>, memo: &mut FxMap<Term, Domain>) -> Domain {
        let mut stack = vec![(t, false)];
        while let Some((u, ready)) = stack.pop() {
            if memo.contains_key(&u) {
                continue;
            }
            let sort = self.terms.sort(u);
            let small = sort.is_bool() || (sort.is_bv() && sort.width() <= 64);
            if !small {
                memo.insert(u, self.terms.raw_domain(u));
                continue;
            }
            if let Some(d) = vars.get(&u) {
                memo.insert(u, *d);
                continue;
            }
            if !ready {
                stack.push((u, true));
                for &a in self.terms.args(u) {
                    stack.push((a, false));
                }
                continue;
            }
            let d = self.terms.transfer(u, |a| memo.get(&a).copied().unwrap_or_else(|| self.terms.raw_domain(a)));
            let w = sort.width();
            memo.insert(u, d.meet(self.terms.raw_domain(u), w));
        }
        memo[&t]
    }

    /// Folds comparisons the constants' domains decide.
    fn simplify_in_context(&mut self, roots: &[Term], vars: &FxMap<Term, Domain>) -> Vec<Term> {
        let mut memo: FxMap<Term, Term> = FxMap::default();
        let mut doms: FxMap<Term, Domain> = FxMap::default();
        let order = self.terms.topological(roots);
        for t in order {
            let args: Vec<Term> = self.terms.args(t).iter().map(|a| memo[a]).collect();
            let mut new = if args.as_slice() == self.terms.args(t) { t } else { self.terms.rebuild(t, &args) };
            if let Some(decided) = self.decide(new, vars, &mut doms) {
                new = self.terms.bool_val(decided);
            }
            memo.insert(t, new);
        }
        roots.iter().map(|r| memo[r]).collect()
    }

    fn decide(&self, t: Term, vars: &FxMap<Term, Domain>, doms: &mut FxMap<Term, Domain>) -> Option<bool> {
        let kind = self.terms.kind(t);
        if !matches!(kind, Kind::BvUlt | Kind::BvSlt | Kind::Eq) {
            return None;
        }
        let (a, b) = (self.terms.arg(t, 0), self.terms.arg(t, 1));
        if !self.terms.sort(a).is_bv() || self.terms.width(a) > 64 {
            return None;
        }
        let da = self.context_domain(a, vars, doms);
        let db = self.context_domain(b, vars, doms);
        match kind {
            Kind::BvUlt => domain::ult(&da, &db),
            Kind::BvSlt => domain::slt(&da, &db, self.terms.width(a)),
            _ => domain::eq(&da, &db),
        }
    }

    /// Replaces `op(x, t)` by a fresh variable when `x` is a declared bit-vector constant
    /// used exactly once and the operation can produce every value of its sort for
    /// some `x`. Each replacement is recorded for model reconstruction.
    fn eliminate_unconstrained(
        &mut self,
        roots: &[Term],
        protected: &[Term],
        recover: &mut Vec<Vec<Recover>>,
    ) -> Vec<Term> {
        let mut roots = roots.to_vec();
        for _ in 0..4 {
            let mut round = Vec::new();
            let order = self.terms.topological(&roots);
            let mut uses: FxMap<Term, u32> = FxMap::default();
            for &t in &order {
                for &a in self.terms.args(t) {
                    *uses.entry(a).or_insert(0) += 1;
                }
            }
            for &r in &roots {
                *uses.entry(r).or_insert(0) += 1;
            }
            let free = |s: &Solver, x: Term| {
                assignable(&s.terms, x)
                    && s.terms.sort(x).is_bv()
                    && uses.get(&x) == Some(&1)
                    && !protected.contains(&x)
            };
            let mut map: FxMap<Term, Term> = FxMap::default();
            let mut taken: FxMap<Term, ()> = FxMap::default();
            for &t in &order {
                let kind = self.terms.kind(t);
                let args = self.terms.args(t).to_vec();
                let pick = |s: &Solver| -> Option<(usize, Term)> {
                    args.iter().enumerate().find(|&(_, &a)| free(s, a)).map(|(i, &a)| (i, a))
                };
                let Some((pos, var)) = (match kind {
                    Kind::BvAdd | Kind::BvSub | Kind::BvXor | Kind::BvNot | Kind::BvNeg => pick(self),
                    Kind::Eq if self.terms.sort(args[0]).is_bv() => pick(self),
                    _ => None,
                }) else {
                    continue;
                };
                if taken.contains_key(&var) || args.iter().filter(|&&a| a == var).count() != 1 {
                    continue;
                }
                taken.insert(var, ());
                let other = args.get(1 - pos.min(1)).copied().filter(|_| args.len() == 2);
                let fresh = self.terms.auxiliary(self.terms.sort(t));
                let rec = match (kind, other) {
                    (Kind::BvAdd, Some(other)) => Recover::Add { var, fresh, other },
                    (Kind::BvSub, Some(other)) => Recover::Sub { var, fresh, other, var_first: pos == 0 },
                    (Kind::BvXor, Some(other)) => Recover::Xor { var, fresh, other },
                    (Kind::BvNot, None) => Recover::Not { var, fresh },
                    (Kind::BvNeg, None) => Recover::Neg { var, fresh },
                    (Kind::Eq, Some(other)) => Recover::Eq { var, fresh, other },
                    _ => continue,
                };
                round.push(rec);
                map.insert(t, fresh);
                self.stats.eliminated += 1;
            }
            if map.is_empty() {
                break;
            }
            recover.push(round);
            roots = self.terms.substitute(&roots, &map);
        }
        roots
    }

    // ------------------------------------------------------------------
    // Exhaustive evaluation

    fn try_exhaustive(&mut self, original: &[Term], prepared: &PreparedQuery) -> Option<SolveResult> {
        let limit = self.config.exhaustive_limit;
        if limit == 0 {
            return None;
        }
        let flag = self.terminate.as_deref();
        let cancelled = || flag.is_some_and(|flag| flag.load(Ordering::Relaxed));
        // Check the whole product before even the first value vector or
        // instruction. Shared inputs count once, independent of DFS order.
        let mut size = 1u128;
        let mut count_input = |x, sort: Sort| {
            let count = input_domain(&prepared.domains, x, sort).count(sort.width());
            size = size.checked_mul(count)?;
            let fits_vec = count <= (isize::MAX as usize / size_of::<u64>()) as u128;
            (size != 0 && size <= limit && fits_vec && !cancelled()).then_some(())
        };
        let feasible = if let Some(program) = self.programs.lookup(&self.terms, &prepared.evaluate) {
            program.inputs.iter().try_for_each(|&x| count_input(x, self.terms.sort(x)))
        } else {
            self.terms.visit_word_inputs(&prepared.evaluate, count_input)
        };
        if cancelled() {
            return Some(Self::interrupted());
        }
        if size == 0 {
            self.stats.exhaustive_checks += 1;
            return Some(SolveResult::Unsat(UnsatCert::Exhaustive { domain_size: 0 }));
        }
        feasible?;
        let program = self.programs.get(&self.terms, &prepared.evaluate, false)?;
        let mut domains = Vec::with_capacity(program.inputs.len());
        for &x in &program.inputs {
            let sort = self.terms.sort(x);
            let w = sort.width();
            let d = input_domain(&prepared.domains, x, sort);
            let Some(values) = d.collect_values(w, d.count(w) as u64, cancelled) else {
                return Some(Self::interrupted());
            };
            domains.push(values);
        }
        self.stats.exhaustive_checks += 1;
        self.last_telemetry.word_program_ops =
            self.last_telemetry.word_program_ops.saturating_add(program.instrs.len() as u64);
        let outcome = self.evaluator.search(&program, &domains, &cancelled);
        // Keep the existing domain-size charge for completed queries. An
        // interrupted evaluation only visited the reported prefix.
        let points = match outcome {
            WordSearch::Interrupted { points } => points,
            _ => size,
        };
        self.stats.exhaustive_points = self.stats.exhaustive_points.saturating_add(points);
        match outcome {
            WordSearch::Interrupted { .. } => Some(Self::interrupted()),
            WordSearch::Exhausted { .. } => Some(SolveResult::Unsat(UnsatCert::Exhaustive { domain_size: size })),
            WordSearch::Found(values) => {
                let mut model = Model::default();
                for (&x, &v) in program.inputs.iter().zip(&values) {
                    model.vars.insert(x, scalar(self.terms.sort(x), v));
                }
                // Constants that only defining roots mention take a value of their domain;
                // a domain without members leaves the query to the engine.
                for (&x, d) in &prepared.domains {
                    if model.vars.contains_key(&x) {
                        continue;
                    }
                    let v = d.min_member(self.terms.width(x))?;
                    model.vars.insert(x, scalar(self.terms.sort(x), v));
                }
                drop(program);
                Some(self.finish_model(model, original, &prepared.recover))
            }
        }
    }

    // ------------------------------------------------------------------
    // Bit-blasting and refinement

    fn solve_engine(
        &mut self,
        prepared: &PreparedQuery,
        family: Option<&mut Vec<Lit>>,
    ) -> Result<SolveResult, GateLimit> {
        let budget = self.work.cdcl_budget();
        let config = &self.config;
        let max_refinements = config.max_refinements;
        // Count creation of the true literal, but never subtract retired work.
        let start_ticks = self.engine.as_ref().map_or(0, |e| e.blaster.sink.work_ticks());
        let lifetime_gates = config.gate_limit.checked_sub(self.retired.gates).ok_or(GateLimit::Lifetime)?;
        let engine = self.engine.get_or_insert_with(|| {
            let mut cdcl = sat_cdcl::Solver::new(config.cdcl.clone());
            if let Some(flag) = &self.terminate {
                cdcl.set_terminate_flag(flag.clone());
            }
            SearchSession::new(CdclSink::new(cdcl), config, lifetime_gates)
        });
        let terms = &mut self.terms;
        if engine.blaster.gate_count > lifetime_gates {
            return Err(GateLimit::Lifetime);
        }
        engine.blaster.gate_limit = lifetime_gates;
        engine.blaster.begin_check(start_ticks, budget);
        // Do not install any activation link or publish a family suffix until
        // all of its roots have completed successfully.
        let activation = family.is_none().then(|| engine.blaster.sink.new_var().positive());
        let blasted = family.as_ref().map_or(0, |lits| lits.len());
        let suffix = &prepared.roots[blasted..];
        for &r in suffix {
            engine.blaster.blast(terms, r)?;
        }
        let assumptions = if let Some(lits) = family {
            lits.extend(suffix.iter().map(|&r| engine.blaster.lit(r)));
            lits.as_slice()
        } else {
            let act = activation.expect("non-family activation");
            for (i, &r) in suffix.iter().enumerate() {
                let lit = engine.blaster.lit(r);
                engine.blaster.add_batch_clause([!act, lit], suffix.len() - i)?;
            }
            activation.as_slice()
        };
        let result = Self::refine_session(terms, &mut self.stats, engine, prepared, assumptions, max_refinements)?;
        // Deactivation is mandatory even after a refinement stop. If it
        // cannot finish within budget, retire the engine instead.
        if let Some(act) = activation {
            engine.blaster.add_batch_clause([!act], 1)?;
            if engine.blaster.remaining_ticks()? == Some(0) {
                return Err(GateLimit::Ticks);
            }
        }
        Ok(result)
    }

    fn refine_session<S: SearchSink>(
        terms: &mut Terms,
        stats: &mut Stats,
        engine: &mut SearchSession<S>,
        prepared: &PreparedQuery,
        assumptions: &[Lit],
        max_refinements: u64,
    ) -> Result<SolveResult, GateLimit> {
        let mut refinements = 0u64;
        // Terms below this check's roots, once a lazy term needs checking.
        let mut cone: Option<FxMap<Term, ()>> = None;
        let result = loop {
            // Lemmas and refinements build terms too.
            if terms.over_limit() {
                break SolveResult::Unknown(Reason::TermLimit);
            }
            let lemmas = engine.theory.eager(terms, &engine.blaster, |e| engine.blaster.sink.deferred(e));
            add_lemmas(terms, engine, &lemmas)?;
            // The eager lemmas build terms: no search past the limit.
            if terms.over_limit() {
                break SolveResult::Unknown(Reason::TermLimit);
            }
            let remaining = engine.blaster.remaining_ticks()?;
            if remaining == Some(0) {
                return Err(GateLimit::Ticks);
            }
            stats.sat_calls += 1;
            let status = engine.blaster.sink.solve(assumptions, remaining);
            if engine.blaster.remaining_ticks().is_err() {
                break SolveResult::Unknown(Reason::TickLimit);
            }
            match status {
                Status::Unsat => break SolveResult::Unsat(UnsatCert::SmtUnsat),
                Status::Unknown => break SolveResult::Unknown(Reason::TickLimit),
                Status::Sat => {}
            }
            let mut linked = false;
            while let Some((eq, fresh)) = engine.blaster.sink.pending() {
                online::link(terms, &mut engine.blaster, &mut engine.theory, eq, fresh)?;
                linked = true;
            }
            if linked {
                refinements += 1;
                stats.refinements += 1;
                if refinements > max_refinements {
                    break SolveResult::Unknown(Reason::RefinementLimit);
                }
                continue;
            }
            if let Some(charged) = refine_lazy(terms, engine, &prepared.roots, &mut cone, stats)? {
                if engine.blaster.remaining_ticks()? == Some(0) {
                    return Err(GateLimit::Ticks);
                }
                if charged {
                    refinements += 1;
                    stats.refinements += 1;
                    if refinements > max_refinements {
                        break SolveResult::Unknown(Reason::RefinementLimit);
                    }
                }
                continue;
            }
            let lemmas = engine.theory.check(terms, &engine.blaster, engine.blaster.sink.solver());
            let incomplete = engine.theory.incomplete.take();
            // A check the term limit cut short accepts no model.
            if lemmas.is_empty() && incomplete.is_none() && !terms.over_limit() {
                let model = build_model(terms, &engine.blaster, engine.blaster.sink.solver(), &engine.theory);
                break SolveResult::Sat(model);
            }
            // The theory records lemmas as asserted when it generates them, so they are
            // added even when this check stops here; a later check relies on them.
            add_lemmas(terms, engine, &lemmas)?;
            if engine.blaster.remaining_ticks()? == Some(0) {
                return Err(GateLimit::Ticks);
            }
            if let Some(why) = incomplete {
                break SolveResult::Unknown(Reason::Incomplete(why));
            }
            if terms.over_limit() {
                break SolveResult::Unknown(Reason::TermLimit);
            }
            // Consistency lemmas between applications of earlier checks only (popped
            // scopes) are kept but charge nothing, as for lazy arithmetic.
            let theory = &engine.theory;
            let charged = theory.other_lemmas > 0 || {
                let cone = cone
                    .get_or_insert_with(|| terms.topological(&prepared.roots).into_iter().map(|t| (t, ())).collect());
                theory.ackermann_pairs.iter().any(|(a, b)| cone.contains_key(a) || cone.contains_key(b))
            };
            if charged {
                refinements += 1;
                stats.refinements += 1;
                if refinements > max_refinements {
                    break SolveResult::Unknown(Reason::RefinementLimit);
                }
            }
        };
        Ok(result)
    }

    /// Reconstructs eliminated constants and validates the model against the original
    /// roots; a failing model is an internal error, never an answer.
    fn finish_model(&mut self, mut model: Model, original: &[Term], recover: &[Vec<Recover>]) -> SolveResult {
        // Recover single-use variables before the earlier linear projection.
        // Within a round an elimination can sit below another one (in its other
        // operand), never above, so rounds go forward. Each eliminated constant occurred
        // once, under its own eliminated term, so the operands evaluated before its
        // recovery never mention it: one memo serves every recovery.
        let mut memo = FxMap::default();
        for rec in recover.iter().rev().flatten() {
            let mut bv = |t: Term| {
                let value = model.eval_memo(&self.terms, t, &mut memo);
                value.as_bv().cloned().unwrap_or_else(|| BvVal::zero(self.terms.width(t).max(1)))
            };
            let (var, value) = match rec {
                Recover::LinearBridge(substitutions) => {
                    // Evaluate every RHS before modifying any input. A partial
                    // pivot reads the unmodified residual bits of its own word.
                    let mut evaluator = model.evaluator(&self.terms);
                    let updates: Vec<_> = substitutions.iter().map(|&(x, t)| (x, evaluator.eval(t))).collect();
                    model.vars.extend(updates);
                    continue;
                }
                Recover::Add { var, fresh, other } => (*var, bv(*fresh).sub(&bv(*other))),
                Recover::Sub { var, fresh, other, var_first } => {
                    let (f, o) = (bv(*fresh), bv(*other));
                    (*var, if *var_first { f.add(&o) } else { o.sub(&f) })
                }
                Recover::Xor { var, fresh, other } => (*var, bv(*fresh).xor(&bv(*other))),
                Recover::Not { var, fresh } => (*var, bv(*fresh).not()),
                Recover::Neg { var, fresh } => (*var, bv(*fresh).neg()),
                Recover::Eq { var, fresh, other } => {
                    let o = bv(*other);
                    let equal = model.eval_memo(&self.terms, *fresh, &mut memo).as_bool().unwrap_or(false);
                    (*var, if equal { o } else { o.add(&BvVal::from_u64(1, o.width())) })
                }
            };
            model.vars.insert(var, Value::Bv(value));
        }
        model.discard_auxiliaries(&self.terms);
        let mut memo = FxMap::default();
        for &r in original {
            if model.eval_memo(&self.terms, r, &mut memo).as_bool() != Some(true) {
                return SolveResult::Unknown(Reason::Internal(format!("model violates assertion {}", r.index())));
            }
        }
        SolveResult::Sat(model)
    }

    // ------------------------------------------------------------------
    // Certified (eager) encoding

    /// The assertions as one CNF with every theory lemma instantiated eagerly, for a
    /// fresh proof-producing SAT solve. Always encode the original assertions:
    /// no algebraic verdict, substitution, or probe has a connecting CNF proof.
    /// Each ROM read needs an address domain of at most
    /// `rom_limit` values, or at most `rom_limit` addresses at which it touches the table.
    /// A store over [`Config::term_limit`], before or after the lemmas, is
    /// [`Reason::TermLimit`].
    pub fn certified_cnf(&mut self, rom_limit: u64) -> Result<CertifiedCnf, Reason> {
        self.certified_cnf_assuming(&[], rom_limit)
    }

    /// Like [`Self::certified_cnf`], but also encode this call's assumptions as
    /// root units of the fresh instance. No assumption is retained by `self`.
    /// A later `certified_cnf()` alone cannot certify a previous probe.
    pub fn certified_cnf_assuming(&self, assumptions: &[Term], rom_limit: u64) -> Result<CertifiedCnf, Reason> {
        let poll = || {
            if self.cancelled() { Err(Reason::Incomplete("cancelled".into())) } else { Ok(()) }
        };
        poll()?;
        if self.terms.len() as u64 > self.config.term_limit {
            return Err(Reason::TermLimit);
        }
        let mut roots = Vec::with_capacity(self.assertions.len() + assumptions.len());
        roots.extend_from_slice(&self.assertions);
        for &a in assumptions {
            assert!(self.terms.sort(a).is_bool(), "assumptions are Boolean");
            roots.push(a);
        }
        let mut blaster = Blaster::new(CnfSink::default(), self.config.gate_limit, self.config.rom_inline_limit);
        blaster.slice_shifts = self.config.slice_shifts;
        let mut theory = Theory::new(u32::MAX, 0);
        let mut units = Vec::new();
        for &r in &roots {
            poll()?;
            blaster.blast(&self.terms, r)?;
            units.push(r);
        }
        // Scalar circuits need no mutable store. Theory lemmas, including
        // their private indices, must never consume the live term allowance.
        poll()?;
        let needs_theory = !blaster.array_eqs.is_empty()
            || !blaster.selects.is_empty()
            || !blaster.applies.is_empty()
            || !blaster.lazy_roms.is_empty();
        let mut encoding_terms =
            needs_theory.then(|| Box::new(self.terms.encoding_fork(self.config.builder_term_limit())));
        if let Some(terms) = &mut encoding_terms {
            loop {
                poll()?;
                let lemmas = theory.saturate(terms, &blaster, rom_limit)?;
                if terms.over_limit() {
                    return Err(Reason::TermLimit);
                }
                if let Some(why) = theory.incomplete.take() {
                    return Err(Reason::Incomplete(why));
                }
                if lemmas.is_empty() {
                    break;
                }
                for l in lemmas {
                    poll()?;
                    blaster.blast(terms, l)?;
                    units.push(l);
                }
            }
            if terms.same_encoding_extent(&self.terms) {
                encoding_terms = None;
            }
        }
        for r in units {
            poll()?;
            let l = blaster.lit(r);
            blaster.sink.add_clause(&[l]);
        }
        poll()?;
        Ok(CertifiedCnf { source_arena_id: self.terms.arena_id(), blaster, theory, roots, encoding_terms })
    }

    /// Decode in the originating solver, with one entry per [`CertifiedCnf::cnf`]
    /// variable, and validate against the assertions the CNF was built from.
    pub fn certified_model(&self, cnf: &CertifiedCnf, assignment: &[bool]) -> Result<Model, Reason> {
        if cnf.source_arena_id != self.terms.arena_id() {
            return Err(Reason::Internal("certified CNF belongs to another term arena".into()));
        }
        let expected = cnf.cnf().num_vars() as usize;
        if assignment.len() != expected {
            return Err(Reason::Internal(format!("expected {expected} assignment bits, got {}", assignment.len())));
        }
        let terms = cnf.encoding_terms.as_deref().unwrap_or(&self.terms);
        let mut model = build_model(terms, &cnf.blaster, assignment, &cnf.theory);
        model.discard_auxiliaries(terms);
        let mut memo = FxMap::default();
        for &r in &cnf.roots {
            if model.eval_memo(&self.terms, r, &mut memo).as_bool() != Some(true) {
                return Err(Reason::Internal(format!("certified model violates assertion {}", r.index())));
            }
        }
        Ok(model)
    }
}

/// An eagerly instantiated CNF of the assertions (see [`Solver::certified_cnf`]).
pub struct CertifiedCnf {
    source_arena_id: u64,
    blaster: Blaster<CnfSink>,
    theory: Theory,
    roots: Vec<Term>,
    encoding_terms: Option<Box<Terms>>,
}

impl CertifiedCnf {
    /// Exactly the clauses to hand to the proof-producing solver.
    pub fn cnf(&self) -> &Cnf {
        &self.blaster.sink.cnf
    }
}

pub(crate) fn scalar(sort: Sort, v: u64) -> Value {
    match sort {
        Sort::Bool => Value::Bool(v == 1),
        Sort::BitVec(w) => Value::Bv(BvVal::from_u64(v, w)),
        Sort::Fp(f) => Value::Bv(BvVal::from_u64(v, f.width())),
        Sort::RoundingMode => Value::Bv(BvVal::from_u64(v, 3)),
        Sort::Array { value, .. } => Value::Bv(BvVal::zero(value)),
    }
}

fn simplify_obligation_roots(
    terms: &mut Terms,
    roots: &[Term],
    ctx: ObligationContext<'_>,
    budget: &mut ObligationBudget,
    telemetry: &mut CheckTelemetry,
    check_contradiction: bool,
) -> Result<(Vec<Term>, bool), HardStop> {
    telemetry.prepared_roots = telemetry.prepared_roots.saturating_add(roots.len() as u64);
    let mut ob_tel = ObligationTelemetry::default();
    let result = obligation::simplify_obligations(terms, roots, ctx, budget, &mut ob_tel);
    telemetry.obligation_rewrites = telemetry.obligation_rewrites.saturating_add(ob_tel.rewrites);
    telemetry.obligation_budget_exits = telemetry.obligation_budget_exits.saturating_add(ob_tel.budget_exits);
    telemetry.affine_attempts = telemetry.affine_attempts.saturating_add(ob_tel.affine_attempts);
    telemetry.affine_proved = telemetry.affine_proved.saturating_add(ob_tel.affine_proved);
    telemetry.affine_cap_exits = telemetry.affine_cap_exits.saturating_add(ob_tel.affine_cap_exits);
    telemetry.gf2_attempts = telemetry.gf2_attempts.saturating_add(ob_tel.gf2_attempts);
    telemetry.gf2_proved = telemetry.gf2_proved.saturating_add(ob_tel.gf2_proved);
    telemetry.gf2_cap_exits = telemetry.gf2_cap_exits.saturating_add(ob_tel.gf2_cap_exits);
    let (simplified, unsat) = result?;
    let contradiction = unsat
        || (check_contradiction
            && !simplified.is_empty()
            && !terms.over_limit()
            && (ctx.affine.contradiction(terms, &simplified, None)
                || ctx.gf2.contradiction(terms, &simplified, None, &mut budget.packed)?));
    Ok((simplified, contradiction))
}

fn build_base_cone(terms: &Terms, assertions: &[Term]) -> BaseCone {
    let mut seen: FxMap<Term, ()> = FxMap::default();
    let mut stack = assertions.to_vec();
    let (mut active_terms, mut active_selects, mut active_uapps) = (0usize, 0usize, 0usize);
    while let Some(t) = stack.pop() {
        if seen.insert(t, ()).is_some() {
            continue;
        }
        active_terms += 1;
        match terms.kind(t) {
            Kind::Select => active_selects += 1,
            Kind::Apply(_) => active_uapps += 1,
            _ => {}
        }
        stack.extend_from_slice(terms.args(t));
    }
    BaseCone { seen, active_terms, active_selects, active_uapps }
}

fn count_probe_delta(terms: &Terms, base: &BaseCone, assumptions: &[Term]) -> (usize, usize, usize) {
    let mut probe_seen: FxMap<Term, ()> = FxMap::default();
    let mut stack = assumptions.to_vec();
    let (mut active_terms, mut active_selects, mut active_uapps) =
        (base.active_terms, base.active_selects, base.active_uapps);
    while let Some(t) = stack.pop() {
        if base.seen.contains_key(&t) || probe_seen.insert(t, ()).is_some() {
            continue;
        }
        active_terms += 1;
        match terms.kind(t) {
            Kind::Select => active_selects += 1,
            Kind::Apply(_) => active_uapps += 1,
            _ => {}
        }
        stack.extend_from_slice(terms.args(t));
    }
    (active_terms, active_selects, active_uapps)
}

fn count_active(terms: &Terms, assertions: &[Term], assumptions: &[Term]) -> (usize, usize, usize) {
    let mut seen: FxMap<Term, ()> = FxMap::default();
    let mut stack = Vec::with_capacity(assertions.len() + assumptions.len());
    stack.extend_from_slice(assertions);
    stack.extend_from_slice(assumptions);
    let (mut active_terms, mut active_selects, mut active_uapps) = (0usize, 0usize, 0usize);
    while let Some(t) = stack.pop() {
        if seen.insert(t, ()).is_some() {
            continue;
        }
        active_terms += 1;
        match terms.kind(t) {
            Kind::Select => active_selects += 1,
            Kind::Apply(_) => active_uapps += 1,
            _ => {}
        }
        stack.extend_from_slice(terms.args(t));
    }
    (active_terms, active_selects, active_uapps)
}

fn add_lemmas<S: Sink>(terms: &Terms, engine: &mut SearchSession<S>, lemmas: &[Term]) -> Result<(), GateLimit> {
    for (i, &l) in lemmas.iter().enumerate() {
        engine.blaster.blast(terms, l)?;
        let lit = engine.blaster.lit(l);
        engine.blaster.add_batch_clause([lit], lemmas.len() - i)?;
    }
    Ok(())
}

/// Lazy division and multiplication terms the current assignment contradicts. Equal
/// operations on equal operand values (in either order for products) with different
/// results get congruence lemmas first, which settle queries whose sides compute
/// equal values without encoding a circuit; then violated arithmetic facts
/// and exact low product bits, and finally full circuits. Terms of earlier
/// checks are refined too: their values still key array and function entries of the
/// model. Returns `None` when nothing was added, otherwise whether a term below `roots`
/// was involved (only those rounds count against the refinement limit). Each pair gets
/// at most one lemma and each fact is added once, and a round without a new one encodes
/// circuits (a lemma that simplifies to true, or one the raw values of other lazy terms
/// satisfy, need not exclude the assignment), so every round adds a pair, a fact or a
/// circuit and the refinement loop ends; facts create no division terms.
fn refine_lazy<S: SearchSink>(
    terms: &mut Terms,
    engine: &mut SearchSession<S>,
    roots: &[Term],
    cone: &mut Option<FxMap<Term, ()>>,
    stats: &mut Stats,
) -> Result<Option<bool>, GateLimit> {
    if engine.blaster.lazy.is_empty() {
        return Ok(None);
    }
    let blaster = &engine.blaster;
    let assignment = blaster.sink.solver();
    // By kind and operand values (sorted for products): the first term and its
    // first operand's value and result.
    let mut first: FxMap<(Kind, BvVal, BvVal), (Term, BvVal, BvVal)> = FxMap::default();
    let mut congruent = Vec::new();
    let mut wrong = Vec::new();
    for &t in &blaster.lazy {
        let x = word_value(blaster, assignment, terms.arg(t, 0));
        let y = word_value(blaster, assignment, terms.arg(t, 1));
        let value = word_value(blaster, assignment, t);
        let kind = terms.kind(t);
        if exact_value(kind, &x, &y) != value {
            wrong.push(t);
        }
        let key = if kind == Kind::BvMul && y < x { (kind, y, x.clone()) } else { (kind, x.clone(), y) };
        match first.entry(key) {
            Entry::Occupied(seen) => {
                let (u, ux, uvalue) = seen.get();
                if *uvalue != value {
                    congruent.push((*u, t, *ux != x));
                }
            }
            Entry::Vacant(slot) => {
                slot.insert((t, x, value));
            }
        }
    }
    if congruent.is_empty() && wrong.is_empty() {
        return Ok(None);
    }
    let cone = cone.get_or_insert_with(|| terms.topological(roots).into_iter().map(|t| (t, ())).collect());
    let current = |t: &Term| cone.contains_key(t);
    // Keyed with the pairing: the same two products may need both orientations.
    let fresh: Vec<(Term, Term, bool)> =
        congruent.into_iter().filter(|&pair| engine.congruent.insert(pair, ()).is_none()).collect();
    let mut lemmas = Vec::with_capacity(fresh.len());
    let mut charged = false;
    let (mut div_lemmas, mut mul_lemmas) = (0u64, 0u64);
    for &(u, t, crossed) in &fresh {
        let (ua, ub, ta, tb) = (terms.arg(u, 0), terms.arg(u, 1), terms.arg(t, 0), terms.arg(t, 1));
        // Products of equal operands in swapped order are equal too.
        let (ta, tb) = if crossed { (tb, ta) } else { (ta, tb) };
        let same_a = terms.eq(ua, ta);
        let same_b = terms.eq(ub, tb);
        let same_args = terms.and2(same_a, same_b);
        let same = terms.eq(u, t);
        let lemma = terms.implies(same_args, same);
        if terms.bool_value(lemma) != Some(true) {
            charged |= current(&u) || current(&t);
            if terms.kind(t) == Kind::BvMul {
                mul_lemmas += 1;
            } else {
                div_lemmas += 1;
            }
            lemmas.push(lemma);
        }
    }
    if !lemmas.is_empty() {
        add_lemmas(terms, engine, &lemmas)?;
        stats.div_congruence_lemmas += div_lemmas;
        stats.mul_congruence_lemmas += mul_lemmas;
        return Ok(Some(charged));
    }
    // Facts queued this round: one another term queued first still constrains the term
    // producing it, while one asserted in an earlier round cannot be violated (a fact
    // regenerated from raw values that its folded form already satisfies charges nothing).
    let mut queued: FxMap<Term, ()> = FxMap::default();
    let blaster = &engine.blaster;
    let value = |u: Term| blaster.is_blasted(u).then(|| word_value(blaster, blaster.sink.solver(), u));
    // One candidate assignment for every fact: facts often share their guards.
    let mut candidates = FxMap::default();
    const FIRST_PREFIX: usize = 16;
    const LAST_PREFIX: usize = 64;
    const MAX_GUARD_ROUNDS: u8 = 2;
    let mut mul_facts = 0;
    for &t in &wrong {
        let product = terms.kind(t) == Kind::BvMul;
        let mut facts = Vec::new();
        if product {
            if terms.width(t) as usize <= FIRST_PREFIX
                || engine.mul_rounds.get(&t).copied().unwrap_or(0) >= MAX_GUARD_ROUNDS
                || blaster.mul_prefix.contains_key(&t)
            {
                continue;
            }
            multiplication_axioms(terms, t, &value, &mut facts);
        } else {
            let eager_products = (terms.width(t) as usize) < blaster.lazy_mul_width;
            division_axioms(terms, t, &value, eager_products, &mut facts);
        }
        let before = lemmas.len();
        for (l, partner) in facts {
            // The fact as built (subterms folded by their static domains, which raw lazy
            // values may contradict) must exclude the candidate, or it makes no progress.
            if terms.bool_value(l) == Some(true)
                || candidate_value(terms, l, &value, &mut candidates).is_some_and(|v| !v.is_zero())
            {
                continue;
            }
            if engine.axioms.insert(l, ()).is_none() {
                lemmas.push(l);
                queued.insert(l, ());
            }
            if queued.contains_key(&l) {
                // A Euclidean fact also constrains its partner term.
                charged |= current(&t) || partner.is_some_and(|p| current(&p));
            }
        }
        if product && lemmas.len() > before {
            *engine.mul_rounds.entry(t).or_default() += 1;
            mul_facts += (lemmas.len() - before) as u64;
        }
    }
    if !lemmas.is_empty() {
        add_lemmas(terms, engine, &lemmas)?;
        stats.div_axiom_lemmas += lemmas.len() as u64 - mul_facts;
        stats.mul_axiom_lemmas += mul_facts;
        return Ok(Some(charged));
    }
    let charged = wrong.iter().any(current);
    let mut full = 0;
    for i in 0..wrong.len() {
        let t = wrong[i];
        if terms.kind(t) == Kind::BvMul {
            let k = engine.blaster.mul_prefix.get(&t).map_or(FIRST_PREFIX, |old| old * 2);
            if k < terms.width(t) as usize && k <= LAST_PREFIX {
                engine.blaster.refine_prefix(terms, t, k)?;
                stats.mul_prefix_refinements += 1;
                continue;
            }
            engine.mul_rounds.remove(&t);
        }
        wrong[full] = t;
        full += 1;
    }
    wrong.truncate(full);
    if wrong.is_empty() {
        return Ok(Some(charged));
    }
    // One batch: the registry of lazy terms is updated once.
    engine.blaster.refine_lazy(terms, &wrong)?;
    for &t in &wrong {
        if terms.kind(t) == Kind::BvMul {
            stats.mul_refinements += 1;
        } else {
            stats.div_refinements += 1;
        }
    }
    Ok(Some(charged))
}

/// The SMT-LIB2 value of the lazy operation `kind` on `x` and `y`.
fn exact_value(kind: Kind, x: &BvVal, y: &BvVal) -> BvVal {
    match kind {
        Kind::BvMul => x.mul(y),
        Kind::BvUdiv => x.udiv(y),
        Kind::BvUrem => x.urem(y),
        Kind::BvSdiv => x.sdiv(y),
        Kind::BvSrem => x.srem(y),
        _ => x.smod(y),
    }
}

/// The value `t` takes under the current candidate: blasted terms read their bits,
/// others combine their operands' candidate values (as their gates will once blasted).
/// `None` when `t` needs an operation this evaluator does not cover. Guards can be
/// deep, so the evaluation runs on an explicit stack.
/// `memo` holds values under the same candidate.
fn candidate_value(
    terms: &Terms,
    root: Term,
    value: &dyn Fn(Term) -> Option<BvVal>,
    memo: &mut FxMap<Term, Option<BvVal>>,
) -> Option<BvVal> {
    // `(t, next)`: `next` is `None` until `t` is first looked at; then the operands `t`
    // needs before position `next` have values. An `ite` needs its condition, then the
    // selected branch only; other terms need their operands in order, and none past
    // one without a value.
    let mut stack: Vec<(Term, Option<usize>)> = vec![(root, None)];
    'terms: while let Some(&(t, next)) = stack.last() {
        if memo.contains_key(&t) {
            stack.pop();
            continue;
        }
        let kind = terms.kind(t);
        let Some(mut next) = next else {
            let v = value(t);
            if v.is_some() || kind != Kind::Ite && !candidate_kind(terms, t, kind) {
                memo.insert(t, v);
                stack.pop();
            } else {
                stack.last_mut().expect("on the stack").1 = Some(0);
            }
            continue;
        };
        let args = terms.args(t);
        let selected = |memo: &FxMap<Term, Option<BvVal>>| {
            let c = memo[&args[0]].as_ref().expect("the condition has a value");
            args[if c.is_zero() { 2 } else { 1 }]
        };
        let available = loop {
            let operand = match (kind, next) {
                (Kind::Ite, 0) => Some(args[0]),
                (Kind::Ite, 1) => Some(selected(memo)),
                (Kind::Ite, _) => None,
                _ => args.get(next).copied(),
            };
            let Some(operand) = operand else { break true };
            match memo.get(&operand) {
                Some(None) => break false,
                Some(Some(_)) => next += 1,
                None => {
                    stack.last_mut().expect("on the stack").1 = Some(next);
                    stack.push((operand, None));
                    continue 'terms;
                }
            }
        };
        let v = match available {
            false => None,
            true if kind == Kind::Ite => memo[&selected(memo)].clone(),
            true => combine_candidate(terms, t, &|i| memo[&args[i]].clone()),
        };
        memo.insert(t, v);
        stack.pop();
    }
    memo[&root].clone()
}

/// Whether [`combine_candidate`] covers `t` (of kind `kind`), so its operands are worth
/// evaluating.
fn candidate_kind(terms: &Terms, t: Term, kind: Kind) -> bool {
    match kind {
        Kind::Eq => !terms.sort(terms.arg(t, 0)).is_array(),
        Kind::Bool(_)
        | Kind::Const(_)
        | Kind::Not
        | Kind::And
        | Kind::Or
        | Kind::Xor
        | Kind::BvNeg
        | Kind::BvNot
        | Kind::BvAdd
        | Kind::BvSub
        | Kind::BvMul
        | Kind::BvAnd
        | Kind::BvUlt
        | Kind::BvSlt
        | Kind::Extract { .. }
        | Kind::Concat => true,
        _ => false,
    }
}

/// `t`'s candidate value from its operands' (`arg(i)`, `None` when unknown); not for
/// `ite`, whose branches [`candidate_value`] selects.
fn combine_candidate(terms: &Terms, t: Term, arg: &dyn Fn(usize) -> Option<BvVal>) -> Option<BvVal> {
    let bool1 = BvVal::from_bool;
    let kind = terms.kind(t);
    if !candidate_kind(terms, t, kind) {
        return None;
    }
    Some(match kind {
        Kind::Bool(b) => bool1(b),
        Kind::Const(_) => terms.bv_value(t)?.clone(),
        Kind::Not => bool1(arg(0)?.is_zero()),
        Kind::And | Kind::Or => {
            let all = kind == Kind::And;
            let mut acc = all;
            for i in 0..terms.args(t).len() {
                let set = !arg(i)?.is_zero();
                acc = if all { acc && set } else { acc || set };
            }
            bool1(acc)
        }
        Kind::Xor => bool1(arg(0)? != arg(1)?),
        Kind::Eq => bool1(arg(0)? == arg(1)?),
        Kind::BvNeg => arg(0)?.neg(),
        Kind::BvNot => arg(0)?.not(),
        Kind::BvAdd => arg(0)?.add(&arg(1)?),
        Kind::BvSub => arg(0)?.sub(&arg(1)?),
        Kind::BvMul => arg(0)?.mul(&arg(1)?),
        Kind::BvAnd => arg(0)?.and(&arg(1)?),
        Kind::BvUlt => bool1(arg(0)?.ult(&arg(1)?)),
        Kind::BvSlt => bool1(arg(0)?.slt(&arg(1)?)),
        Kind::Extract { hi, lo } => arg(0)?.extract(hi, lo),
        Kind::Concat => arg(0)?.concat(&arg(1)?),
        _ => return None,
    })
}

/// `|v|` of a two's-complement value, as an unsigned value (`|INT_MIN| = 2^(n-1)`).
fn magnitude(v: &BvVal) -> BvVal {
    if v.msb() { v.neg() } else { v.clone() }
}

/// `|x|` as a term (see [`magnitude`]).
fn magnitude_term(terms: &mut Terms, x: Term) -> Term {
    let zero = terms.bv_zero(terms.width(x));
    let negative = terms.bvslt(x, zero);
    let negated = terms.bvneg(x);
    terms.ite(negative, negated, x)
}

/// `x` widened by at least its own width: `(x, signed)` for a zero or sign extension.
fn widened(terms: &Terms, t: Term) -> Option<(Term, bool)> {
    let (inner, extra, signed) = match terms.kind(t) {
        Kind::Concat if terms.bv_value(terms.arg(t, 0)).is_some_and(BvVal::is_zero) => {
            (terms.arg(t, 1), terms.width(terms.arg(t, 0)), false)
        }
        Kind::SignExt(extra) => (terms.arg(t, 0), extra, true),
        _ => return None,
    };
    (extra >= terms.width(inner)).then_some((inner, signed))
}

/// Valid lemmas tying a quotient/remainder pair stated by a conjunct to the division
/// terms of the same operands. A conjunct `ext(q) * ext(d) + ext(r) = ext(n)`, each
/// `w`-bit operand extended by at least `w` bits, states `n = q * d + r` exactly. With
/// zero extensions, `d != 0` and `r <u d`, the unsigned quotient and remainder are
/// unique: `q = n udiv d` and `r = n urem d`. With sign extensions, `d != 0`,
/// `|r| <u |d|` and `r = 0` or `r` has the sign of `n`, truncating division is unique:
/// `q = n sdiv d` and `r = n srem d` (no `w`-bit `q` meets the identity for
/// `INT_MIN / -1`, whose quotient overflows). Each lemma keeps the identity in its
/// premise, so it holds in every model; only division terms already built are named.
fn euclidean_uniqueness(terms: &mut Terms, conjuncts: &[Term]) -> Vec<Term> {
    let mut lemmas = Vec::new();
    let mut bounds = None;
    for &c in conjuncts {
        if terms.kind(c) != Kind::Eq || !terms.sort(terms.arg(c, 0)).is_bv() {
            continue;
        }
        let (a, b) = (terms.arg(c, 0), terms.arg(c, 1));
        for (sum, total) in [(a, b), (b, a)] {
            let Some((n, signed)) = widened(terms, total) else { continue };
            if terms.kind(sum) != Kind::BvAdd {
                continue;
            }
            let (u, v) = (terms.arg(sum, 0), terms.arg(sum, 1));
            for (product, rest) in [(u, v), (v, u)] {
                let Some((r, rs)) = widened(terms, rest) else { continue };
                if terms.kind(product) != Kind::BvMul || rs != signed {
                    continue;
                }
                let (x, y) = (terms.arg(product, 0), terms.arg(product, 1));
                let (Some((x, xs)), Some((y, ys))) = (widened(terms, x), widened(terms, y)) else { continue };
                let w = terms.width(n);
                if xs != signed || ys != signed || [x, y, r].iter().any(|&t| terms.width(t) != w) {
                    continue;
                }
                for (q, d) in [(x, y), (y, x)] {
                    if terms.over_limit() {
                        return lemmas;
                    }
                    if !signed
                        && let Some(lemma) = bounded_residual_division(terms, c, [n, d, q, r], conjuncts, &mut bounds)
                    {
                        lemmas.push(lemma);
                    }
                    let (quotient, remainder) =
                        if signed { (Kind::BvSdiv, Kind::BvSrem) } else { (Kind::BvUdiv, Kind::BvUrem) };
                    let named = [(terms.find(quotient, &[n, d]), q), (terms.find(remainder, &[n, d]), r)];
                    if named.iter().all(|(t, _)| t.is_none()) {
                        continue;
                    }
                    let zero = terms.bv_zero(w);
                    let is_zero = terms.eq(d, zero);
                    let nonzero = terms.not(is_zero);
                    let bounded = if signed {
                        let (mr, md) = (magnitude_term(terms, r), magnitude_term(terms, d));
                        let below = terms.bvult(mr, md);
                        let sign = same_sign_or_zero(terms, r, n);
                        terms.and2(below, sign)
                    } else {
                        terms.bvult(r, d)
                    };
                    let premise = terms.and(&[c, nonzero, bounded]);
                    let mut equal = Vec::new();
                    for (division, value) in named {
                        if let Some(t) = division {
                            equal.push(terms.eq(t, value));
                        }
                    }
                    let conclusion = terms.and(&equal);
                    let lemma = terms.implies(premise, conclusion);
                    if terms.bool_value(lemma) != Some(true) {
                        lemmas.push(lemma);
                    }
                }
            }
        }
    }
    lemmas
}

/// Recover the signed input from the exact unsigned magnitude `ite(x <s 0, -x, x)`.
fn magnitude_input(terms: &Terms, t: Term) -> Option<(Term, Term)> {
    if terms.kind(t) != Kind::Ite {
        return None;
    }
    let (sign, negated, x) = (terms.arg(t, 0), terms.arg(t, 1), terms.arg(t, 2));
    (terms.kind(sign) == Kind::BvSlt
        && terms.arg(sign, 0) == x
        && terms.bv_value(terms.arg(sign, 1)).is_some_and(BvVal::is_zero)
        && terms.kind(negated) == Kind::BvNeg
        && terms.arg(negated, 0) == x)
        .then_some((x, sign))
}

struct ResidualBounds {
    asserted: FxMap<Term, ()>,
    /// Bounds keyed by (divisor, width of the leading zero constant, remaining slice).
    shifted: FxMap<(Term, u32, Term), Term>,
    nonzero: FxMap<Term, Term>,
    #[cfg(test)]
    probes: std::cell::Cell<usize>,
}

impl ResidualBounds {
    fn new(terms: &Terms, conjuncts: &[Term]) -> Self {
        let mut shifted = FxMap::default();
        let mut nonzero = FxMap::default();
        for &t in conjuncts {
            match terms.kind(t) {
                Kind::BvUlt => {
                    if let Some((zeros, slice)) = Self::zero_prefix(terms, terms.arg(t, 0)) {
                        shifted.insert((terms.arg(t, 1), zeros, slice), t);
                    }
                }
                Kind::Not => {
                    // `r >> w < d` canonicalizes to `d != 0`.
                    let e = terms.arg(t, 0);
                    if terms.kind(e) == Kind::Eq && terms.bv_value(terms.arg(e, 1)).is_some_and(BvVal::is_zero) {
                        nonzero.insert(terms.arg(e, 0), t);
                    }
                }
                _ => {}
            }
        }
        Self {
            asserted: conjuncts.iter().map(|&t| (t, ())).collect(),
            shifted,
            nonzero,
            #[cfg(test)]
            probes: std::cell::Cell::new(0),
        }
    }

    fn zero_prefix(terms: &Terms, t: Term) -> Option<(u32, Term)> {
        if terms.kind(t) == Kind::Concat {
            let (hi, lo) = (terms.arg(t, 0), terms.arg(t, 1));
            if terms.bv_value(hi).is_some_and(BvVal::is_zero) {
                return Some((terms.width(hi), lo));
            }
        }
        None
    }

    fn shifted_upper(&self, terms: &Terms, r: Term, d: Term) -> Option<(u32, Term)> {
        let w = terms.width(r);
        // A constant right shift zero-extends its top slice. If the slice starts
        // with zeros too, concatenation merges the prefixes. Check the smallest
        // shifts first, with one lookup per cached slice regardless of divisor fanout.
        if !self.shifted.is_empty() {
            for k in 1..=(w - 1).min(64) {
                let Some(slice) = terms.cached_extract(r, w - 1, k) else { continue };
                let (zeros, low) = Self::zero_prefix(terms, slice).unwrap_or((0, slice));
                #[cfg(test)]
                self.probes.set(self.probes.get() + 1);
                if let Some(&bound) = self.shifted.get(&(d, k + zeros, low)) {
                    return Some((k, bound));
                }
            }
        }
        if w <= 64 {
            #[cfg(test)]
            self.probes.set(self.probes.get() + 1);
            return self.nonzero.get(&d).map(|&bound| (w, bound));
        }
        None
    }
}

/// An exact unsigned `n = q*d + r` and `r >> k < d` permit continuing division
/// from digit `k - 1`. Compute only a bounded prefix of that continuation; if
/// there are more digits, require the remaining residual to be below `d`.
/// The same relation on magnitudes gives signed division after restoring the
/// sign, including SMT-LIB's wrapped `INT_MIN / -1`.
fn bounded_residual_division(
    terms: &mut Terms,
    identity: Term,
    [n, d, q, mut r]: [Term; 4],
    conjuncts: &[Term],
    bounds: &mut Option<ResidualBounds>,
) -> Option<Term> {
    let unsigned = terms.find(Kind::BvUdiv, &[n, d]);
    let signed = magnitude_input(terms, n)
        .zip(magnitude_input(terms, d))
        .and_then(|((nn, sn), (dd, sd))| terms.find(Kind::BvSdiv, &[nn, dd]).map(|t| (t, sn, sd)));
    if unsigned.is_none() && signed.is_none() {
        return None;
    }
    // At most a small fixed number of shift/subtract stages, regardless of word width.
    const MAX_RESIDUAL_BITS: u32 = 4;
    let w = terms.width(n);
    let bounds = bounds.get_or_insert_with(|| ResidualBounds::new(terms, conjuncts));
    let (k, bound) = bounds.shifted_upper(terms, r, d)?;
    let top = terms.bv_u64(u64::from(k - 1), w);
    let highest = terms.bvshl(d, top);
    let unshifted = terms.bvlshr(highest, top);
    let no_loss = terms.eq(d, unshifted);
    let aligned_comparison = terms.bool_value(no_loss) == Some(true) || bounds.asserted.contains_key(&no_loss);
    let last = k.saturating_sub(MAX_RESIDUAL_BITS);
    let mut quotient = q;
    for j in (last..k).rev() {
        if terms.over_limit() {
            return None;
        }
        let shift = terms.bv_u64(u64::from(j), w);
        let (aligned, fits) = if aligned_comparison {
            let down = terms.bv_u64(u64::from(k - 1 - j), w);
            let aligned = terms.bvlshr(highest, down);
            (aligned, terms.bvuge(r, aligned))
        } else {
            let high = terms.bvlshr(r, shift);
            (terms.bvshl(d, shift), terms.bvuge(high, d))
        };
        let bit = 1u64 << j;
        let digit = terms.bv_u64(bit, w);
        let update = if terms.domain(quotient).is_some_and(|dom| dom.zeros & bit != 0) {
            terms.bvor(quotient, digit)
        } else {
            terms.bvadd(quotient, digit)
        };
        quotient = terms.ite(fits, update, quotient);
        if j != 0 {
            let reduced = terms.bvsub(r, aligned);
            r = terms.ite(fits, reduced, r);
        }
    }
    let mut premise = terms.and2(identity, bound);
    if aligned_comparison {
        premise = terms.and2(premise, no_loss);
    }
    let next_bound = if last != 0 {
        let shift = terms.bv_u64(u64::from(last), w);
        let high = terms.bvlshr(r, shift);
        let next = terms.bvult(high, d);
        Some(terms.implies(premise, next))
    } else {
        None
    };
    let direct = unsigned.map(|u| terms.eq(u, quotient));
    let with_sign = signed.map(|(s, sn, sd)| {
        let differ = terms.xor(sn, sd);
        let negated = terms.bvneg(quotient);
        let value = terms.ite(differ, negated, quotient);
        terms.eq(s, value)
    });
    let conclusion = match (direct, with_sign) {
        (Some(a), Some(b)) => terms.and2(a, b),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => return None,
    };
    // The initial strict unsigned bound already implies a nonzero divisor.
    if last != 0 {
        let done = terms.bvult(r, d);
        premise = terms.and2(premise, done);
    }
    let result = terms.implies(premise, conclusion);
    Some(next_bound.map_or(result, |b| terms.and2(b, result)))
}

/// Model-guided *guards*, never assumptions about later models. The short
/// cases and divisibility hold modulo 2^w; only the interval lemma requires
/// a proof that the unsigned mathematical product is representable.
fn multiplication_axioms(
    terms: &mut Terms,
    t: Term,
    value: &dyn Fn(Term) -> Option<BvVal>,
    out: &mut Vec<(Term, Option<Term>)>,
) {
    let (a, b) = (terms.arg(t, 0), terms.arg(t, 1));
    let (Some(x), Some(y), Some(v)) = (value(a), value(b), value(t)) else { return };
    let w = x.width();
    for (factor, other, c) in [(a, b, &x), (b, a, &y)] {
        let exact = if c.is_zero() {
            terms.bv_zero(w)
        } else if c.is_one() {
            other
        } else if c.is_ones() {
            terms.bvneg(other)
        } else if let Some(k) = c.power_of_two() {
            let amount = terms.bv_u64(u64::from(k), w);
            terms.bvshl(other, amount)
        } else {
            continue;
        };
        let constant = terms.bv(c.clone());
        let guard = terms.eq_plain(factor, constant);
        let equation = terms.eq_plain(t, exact);
        out.push((terms.implies(guard, equation), None));
        return;
    }
    let trailing = |n: &BvVal| {
        n.limbs().iter().position(|&limb| limb != 0).map_or(w, |i| (64 * i) as u32 + n.limbs()[i].trailing_zeros())
    };
    let (i, j) = (trailing(&x), trailing(&y));
    let zeros = (i + j).min(w);
    if trailing(&v) < zeros {
        let low_zero = |terms: &mut Terms, word, count| {
            if count == 0 {
                return terms.tt();
            }
            let mask = terms.bv(BvVal::ones(count).zero_extend(w - count));
            let low = terms.bvand(word, mask);
            let zero = terms.bv_zero(w);
            terms.eq_plain(low, zero)
        };
        let ax = low_zero(terms, a, i);
        let by = low_zero(terms, b, j);
        let guard = terms.and2(ax, by);
        let result = low_zero(terms, t, zeros);
        out.push((terms.implies(guard, result), None));
    }
    let (p, q) = (w - x.leading_zeros(), w - y.leading_zeros());
    // For 1 <= a < 2^p, 1 <= b < 2^q and p+q <= w:
    // max(a,b) <= a*b < 2^(p+q). A wrapped product has no such lower bound.
    if p + q <= w && (v.ult(&x) || v.ult(&y) || w - v.leading_zeros() > p + q) {
        let fits = |terms: &mut Terms, word, bits| {
            let upper = terms.bv(BvVal::ones(bits).zero_extend(w - bits));
            terms.bvule(word, upper)
        };
        let zero = terms.bv_zero(w);
        let positive_x = terms.bvult(zero, a);
        let positive_y = terms.bvult(zero, b);
        let small_x = fits(terms, a, p);
        let small_y = fits(terms, b, q);
        let guard = terms.and(&[positive_x, positive_y, small_x, small_y]);
        let lower_x = terms.bvule(a, t);
        let lower_y = terms.bvule(b, t);
        let upper = fits(terms, t, p + q);
        let bounds = terms.and(&[lower_x, lower_y, upper]);
        out.push((terms.implies(guard, bounds), None));
    }
}

/// Appends to `out` the valid facts about the lazy division term `t = op(a, d)` that
/// the current values of `a`, `d` and `t` (and of the matching quotient or remainder
/// term, for the Euclidean identity) violate. Each holds for every `a` and `d` under
/// SMT-LIB2 total semantics (`INT_MIN` and width one included):
/// - `bvurem`: `d != 0 => t < d`; `t <= a`; `d = 0 => t = a`;
/// - `bvudiv`: `d = 0 => t = ~0`; `d != 0 => t <= a`; `d = 1 => t = a`;
/// - `bvsdiv`: `d = 0 => t = (a <s 0 ? 1 : ~0)`; `d = 1 => t = a`; `d = ~0 => t = -a`;
///   `d != 0 => |t| <= |a|`;
/// - `bvsrem`: `d = 0 => t = a`; `d = 1 => t = 0`; `d = ~0 => t = 0`;
///   `d != 0 => |t| < |d|`; `|t| <= |a|`; `t = 0` or `t` has `a`'s sign;
/// - `bvsmod`: `d = 0 => t = a`; `d = 1 => t = 0`; `d = ~0 => t = 0`;
///   `d != 0 => |t| < |d|`; `d != 0 => t = 0` or `t` has `d`'s sign;
/// - `udiv(a, d) * d + urem(a, d) = a` and `sdiv(a, d) * d + srem(a, d) = a` (modulo
///   `2^n`), when both terms of the pair are blasted and the product's value is known:
///   blasted already, or `eager_products` (it will be encoded exactly).
///
/// Magnitudes are compared unsigned. The facts mention only `a`, `d`, `t`, its partner
/// and their product, so they create no division terms.
fn division_axioms(
    terms: &mut Terms,
    t: Term,
    value: &dyn Fn(Term) -> Option<BvVal>,
    eager_products: bool,
    out: &mut Vec<(Term, Option<Term>)>,
) {
    let (a, d) = (terms.arg(t, 0), terms.arg(t, 1));
    let (Some(x), Some(y), Some(v)) = (value(a), value(d), value(t)) else { return };
    let w = x.width();
    let (zero, one, ones) = (BvVal::zero(w), BvVal::from_u64(1, w), BvVal::ones(w));
    let kind = terms.kind(t);
    // `d = c => t = r` as a lemma.
    let divisor_case = |terms: &mut Terms, c: &BvVal, r: Term| {
        let c = terms.bv(c.clone());
        let hit = terms.eq(d, c);
        let result = terms.eq(t, r);
        terms.implies(hit, result)
    };
    let nonzero = |terms: &mut Terms| {
        let z = terms.bv_zero(w);
        let e = terms.eq(d, z);
        terms.not(e)
    };
    match kind {
        Kind::BvUrem => {
            if !y.is_zero() && !v.ult(&y) {
                let nz = nonzero(terms);
                let below = terms.bvult(t, d);
                out.push((terms.implies(nz, below), None));
            }
            if x.ult(&v) {
                out.push((terms.bvule(t, a), None));
            }
            if y.is_zero() && v != x {
                out.push((divisor_case(terms, &zero, a), None));
            }
        }
        Kind::BvUdiv => {
            if y.is_zero() && v != ones {
                let r = terms.bv(ones.clone());
                out.push((divisor_case(terms, &zero, r), None));
            }
            if !y.is_zero() && x.ult(&v) {
                let nz = nonzero(terms);
                let le = terms.bvule(t, a);
                out.push((terms.implies(nz, le), None));
            }
            if y == one && v != x {
                out.push((divisor_case(terms, &one, a), None));
            }
        }
        Kind::BvSdiv => {
            if y.is_zero() && v != if x.msb() { one.clone() } else { ones.clone() } {
                let z = terms.bv_zero(w);
                let negative = terms.bvslt(a, z);
                let (p, m) = (terms.bv(one.clone()), terms.bv(ones.clone()));
                let r = terms.ite(negative, p, m);
                out.push((divisor_case(terms, &zero, r), None));
            }
            if y == one && v != x {
                out.push((divisor_case(terms, &one, a), None));
            }
            if y == ones && v != x.neg() {
                let r = terms.bvneg(a);
                out.push((divisor_case(terms, &ones, r), None));
            }
            if !y.is_zero() && magnitude(&x).ult(&magnitude(&v)) {
                let nz = nonzero(terms);
                let (mt, ma) = (magnitude_term(terms, t), magnitude_term(terms, a));
                let le = terms.bvule(mt, ma);
                out.push((terms.implies(nz, le), None));
            }
        }
        _ => {
            // bvsrem and bvsmod.
            if y.is_zero() && v != x {
                out.push((divisor_case(terms, &zero, a), None));
            }
            for c in [&one, &ones] {
                if y == *c && !v.is_zero() {
                    let z = terms.bv_zero(w);
                    out.push((divisor_case(terms, c, z), None));
                }
            }
            if !y.is_zero() && !magnitude(&v).ult(&magnitude(&y)) {
                let nz = nonzero(terms);
                let (mt, md) = (magnitude_term(terms, t), magnitude_term(terms, d));
                let below = terms.bvult(mt, md);
                out.push((terms.implies(nz, below), None));
            }
            if kind == Kind::BvSrem {
                if magnitude(&x).ult(&magnitude(&v)) {
                    let (mt, ma) = (magnitude_term(terms, t), magnitude_term(terms, a));
                    out.push((terms.bvule(mt, ma), None));
                }
                if !v.is_zero() && v.msb() != x.msb() {
                    out.push((same_sign_or_zero(terms, t, a), None));
                }
            } else if !y.is_zero() && !v.is_zero() && v.msb() != y.msb() {
                let nz = nonzero(terms);
                let signed = same_sign_or_zero(terms, t, d);
                out.push((terms.implies(nz, signed), None));
            }
        }
    }
    // The Euclidean identity with the partner term of the same operands.
    let (quotient, remainder) = match kind {
        Kind::BvUdiv | Kind::BvUrem => (Kind::BvUdiv, Kind::BvUrem),
        Kind::BvSdiv | Kind::BvSrem => (Kind::BvSdiv, Kind::BvSrem),
        _ => return,
    };
    let (Some(q), Some(r)) = (terms.find(quotient, &[a, d]), terms.find(remainder, &[a, d])) else { return };
    let (Some(qv), Some(rv)) = (value(q), value(r)) else { return };
    let product = terms.bvmul(q, d);
    let pv = match value(product) {
        Some(pv) => pv,
        None if eager_products => qv.mul(&y),
        None => return,
    };
    if pv.add(&rv) != x {
        let sum = terms.bvadd(product, r);
        let partner = if t == q { r } else { q };
        out.push((terms.eq(sum, a), Some(partner)));
    }
}

/// `t = 0`, or `t` and `s` have the same sign bit.
fn same_sign_or_zero(terms: &mut Terms, t: Term, s: Term) -> Term {
    let z = terms.bv_zero(terms.width(t));
    let is_zero = terms.eq(t, z);
    let (nt, ns) = (terms.bvslt(t, z), terms.bvslt(s, z));
    let same = terms.eq(nt, ns);
    terms.or2(is_zero, same)
}

/// The model of the blasted terms under a propositional assignment.
fn build_model<S: Sink>(
    terms: &Terms,
    blaster: &Blaster<S>,
    assignment: &(impl Assignment + ?Sized),
    theory: &Theory,
) -> Model {
    let mut model = Model::default();
    for i in 0..terms.len() {
        let t = Term(i as u32);
        if !terms.is_var(t) || !blaster.is_blasted(t) {
            continue;
        }
        let v = match terms.sort(t) {
            Sort::Bool => Value::Bool(assignment.lit_value(blaster.lit(t))),
            Sort::BitVec(_) | Sort::Fp(_) | Sort::RoundingMode => Value::Bv(word_value(blaster, assignment, t)),
            Sort::Array { .. } => continue,
        };
        model.vars.insert(t, v);
    }
    for &s in &blaster.selects {
        let (base, i) = (terms.arg(s, 0), terms.arg(s, 1));
        if !terms.is_var(base) {
            continue;
        }
        let entry = model.arrays.entry(base).or_insert_with(ArrayModel::default);
        entry.entries.insert(word_value(blaster, assignment, i), word_value(blaster, assignment, s));
    }
    for (array, default) in theory.array_defaults(terms, blaster, assignment) {
        model.arrays.entry(array).or_default().default = Some(default);
    }
    for &app in &blaster.applies {
        let Kind::Apply(f) = terms.kind(app) else { continue };
        let key: Vec<BvVal> = terms.args(app).iter().map(|&a| word_value(blaster, assignment, a)).collect();
        let value = match terms.sort(app) {
            Sort::Bool => Value::Bool(assignment.lit_value(blaster.lit(app))),
            _ => Value::Bv(word_value(blaster, assignment, app)),
        };
        model.funs.entry(f).or_insert_with(BTreeMap::new).insert(key, value);
    }
    model
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cdcl_only() -> Solver {
        Solver::with_config(Config {
            exhaustive_limit: 0,
            prop_steps: 0,
            linear: None,
            eliminate_unconstrained: false,
            ..Config::default()
        })
    }

    #[test]
    fn algebraic_definition_beats_a_slice_in_either_order_and_keeps_both_equations() {
        for slice_first in [true, false] {
            let mut s = cdcl_only();
            let word = s.declare_bv("word", 64);
            let [raw, x, y] = ["raw", "x", "y"].map(|n| s.declare_bv(n, 32));
            let low = s.extract(word, 31, 0);
            let xor = s.bvxor(x, y);
            let defs = if slice_first { [s.eq(raw, low), s.eq(raw, xor)] } else { [s.eq(raw, xor), s.eq(raw, low)] };
            let [slice, algebraic] = if slice_first { defs } else { [defs[1], defs[0]] };
            assert_eq!(slice.index() < algebraic.index(), slice_first);
            let use_raw = s.bvult(raw, x);
            let (out, resolved) = s.substitute_definitions(vec![defs[0], defs[1], use_raw]);
            assert_eq!(resolved.get(&raw), Some(&xor));
            assert!(out.contains(&slice) && out.contains(&algebraic));
            assert!(out.contains(&s.bvult(xor, x)));
            for root in defs {
                s.assert(root);
            }
            let sat = s.check_sat_assuming(&[use_raw]);
            let model = sat.model().expect("compatible slice and expression");
            for root in [slice, algebraic, use_raw] {
                assert_eq!(model.eval_bool(&s, root), Some(true));
            }
            let equivalent = s.eq(low, xor);
            let mismatch = s.not(equivalent);
            assert!(matches!(s.check_sat_assuming(&[mismatch]), SolveResult::Unsat(_)));
        }
    }

    #[test]
    fn preferred_definition_still_rejects_direct_and_indirect_cycles() {
        let mut s = cdcl_only();
        let wide = s.declare_bv("wide", 16);
        let [x, y, z] = ["x", "y", "z"].map(|n| s.declare_bv(n, 8));
        let low = s.extract(wide, 7, 0);
        let slice = s.eq(x, low);
        let nx = s.bvnot(x);
        let self_ref = s.eq(x, nx);
        let (out, resolved) = s.substitute_definitions(vec![slice, self_ref]);
        assert!(!resolved.contains_key(&x));
        assert!(out.contains(&slice) && out.contains(&self_ref));
        assert!(matches!(s.check_sat_assuming(&out), SolveResult::Unsat(_)));

        let yz = s.bvxor(y, z);
        let better = s.eq(x, yz);
        let back = s.eq(y, nx);
        let (out, resolved) = s.substitute_definitions(vec![slice, back, better]);
        assert_eq!(resolved.get(&x), Some(&yz));
        assert!(!resolved.contains_key(&y));
        assert!(out.contains(&slice) && out.contains(&better));
        let sat = s.check_sat_assuming(&[slice, back, better]);
        let model = sat.model().expect("cycle forces z to all ones");
        assert_eq!(model.eval_bv(&s, z), Some(BvVal::from_u64(255, 8)));
    }

    #[test]
    fn solve_forwarding_rewrites_nested_store_values_and_indices_bottom_up() {
        let mut s = cdcl_only();
        let mem = s.declare_array("m", 8, 8);
        let [i, j, x] = ["i", "j", "x"].map(|n| s.declare_bv(n, 8));
        let stored = s.store(mem, i, x);
        let inner = s.select(stored, j);
        let old = s.select(mem, j);
        let hit = s.eq(i, j);
        let expected = s.ite(hit, x, old);
        // Only after rewriting both the stored value and the outer index
        // does this become a read at exactly the address just written.
        let outer_store = s.store(mem, expected, inner);
        let outer = s.select(outer_store, inner);
        assert_eq!(s.kind(outer), Kind::Select);
        let same = s.eq(outer, expected);
        let bad = s.not(same);
        let _ = s.visible_ram_diff(mem, stored, |t, _| t.tt());
        let ram = s.last_ram_diff_stats().clone();
        assert_eq!(ram.finite_diff_fired, 1);
        assert!(matches!(s.check_sat_assuming(&[bad]), SolveResult::Unsat(_)));
        let last = s.last_check_telemetry();
        assert_eq!(last.solve_forward.rewritten, 2);
        assert_eq!(last.solve_forward.alias.may_alias, 1);
        assert_eq!(last.solve_forward.alias.same, 1);
        assert_eq!(last.cdcl_calls, 0);
        let sat = s.check_sat_assuming(&[same]);
        assert_eq!(sat.model().expect("exact forwarding").eval_bool(&s, same), Some(true));
        assert_eq!(s.last_check_telemetry().solve_forward.rewritten, 2);
        assert_eq!(s.telemetry().solve_forward.rewritten, 4);
        assert_eq!(s.stats().solve_forward, s.telemetry().solve_forward);
        assert_eq!(s.last_ram_diff_stats(), &ram);
        assert_eq!(s.ram_diff_stats(), &ram);
    }

    #[test]
    fn family_probe_forwarding_never_populates_the_base_memo() {
        let mut s = cdcl_only();
        let [x, y, z, i, j] = ["x", "y", "z", "i", "j"].map(|n| s.declare_bv(n, 8));
        let rhs = s.bvxor(y, z);
        let def = s.eq(x, rhs);
        s.assert(def);
        s.begin_family();
        assert!(s.check_sat().model().is_some());
        let snapshot = |s: &Solver| {
            let (base, context) = s.family.as_ref().expect("family").base.as_ref().expect("base");
            (base.roots.clone(), base.evaluate.clone(), context.memo.clone())
        };
        let before = snapshot(&s);
        assert_eq!(before.2.get(&x), Some(&rhs));
        let m = s.declare_array("m", 8, 8);
        let store = s.store(m, i, x);
        let read = s.select(store, j);
        let hit = s.eq(i, j);
        let same = s.eq(read, x);
        let differs = s.not(same);
        assert!(matches!(s.check_sat_assuming(&[hit, differs]), SolveResult::Unsat(_)));
        assert_eq!(s.last_check_telemetry().solve_forward.rewritten, 1);
        assert_eq!(snapshot(&s), before);
        let miss = s.not(hit);
        let result = s.check_sat_assuming(&[miss, differs]);
        let model = result.model().expect("miss may read a different value");
        for goal in [def, miss, differs] {
            assert_eq!(model.eval_bool(&s, goal), Some(true));
        }
        assert_eq!(s.last_check_telemetry().solve_forward.rewritten, 1);
        assert_eq!(snapshot(&s), before);
    }

    fn shift_query() -> Solver {
        let mut s = cdcl_only();
        let x = s.declare_bv("x", 64);
        let y = s.declare_bv("y", 64);
        let shifted = s.bvlshr(x, y);
        let byte = s.extract(shifted, 7, 0);
        let value = s.bv_u64(42, 8);
        let goal = s.eq(byte, value);
        s.assert(goal);
        s
    }

    #[test]
    fn exhaustive_preflight_counts_shared_inputs_and_intersects_rounding_domains() {
        let mut s = cdcl_only();
        let rm = s.declare("rm", Sort::RoundingMode);
        let bits = s.rm_bits(rm);
        let x = s.declare_bv("x", 3);
        let eq = s.eq(bits, x);
        let ne = s.not(eq);
        let roots = vec![eq, ne, eq];
        let mut p = PreparedQuery {
            roots: roots.clone(),
            evaluate: roots.clone(),
            domains: FxMap::default(),
            recover: Vec::new(),
        };
        s.set_exhaustive_limit(39);
        assert!(s.try_exhaustive(&roots, &p).is_none());
        assert!(s.programs.lookup(&s, &roots).is_none());
        s.set_exhaustive_limit(40);
        assert!(matches!(
            s.try_exhaustive(&roots, &p),
            Some(SolveResult::Unsat(UnsatCert::Exhaustive { domain_size: 40 }))
        ));
        assert!(s.programs.lookup(&s, &roots).is_some());
        // Recompute runtime domains even on a program hit. RM codes 3 and 4
        // are legal, 5..=7 are not. One known bit leaves four values of x.
        p.domains.insert(rm, Domain { lo: 3, ..Domain::top(3) });
        p.domains.insert(x, Domain { ones: 1, ..Domain::top(3) });
        s.set_exhaustive_limit(7);
        assert!(s.try_exhaustive(&roots, &p).is_none());
        s.set_exhaustive_limit(8);
        assert!(matches!(
            s.try_exhaustive(&roots, &p),
            Some(SolveResult::Unsat(UnsatCert::Exhaustive { domain_size: 8 }))
        ));
        assert_eq!(s.stats.exhaustive_points, 48);
    }

    #[test]
    fn empty_input_domain_needs_neither_a_program_nor_a_value_vector() {
        let mut s = cdcl_only();
        let rm = s.declare("rm", Sort::RoundingMode);
        let bits = s.rm_bits(rm);
        let invalid = s.bv_u64(5, 3);
        let root = s.eq(bits, invalid);
        let mut domains = FxMap::default();
        domains.insert(rm, Domain::constant(5));
        let prepared = PreparedQuery { roots: vec![root], domains, evaluate: vec![root], recover: Vec::new() };
        s.set_exhaustive_limit(1);
        assert!(matches!(
            s.try_exhaustive(&[root], &prepared),
            Some(SolveResult::Unsat(UnsatCert::Exhaustive { domain_size: 0 }))
        ));
        assert_eq!((s.stats.exhaustive_checks, s.stats.exhaustive_points), (1, 0));
        assert!(s.programs.lookup(&s, &[root]).is_none());
    }

    #[test]
    fn exhaustive_preflight_declines_huge_products_and_nested_non_words() {
        let mut s = cdcl_only();
        let [a, b, c] = ["a", "b", "c"].map(|n| s.declare_bv(n, 48));
        let roots = vec![s.bvult(a, b), s.bvult(b, c)];
        let p = PreparedQuery {
            roots: roots.clone(),
            evaluate: roots.clone(),
            domains: FxMap::default(),
            recover: Vec::new(),
        };
        s.set_exhaustive_limit(u128::MAX);
        assert!(s.try_exhaustive(&roots, &p).is_none(), "2^144 cannot fit");
        assert!(s.programs.lookup(&s, &roots).is_none());
        assert_eq!(s.stats.exhaustive_checks, 0);
        let w = s.declare_bv("w", 65);
        let zero = s.bv_zero(65);
        let wide = s.bvslt(w, zero);
        let nested = s.or2(roots[0], wide);
        assert!(!s.word_fragment(&[nested]));
        assert!(prop::run(&s.terms, &[nested], &p.domains, 64, &mut s.programs).is_none());
        assert!(s.programs.lookup(&s, &[nested]).is_none());
        assert!(s.word_fragment(&roots), "a declined walk must release its entire queue");
    }

    #[test]
    fn cut_candidates_are_charged_once_per_engine_not_per_check() {
        let mut s = cdcl_only();
        let a = s.declare_bool("a");
        let b = s.declare_bool("b");
        let gate = s.or2(a, b);
        s.assert(gate);
        // OR is one complemented AND. Only the first check runs root congruence.
        for (reset, delta, total) in [(false, 1, 1), (false, 0, 1), (true, 1, 2)] {
            if reset {
                s.reset_engine();
            }
            assert!(s.check_sat().model().is_some());
            assert_eq!(s.last_check_telemetry().cdcl.cut_and_gates, delta);
            assert_eq!(s.telemetry().cdcl.cut_and_gates, total);
            assert_eq!(s.stats().cdcl.cut_and_gates, total);
        }
    }

    #[test]
    fn fresh_checks_charge_local_ticks_and_publish_lifetime_totals() {
        let mut s = shift_query();
        s.set_tick_limit(Some(u64::MAX));
        assert!(s.check_sat().model().is_some());
        let first = s.last_check_telemetry().clone();
        let before = s.stats().clone();
        assert_eq!(first.linear_work, 0);
        assert!(first.cdcl_calls > 0 && first.cdcl_ticks > 0 && first.fresh_gates > 0);
        assert_eq!(before.sliced_shifts, 1);
        assert_eq!(first.cdcl_ticks, before.cdcl_ticks);
        assert_eq!(first.cdcl, before.cdcl);
        assert_eq!(first.cdcl.solves, first.cdcl_calls);
        assert_eq!(first.cdcl.work_ticks, first.cdcl_ticks);
        assert!(first.cdcl.propagations > 0);
        s.reset_engine();
        s.reset_engine();
        assert_eq!(s.last_check_telemetry(), &first);
        assert_eq!(s.stats().cdcl_ticks, before.cdcl_ticks);
        assert!(s.check_sat().model().is_some());
        let active = &s.engine.as_ref().expect("fresh SAT engine").blaster;
        let local = active.sink.solver.stats();
        assert_eq!(local.work_ticks(), first.cdcl_ticks);
        assert_eq!(s.last_check_telemetry().cdcl_ticks, local.work_ticks());
        assert_eq!(s.last_check_telemetry().fresh_gates, active.gate_count);
        assert_eq!(s.stats().cdcl_ticks, before.cdcl_ticks + local.work_ticks());
        assert_eq!(s.stats().gates, before.gates + active.gate_count);
        assert_eq!(s.stats().decisions, before.decisions + local.decisions);
        assert_eq!(s.stats().conflicts, before.conflicts + local.conflicts);
        assert_eq!(s.stats().sliced_shifts, 2);
        assert_eq!(s.telemetry().fresh_gates, s.stats().gates);
        assert_eq!(s.telemetry().cdcl_ticks, 2 * first.cdcl_ticks);
        assert_eq!(s.telemetry().cdcl_calls, 2 * first.cdcl_calls);
    }

    #[test]
    fn cdcl_deltas_exclude_previous_checks_and_survive_early_exits_and_retirement() {
        let mut s = shift_query();
        let flag = Arc::new(AtomicBool::new(false));
        s.set_terminate_flag(flag.clone());
        let mut sum = crate::CdclCounters::default();
        for check in 1..=3 {
            if check == 3 {
                s.reset_engine();
                s.reset_engine();
                assert_eq!(s.stats().cdcl, sum);
            }
            assert!(s.check_sat().model().is_some());
            let t = s.last_check_telemetry();
            assert_eq!(t.outcome, Some(QueryOutcome::Sat));
            assert_eq!(t.query_index, check);
            assert!(t.cdcl.solves > 0);
            assert_eq!(t.cdcl.solves, t.cdcl_calls);
            assert_eq!(t.cdcl_ticks, t.cdcl.work_ticks);
            sum = sum.saturating_add(&t.cdcl);
            let active = s.engine.as_ref().unwrap().blaster.sink.solver.stats().counters();
            assert_eq!(sum, s.retired.cdcl.saturating_add(&active));
            assert_eq!(s.stats().cdcl, sum);
            assert_eq!(s.telemetry().cdcl, sum);
            assert_eq!(s.stats().cdcl_ticks, sum.work_ticks);
        }

        flag.store(true, Ordering::Relaxed);
        let a = s.declare_bool("probe");
        assert!(matches!(s.check_sat_assuming(&[a, a]), SolveResult::Unknown(Reason::Incomplete(_))));
        let cancelled = s.last_check_telemetry();
        assert_eq!(cancelled.cdcl, crate::CdclCounters::default());
        assert_eq!(cancelled.active_assumptions, 2);
        assert_eq!(cancelled.outcome, Some(QueryOutcome::Unknown(Reason::Incomplete("cancelled".into()))));
        flag.store(false, Ordering::Relaxed);
        s.set_term_limit(Some(0));
        assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::TermLimit)));
        assert_eq!(s.last_check_telemetry().cdcl, crate::CdclCounters::default());
        assert_eq!(s.telemetry().outcome, Some(QueryOutcome::Unknown(Reason::TermLimit)));
        assert_eq!(s.telemetry().active_assumptions, 0);
        assert_eq!(s.telemetry().query_index, 5);
        assert_eq!(s.telemetry().cdcl, sum);
        assert_eq!(s.stats().cdcl, sum);
    }

    #[test]
    fn retired_ticks_cannot_subsidize_the_next_check() {
        let mut s = shift_query();
        s.set_tick_limit(Some(u64::MAX));
        assert!(s.check_sat().model().is_some());
        let first = s.last_check_telemetry();
        let first_cdcl = first.cdcl;
        let required = first.cdcl_ticks + 4 * first.fresh_gates;
        s.reset_engine();
        s.set_tick_limit(Some(required - 1));
        assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::TickLimit)));
        assert_eq!(s.telemetry().cdcl_ticks, s.stats().cdcl_ticks);
        assert!(s.engine.is_none());
        assert!(s.last_check_telemetry().cdcl_ticks > 0);
        assert_eq!(s.telemetry().cdcl, s.retired.cdcl);
        assert_eq!(s.retired.cdcl, first_cdcl.saturating_add(&s.last_check_telemetry().cdcl));
    }

    #[test]
    fn lifetime_gate_limit_includes_partial_blasts_across_retirement() {
        let mut s = cdcl_only();
        s.update_config(|c| c.gate_limit = 1);
        let a = s.declare_bool("a");
        let b = s.declare_bool("b");
        let xor = s.xor(a, b);
        s.begin_family();
        assert!(s.check_sat_assuming(&[xor]).model().is_some());
        assert_eq!(s.stats().gates, 1);
        s.reset_engine();
        assert!(s.check_sat_assuming(&[a]).model().is_some(), "exactly at the cap");
        let before = s.stats().cdcl_ticks;
        assert!(matches!(s.check_sat_assuming(&[xor]), SolveResult::Unknown(Reason::GateLimit)));
        assert_eq!(s.last_check_telemetry().cdcl_calls, 0);
        assert_eq!(s.last_check_telemetry().fresh_gates, 0);
        assert_eq!(s.stats().gates, 1);
        assert_eq!(s.stats().cdcl_ticks, before + s.last_check_telemetry().cdcl_ticks);
        assert!(s.engine.is_none());
        assert!(s.check_sat_assuming(&[a]).model().is_some(), "no overshoot: gate-free checks still fit");
        assert_eq!(s.stats().gates, 1);
        s.update_config(|c| c.gate_limit = 2);
        assert!(s.check_sat_assuming(&[xor]).model().is_some());
        assert_eq!(s.stats().gates, 2);
    }

    #[test]
    fn retirement_discards_partial_witness_and_its_seen_bit_together() {
        let mut s = cdcl_only();
        let a = s.declare_array("a", 16, 8);
        let b = s.declare_array("b", 16, 8);
        let eq = s.eq(a, b);
        let different = s.not(eq);
        s.begin_family();
        s.update_config(|c| c.gate_limit = 2);
        for attempt in 1..=2 {
            assert!(matches!(s.check_sat_assuming(&[different]), SolveResult::Unknown(Reason::GateLimit)));
            assert!(s.engine.is_none());
            assert!(s.family.as_ref().unwrap().lits.is_empty());
            assert_eq!(s.stats().theory.extensionality_lemmas, attempt);
            assert_eq!(s.telemetry().refinements_array, attempt);
            assert_eq!(s.stats().gates, 2);
            assert_eq!(s.stats().cdcl_ticks, s.retired.cdcl.work_ticks);
            assert_eq!(s.telemetry().historical_selects, 0);
        }
        s.update_config(|c| c.gate_limit = 1000);
        let result = s.check_sat_assuming(&[different]);
        assert_eq!(result.model().expect("fresh witness").eval_bool(&s, eq), Some(false));
        assert_eq!(s.stats().theory.extensionality_lemmas, 3);
        assert_eq!(s.last_check_telemetry().refinements_array, 1);
    }

    #[test]
    fn activation_batches_reserve_even_gate_free_links_on_a_warm_engine() {
        let mut s = cdcl_only();
        let roots: Vec<_> = (0..64).map(|_| s.declare_bool("root")).collect();
        for limit in [0, 5 * roots.len() as u64 - 1] {
            s.set_tick_limit(None);
            assert!(s.check_sat().model().is_some());
            assert!(s.engine.is_some());
            s.set_tick_limit(Some(limit));
            assert!(matches!(s.check_sat_assuming(&roots), SolveResult::Unknown(Reason::TickLimit)));
            let t = s.last_check_telemetry();
            assert_eq!((t.fresh_gates, t.cdcl_calls, t.cdcl_ticks), (0, 0, 0));
            assert!(s.engine.is_none());
        }
        s.set_tick_limit(None);
        let opposite = s.not(roots[0]);
        assert!(s.check_sat_assuming(&[opposite]).model().is_some());
    }

    fn lazy_link_query(limit: Option<u64>, family: bool) -> (Solver, SolveResult) {
        let mut s = cdcl_only();
        s.update_config(|c| {
            c.tick_limit = limit;
            c.max_refinements = 0;
            c.cdcl = sat_cdcl::Config::baseline();
        });
        // A wide pin survives domain propagation. The lazy candidate can
        // claim 0*y = 1, so its first refinement must link the multiplier.
        let wide = s.declare_bv("wide", 65);
        let x = s.extract(wide, 8, 0);
        let y = s.declare_bv("y", 9);
        let product = s.bvmul(x, y);
        let zero = s.bv_zero(65);
        let one = s.bv_u64(1, 9);
        let pin = s.eq(wide, zero);
        let wrong = s.eq(product, one);
        s.assert(pin);
        s.assert(wrong);
        if family {
            s.begin_family();
        }
        let result = s.check_sat();
        (s, result)
    }

    #[test]
    fn deactivation_tick_stop_precedes_refinement_limit() {
        let (reference, result) = lazy_link_query(Some(u64::MAX), false);
        assert!(matches!(result, SolveResult::Unknown(Reason::RefinementLimit)));
        let t = reference.last_check_telemetry();
        // The fresh negative activation unit costs three insertion ticks and
        // one propagation tick. No clause watches its positive literal.
        let linked = t.linear_work + t.cdcl_ticks + 4 * t.fresh_gates - 4;
        for left in 1..=4 {
            let (mut s, result) = lazy_link_query(Some(linked + left), false);
            assert!(matches!(result, SolveResult::Unknown(Reason::TickLimit)), "{left}: {result:?}");
            let t = s.last_check_telemetry();
            assert_eq!((s.stats().mul_refinements, s.stats().refinements), (1, 1));
            assert_eq!(t.linear_work + t.cdcl_ticks + 4 * t.fresh_gates, linked + if left < 3 { 0 } else { left });
            assert!(s.engine.is_none());
            s.set_tick_limit(None);
            s.set_max_refinements(1);
            assert!(matches!(s.check_sat(), SolveResult::Unsat(UnsatCert::SmtUnsat)));
        }
    }

    #[test]
    fn theory_lemma_exhausting_the_last_tick_precedes_refinement_limit() {
        fn query(ticks: u64) -> (Solver, SolveResult) {
            let mut s = cdcl_only();
            s.set_tick_limit(Some(ticks));
            s.set_max_refinements(0);
            let [x, y] = ["x", "y"].map(|n| s.declare_bool(n));
            let f = s.declare_fun("f", &[Sort::Bool], Sort::Bool);
            let (fx, fy) = (s.apply(f, &[x]), s.apply(f, &[y]));
            let equal = s.eq(x, y);
            let differ = s.xor(fx, fy);
            s.begin_family();
            let result = s.check_sat_assuming(&[equal, differ]);
            (s, result)
        }
        let (reference, result) = query(u64::MAX);
        assert!(matches!(result, SolveResult::Unknown(Reason::RefinementLimit)));
        let t = reference.last_check_telemetry();
        let (s, result) = query(t.linear_work + t.cdcl_ticks + 4 * t.fresh_gates);
        assert_eq!(s.last_check_telemetry().refinements_uf, 1);
        assert!(matches!(result, SolveResult::Unknown(Reason::TickLimit)));
        assert!(s.engine.is_none());
    }

    #[test]
    fn lazy_link_tick_stop_precedes_refinement_limit_and_retires_the_family_engine() {
        let (reference, result) = lazy_link_query(None, true);
        assert!(matches!(result, SolveResult::Unknown(Reason::RefinementLimit)));
        assert_eq!(reference.stats().mul_refinements, 1);
        let t = reference.last_check_telemetry();
        let cost = t.linear_work + t.cdcl_ticks + 4 * t.fresh_gates;
        for limit in [cost - 1, cost] {
            let (mut s, result) = lazy_link_query(Some(limit), true);
            assert!(matches!(result, SolveResult::Unknown(Reason::TickLimit)), "{result:?}");
            let actual = s.last_check_telemetry();
            assert_eq!((actual.cdcl_calls, actual.fresh_gates), (1, t.fresh_gates));
            assert!(actual.linear_work + actual.cdcl_ticks + 4 * actual.fresh_gates <= limit);
            assert_eq!(s.stats().mul_refinements, u64::from(limit == cost));
            assert!(s.engine.is_none());
            assert!(s.family.as_ref().unwrap().lits.is_empty());
            s.set_tick_limit(None);
            s.set_max_refinements(1);
            assert!(matches!(s.check_sat(), SolveResult::Unsat(UnsatCert::SmtUnsat)));
        }
    }

    #[test]
    fn interrupted_arithmetic_lemmas_are_not_counted_as_installed() {
        for (product, pair) in [(true, true), (false, true), (false, false)] {
            let mut s = cdcl_only();
            s.begin_family();
            assert!(s.check_sat().model().is_some());
            let [x, y, a, b] = ["x", "y", "a", "b"].map(|n| s.declare_bv(n, 8));
            let ops = if product { [s.bvmul(x, y), s.bvmul(a, b)] } else { [s.bvudiv(x, y), s.bvudiv(a, b)] };
            let roots = &ops[..if pair { 2 } else { 1 }];
            let engine = s.engine.as_mut().unwrap();
            let blast = &mut engine.blaster;
            for &op in roots {
                blast.blast(&s.terms, op).unwrap();
            }
            // Equal operands with distinct claimed results demand congruence;
            // a single zero quotient for 0/0 demands a division axiom.
            let mut pins = Vec::new();
            for t in [x, y, a, b, ops[0]] {
                if blast.is_blasted(t) {
                    pins.extend(blast.bits(t).iter().map(|&bit| !bit));
                }
            }
            if pair {
                pins.extend_from_slice(blast.bits(ops[1]));
            }
            assert_eq!(blast.sink.solver.solve_with_assumptions(&pins), Status::Sat);
            blast.gate_limit = blast.gate_count;
            assert_eq!(refine_lazy(&mut s.terms, engine, roots, &mut None, &mut s.stats), Err(GateLimit::Lifetime));
            assert_eq!(s.stats.mul_congruence_lemmas, 0);
            assert_eq!(s.stats.div_congruence_lemmas, 0);
            assert_eq!(s.stats.div_axiom_lemmas, 0);
        }
    }

    #[test]
    fn arithmetic_abort_charges_only_completed_gates_and_never_reuses_links() {
        for family in [false, true] {
            let mut s = cdcl_only();
            s.update_config(|c| {
                c.lazy_mul_width = u32::MAX;
                c.gate_limit = 100_000;
            });
            let a = s.declare_bool("a");
            let (x, y) = (s.declare_bv("x", 16), s.declare_bv("y", 16));
            let prod = s.bvmul(x, y);
            let zero = s.bv_zero(16);
            let goal = s.eq(prod, zero);
            s.assert(a);
            if family {
                s.begin_family();
            }
            assert!(s.check_sat().model().is_some());
            let before = s.stats().cdcl_ticks;
            s.set_tick_limit(Some(256));
            assert!(matches!(s.check_sat_assuming(&[goal]), SolveResult::Unknown(Reason::TickLimit)));
            let charged = s.last_check_telemetry().fresh_gates;
            assert!((1..=64).contains(&charged));
            assert_eq!(s.retired.gates, charged);
            assert_eq!(s.stats().cdcl_ticks, before + s.last_check_telemetry().cdcl_ticks);
            assert!(s.engine.is_none());
            s.set_tick_limit(None);
            let opposite = s.not(goal);
            let result = s.check_sat_assuming(&[opposite]);
            let m = result.model().expect("fresh query");
            assert_eq!(m.eval_bool(&s, a), Some(true));
            assert_eq!(m.eval_bool(&s, goal), Some(false));
            assert_eq!(s.stats().gates, charged + s.last_check_telemetry().fresh_gates);
        }
    }

    #[test]
    fn retirement_reblasts_the_family_prefix_and_preserves_scopes_and_cancellation() {
        let mut s = cdcl_only();
        let a = s.declare_bool("a");
        let b = s.declare_bool("b");
        let xor = s.xor(a, b);
        s.push();
        s.assert(xor);
        s.begin_family();
        let stop = Arc::new(AtomicBool::new(false));
        s.set_terminate_flag(stop.clone());
        assert!(s.check_sat_assuming(&[a]).model().is_some());
        assert!(!s.family.as_ref().expect("family").lits.is_empty());
        s.reset_engine();
        let family = s.family.as_ref().expect("retained word base");
        assert!(family.base.is_some() && family.lits.is_empty());
        assert_eq!(s.assertions(), &[xor]);
        assert_eq!(s.scope_depth(), 1);
        stop.store(true, Ordering::Relaxed);
        assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::Incomplete(_))));
        assert!(s.engine.is_none());
        stop.store(false, Ordering::Relaxed);
        assert!(matches!(s.check_sat_assuming(&[a, b]), SolveResult::Unsat(_)));
        assert_eq!(s.last_check_telemetry().fresh_gates, 1);
        s.pop(1);
        assert!(s.check_sat_assuming(&[a, b]).model().is_some());
    }

    #[test]
    fn unlimited_linear_work_shares_headroom_without_capping_cdcl() {
        let mut work = CheckWork { gf2_packed_work: u64::MAX - 7, other_linear_work: 4, ..CheckWork::default() };
        assert_eq!(work.remaining_ticks(), 3);
        assert_eq!(work.cdcl_budget(), None);
        work.other_linear_work += 3;
        assert_eq!(work.remaining_ticks(), 0);
        assert_eq!(work.cdcl_budget(), None);
    }

    #[test]
    fn eager_encoding_keeps_the_fork_only_for_new_handles() {
        let mut s = Solver::new();
        let x = s.declare_bool("x");
        let f = s.declare_fun("f", &[Sort::Bool], Sort::Bool);
        let fx = s.apply(f, &[x]);
        let single = s.certified_cnf_assuming(&[fx], 0).unwrap();
        assert!(single.encoding_terms.is_none());
        let a = s.declare_array("a", 16, 8);
        let b = s.declare_array("b", 16, 8);
        let same = s.eq(a, b);
        let extensional = s.certified_cnf_assuming(&[same], 0).unwrap();
        assert!(extensional.encoding_terms.is_some());
        let mut sat = sat_cdcl::Solver::default();
        sat.add_cnf(single.cnf());
        assert_eq!(sat.solve(), sat_types::Status::Sat);
        let bits: Vec<_> = single.cnf().vars().map(|v| sat.model_value(v.positive()) == Some(true)).collect();
        let model = s.certified_model(&single, &bits).unwrap();
        assert_eq!(model.eval_bool(&s, fx), Some(true));
    }

    #[test]
    fn residual_bound_probes_do_not_scale_with_shared_divisor_fanout() {
        const WIDTH: u32 = 64;
        const COUNT: usize = 128;
        let mut terms = Terms::new();
        let d = terms.declare_bv("d", WIDTH);
        let shift = terms.bv_u64(1, WIDTH);
        let mut conjuncts = Vec::new();
        let mut residuals = Vec::new();
        for i in 0..COUNT {
            let extra = if i % 2 == 0 { 0 } else { 3 };
            let x = terms.declare_bv(&format!("r{i}"), WIDTH - extra);
            let r = terms.zext(x, extra);
            let shifted = terms.bvlshr(r, shift);
            conjuncts.push(terms.bvult(shifted, d));
            residuals.push(r);
        }
        let missing = terms.declare_bv("missing", WIDTH);
        for k in 1..WIDTH {
            let shift = terms.bv_u64(u64::from(k), WIDTH);
            terms.bvlshr(missing, shift);
        }
        let zero = terms.bv_zero(WIDTH);
        let is_zero = terms.eq(d, zero);
        let nonzero = terms.not(is_zero);
        conjuncts.push(nonzero);

        let index = ResidualBounds::new(&terms, &conjuncts);
        for (&r, &bound) in residuals.iter().zip(&conjuncts) {
            assert_eq!(index.shifted_upper(&terms, r, d), Some((1, bound)));
        }
        assert_eq!(index.probes.get(), COUNT, "one probe should find the smallest possible shift");
        index.probes.set(0);
        assert_eq!(index.shifted_upper(&terms, missing, d), Some((WIDTH, nonzero)));
        assert_eq!(index.probes.get(), WIDTH as usize, "at most one probe per possible shift");
    }

    #[test]
    fn guarded_product_facts_are_true_even_after_wrap_and_guard_changes() {
        let mut t = Terms::new();
        let (a, b) = (t.declare_bv("a", 5), t.declare_bv("b", 5));
        let product = t.bvmul(a, b);
        let mut facts = Vec::new();
        for (x, y, wrong) in [(0, 3, 5), (3, 1, 0), (31, 3, 1), (3, 8, 2), (6, 12, 1), (3, 5, 0), (3, 3, 30)] {
            let candidate = |u| {
                Some(BvVal::from_u64(
                    if u == a {
                        x
                    } else if u == b {
                        y
                    } else {
                        wrong
                    },
                    5,
                ))
            };
            let before = facts.len();
            multiplication_axioms(&mut t, product, &candidate, &mut facts);
            assert!(
                facts[before..].iter().any(|&(lemma, _)| {
                    let value = |u| [a, b, product].contains(&u).then(|| candidate(u).unwrap());
                    candidate_value(&t, lemma, &value, &mut FxMap::default()).is_some_and(|v| v.is_zero())
                }),
                "no violated fact for {x} * {y} = {wrong}"
            );
        }
        let mut wrap = Vec::new();
        let value = |u| {
            Some(BvVal::from_u64(
                if u == a {
                    11
                } else if u == b {
                    9
                } else {
                    1
                },
                5,
            ))
        };
        multiplication_axioms(&mut t, product, &value, &mut wrap);
        assert!(wrap.is_empty(), "a wrapped product can be below either operand");
        for x in 0..32 {
            for y in 0..32 {
                let mut m = Model::default();
                m.vars.insert(a, Value::Bv(BvVal::from_u64(x, 5)));
                m.vars.insert(b, Value::Bv(BvVal::from_u64(y, 5)));
                for &(lemma, _) in &facts {
                    assert_eq!(m.eval_bool(&t, lemma), Some(true), "x={x}, y={y}, lemma={lemma:?}");
                }
            }
        }
    }

    #[test]
    fn persistent_high_product_error_forces_exact_prefixes_then_full_circuit() {
        let mut s = cdcl_only();
        s.update_config(|c| c.lazy_mul_width = 1);
        s.begin_family();
        assert!(s.check_sat().model().is_some());
        let [a, b] = ["a", "b"].map(|n| s.declare_bv(n, 65));
        let t = s.bvmul(a, b);
        let e = s.engine.as_mut().unwrap();
        e.blaster.blast(&s.terms, t).unwrap();
        let x = BvVal::from_u64((1 << 40) + 3, 65);
        let y = BvVal::from_u64((1 << 40) + 5, 65);
        let product = x.mul(&y);
        let mut pins = Vec::new();
        for (term, value) in [(a, &x), (b, &y), (t, &product)] {
            for (i, &bit) in e.blaster.bits(term).iter().enumerate() {
                pins.push(if value.bit(i as u32) { bit } else { !bit });
            }
        }
        pins[194] = !pins[194];
        for k in [16, 32, 64, 65] {
            assert_eq!(e.blaster.sink.solver.solve_with_assumptions(&pins), Status::Sat);
            assert_eq!(refine_lazy(&mut s.terms, e, &[t], &mut None, &mut s.stats), Ok(Some(true)));
            if k < 65 {
                assert_eq!(e.blaster.mul_prefix[&t], k);
                assert!(e.blaster.lazy.contains(&t));
                pins[130 + k - 1] = !pins[130 + k - 1];
                assert_eq!(e.blaster.sink.solver.solve_with_assumptions(&pins), Status::Unsat);
                pins[130 + k - 1] = !pins[130 + k - 1];
            }
        }
        assert_eq!(s.stats.mul_prefix_refinements, 3);
        assert_eq!(s.stats.mul_refinements, 1);
        assert!(e.blaster.mul_prefix.is_empty() && e.blaster.lazy.is_empty());
        assert_eq!(e.blaster.sink.solver.solve_with_assumptions(&pins), Status::Unsat);
        pins[194] = !pins[194];
        assert_eq!(e.blaster.sink.solver.solve_with_assumptions(&pins), Status::Sat);
    }

    #[test]
    fn multiplication_fact_is_guarded_across_family_probes_and_proof_mode() {
        let mut s = cdcl_only();
        s.update_config(|c| c.lazy_mul_width = 1);
        let [a, b] = ["a", "b"].map(|n| s.declare_bv(n, 65));
        let t = s.bvmul(a, b);
        let zero = s.bv_zero(65);
        let one = s.bv_u64(1, 65);
        let (a_zero, a_one, b_one, goal) = (s.eq(a, zero), s.eq(a, one), s.eq(b, one), s.eq(t, one));
        s.begin_family();
        assert!(matches!(s.check_sat_assuming(&[a_zero, goal]), SolveResult::Unsat(_)));
        assert!(s.stats.mul_axiom_lemmas > 0);
        assert_eq!(s.stats.mul_refinements, 0);
        for proof in [true, false] {
            let result = s.check_sat_assuming_mode(&[a_one, b_one, goal], proof);
            assert_eq!(result.model().unwrap().eval_bool(&s, goal), Some(true));
            if proof {
                assert_eq!(s.last_check_telemetry().bounds_work, 0);
            }
        }
    }

    /// Every distinct fact `division_axioms` emits, for any claimed result (and, up to
    /// three bits, any claimed partner result) at any operand pair, holds at every
    /// operand pair under the operations' true semantics: no fact excludes a real value,
    /// whatever its guard.
    #[test]
    fn division_facts_hold_for_every_value() {
        let mut checked = 0usize;
        for w in 1..=4u32 {
            let n = 1u64 << w;
            for kind in [Kind::BvUdiv, Kind::BvUrem, Kind::BvSdiv, Kind::BvSrem, Kind::BvSmod] {
                let mut terms = Terms::new();
                let (a, d) = (terms.declare_bv("a", w), terms.declare_bv("d", w));
                let (t, partner) = match kind {
                    Kind::BvUdiv => (terms.bvudiv(a, d), Some(terms.bvurem(a, d))),
                    Kind::BvUrem => (terms.bvurem(a, d), Some(terms.bvudiv(a, d))),
                    Kind::BvSdiv => (terms.bvsdiv(a, d), Some(terms.bvsrem(a, d))),
                    Kind::BvSrem => (terms.bvsrem(a, d), Some(terms.bvsdiv(a, d))),
                    _ => (terms.bvsmod(a, d), None),
                };
                let partner_kind = partner.map_or(kind, |u| terms.kind(u));
                assert_eq!(terms.kind(t), kind);
                let partner_values = if partner.is_some() && w <= 3 { n } else { 1 };
                let mut emitted = Vec::new();
                for (x, y, v, p) in (0..n).flat_map(|x| {
                    (0..n).flat_map(move |y| (0..n).flat_map(move |v| (0..partner_values).map(move |p| (x, y, v, p))))
                }) {
                    let (xv, yv) = (BvVal::from_u64(x, w), BvVal::from_u64(y, w));
                    let value = |u: Term| {
                        if u == a {
                            Some(xv.clone())
                        } else if u == d {
                            Some(yv.clone())
                        } else if u == t {
                            Some(BvVal::from_u64(v, w))
                        } else if Some(u) == partner {
                            Some(if partner_values > 1 {
                                BvVal::from_u64(p, w)
                            } else {
                                exact_value(partner_kind, &xv, &yv)
                            })
                        } else {
                            None
                        }
                    };
                    division_axioms(&mut terms, t, &value, true, &mut emitted);
                }
                let mut facts: Vec<Term> = emitted.into_iter().map(|(fact, _)| fact).collect();
                facts.sort_unstable();
                facts.dedup();
                assert!(facts.len() >= 3, "{kind:?} at {w} bits: only {} distinct facts", facts.len());
                for x in 0..n {
                    for y in 0..n {
                        let mut model = Model::default();
                        model.vars.insert(a, Value::Bv(BvVal::from_u64(x, w)));
                        model.vars.insert(d, Value::Bv(BvVal::from_u64(y, w)));
                        for &f in &facts {
                            checked += 1;
                            assert_eq!(
                                model.eval_bool(&terms, f),
                                Some(true),
                                "{kind:?} at {w} bits, a = {x}, d = {y}"
                            );
                        }
                    }
                }
            }
        }
        assert!(checked > 5_000, "only {checked} fact evaluations");
    }
}
