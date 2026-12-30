//! Bounded memoized selected-byte forwarding and exact finite-support
//! visible-memory-difference construction.
//!
//! Soundness invariants:
//! - Forwarding simplifies a store read on `Same` or `Different` from
//!   [`address::classify_address_pair`], or a check-local proof of equality/disequality
//!   during preparation. Every remaining `MayAlias` emits a shared `ite(pred, v, rest)`
//!   using a canonicalized modular equality predicate, and hitting any depth, DAG, or
//!   term limit falls back cleanly to `terms.select(cur, index)` (lazy array theory).
//! - Finite-support difference fires only when `a` and `b` share a proven common
//!   post-dominating tail array `T`, every path from `a` and `b` to `T` consists solely
//!   of `Store` nodes (and `Ite` nodes when `allow_guarded_stores` is enabled), and the
//!   exact deduplicated write support `W` fits within `max_support`.
//! - Any violation of those preconditions returns [`RamDiffOutcome::Fallback`] with an
//!   explicit [`RamDiffFallback`] reason so callers fall back without ever dropping an
//!   index.
//! - Iteration order follows ordered collections or input order. The solve pass's
//!   hash memo is used only for lookups, never to choose a rewrite order.

use crate::address::{self, AddressRelation, AliasCache, AliasStats};
use crate::term::{FxMap, Kind, Sort, Term, Terms};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Hard cap on nodes processed by the `Ite`-aware post-dominator pass.
const MAX_POSTDOM_NODES: usize = 512;

/// Bounds for memoized store forwarding and finite-support visible-RAM differencing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardConfig {
    /// Maximum `Store` / `Ite` nodes walked per side during tail search or forwarding.
    pub max_chain_depth: usize,
    /// Maximum new forwarding `ite` nodes created within one [`ForwardContext`].
    pub max_dag_nodes: usize,
    /// Maximum deduplicated candidate write indices `|W|` allowed in finite-support diff.
    pub max_support: usize,
    /// Whether `Ite` nodes over arrays are allowed above the common tail.
    pub allow_guarded_stores: bool,
}

impl Default for ForwardConfig {
    fn default() -> ForwardConfig {
        ForwardConfig { max_chain_depth: 128, max_dag_nodes: 512, max_support: 256, allow_guarded_stores: true }
    }
}

/// Explicit reason why finite-support visible-RAM differencing declined.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum RamDiffFallback {
    /// No single common tail array exists for both sides.
    UnrelatedBases,
    /// Encountered an array operator outside `Store` (and `Ite` when enabled), such as `Apply`.
    NonStoreNode,
    /// Encountered an `Ite` array above the tail while `allow_guarded_stores` was `false`.
    GuardedArray,
    /// Store / `Ite` traversal exceeded `max_chain_depth` (or the post-dominator cap).
    DepthLimit,
    /// Deduplicated write support `|W|` exceeded `max_support`.
    SupportLimit,
    /// Term store exceeded its configured term limit.
    TermLimit,
}

/// Deterministic telemetry for forwarding and finite-support visible-RAM differencing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RamDiffStats {
    /// Number of calls where finite-support differencing succeeded.
    pub finite_diff_fired: u64,
    /// Number of calls that declined and fell back.
    pub fallback_count: u64,
    /// Most recent fallback reason, if the latest call declined.
    pub last_fallback: Option<RamDiffFallback>,
    /// Deduplicated support size `|W|` from the latest finite-support build (or before cap hit).
    pub support_size: usize,
    /// Sum of deduplicated support sizes across finite-support builds.
    pub total_support_indices: u64,
    /// Address-pair alias classification counts.
    pub alias: AliasStats,
    /// Canonical alias predicates reused from cache across neighboring accesses.
    pub alias_pred_reused: u64,
    /// Forwarding memo hits on `(array, index)`.
    pub forward_memo_hits: u64,
    /// Forwarding `ite` nodes emitted (bounded by `max_dag_nodes` per context).
    pub forward_nodes: u64,
    /// Times forwarding fell back cleanly to `terms.select(cur, index)`.
    pub forward_fallbacks: u64,
}

impl RamDiffStats {
    pub fn accumulate(&mut self, other: &RamDiffStats) {
        self.finite_diff_fired = self.finite_diff_fired.saturating_add(other.finite_diff_fired);
        self.fallback_count = self.fallback_count.saturating_add(other.fallback_count);
        self.last_fallback = other.last_fallback;
        self.support_size = other.support_size;
        self.total_support_indices = self.total_support_indices.saturating_add(other.total_support_indices);
        self.alias.accumulate(&other.alias);
        self.alias_pred_reused = self.alias_pred_reused.saturating_add(other.alias_pred_reused);
        self.forward_memo_hits = self.forward_memo_hits.saturating_add(other.forward_memo_hits);
        self.forward_nodes = self.forward_nodes.saturating_add(other.forward_nodes);
        self.forward_fallbacks = self.forward_fallbacks.saturating_add(other.forward_fallbacks);
    }
}

/// Store forwarding during solve preparation only, independent of explicit
/// visible-RAM differences. Work counts include attempts rolled back at a cap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SolveForwardStats {
    /// Traversal frames and operand slots, including the forwarding walk.
    pub visits: u64,
    /// Reachable reads of rewritten stores considered for forwarding.
    pub selects: u64,
    /// Selects changed in committed rewrites.
    pub rewritten: u64,
    pub alias: AliasStats,
    pub alias_pred_reused: u64,
    pub memo_hits: u64,
    /// Newly interned forwarding ITEs, not cache hits or rebuilt ancestors.
    pub nodes: u64,
    /// Local depth or DAG stops retaining a lazy read.
    pub fallbacks: u64,
    /// Total arena growth committed by this pass, including rebuilt ancestors.
    pub new_terms: u64,
    /// Abandoned passes (visit, alias, term or cancellation limit).
    pub cap_exits: u64,
}

impl SolveForwardStats {
    pub(crate) fn accumulate(&mut self, other: Self) {
        self.visits = self.visits.saturating_add(other.visits);
        self.selects = self.selects.saturating_add(other.selects);
        self.rewritten = self.rewritten.saturating_add(other.rewritten);
        self.alias.accumulate(&other.alias);
        self.alias_pred_reused = self.alias_pred_reused.saturating_add(other.alias_pred_reused);
        self.memo_hits = self.memo_hits.saturating_add(other.memo_hits);
        self.nodes = self.nodes.saturating_add(other.nodes);
        self.fallbacks = self.fallbacks.saturating_add(other.fallbacks);
        self.new_terms = self.new_terms.saturating_add(other.new_terms);
        self.cap_exits = self.cap_exits.saturating_add(other.cap_exits);
    }
}

// One allowance per check, shared by a first family preparation and its probe.
// The ITE bound alone cannot limit cache hits, disjoint stores or rebuilt users.
const SOLVE_VISITS: u64 = 131_072;
const SOLVE_ALIASES: u64 = 4_096;
pub(crate) const SOLVE_TERMS: usize = 4_096;
const SOLVE_ITES: usize = 512;

/// Irreversible forwarding effort spent during a check; never rolled back on
/// speculative abort. Committed results live separately in [`ForwardOutcome`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ForwardEffort {
    pub visits: u64,
    pub selects: u64,
    pub alias: AliasStats,
    pub alias_pred_reused: u64,
    pub memo_hits: u64,
    pub nodes: u64,
    pub fallbacks: u64,
    pub cap_exits: u64,
}

impl ForwardEffort {
    pub(crate) fn from_stats(stats: SolveForwardStats) -> Self {
        Self {
            visits: stats.visits,
            selects: stats.selects,
            alias: stats.alias,
            alias_pred_reused: stats.alias_pred_reused,
            memo_hits: stats.memo_hits,
            nodes: stats.nodes,
            fallbacks: stats.fallbacks,
            cap_exits: stats.cap_exits,
        }
    }

    pub(crate) fn apply_to(self, stats: &mut SolveForwardStats) {
        stats.visits = self.visits;
        stats.selects = self.selects;
        stats.alias = self.alias;
        stats.alias_pred_reused = self.alias_pred_reused;
        stats.memo_hits = self.memo_hits;
        stats.nodes = self.nodes;
        stats.fallbacks = self.fallbacks;
        stats.cap_exits = self.cap_exits;
    }

    fn accumulate(&mut self, other: Self) {
        self.visits = self.visits.saturating_add(other.visits);
        self.selects = self.selects.saturating_add(other.selects);
        self.alias.accumulate(&other.alias);
        self.alias_pred_reused = self.alias_pred_reused.saturating_add(other.alias_pred_reused);
        self.memo_hits = self.memo_hits.saturating_add(other.memo_hits);
        self.nodes = self.nodes.saturating_add(other.nodes);
        self.fallbacks = self.fallbacks.saturating_add(other.fallbacks);
        self.cap_exits = self.cap_exits.saturating_add(other.cap_exits);
    }
}

/// Staged outcomes committed only when the enclosing rewrite transaction succeeds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ForwardOutcome {
    pub rewritten: u64,
    pub new_terms: u64,
}

impl ForwardOutcome {
    pub(crate) fn accumulate(&mut self, other: Self) {
        self.rewritten = self.rewritten.saturating_add(other.rewritten);
        self.new_terms = self.new_terms.saturating_add(other.new_terms);
    }

    pub(crate) fn commit_to(self, stats: &mut SolveForwardStats) {
        stats.rewritten = stats.rewritten.saturating_add(self.rewritten);
        stats.new_terms = stats.new_terms.saturating_add(self.new_terms);
    }
}

/// Check-local consequences. `guards` only *suffice* for the indicated
/// relation: the other branch must still test the actual address equality.
/// Borrow the explanation so it cannot survive rollback of its proof scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IndexRelation<'a> {
    ProvedEqual,
    ProvedDifferent,
    ConditionalEquality { guards: &'a [Term], premises: &'a [Term], equal: bool },
    Unknown,
}

type IndexOracle<'a> = dyn Fn(Term, Term) -> IndexRelation<'a> + 'a;

struct SolveMeter {
    visits_left: u64,
    aliases_left: u64,
    effort: ForwardEffort,
    rewritten: u64,
}

impl SolveMeter {
    fn charge(&mut self, terms: &Terms, n: usize) -> Option<()> {
        if terms.over_limit() {
            return None;
        }
        self.visits_left = self.visits_left.checked_sub(n as u64)?;
        self.effort.visits += n as u64;
        Some(())
    }
}

/// A forwarding leaf can still expand an entire masked-ROM chain. Rebuilt
/// selects with a changed index must use the same meter as store-tail reads.
fn read_leaf(terms: &mut Terms, array: Term, index: Term, meter: Option<&mut SolveMeter>) -> Option<Term> {
    match meter {
        Some(meter) => terms.select_unexpanded_with(array, index, |t| meter.charge(t, 1)),
        None => Some(terms.select_unexpanded(array, index)),
    }
}

/// Result of attempting an exact finite-support visible-memory difference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RamDiffOutcome {
    /// Exact formula `OR_{i in W} (visible(i) && A[i] != B[i])`.
    Finite { diff: Term, stats: RamDiffStats },
    /// Declined cleanly; caller must fall back to a witness or extensional encoding.
    Fallback { reason: RamDiffFallback, stats: RamDiffStats },
}

/// Formula returned by [`visible_ram_diff_or_witness`], distinguishing an exact
/// equivalence predicate from a positive-polarity-only Skolem witness formula.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VisibleDiffFormula {
    /// Exact formula equivalent to `exists k. visible(k) && A[k] != B[k]` in any polarity.
    Exact { term: Term, stats: RamDiffStats },
    /// Skolem witness formula `visible(witness) && A[witness] != B[witness]`.
    ///
    /// Sound **only** in positive (existential) polarity, with `witness` kept fresh and
    /// unconstrained outside that query. Negating `term` is NOT equivalent to
    /// `forall k. visible(k) => A[k] == B[k]`.
    PositiveWitness { term: Term, witness: Term, stats: RamDiffStats },
}

impl VisibleDiffFormula {
    pub fn term(&self) -> Term {
        match self {
            VisibleDiffFormula::Exact { term, .. } | VisibleDiffFormula::PositiveWitness { term, .. } => *term,
        }
    }

    pub fn stats(&self) -> &RamDiffStats {
        match self {
            VisibleDiffFormula::Exact { stats, .. } | VisibleDiffFormula::PositiveWitness { stats, .. } => stats,
        }
    }

    pub fn is_exact(&self) -> bool {
        matches!(self, VisibleDiffFormula::Exact { .. })
    }
}

enum ForwardFrame {
    Enter { arr: Term, depth: usize },
    StoreWrap { arr: Term, cond: Term, value: Term, base: Term, reserved: bool },
    IteWrap { arr: Term, cond: Term, then_arr: Term, else_arr: Term, reserved: bool },
}

/// Shared arena-bound memoization state for selected-byte forwarding and alias-predicate reuse.
pub struct ForwardContext {
    config: ForwardConfig,
    arena_id: Option<u64>,
    memo: BTreeMap<(Term, Term, Option<Term>), Term>,
    aliases: Option<AliasCache>,
    forward_nodes_used: usize,
    pending_nodes: usize,
    stats: RamDiffStats,
}

impl ForwardContext {
    /// Creates a context that binds to the first [`Terms`] arena passed to it and rejects
    /// any subsequent call from a different arena.
    pub fn new(config: ForwardConfig) -> ForwardContext {
        ForwardContext {
            config,
            arena_id: None,
            memo: BTreeMap::new(),
            aliases: None,
            forward_nodes_used: 0,
            pending_nodes: 0,
            stats: RamDiffStats::default(),
        }
    }

    /// Creates a context immediately bound to `terms`'s arena.
    pub fn for_terms(terms: &Terms, config: ForwardConfig) -> ForwardContext {
        ForwardContext {
            config,
            arena_id: Some(terms.arena_id()),
            memo: BTreeMap::new(),
            aliases: Some(AliasCache::new(terms)),
            forward_nodes_used: 0,
            pending_nodes: 0,
            stats: RamDiffStats::default(),
        }
    }

    fn bind_arena(&mut self, terms: &Terms) {
        let arena = terms.arena_id();
        match self.arena_id {
            Some(expected) => assert_eq!(expected, arena, "ForwardContext used across distinct Terms arenas"),
            None => {
                self.arena_id = Some(arena);
                self.aliases = Some(AliasCache::new(terms));
            }
        }
    }

    pub fn stats(&self) -> &RamDiffStats {
        &self.stats
    }

    pub fn into_stats(self) -> RamDiffStats {
        self.stats
    }

    /// Reads `array[index]` using bounded memoized forwarding over `Store` and `Ite`.
    pub fn select(&mut self, terms: &mut Terms, array: Term, index: Term) -> Term {
        self.select_with_stop(terms, array, index, None)
    }

    /// Like [`ForwardContext::select`], stopping at `stop` via non-expanding select.
    ///
    /// Memo entries are keyed by `(array, index, stop)`, so mixed `stop` values on the
    /// same context remain isolated.
    pub fn select_with_stop(&mut self, terms: &mut Terms, array: Term, index: Term, stop: Option<Term>) -> Term {
        self.select_metered(terms, array, index, stop, None, None).expect("no solve meter")
    }

    /// A metered abort discards the entire local context, including reservations
    /// and memo entries from the unfinished traversal.
    fn select_metered(
        &mut self,
        terms: &mut Terms,
        array: Term,
        index: Term,
        stop: Option<Term>,
        mut meter: Option<&mut SolveMeter>,
        oracle: Option<&IndexOracle<'_>>,
    ) -> Option<Term> {
        self.bind_arena(terms);
        let Sort::Array { index: iw, .. } = terms.sort(array) else {
            panic!("expected an array term, got {:?}", terms.sort(array));
        };
        let Sort::BitVec(actual_iw) = terms.sort(index) else {
            panic!("expected a bit-vector term, got {:?}", terms.sort(index));
        };
        assert_eq!(actual_iw, iw, "select index width");
        if let Some(&cached) = self.memo.get(&(array, index, stop)) {
            self.stats.forward_memo_hits = self.stats.forward_memo_hits.saturating_add(1);
            return Some(cached);
        }
        let mut stack = vec![ForwardFrame::Enter { arr: array, depth: 0 }];
        while let Some(frame) = stack.pop() {
            if let Some(meter) = meter.as_deref_mut() {
                meter.charge(terms, 1)?;
            }
            match frame {
                ForwardFrame::Enter { arr, depth } => {
                    if self.memo.contains_key(&(arr, index, stop)) {
                        self.stats.forward_memo_hits = self.stats.forward_memo_hits.saturating_add(1);
                        continue;
                    }
                    if stop == Some(arr) {
                        let leaf = read_leaf(terms, arr, index, meter.as_deref_mut())?;
                        self.memo.insert((arr, index, stop), leaf);
                        continue;
                    }
                    if terms.over_limit() || depth >= self.config.max_chain_depth {
                        self.stats.forward_fallbacks = self.stats.forward_fallbacks.saturating_add(1);
                        let leaf = read_leaf(terms, arr, index, meter.as_deref_mut())?;
                        self.memo.insert((arr, index, stop), leaf);
                        continue;
                    }
                    match terms.kind(arr) {
                        Kind::ConstArray => {
                            let val = terms.arg(arr, 0);
                            self.memo.insert((arr, index, stop), val);
                        }
                        Kind::Store => {
                            if let Some(meter) = meter.as_deref_mut() {
                                meter.aliases_left = meter.aliases_left.checked_sub(1)?;
                            }
                            let (base, j, val) = (terms.arg(arr, 0), terms.arg(arr, 1), terms.arg(arr, 2));
                            let (mut rel, key) = address::classify_and_key(terms, index, j);
                            let mut conditional = None;
                            if rel == AddressRelation::MayAlias
                                && let Some(prove) = oracle
                            {
                                match prove(index, j) {
                                    IndexRelation::ProvedEqual => rel = AddressRelation::Same,
                                    IndexRelation::ProvedDifferent => rel = AddressRelation::Different,
                                    IndexRelation::ConditionalEquality { guards, premises, equal } => {
                                        debug_assert!(!guards.is_empty() && !premises.is_empty());
                                        if let Some(meter) = meter.as_deref_mut() {
                                            meter.charge(terms, guards.len() + premises.len())?;
                                        }
                                        conditional = Some((guards, equal));
                                    }
                                    IndexRelation::Unknown => {}
                                }
                            }
                            match rel {
                                AddressRelation::Same => {
                                    self.stats.alias.record(rel);
                                    self.memo.insert((arr, index, stop), val);
                                }
                                AddressRelation::Different => {
                                    self.stats.alias.record(rel);
                                    if let Some(&base_val) = self.memo.get(&(base, index, stop)) {
                                        self.stats.forward_memo_hits = self.stats.forward_memo_hits.saturating_add(1);
                                        self.memo.insert((arr, index, stop), base_val);
                                    } else {
                                        stack.push(ForwardFrame::StoreWrap {
                                            arr,
                                            cond: terms.ff(),
                                            value: val,
                                            base,
                                            reserved: false,
                                        });
                                        stack.push(ForwardFrame::Enter { arr: base, depth: depth + 1 });
                                    }
                                }
                                AddressRelation::MayAlias => {
                                    if self.forward_nodes_used.saturating_add(self.pending_nodes)
                                        >= self.config.max_dag_nodes
                                    {
                                        self.stats.alias.record(rel);
                                        self.stats.forward_fallbacks = self.stats.forward_fallbacks.saturating_add(1);
                                        let leaf = read_leaf(terms, arr, index, meter.as_deref_mut())?;
                                        self.memo.insert((arr, index, stop), leaf);
                                        continue;
                                    }
                                    let aliases = self.aliases.as_mut().expect("arena bound above");
                                    let key = key.expect("MayAlias yields a canonical key");
                                    let cond = address::canonical_eq_from_key(
                                        terms,
                                        index,
                                        j,
                                        key,
                                        aliases,
                                        &mut self.stats.alias,
                                        &mut self.stats.alias_pred_reused,
                                    );
                                    let cond = if let Some((guards, equal)) = conditional {
                                        let enabled = terms.and(guards);
                                        // One hit/miss predicate and one shared tail, not
                                        // one copy of the remaining chain per guard.
                                        if equal {
                                            terms.or2(enabled, cond)
                                        } else {
                                            let disabled = terms.not(enabled);
                                            terms.and2(disabled, cond)
                                        }
                                    } else {
                                        cond
                                    };
                                    self.pending_nodes += 1;
                                    stack.push(ForwardFrame::StoreWrap { arr, cond, value: val, base, reserved: true });
                                    stack.push(ForwardFrame::Enter { arr: base, depth: depth + 1 });
                                }
                            }
                        }
                        Kind::Ite if self.config.allow_guarded_stores => {
                            if self.forward_nodes_used.saturating_add(self.pending_nodes) >= self.config.max_dag_nodes {
                                self.stats.forward_fallbacks = self.stats.forward_fallbacks.saturating_add(1);
                                let leaf = read_leaf(terms, arr, index, meter.as_deref_mut())?;
                                self.memo.insert((arr, index, stop), leaf);
                                continue;
                            }
                            let (cond, then_arr, else_arr) = (terms.arg(arr, 0), terms.arg(arr, 1), terms.arg(arr, 2));
                            self.pending_nodes += 1;
                            stack.push(ForwardFrame::IteWrap { arr, cond, then_arr, else_arr, reserved: true });
                            stack.push(ForwardFrame::Enter { arr: else_arr, depth: depth + 1 });
                            stack.push(ForwardFrame::Enter { arr: then_arr, depth: depth + 1 });
                        }
                        _ => {
                            let leaf = read_leaf(terms, arr, index, meter.as_deref_mut())?;
                            self.memo.insert((arr, index, stop), leaf);
                        }
                    }
                }
                ForwardFrame::StoreWrap { arr, cond, value, base, reserved } => {
                    if reserved {
                        self.pending_nodes -= 1;
                    }
                    let base_val = self.memo[&(base, index, stop)];
                    let res = if terms.bool_value(cond) == Some(false) {
                        base_val
                    } else if terms.over_limit() {
                        self.stats.forward_fallbacks = self.stats.forward_fallbacks.saturating_add(1);
                        read_leaf(terms, arr, index, meter.as_deref_mut())?
                    } else {
                        let before = terms.len();
                        let out = terms.ite_direct(cond, value, base_val);
                        if reserved && terms.len() > before {
                            self.forward_nodes_used += 1;
                            self.stats.forward_nodes = self.stats.forward_nodes.saturating_add(1);
                        }
                        out
                    };
                    self.memo.insert((arr, index, stop), res);
                }
                ForwardFrame::IteWrap { arr, cond, then_arr, else_arr, reserved } => {
                    if reserved {
                        self.pending_nodes -= 1;
                    }
                    let tv = self.memo[&(then_arr, index, stop)];
                    let ev = self.memo[&(else_arr, index, stop)];
                    let res = if tv == ev {
                        tv
                    } else if terms.over_limit() {
                        self.stats.forward_fallbacks = self.stats.forward_fallbacks.saturating_add(1);
                        read_leaf(terms, arr, index, meter.as_deref_mut())?
                    } else {
                        let before = terms.len();
                        let out = terms.ite_direct(cond, tv, ev);
                        if reserved && terms.len() > before {
                            self.forward_nodes_used += 1;
                            self.stats.forward_nodes = self.stats.forward_nodes.saturating_add(1);
                        }
                        out
                    };
                    self.memo.insert((arr, index, stop), res);
                }
            }
        }
        Some(self.memo[&(array, index, stop)])
    }

    /// Walk only the reachable cone. Rebuild changed users (including stores)
    /// before forwarding their reads; a substitution of original selects alone
    /// would leave unforwarded reads inside the replacement values and indices.
    fn rewrite_roots<'a>(
        &mut self,
        terms: &mut Terms,
        roots: &'a [Term],
        meter: &mut SolveMeter,
        oracle: Option<&IndexOracle<'_>>,
        barriers: Option<&FxMap<Term, ()>>,
    ) -> Option<Cow<'a, [Term]>> {
        meter.charge(terms, roots.len())?;
        let mut out = Cow::Borrowed(roots);
        let mut memo = FxMap::default();
        if let Some(barriers) = barriers {
            meter.charge(terms, barriers.len())?;
            for &p in barriers.keys() {
                memo.insert(p, p);
            }
        }
        let mut stack = Vec::new();
        let mut args = Vec::new();
        for (i, &root) in roots.iter().enumerate() {
            stack.push((root, false));
            while let Some((t, ready)) = stack.pop() {
                meter.charge(terms, 1)?;
                if memo.contains_key(&t) {
                    continue;
                }
                let children = terms.args(t);
                if !ready {
                    meter.charge(terms, children.len())?;
                    stack.push((t, true));
                    stack.extend(children.iter().rev().map(|&a| (a, false)));
                    continue;
                }
                args.clear();
                args.extend(children.iter().map(|a| memo[a]));
                let rewritten = if terms.kind(t) == Kind::Select && terms.kind(args[0]) == Kind::Store {
                    meter.effort.selects += 1;
                    let read = self.select_metered(terms, args[0], args[1], None, Some(meter), oracle)?;
                    meter.rewritten += u64::from(read != t);
                    read
                } else if args == children {
                    t
                } else {
                    terms.rebuild_metered(t, &args, |ts, n| meter.charge(ts, n).is_some())?
                };
                memo.insert(t, rewritten);
            }
            if memo[&root] != root {
                out.to_mut()[i] = memo[&root];
            }
        }
        meter.charge(terms, 0)?;
        Some(out)
    }
}

/// Optional, exact rewrite. Only committed roots and numeric accounting escape
/// the transaction: `try_rewrite` may immediately recycle every other handle.
pub(crate) fn forward_roots(
    terms: &mut Terms,
    roots: &[Term],
    stop: Option<&Arc<AtomicBool>>,
    stats: &mut SolveForwardStats,
) -> Option<Vec<Term>> {
    let mut effort = ForwardEffort::from_stats(*stats);
    let outcome = forward_roots_with(terms, roots, stop, &mut effort, stats.new_terms as usize, None, None);
    effort.apply_to(stats);
    let (changed, committed) = outcome?;
    committed.commit_to(stats);
    Some(changed)
}

/// One fresh forwarding memo per oracle scope. The caller must retain all
/// premises used by `oracle` alongside the returned roots. Any term in
/// `barriers` is treated as an opaque identity so premises never rewrite their
/// own descendants. Irreversible effort updates `effort` even when the
/// transaction aborts; committed node growth and rewrite counts are returned
/// only inside `Some`.
pub(crate) fn forward_roots_with(
    terms: &mut Terms,
    roots: &[Term],
    stop: Option<&Arc<AtomicBool>>,
    effort: &mut ForwardEffort,
    committed_new_terms: usize,
    oracle: Option<&IndexOracle<'_>>,
    barriers: Option<&FxMap<Term, ()>>,
) -> Option<(Vec<Term>, ForwardOutcome)> {
    if roots.is_empty() || !terms.has_stores {
        return None;
    }
    let start = terms.len();
    let ceiling = start.saturating_add(SOLVE_TERMS.saturating_sub(committed_new_terms));
    let mut meter = SolveMeter {
        visits_left: SOLVE_VISITS - effort.visits,
        aliases_left: SOLVE_ALIASES - effort.alias.same - effort.alias.different - effort.alias.may_alias,
        effort: ForwardEffort::default(),
        rewritten: 0,
    };
    let config = ForwardConfig {
        max_dag_nodes: SOLVE_ITES - effort.nodes as usize,
        allow_guarded_stores: false,
        ..ForwardConfig::default()
    };
    let result = terms.try_rewrite_bounded(ceiling, stop, |terms| {
        let mut context = ForwardContext::for_terms(terms, config);
        let result = context.rewrite_roots(terms, roots, &mut meter, oracle, barriers);
        let work = context.into_stats();
        meter.effort.alias = work.alias;
        meter.effort.alias_pred_reused = work.alias_pred_reused;
        meter.effort.memo_hits = work.forward_memo_hits;
        meter.effort.nodes = work.forward_nodes;
        meter.effort.fallbacks = work.forward_fallbacks;
        result
    });
    if result.is_none() {
        meter.effort.cap_exits = 1;
    }
    effort.accumulate(meter.effort);
    match result {
        Some(Cow::Owned(changed)) => {
            let outcome = ForwardOutcome { rewritten: meter.rewritten, new_terms: (terms.len() - start) as u64 };
            Some((changed, outcome))
        }
        _ => None,
    }
}

/// Convenience helper for one-shot bounded forwarding over `array[index]`.
pub fn forward_select(terms: &mut Terms, array: Term, index: Term, config: &ForwardConfig) -> (Term, RamDiffStats) {
    let mut ctx = ForwardContext::for_terms(terms, config.clone());
    let value = ctx.select(terms, array, index);
    (value, ctx.into_stats())
}

fn is_transparent_leaf(kind: Kind) -> bool {
    matches!(kind, Kind::Var(_) | Kind::ConstArray | Kind::RomArray { free: None, .. })
}

/// Linear `Store`-only common-tail lookup. Returns `Ok(Some(tail))` when found without
/// traversing any `Ite` node, `Ok(None)` when no linear common tail exists, or `Err` on
/// depth-limit exhaustion.
fn find_linear_tail(
    terms: &Terms,
    a: Term,
    b: Term,
    max_depth: usize,
) -> Result<(Option<Term>, bool, bool), RamDiffFallback> {
    let mut anc_a = BTreeSet::new();
    let mut saw_ite = false;
    let mut saw_non_store = false;
    let mut cur = a;
    for step in 0..=max_depth {
        anc_a.insert(cur);
        match terms.kind(cur) {
            Kind::Store => {
                if step == max_depth {
                    return Err(RamDiffFallback::DepthLimit);
                }
                cur = terms.arg(cur, 0);
            }
            Kind::Ite => {
                saw_ite = true;
                break;
            }
            kind => {
                if !is_transparent_leaf(kind) {
                    saw_non_store = true;
                }
                break;
            }
        }
    }
    let mut cur = b;
    for step in 0..=max_depth {
        if anc_a.contains(&cur) {
            return Ok((Some(cur), saw_ite, saw_non_store));
        }
        match terms.kind(cur) {
            Kind::Store => {
                if step == max_depth {
                    return Err(RamDiffFallback::DepthLimit);
                }
                cur = terms.arg(cur, 0);
            }
            Kind::Ite => {
                saw_ite = true;
                break;
            }
            kind => {
                if !is_transparent_leaf(kind) {
                    saw_non_store = true;
                }
                break;
            }
        }
    }
    Ok((None, saw_ite, saw_non_store))
}

/// Exact nearest common post-dominator across `Store` and `Ite` array DAGs.
///
/// For any node `u`:
/// - `Store(base, _, _)`: `must_hit(u) = {u} U must_hit(base)`
/// - `Ite(_, t, e)`: `must_hit(u) = {u} U (must_hit(t) ∩ must_hit(e))`
/// - any other leaf `l`: `must_hit(l) = {l}`
///
/// Every valid common tail lies in `must_hit(a) ∩ must_hit(b)`. Because `Terms` is
/// hash-consed with child IDs strictly less than parent IDs, the largest `Term` in the
/// intersection is the unique nearest common tail.
fn find_common_tail(terms: &Terms, a: Term, b: Term, config: &ForwardConfig) -> Result<Term, RamDiffFallback> {
    let (linear, saw_ite, saw_non_store) = find_linear_tail(terms, a, b, config.max_chain_depth)?;
    if let Some(tail) = linear {
        return Ok(tail);
    }
    if saw_ite && !config.allow_guarded_stores {
        return Err(RamDiffFallback::GuardedArray);
    }
    if !saw_ite {
        return Err(if saw_non_store { RamDiffFallback::NonStoreNode } else { RamDiffFallback::UnrelatedBases });
    }
    let cap = config.max_chain_depth.min(MAX_POSTDOM_NODES);
    let mut visited = BTreeSet::new();
    let mut order = Vec::new();
    let mut stack = vec![(a, false), (b, false)];
    let mut unknown_leaf = false;
    while let Some((t, ready)) = stack.pop() {
        if ready {
            order.push(t);
            continue;
        }
        if !visited.insert(t) {
            continue;
        }
        if visited.len() > cap {
            return Err(RamDiffFallback::DepthLimit);
        }
        stack.push((t, true));
        match terms.kind(t) {
            Kind::Store => {
                stack.push((terms.arg(t, 0), false));
            }
            Kind::Ite => {
                stack.push((terms.arg(t, 2), false));
                stack.push((terms.arg(t, 1), false));
            }
            kind => {
                if !is_transparent_leaf(kind) {
                    unknown_leaf = true;
                }
            }
        }
    }
    let mut must_hit: BTreeMap<Term, BTreeSet<Term>> = BTreeMap::new();
    for t in order {
        let mut set = match terms.kind(t) {
            Kind::Store => must_hit[&terms.arg(t, 0)].clone(),
            Kind::Ite => {
                let left = &must_hit[&terms.arg(t, 1)];
                let right = &must_hit[&terms.arg(t, 2)];
                left.intersection(right).copied().collect()
            }
            _ => BTreeSet::new(),
        };
        set.insert(t);
        must_hit.insert(t, set);
    }
    let common = must_hit[&a].intersection(&must_hit[&b]).last().copied();
    common.ok_or(if unknown_leaf { RamDiffFallback::NonStoreNode } else { RamDiffFallback::UnrelatedBases })
}

struct SupportCollector<'a> {
    tail: Term,
    config: &'a ForwardConfig,
    seen_nodes: BTreeSet<Term>,
    seen_raw_indices: BTreeSet<Term>,
    support: Vec<Term>,
    alias_stats: AliasStats,
}

impl<'a> SupportCollector<'a> {
    fn new(tail: Term, config: &'a ForwardConfig) -> SupportCollector<'a> {
        SupportCollector {
            tail,
            config,
            seen_nodes: BTreeSet::new(),
            seen_raw_indices: BTreeSet::new(),
            support: Vec::new(),
            alias_stats: AliasStats::default(),
        }
    }

    /// Collects every `Store` index along all paths from `root` down to `tail`.
    fn visit(&mut self, terms: &Terms, root: Term) -> Result<(), RamDiffFallback> {
        let mut stack = vec![root];
        while let Some(t) = stack.pop() {
            if t == self.tail || !self.seen_nodes.insert(t) {
                continue;
            }
            if self.seen_nodes.len() > self.config.max_chain_depth.saturating_mul(2) {
                return Err(RamDiffFallback::DepthLimit);
            }
            match terms.kind(t) {
                Kind::Store => {
                    let (base, idx) = (terms.arg(t, 0), terms.arg(t, 1));
                    if self.seen_raw_indices.insert(idx) {
                        let mut duplicate = false;
                        for &kept in &self.support {
                            let rel = address::classify_address_pair(terms, idx, kept);
                            self.alias_stats.record(rel);
                            if rel == AddressRelation::Same {
                                duplicate = true;
                                break;
                            }
                        }
                        if !duplicate {
                            if self.support.len() >= self.config.max_support {
                                return Err(RamDiffFallback::SupportLimit);
                            }
                            self.support.push(idx);
                        }
                    }
                    stack.push(base);
                }
                Kind::Ite if self.config.allow_guarded_stores => {
                    stack.push(terms.arg(t, 2));
                    stack.push(terms.arg(t, 1));
                }
                Kind::Ite => return Err(RamDiffFallback::GuardedArray),
                _ => return Err(RamDiffFallback::NonStoreNode),
            }
        }
        Ok(())
    }
}

fn fallback_outcome(reason: RamDiffFallback, mut stats: RamDiffStats) -> RamDiffOutcome {
    stats.fallback_count = stats.fallback_count.saturating_add(1);
    stats.last_fallback = Some(reason);
    RamDiffOutcome::Fallback { reason, stats }
}

/// Builds an exact finite-support visible-memory-difference predicate with default bounds.
///
/// `visible` must be an extensional predicate of the index value (independent of term
/// syntax) so finite-support and witness encodings agree semantically.
pub fn visible_ram_diff(
    terms: &mut Terms,
    a: Term,
    b: Term,
    visible: impl FnMut(&mut Terms, Term) -> Term,
) -> RamDiffOutcome {
    visible_ram_diff_with_config(terms, a, b, &ForwardConfig::default(), visible)
}

/// Builds `OR_{i in W} (visible(i) && A[i] != B[i])` when `a` and `b` share a strict
/// common tail with exact finite write support `W`, falling back cleanly otherwise.
///
/// `visible` must be an extensional predicate of the index value (independent of term
/// syntax) so finite-support and witness encodings agree semantically.
pub fn visible_ram_diff_with_config(
    terms: &mut Terms,
    a: Term,
    b: Term,
    config: &ForwardConfig,
    mut visible: impl FnMut(&mut Terms, Term) -> Term,
) -> RamDiffOutcome {
    let sort = terms.sort(a);
    assert!(matches!(sort, Sort::Array { .. }), "expected an array term, got {sort:?}");
    assert_eq!(terms.sort(b), sort, "array sorts differ");
    let mut stats = RamDiffStats::default();
    if terms.over_limit() {
        return fallback_outcome(RamDiffFallback::TermLimit, stats);
    }
    if a == b {
        stats.finite_diff_fired = 1;
        stats.support_size = 0;
        return RamDiffOutcome::Finite { diff: terms.ff(), stats };
    }
    let tail = match find_common_tail(terms, a, b, config) {
        Ok(tail) => tail,
        Err(reason) => return fallback_outcome(reason, stats),
    };
    let mut collector = SupportCollector::new(tail, config);
    for root in [a, b] {
        if let Err(reason) = collector.visit(terms, root) {
            stats.support_size = collector.support.len();
            stats.alias.accumulate(&collector.alias_stats);
            return fallback_outcome(reason, stats);
        }
    }
    let support = collector.support;
    stats.support_size = support.len();
    stats.alias.accumulate(&collector.alias_stats);
    let mut ctx = ForwardContext::for_terms(terms, config.clone());
    ctx.stats.alias.accumulate(&stats.alias);
    ctx.stats.support_size = support.len();
    let mut disjuncts = Vec::with_capacity(support.len());
    for i in support {
        if terms.over_limit() {
            return fallback_outcome(RamDiffFallback::TermLimit, ctx.into_stats());
        }
        let va = ctx.select_with_stop(terms, a, i, Some(tail));
        if terms.over_limit() {
            return fallback_outcome(RamDiffFallback::TermLimit, ctx.into_stats());
        }
        let vb = ctx.select_with_stop(terms, b, i, Some(tail));
        if terms.over_limit() {
            return fallback_outcome(RamDiffFallback::TermLimit, ctx.into_stats());
        }
        if va == vb {
            continue;
        }
        let eq = terms.eq(va, vb);
        if terms.bool_value(eq) == Some(true) {
            continue;
        }
        let neq = terms.not(eq);
        let vis = visible(terms, i);
        if terms.over_limit() {
            return fallback_outcome(RamDiffFallback::TermLimit, ctx.into_stats());
        }
        assert!(terms.sort(vis).is_bool(), "visibility predicate must return Bool");
        let diff_at_i = terms.and2(vis, neq);
        if terms.bool_value(diff_at_i) == Some(true) {
            ctx.stats.finite_diff_fired = 1;
            ctx.stats.total_support_indices = ctx.stats.support_size as u64;
            return RamDiffOutcome::Finite { diff: terms.tt(), stats: ctx.into_stats() };
        }
        if terms.bool_value(diff_at_i) != Some(false) {
            disjuncts.push(diff_at_i);
        }
    }
    let diff = terms.or(&disjuncts);
    if terms.over_limit() {
        return fallback_outcome(RamDiffFallback::TermLimit, ctx.into_stats());
    }
    ctx.stats.finite_diff_fired = 1;
    ctx.stats.total_support_indices = ctx.stats.support_size as u64;
    RamDiffOutcome::Finite { diff, stats: ctx.into_stats() }
}

/// Like [`visible_ram_diff_with_config`], falling back to the legacy Skolem witness
/// encoding `visible(witness) && a[witness] != b[witness]` on decline.
///
/// Callers must check the returned [`VisibleDiffFormula`] variant:
/// [`VisibleDiffFormula::Exact`] holds in any polarity, whereas
/// [`VisibleDiffFormula::PositiveWitness`] is sound **only** in positive (existential)
/// polarity with `witness` kept fresh and unconstrained outside that query.
/// `visible` must be an extensional predicate of the index value (independent of term
/// syntax) so both paths agree semantically.
pub fn visible_ram_diff_or_witness(
    terms: &mut Terms,
    a: Term,
    b: Term,
    witness_name: &str,
    config: &ForwardConfig,
    mut visible: impl FnMut(&mut Terms, Term) -> Term,
) -> VisibleDiffFormula {
    let Sort::Array { index, .. } = terms.sort(a) else {
        panic!("expected an array term, got {:?}", terms.sort(a));
    };
    match visible_ram_diff_with_config(terms, a, b, config, &mut visible) {
        RamDiffOutcome::Finite { diff, stats } => VisibleDiffFormula::Exact { term: diff, stats },
        RamDiffOutcome::Fallback { stats, .. } => {
            if a == b {
                return VisibleDiffFormula::Exact { term: terms.ff(), stats };
            }
            let k = terms.declare_bv(witness_name, index);
            let va = terms.select_unexpanded(a, k);
            let vb = terms.select_unexpanded(b, k);
            let eq = terms.eq(va, vb);
            let neq = terms.not(eq);
            let vis = visible(terms, k);
            assert!(terms.sort(vis).is_bool(), "visibility predicate must return Bool");
            let term = terms.and2(vis, neq);
            VisibleDiffFormula::PositiveWitness { term, witness: k, stats }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    fn overlay_chain(t: &mut Terms, depth: usize) -> Term {
        let mut array = t.declare_array("base", 16, 8);
        let free = t.add_rom(crate::RomTable::new(0, vec![0x0f, 0x33]));
        for i in 0..depth {
            let values = t.add_rom(crate::RomTable::new(i as u64, vec![0x80]));
            array = t.rom_array(values, 16, Some((free, array)));
        }
        array
    }

    #[test]
    fn overlay_descent_and_lowering_stop_inside_the_metered_walk() {
        let mut t = Terms::new();
        let array = overlay_chain(&mut t, 256);
        let i = t.declare_bv("i", 16);
        let start = t.len();
        let stop = Arc::new(AtomicBool::new(false));
        let mut meter =
            SolveMeter { visits_left: 8, aliases_left: SOLVE_ALIASES, effort: ForwardEffort::default(), rewritten: 0 };
        let mut context = ForwardContext::new(ForwardConfig::default());
        assert_eq!(context.select_metered(&mut t, array, i, None, Some(&mut meter), None), None);
        assert_eq!(meter.visits_left, 0);
        assert_eq!(t.len(), start, "visit limit must stop descent before the base read");

        // Cancel deterministically during the return walk, after the base read.
        meter.visits_left = SOLVE_VISITS;
        let result = t.try_rewrite_bounded(start + 8, Some(&stop), |t| {
            let read = t.select_unexpanded_with(array, i, |t| {
                if t.len() > start {
                    stop.store(true, Ordering::Relaxed);
                }
                meter.charge(t, 1)
            });
            assert_eq!(t.len(), start + 1);
            assert_eq!(read, None);
            read
        });
        assert!(stop.load(Ordering::Relaxed));
        assert_eq!(result, None);
        assert_eq!(t.len(), start);
    }

    #[test]
    fn rewritten_rom_index_stops_lowering_at_the_solve_term_ceiling() {
        let mut t = Terms::new();
        let array = overlay_chain(&mut t, 256);
        let indices = t.declare_array("indices", 16, 16);
        let i = t.declare_bv("i", 16);
        let j = t.declare_bv("j", 16);
        let updated = t.store(indices, i, j);
        let raw_index = t.select_unexpanded(updated, i);
        t.set_limit(Some(0));
        let raw_read = t.select_unexpanded(array, raw_index);
        t.set_limit(None);
        assert_eq!(t.kind(raw_read), Kind::Select);

        let start = t.len();
        let mut meter = SolveMeter {
            visits_left: SOLVE_VISITS,
            aliases_left: SOLVE_ALIASES,
            effort: ForwardEffort::default(),
            rewritten: 0,
        };
        let aborted = t.try_rewrite_bounded(start + 8, None, |t| {
            let mut context = ForwardContext::new(ForwardConfig::default());
            let result = context.rewrite_roots(t, &[raw_read], &mut meter, None, None).map(|_| ());
            assert_eq!(meter.rewritten, 1, "the index was forwarded");
            // At most the in-flight layer (two reads, AND and OR) can overshoot.
            assert!((start + 9..=start + 12).contains(&t.len()));
            result
        });
        assert_eq!(aborted, None);
        assert_eq!(t.len(), start);
    }

    #[test]
    fn solve_forwarding_rolls_back_before_recycling_alias_and_read_handles() {
        let mut t = Terms::new();
        let m = t.declare_array("m", 8, 8);
        let [i, j, x] = ["i", "j", "x"].map(|n| t.declare_bv(n, 8));
        let stored = t.store(m, i, x);
        let read = t.select(stored, j);
        let start = t.len();
        t.set_limit(Some(start + 1));
        let mut stats = SolveForwardStats::default();
        assert_eq!(forward_roots(&mut t, &[read], None, &mut stats), None);
        assert_eq!(stats.alias.may_alias, 1);
        assert_eq!(stats.cap_exits, 1);
        assert_eq!(stats.new_terms, 0);
        assert_eq!(t.len(), start);
        t.set_limit(None);
        let recycled = t.declare_bool("recycled");
        assert_eq!(recycled.index(), start);
        let out = forward_roots(&mut t, &[read], None, &mut stats).expect("retry");
        let hit = t.eq(i, j);
        let old = t.select(m, j);
        assert_ne!(hit, recycled);
        assert_eq!(out, [t.ite(hit, x, old)]);
        assert_eq!(stats.nodes, 1);
        assert_eq!(stats.rewritten, 1);
    }

    #[test]
    fn solve_forwarding_shares_caps_but_static_hits_need_no_ites() {
        let mut t = Terms::new();
        let m = t.declare_array("m", 8, 8);
        let [i, j, x] = ["i", "j", "x"].map(|n| t.declare_bv(n, 8));
        let one = t.bv_u64(1, 8);
        let next = t.bvadd(i, one);
        let first = t.store(m, i, x);
        let second = t.store(first, next, j);
        let hit = t.select_unexpanded(second, i);
        let maybe = t.select(first, j);
        let mut stats = SolveForwardStats { nodes: SOLVE_ITES as u64, ..SolveForwardStats::default() };
        let out = forward_roots(&mut t, &[hit, maybe], None, &mut stats).expect("static hit");
        assert_eq!(out, [x, maybe]);
        assert_eq!((stats.alias.different, stats.alias.same, stats.fallbacks), (1, 1, 1));

        // Simulate the remaining budget after a first family preparation.
        let start = t.len();
        for mut prior in [
            SolveForwardStats { visits: SOLVE_VISITS - 1, ..SolveForwardStats::default() },
            SolveForwardStats {
                alias: AliasStats { different: SOLVE_ALIASES, ..AliasStats::default() },
                ..SolveForwardStats::default()
            },
            SolveForwardStats { new_terms: SOLVE_TERMS as u64, ..SolveForwardStats::default() },
        ] {
            assert_eq!(forward_roots(&mut t, &[maybe], None, &mut prior), None);
            assert_eq!(prior.cap_exits, 1);
            assert_eq!(t.len(), start);
        }
        let stop = Arc::new(AtomicBool::new(true));
        let mut cancelled = SolveForwardStats::default();
        assert_eq!(forward_roots(&mut t, &[maybe], Some(&stop), &mut cancelled), None);
        assert_eq!((cancelled.visits, cancelled.cap_exits), (0, 1));
    }

    #[test]
    fn common_tail_handles_linear_guarded_and_unrelated_arrays() {
        let mut t = Terms::new();
        let m1 = t.declare_array("m1", 64, 8);
        let m2 = t.declare_array("m2", 64, 8);
        let p = t.declare_bv("p", 64);
        let q = t.declare_bv("q", 64);
        let r = t.declare_bv("r", 64);
        let v1 = t.bv_u64(1, 8);
        let v2 = t.bv_u64(2, 8);
        let v3 = t.bv_u64(3, 8);
        let g = t.declare_bool("g");
        let h = t.declare_bool("h");
        let cfg = ForwardConfig::default();

        // Shared non-base store tail.
        let base = t.store(m1, p, v1);
        let a = t.store(base, q, v2);
        let b = t.store(base, r, v3);
        assert_eq!(find_common_tail(&t, a, b, &cfg), Ok(base));

        // Guarded store over common tail.
        let s_p = t.store(m1, p, v1);
        let ga = t.ite(g, s_p, m1);
        let gb = t.store(m1, q, v2);
        assert_eq!(find_common_tail(&t, ga, gb, &cfg), Ok(m1));
        let no_guard = ForwardConfig { allow_guarded_stores: false, ..cfg.clone() };
        assert_eq!(find_common_tail(&t, ga, gb, &no_guard), Err(RamDiffFallback::GuardedArray));

        // Guarded store over a shared nested ite tail (even with two bases below the tail).
        let shared_ite = t.ite(h, m1, m2);
        let s_shared = t.store(shared_ite, p, v1);
        let sa = t.ite(g, s_shared, shared_ite);
        let sb = t.store(shared_ite, q, v2);
        assert_eq!(find_common_tail(&t, sa, sb, &cfg), Ok(shared_ite));

        // Guarded mixed bases must decline.
        let bad_a = t.ite(g, s_p, m2);
        assert_eq!(find_common_tail(&t, bad_a, gb, &cfg), Err(RamDiffFallback::UnrelatedBases));

        // Distinct ite trees over same leaves must decline.
        let i1 = t.ite(g, m1, m2);
        let i2 = t.ite(h, m1, m2);
        assert_eq!(find_common_tail(&t, i1, i2, &cfg), Err(RamDiffFallback::UnrelatedBases));

        // Nested common node on one branch only must fall back to the true post-dominator `m1`.
        let s_q = t.store(m1, q, v2);
        let branch_a = t.ite(g, base, s_q);
        assert_eq!(find_common_tail(&t, branch_a, base, &cfg), Ok(m1));
        assert_eq!(find_common_tail(&t, base, branch_a, &cfg), Ok(m1));

        // Unrelated bases.
        let u1 = t.store(m1, p, v1);
        let u2 = t.store(m2, p, v1);
        assert_eq!(find_common_tail(&t, u1, u2, &cfg), Err(RamDiffFallback::UnrelatedBases));
    }

    #[test]
    fn forward_select_reuses_memo_and_falls_back_cleanly() {
        let mut t = Terms::new();
        let m = t.declare_array("m", 64, 8);
        let p = t.declare_bv("p", 64);
        let q = t.declare_bv("q", 64);
        let v1 = t.bv_u64(0x11, 8);
        let v2 = t.bv_u64(0x22, 8);
        let s1 = t.store(m, p, v1);
        let s2 = t.store(s1, q, v2);
        let mut ctx = ForwardContext::new(ForwardConfig::default());
        let r1 = ctx.select(&mut t, s2, p);
        let r2 = ctx.select(&mut t, s2, p);
        assert_eq!(r1, r2);
        assert_eq!(ctx.stats().forward_memo_hits, 1);
        assert_eq!(ctx.stats().forward_nodes, 1);

        let capped = ForwardConfig { max_dag_nodes: 0, ..ForwardConfig::default() };
        let (r_cap, cap_stats) = forward_select(&mut t, s2, p, &capped);
        assert_eq!(t.kind(r_cap), Kind::Select);
        assert_eq!(cap_stats.forward_fallbacks, 1);
    }
}
