//! Hash-consed QF_AUFBV terms with a rewriting builder.
//!
//! Every constructor simplifies before interning, so structurally equal terms share one
//! `Term` id and every stored term is already in the rewriter's normal form. Rules only
//! rewrite to an equivalent term for every assignment (constants are folded with
//! [`BvVal`]'s SMT-LIB2 semantics; known bits and intervals of a node abstract all of its
//! values, never the values under some assertion).
//!
//! Constructors panic on sort errors: they are programming errors of the caller. The
//! SMT-LIB2 front end checks sorts before it builds terms.

use crate::bv::{BvVal, MAX_WIDTH, mask64};
use crate::domain::{self, Domain};
use crate::fp::domain::FpDomain;
use crate::fp::{Format, FpOp};
use crate::rom::{Endian, RomId, RomTable};
use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Monotonic unique ID generator so caches keyed by [`Term`] never alias across arenas.
static NEXT_ARENA_ID: AtomicU64 = AtomicU64::new(1);

fn next_arena_id() -> u64 {
    NEXT_ARENA_ID.fetch_add(1, Ordering::Relaxed)
}

/// A term id, valid for the [`Terms`] store that created it.
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Term(pub(crate) u32);

impl Term {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

mod fp;

pub(crate) use fp::evaluate as evaluate_fp;

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Sort {
    Bool,
    BitVec(u32),
    /// Bit-vector indices to bit-vector values.
    Array {
        index: u32,
        value: u32,
    },
    /// IEEE-754 binary floating point, represented by its interchange encoding.
    Fp(Format),
    /// The SMT-LIB2 rounding modes, represented by their 3-bit code.
    RoundingMode,
}

impl Sort {
    /// The width of a bit-vector sort (one for `Bool`, zero for arrays), or of the
    /// representation of a floating-point sort or rounding mode.
    pub fn width(self) -> u32 {
        match self {
            Sort::Bool => 1,
            Sort::BitVec(w) => w,
            Sort::Array { .. } => 0,
            Sort::Fp(f) => f.width(),
            Sort::RoundingMode => 3,
        }
    }

    pub fn is_fp(self) -> bool {
        matches!(self, Sort::Fp(_))
    }

    pub fn is_bool(self) -> bool {
        self == Sort::Bool
    }

    pub fn is_bv(self) -> bool {
        matches!(self, Sort::BitVec(_))
    }

    pub fn is_array(self) -> bool {
        matches!(self, Sort::Array { .. })
    }
}

/// An uninterpreted function symbol over Bool and bit-vector sorts.
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct FunId(pub(crate) u32);

/// Node operators. Derived operators (`bvule`, `bvsge`, `zero_extend`, ...) are expressed
/// with these by the builder.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Bool(bool),
    /// Index into the constant table.
    Const(u32),
    /// Index into the declaration table.
    Var(u32),
    Not,
    And,
    Or,
    Xor,
    /// Over any sort: `(cond, then, else)`.
    Ite,
    /// Over any sort.
    Eq,
    BvNot,
    BvNeg,
    BvAnd,
    BvOr,
    BvXor,
    BvAdd,
    BvSub,
    BvMul,
    BvUdiv,
    BvUrem,
    BvSdiv,
    BvSrem,
    BvSmod,
    BvShl,
    BvLshr,
    BvAshr,
    /// Rotation by the second operand modulo the width.
    BvRol,
    BvRor,
    BvUlt,
    BvSlt,
    Extract {
        hi: u32,
        lo: u32,
    },
    Concat,
    SignExt(u32),
    /// `(array, index)`.
    Select,
    /// `(array, index, value)`.
    Store,
    /// `(value)` everywhere.
    ConstArray,
    /// A byte array holding a ROM table (zero outside it). With `free`, the array is
    /// `values[a] | (base[a] & free[a])` for the single operand `base`.
    RomArray {
        values: RomId,
        free: Option<RomId>,
    },
    Apply(FunId),
    /// `(address)`: `bytes` bytes of the table in byte order `endian`.
    RomRead {
        rom: RomId,
        bytes: u32,
        endian: Endian,
    },
    /// A floating-point operator (see [`FpOp`] for its operands).
    Fp(FpOp),
}

#[derive(Clone, Copy)]
struct Node {
    kind: Kind,
    sort: Sort,
    start: u32,
    len: u32,
    word: WordState,
}

/// Membership is transitive over *evaluation* operands. During the exclusive
/// cardinality walk, eligible nodes double as the queue and visited set. The
/// tail links to itself; no reserved term ID, recursion or arena-sized scratch.
#[derive(Clone, Copy)]
enum WordState {
    Unsupported,
    Ready,
    Queued(Term),
}

struct WordQueue<'a> {
    nodes: &'a mut [Node],
    first: Option<Term>,
    last: Option<Term>,
}

impl WordQueue<'_> {
    fn enqueue(&mut self, t: Term) {
        if matches!(self.nodes[t.index()].word, WordState::Ready) {
            self.nodes[t.index()].word = WordState::Queued(t);
            if let Some(last) = self.last.replace(t) {
                self.nodes[last.index()].word = WordState::Queued(t);
            } else {
                self.first = Some(t);
            }
        }
    }

    fn next(&self, t: Term) -> Option<Term> {
        let WordState::Queued(next) = self.nodes[t.index()].word else { unreachable!() };
        (next != t).then_some(next)
    }
}

impl Drop for WordQueue<'_> {
    fn drop(&mut self) {
        // Clear only the active cone, including on an early decline or unwind.
        while let Some(t) = self.first {
            self.first = self.next(t);
            self.nodes[t.index()].word = WordState::Ready;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FunDecl {
    pub name: String,
    pub domain: Vec<Sort>,
    pub range: Sort,
}

/// Ordinals among identical signatures. The same index serves an explicitly
/// indexed store and a metered prefix local to a single unindexed snapshot.
struct Ordinals<D> {
    counts: FxMap<D, u32>,
    occurrences: Vec<u32>,
}

impl<D> Default for Ordinals<D> {
    fn default() -> Self {
        Self { counts: FxMap::default(), occurrences: Vec::new() }
    }
}

impl<D: Eq + Hash> Ordinals<D> {
    fn record(&mut self, signature: D) {
        let ordinal = self.counts.entry(signature).or_default();
        self.occurrences.push(*ordinal);
        *ordinal += 1;
    }

    fn undo_record(&mut self, signature: D) {
        let previous = self.occurrences.pop().expect("recorded declaration");
        if previous == 0 {
            self.counts.remove(&signature);
        } else {
            *self.counts.get_mut(&signature).expect("recorded signature") = previous;
        }
    }

    fn scan<E>(
        &mut self,
        id: usize,
        mut charge: impl FnMut() -> Result<(), E>,
        signature: impl Fn(usize) -> D,
    ) -> Result<u32, E> {
        while self.occurrences.len() <= id {
            charge()?;
            self.record(signature(self.occurrences.len()));
        }
        Ok(self.occurrences[id])
    }
}

/// A query-local prefix borrows names and functions. Only an explicitly
/// enabled, persistent index owns its keys across mutations of the arena.
#[derive(Default)]
pub(crate) struct DeclarationOrdinals<'a> {
    vars: Ordinals<(Option<Cow<'a, str>>, Sort)>,
    funs: Ordinals<Cow<'a, FunDecl>>,
}

/// Deterministic multiplicative hasher (FxHash).
#[derive(Default, Clone, Copy)]
pub(crate) struct Fx(u64);

impl Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }

    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}

pub(crate) type FxBuild = BuildHasherDefault<Fx>;
pub(crate) type FxMap<K, V> = HashMap<K, V, FxBuild>;

#[derive(Clone)]
enum Slot {
    One(Term),
    Many(Vec<Term>),
}

/// `a == bit` in terms of one-bit operands each compared with a bit (see
/// `Terms::bit_eq_parts`).
enum BitEq {
    Same((Term, bool)),
    And(((Term, bool), (Term, bool))),
    Or(((Term, bool), (Term, bool))),
}

impl BitEq {
    fn operands(self) -> impl Iterator<Item = (Term, bool)> {
        let (x, y) = match self {
            Self::Same(x) => (x, None),
            Self::And((x, y)) | Self::Or((x, y)) => (x, Some(y)),
        };
        std::iter::once(x).chain(y)
    }
}

/// Largest address domain whose table values are scanned for a read's known bits.
const ROM_SCAN_LIMIT: u64 = 4096;

/// Most leaf combinations an operation over ite trees of constants is folded into
/// (see `Terms::lift2`).
const LIFT_LEAVES: usize = 16;

/// Most non-constant factors a product is flattened and sorted over (see
/// `Terms::bvmul`); longer products keep their two operands.
const MUL_FACTORS: usize = 8;

/// Visits across both operands of one symbolic difference, counting repeated
/// paths separately. A depth bound alone permits exponential work on `x + x` DAGs.
const ADD_VISITS: usize = 64;

/// Most nested levels the rewrites that rebuild operands descend (products, slices,
/// equalities split at concatenations, masks split at concatenations): they share one
/// counter, since they call each other. Deeper terms keep their operands as built, so
/// construction uses bounded stack.
const REWRITE_DEPTH: u32 = 32;

/// Longest nested conjunction (disjunction) whose operands `and` (`or`) merges into its
/// own; longer ones stay single operands.
const FLATTEN_ARGS: usize = 64;

/// Unlike the interning tables, these caches can change even when no new
/// node is interned, and a deeper rewrite can overwrite an old slice.
enum CacheWrite {
    IteRead((Term, Term), Option<Term>),
    Extract((Term, u32, u32), Option<(Term, u32)>),
    BitEq((Term, bool), Option<Term>),
    FpNan(Format, Option<Term>),
    FpHidden(fp::Hidden, Option<FunId>),
}

#[derive(Default)]
struct RewriteLog {
    active: bool,
    writes: Vec<CacheWrite>,
    // Inner rewrites must still observe cancellation of their parents.
    stops: Vec<Arc<AtomicBool>>,
    #[cfg(test)]
    aborted_nodes: usize,
}

impl RewriteLog {
    fn cancelled(&self) -> bool {
        self.stops.iter().any(|flag| flag.load(Ordering::Relaxed))
    }

    fn insert<K: Copy + Eq + Hash, V>(
        &mut self,
        map: &mut FxMap<K, V>,
        key: K,
        value: V,
        entry: impl FnOnce(K, Option<V>) -> CacheWrite,
    ) {
        let old = map.insert(key, value);
        if self.active {
            self.writes.push(entry(key, old));
        }
    }
}

fn restore<K: Eq + Hash, V>(map: &mut FxMap<K, V>, key: K, old: Option<V>) {
    if let Some(value) = old {
        // Reverse undo leaves the overwritten key present. Inserting again
        // could reserve and rehash a full historical cache during rollback.
        let slot = map.get_mut(&key);
        debug_assert!(slot.is_some() || std::thread::panicking(), "missing overwritten cache key");
        if let Some(slot) = slot {
            *slot = value;
        }
    } else {
        map.remove(&key);
    }
}

/// A nested commit leaves its writes in the enclosing transaction. Early
/// returns and unwinding restore only this guard's suffix, in reverse order.
struct RewriteGuard<'a> {
    terms: &'a mut Terms,
    nested: bool,
    committed: bool,
    writes: usize,
    stops: usize,
    limit: Option<usize>,
    nodes: usize,
    args: usize,
    consts: usize,
    funs: usize,
    roms: usize,
    has_stores: bool,
    descent: u32,
    cut: bool,
}

impl Drop for RewriteGuard<'_> {
    fn drop(&mut self) {
        let t = &mut *self.terms;
        t.log.active = self.nested;
        t.log.stops.truncate(self.stops);
        t.limit = self.limit;
        t.descent = self.descent;
        t.cut = self.cut;
        if self.committed {
            if !self.nested {
                t.log.writes.clear();
            }
            return;
        }
        for change in t.log.writes.drain(self.writes..).rev() {
            match change {
                CacheWrite::IteRead(k, v) => restore(&mut t.ite_reads, k, v),
                CacheWrite::Extract(k, v) => restore(&mut t.extracts, k, v),
                CacheWrite::BitEq(k, v) => restore(&mut t.bit_eqs, k, v),
                CacheWrite::FpNan(k, v) => restore(&mut t.fp_nans, k, v),
                CacheWrite::FpHidden(k, v) => restore(&mut t.fp_hidden, k, v),
            }
        }
        #[cfg(test)]
        {
            // Committed growth alone cannot detect an oversized discarded rewrite.
            t.log.aborted_nodes += t.len() - self.nodes;
        }
        t.rollback_nodes(self.nodes, self.args);
        for value in &t.consts[self.consts..] {
            t.const_ids.remove(value);
        }
        t.consts.truncate(self.consts);
        for fun in t.funs.drain(self.funs..).rev() {
            if let Some(index) = &mut t.proof_ordinals {
                index.funs.undo_record(Cow::Owned(fun));
            }
        }
        t.roms.truncate(self.roms);
        t.has_stores = self.has_stores;
    }
}

/// The term store and builder.
pub struct Terms {
    /// Unique identifier for this store; term IDs are valid only within one arena.
    arena_id: u64,
    nodes: Vec<Node>,
    args: Vec<Term>,
    domains: Vec<Domain>,
    table: FxMap<u64, Slot>,
    consts: Vec<BvVal>,
    const_ids: FxMap<BvVal, u32>,
    /// Proof and recovery auxiliaries have no public name, even if a caller
    /// declares a symbol with the spelling of an internal witness.
    vars: Vec<Option<String>>,
    funs: Vec<FunDecl>,
    proof_ordinals: Option<Box<DeclarationOrdinals<'static>>>,
    roms: Vec<RomTable>,
    /// Conservative fast path: pure word queries need no store-forwarding walk.
    pub(crate) has_stores: bool,
    /// Reads of ite arrays by `(array, index)`: both branches of nested ites often reach
    /// one shared array, which would otherwise be read once per path.
    ite_reads: FxMap<(Term, Term), Term>,
    /// Private index symbols only, never Boolean ranges or assumptions.
    /// Arena ownership prevents reuse after replacement of the term store.
    online_witnesses: FxMap<Term, Term>,
    /// Slices by `(term, hi, lo)`: slicing pushes through shared operands (sums,
    /// products, bitwise operations), which would otherwise be revisited once per path
    /// through the DAG. Each comes with the depth budget it was built with (`u32::MAX`
    /// when no rewrite below it stopped at `REWRITE_DEPTH`): a slice cut short is reused
    /// only where the remaining budget is no larger, so a shallower request rebuilds it
    /// (at most `REWRITE_DEPTH` times) while shared operands stay linear.
    extracts: FxMap<(Term, u32, u32), (Term, u32)>,
    /// One-bit `bvand`/`bvor` trees compared with a constant bit, by `(tree, bit)`: the
    /// Boolean form pushes through shared operands like `extracts`.
    bit_eqs: FxMap<(Term, bool), Term>,
    /// The abstraction of every floating-point node.
    fp_domains: FxMap<Term, FpDomain>,
    /// The hidden NaN encoding `fp.to_ieee_bv` gives for NaN, by format.
    fp_nans: FxMap<Format, Term>,
    /// Hidden functions of unspecified floating-point results.
    fp_hidden: FxMap<fp::Hidden, FunId>,
    log: RewriteLog,
    /// Nesting of operand-rebuilding rewrites in progress (see `REWRITE_DEPTH`).
    descent: u32,
    /// Set when such a rewrite stopped at the bound: a result built meanwhile may not be
    /// canonical, so it is memoized only for requests with no more budget.
    cut: bool,
    /// Terms the store may hold before operand-rebuilding rewrites stop (see
    /// [`Terms::over_limit`]); `None` is unlimited.
    limit: Option<usize>,
}

impl Default for Terms {
    fn default() -> Terms {
        Terms {
            arena_id: next_arena_id(),
            nodes: Vec::new(),
            args: Vec::new(),
            domains: Vec::new(),
            table: FxMap::default(),
            consts: Vec::new(),
            const_ids: FxMap::default(),
            vars: Vec::new(),
            funs: Vec::new(),
            proof_ordinals: None,
            roms: Vec::new(),
            has_stores: false,
            ite_reads: FxMap::default(),
            online_witnesses: FxMap::default(),
            extracts: FxMap::default(),
            bit_eqs: FxMap::default(),
            fp_domains: FxMap::default(),
            fp_nans: FxMap::default(),
            fp_hidden: FxMap::default(),
            log: RewriteLog::default(),
            descent: 0,
            cut: false,
            limit: None,
        }
    }
}

impl Terms {
    pub fn new() -> Terms {
        Terms::default()
    }

    /// Eager theory instantiation can intern private witnesses and arbitrary
    /// lemma terms. Preserve the input handles in an independent arena, but
    /// start with empty rewrite caches and a distinct cache identity.
    pub(crate) fn encoding_fork(&self, limit: Option<usize>) -> Self {
        Self {
            nodes: self.nodes.clone(),
            args: self.args.clone(),
            domains: self.domains.clone(),
            table: self.table.clone(),
            consts: self.consts.clone(),
            const_ids: self.const_ids.clone(),
            vars: self.vars.clone(),
            funs: self.funs.clone(),
            roms: self.roms.clone(),
            has_stores: self.has_stores,
            fp_domains: self.fp_domains.clone(),
            fp_nans: self.fp_nans.clone(),
            fp_hidden: self.fp_hidden.clone(),
            limit,
            ..Self::new()
        }
    }

    /// A fork shares a prefix of immutable handles with its source. Without
    /// new handles the source is sufficient for decoding the eager model.
    pub(crate) fn same_encoding_extent(&self, source: &Self) -> bool {
        self.len() == source.len()
            && self.vars.len() == source.vars.len()
            && self.funs.len() == source.funs.len()
            && self.roms.len() == source.roms.len()
    }

    /// Opt in to constant-time symbol ordinals for repeated proof captures.
    /// Enabling indexes existing declarations once and tracks future ones;
    /// disabling drops the index. Off by default, including on encoding forks.
    pub fn set_proof_origin_index(&mut self, enabled: bool) {
        if !enabled {
            self.proof_ordinals = None;
        } else if self.proof_ordinals.is_none() {
            let mut index = Box::<DeclarationOrdinals>::default();
            for (id, name) in self.vars.iter().enumerate() {
                index.vars.record((name.clone().map(Cow::Owned), self.var_sort(id)));
            }
            for fun in &self.funs {
                index.funs.record(Cow::Owned(fun.clone()));
            }
            self.proof_ordinals = Some(index);
        }
    }

    /// Unique identifier of this term store, used to prevent cross-arena cache reuse.
    pub fn arena_id(&self) -> u64 {
        self.arena_id
    }

    // ------------------------------------------------------------------
    // Inspection

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Bounds the store: once it holds more than `limit` terms, rewrites that rebuild
    /// operands stop, so each further construction adds a bounded number of terms.
    pub fn set_limit(&mut self, limit: Option<usize>) {
        // A speculative scope can tighten, but never relax, an inherited limit.
        self.limit = match (self.log.active, self.limit) {
            (true, Some(outer)) => Some(outer.min(limit.unwrap_or(usize::MAX))),
            _ => limit,
        };
    }

    /// Whether the store exceeds its limit or the active rewrite was cancelled.
    pub fn over_limit(&self) -> bool {
        self.limit.is_some_and(|limit| self.nodes.len() > limit) || self.log.cancelled()
    }

    pub(crate) fn at_limit(&self) -> bool {
        self.limit.is_some_and(|limit| self.nodes.len() >= limit) || self.log.cancelled()
    }

    /// Apply the pass budget inside simplifying constructors as well as between
    /// traversal frames. The enclosing guard restores both limits on every exit.
    pub(crate) fn try_rewrite_bounded<T>(
        &mut self,
        ceiling: usize,
        stop: Option<&Arc<AtomicBool>>,
        build: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<T> {
        // Clamp against the caller's limit before entering the transaction,
        // whether it came from Config or an enclosing speculative rewrite.
        let ceiling = ceiling.min(self.limit.unwrap_or(usize::MAX));
        self.try_rewrite(|terms| {
            terms.limit = Some(ceiling);
            if let Some(flag) = stop {
                terms.log.stops.push(Arc::clone(flag));
            }
            if terms.over_limit() {
                return None;
            }
            build(terms)
        })
    }

    /// Build an optional rewrite without publishing intermediate term IDs.
    /// Even one simplifying constructor can intern multiple nodes. If it
    /// overshoots or the pass aborts, discard the entire unpublished suffix.
    pub(crate) fn try_rewrite<T>(&mut self, build: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.at_limit() {
            return None;
        }
        let mut guard = RewriteGuard {
            nested: std::mem::replace(&mut self.log.active, true),
            committed: false,
            writes: self.log.writes.len(),
            stops: self.log.stops.len(),
            limit: self.limit,
            nodes: self.len(),
            args: self.args.len(),
            consts: self.consts.len(),
            funs: self.funs.len(),
            roms: self.roms.len(),
            has_stores: self.has_stores,
            descent: self.descent,
            cut: self.cut,
            terms: self,
        };
        let result = build(guard.terms)?;
        if guard.terms.over_limit() {
            return None;
        }
        guard.committed = true;
        Some(result)
    }

    fn rollback_nodes(&mut self, start: usize, args_start: usize) {
        // Hash collisions are appended in insertion order. Remove in reverse
        // so no entry (including an interned constant) refers to a recycled ID.
        for i in (start..self.len()).rev() {
            let t = Term(i as u32);
            let key = Self::hash_key(&self.kind(t), self.eval_args(t));
            let slot = self.table.get_mut(&key).expect("interned suffix");
            match slot {
                Slot::One(id) => {
                    debug_assert_eq!(*id, t);
                    self.table.remove(&key);
                }
                Slot::Many(ids) => {
                    let last = ids.pop();
                    debug_assert_eq!(last, Some(t));
                    if ids.len() == 1 {
                        *slot = Slot::One(ids[0]);
                    }
                }
            }
            if self.sort(t).is_fp() {
                self.fp_domains.remove(&t);
            }
            // A new FP NaN witness is also a variable declaration.
            if let Kind::Var(id) = self.kind(t) {
                let name = self.vars.pop().expect("interned variable");
                debug_assert_eq!(self.vars.len(), id as usize);
                let sort = self.sort(t);
                if let Some(index) = &mut self.proof_ordinals {
                    index.vars.undo_record((name.map(Cow::Owned), sort));
                }
            }
        }
        self.args.truncate(args_start);
        self.nodes.truncate(start);
        self.domains.truncate(start);
    }

    /// Nested operand-rebuilding rewrites still allowed: none past the term limit.
    fn depth_left(&self) -> u32 {
        if self.over_limit() { 0 } else { REWRITE_DEPTH.saturating_sub(self.descent) }
    }

    pub fn kind(&self, t: Term) -> Kind {
        self.nodes[t.index()].kind
    }

    pub fn sort(&self, t: Term) -> Sort {
        self.nodes[t.index()].sort
    }

    /// Width of a bit-vector term (one for Booleans).
    pub fn width(&self, t: Term) -> u32 {
        self.sort(t).width()
    }

    /// Expression operands, excluding solver-private encoding choices.
    pub fn args(&self, t: Term) -> &[Term] {
        let args = self.eval_args(t);
        match self.kind(t) {
            Kind::Fp(FpOp::ToIeee) => &args[..1],
            _ => args,
        }
    }

    /// Full dependencies for interning, bit-blasting and concrete evaluation.
    pub(crate) fn eval_args(&self, t: Term) -> &[Term] {
        let n = &self.nodes[t.index()];
        &self.args[n.start as usize..(n.start + n.len) as usize]
    }

    pub(crate) fn word_fragment(&self, roots: &[Term]) -> bool {
        roots.iter().all(|t| matches!(self.nodes[t.index()].word, WordState::Ready))
    }

    /// Visit each distinct word input once, including private FP choices.
    /// A rejected product or cancellation need not walk the remaining cone.
    pub(crate) fn visit_word_inputs(
        &mut self,
        roots: &[Term],
        mut visit: impl FnMut(Term, Sort) -> Option<()>,
    ) -> Option<()> {
        if !self.word_fragment(roots) {
            return None;
        }
        let mut queue = WordQueue { nodes: &mut self.nodes, first: None, last: None };
        for &root in roots {
            queue.enqueue(root);
        }
        let mut current = queue.first;
        while let Some(t) = current {
            let node = queue.nodes[t.index()];
            if matches!(node.kind, Kind::Var(_)) {
                visit(t, node.sort)?;
            }
            for &child in &self.args[node.start as usize..(node.start + node.len) as usize] {
                queue.enqueue(child);
            }
            current = queue.next(t);
        }
        Some(())
    }

    pub fn arg(&self, t: Term, i: usize) -> Term {
        self.args(t)[i]
    }

    /// The value of a constant: a bit-vector, or the representation of a floating-point
    /// constant or rounding mode.
    pub fn bv_value(&self, t: Term) -> Option<&BvVal> {
        self.const_value_of(self.kind(t))
    }

    pub(crate) fn const_value(&self, t: Term) -> Option<&BvVal> {
        self.const_value_of(self.kind(t))
    }

    pub(crate) fn const_value_of(&self, kind: Kind) -> Option<&BvVal> {
        match kind {
            Kind::Const(i) => Some(&self.consts[i as usize]),
            _ => None,
        }
    }

    pub fn bool_value(&self, t: Term) -> Option<bool> {
        match self.kind(t) {
            Kind::Bool(b) => Some(b),
            _ => None,
        }
    }

    /// The known bits and unsigned interval of a term of at most 64 bits (or Boolean).
    pub fn domain(&self, t: Term) -> Option<&Domain> {
        let sort = self.sort(t);
        (sort.is_bool() || (sort.is_bv() && sort.width() <= 64)).then(|| &self.domains[t.index()])
    }

    pub(crate) fn raw_domain(&self, t: Term) -> Domain {
        self.domains[t.index()]
    }

    pub fn var_name(&self, t: Term) -> Option<&str> {
        match self.kind(t) {
            Kind::Var(i) => self.vars[i as usize].as_deref(),
            _ => None,
        }
    }

    // Kind::Var carries a fresh declaration ID. The existing interning
    // table recovers its node without a second sort or a lifetime DAG scan.
    fn var_sort(&self, id: usize) -> Sort {
        let var = self.find(Kind::Var(id as u32), &[]).expect("interned variable declaration");
        self.sort(var)
    }

    pub(crate) fn var_ordinal<'a, E>(
        &'a self,
        id: u32,
        fallback: &mut DeclarationOrdinals<'a>,
        charge: impl FnMut() -> Result<(), E>,
    ) -> Result<u32, E> {
        match &self.proof_ordinals {
            Some(index) => Ok(index.vars.occurrences[id as usize]),
            None => fallback
                .vars
                .scan(id as usize, charge, |i| (self.vars[i].as_deref().map(Cow::Borrowed), self.var_sort(i))),
        }
    }

    pub fn fun(&self, f: FunId) -> &FunDecl {
        &self.funs[f.0 as usize]
    }

    pub(crate) fn fun_ordinal<'a, E>(
        &'a self,
        f: FunId,
        fallback: &mut DeclarationOrdinals<'a>,
        charge: impl FnMut() -> Result<(), E>,
    ) -> Result<u32, E> {
        match &self.proof_ordinals {
            Some(index) => Ok(index.funs.occurrences[f.0 as usize]),
            None => fallback.funs.scan(f.0 as usize, charge, |i| Cow::Borrowed(&self.funs[i])),
        }
    }

    pub fn rom(&self, r: RomId) -> &RomTable {
        &self.roms[r.index()]
    }

    pub fn is_var(&self, t: Term) -> bool {
        matches!(self.kind(t), Kind::Var(_))
    }

    // ------------------------------------------------------------------
    // Interning

    fn hash_key(kind: &Kind, args: &[Term]) -> u64 {
        let mut h = Fx::default();
        kind.hash(&mut h);
        for a in args {
            h.write_u32(a.0);
        }
        h.finish()
    }

    /// The interned node `kind(args)`, if one exists (never creates it).
    pub(crate) fn find(&self, kind: Kind, args: &[Term]) -> Option<Term> {
        let candidates: &[Term] = match self.table.get(&Terms::hash_key(&kind, args))? {
            Slot::One(t) => std::slice::from_ref(t),
            Slot::Many(v) => v,
        };
        candidates.iter().copied().find(|&t| self.nodes[t.index()].kind == kind && self.eval_args(t) == args)
    }

    fn intern(&mut self, kind: Kind, sort: Sort, args: &[Term]) -> Term {
        let key = Terms::hash_key(&kind, args);
        if let Some(slot) = self.table.get(&key) {
            let candidates: &[Term] = match slot {
                Slot::One(t) => std::slice::from_ref(t),
                Slot::Many(v) => v,
            };
            for &t in candidates {
                let n = self.nodes[t.index()];
                if n.kind == kind && n.sort == sort && self.eval_args(t) == args {
                    return t;
                }
            }
        }
        let dom = self.compute_domain(kind, sort, args);
        // An operation whose abstraction admits one value is that constant.
        if !matches!(kind, Kind::Const(_) | Kind::Bool(_) | Kind::Var(_))
            && let Some(v) = dom.value()
        {
            match sort {
                Sort::Bool => return self.bool_val(v == 1),
                Sort::BitVec(w) if w <= 64 => return self.bv_u64(v, w),
                Sort::BitVec(_) | Sort::Array { .. } | Sort::Fp(_) | Sort::RoundingMode => {}
            }
        }
        let fp_domain = match sort {
            Sort::Fp(f) => Some(crate::fp::domain::node(self, kind, f, args)),
            Sort::Bool | Sort::BitVec(_) | Sort::Array { .. } | Sort::RoundingMode => None,
        };
        let id = Term(u32::try_from(self.nodes.len()).expect("term store exceeds 2^32 terms"));
        let start = u32::try_from(self.args.len()).expect("term argument arena exceeds 2^32 entries");
        self.args.extend_from_slice(args);
        let word = if crate::word_eval::supports(kind, sort, args.len()) && self.word_fragment(args) {
            WordState::Ready
        } else {
            WordState::Unsupported
        };
        self.nodes.push(Node { kind, sort, start, len: args.len() as u32, word });
        self.domains.push(dom);
        if let Some(d) = fp_domain {
            self.fp_domains.insert(id, d);
        }
        match self.table.get_mut(&key) {
            None => {
                self.table.insert(key, Slot::One(id));
            }
            Some(slot) => match slot {
                Slot::One(t) => *slot = Slot::Many(vec![*t, id]),
                Slot::Many(v) => v.push(id),
            },
        }
        id
    }

    fn compute_domain(&self, kind: Kind, sort: Sort, args: &[Term]) -> Domain {
        self.transfer_with(kind, sort, args, |a| self.domains[a.index()])
    }

    /// The abstraction of `t` computed from its operands' domains `dom` (for example
    /// domains that hold under some assertions).
    pub(crate) fn transfer(&self, t: Term, dom: impl Fn(Term) -> Domain) -> Domain {
        self.transfer_with(self.kind(t), self.sort(t), self.args(t), dom)
    }

    fn transfer_with(&self, kind: Kind, sort: Sort, args: &[Term], dom: impl Fn(Term) -> Domain) -> Domain {
        let width = match sort {
            Sort::Bool => 1,
            Sort::BitVec(w) if w <= 64 => w,
            Sort::BitVec(_) | Sort::Array { .. } | Sort::Fp(_) | Sort::RoundingMode => return Domain::top(64),
        };
        let d = |i: usize| dom(args[i]);
        let small = |i: usize| self.width(args[i]) <= 64;
        match kind {
            Kind::Bool(b) => Domain::boolean(Some(b)),
            Kind::Const(i) => Domain::constant(self.consts[i as usize].low_u64()).meet(Domain::top(width), width),
            Kind::BvNot => domain::not(&d(0), width),
            Kind::BvNeg => domain::neg(&d(0), width),
            Kind::BvAnd => domain::and(&d(0), &d(1), width),
            Kind::BvOr => domain::or(&d(0), &d(1), width),
            Kind::BvXor => domain::xor(&d(0), &d(1), width),
            Kind::BvAdd => domain::add(&d(0), &d(1), width),
            Kind::BvSub => domain::sub(&d(0), &d(1), width),
            Kind::BvMul => domain::mul(&d(0), &d(1), width),
            Kind::BvUdiv => domain::udiv(&d(0), &d(1), width),
            Kind::BvUrem => domain::urem(&d(0), &d(1), width),
            Kind::BvLshr => domain::lshr(&d(0), &d(1), width),
            Kind::Ite if sort.is_bv() || sort.is_bool() => domain::ite(&d(0), &d(1), &d(2), width),
            Kind::Extract { hi, lo } if small(0) => domain::extract(&d(0), hi, lo),
            Kind::Concat if small(0) && small(1) => domain::concat(&d(0), &d(1), self.width(args[1]), width),
            Kind::SignExt(k) if small(0) => domain::sign_extend(&d(0), width - k, width),
            Kind::RomRead { rom, bytes, endian } if small(0) => {
                self.rom_domain(rom, bytes, endian, &d(0), self.width(args[0]), width)
            }
            Kind::Extract { .. } | Kind::Concat | Kind::SignExt(_) | Kind::RomRead { .. } => Domain::top(width),
            Kind::Var(_)
            | Kind::Not
            | Kind::And
            | Kind::Or
            | Kind::Xor
            | Kind::Ite
            | Kind::Eq
            | Kind::BvSdiv
            | Kind::BvSrem
            | Kind::BvSmod
            | Kind::BvShl
            | Kind::BvAshr
            | Kind::BvRol
            | Kind::BvRor
            | Kind::BvUlt
            | Kind::BvSlt
            | Kind::Select
            | Kind::Store
            | Kind::ConstArray
            | Kind::RomArray { .. }
            | Kind::Apply(_)
            | Kind::Fp(_) => Domain::top(width),
        }
    }

    fn rom_domain(&self, rom: RomId, bytes: u32, endian: Endian, addr: &Domain, aw: u32, width: u32) -> Domain {
        let Some(addrs) = addr.values(aw, ROM_SCAN_LIMIT) else {
            return Domain::top(width);
        };
        let table = &self.roms[rom.index()];
        let mut acc: Option<Domain> = None;
        for a in addrs {
            let v = Domain::constant(table.read_u64(a, bytes, endian, aw)).meet(Domain::top(width), width);
            acc = Some(match acc {
                None => v,
                Some(d) => {
                    Domain { zeros: d.zeros & v.zeros, ones: d.ones & v.ones, lo: d.lo.min(v.lo), hi: d.hi.max(v.hi) }
                        .normalize(width)
                }
            });
        }
        acc.unwrap_or_else(|| Domain::top(width))
    }

    // ------------------------------------------------------------------
    // Leaves and declarations

    pub fn bool_val(&mut self, value: bool) -> Term {
        self.intern(Kind::Bool(value), Sort::Bool, &[])
    }

    pub fn tt(&mut self) -> Term {
        self.bool_val(true)
    }

    pub fn ff(&mut self) -> Term {
        self.bool_val(false)
    }

    pub fn bv(&mut self, value: BvVal) -> Term {
        let width = value.width();
        self.const_of(value, Sort::BitVec(width))
    }

    /// The constant of `sort` represented by `value`.
    fn const_of(&mut self, value: BvVal, sort: Sort) -> Term {
        let next = self.consts.len() as u32;
        let id = *self.const_ids.entry(value.clone()).or_insert(next);
        if id == next {
            self.consts.push(value);
        }
        self.intern(Kind::Const(id), sort, &[])
    }

    pub fn bv_u64(&mut self, value: u64, width: u32) -> Term {
        self.bv(BvVal::from_u64(value, width))
    }

    pub fn bv_zero(&mut self, width: u32) -> Term {
        self.bv(BvVal::zero(width))
    }

    pub fn bv_ones(&mut self, width: u32) -> Term {
        self.bv(BvVal::ones(width))
    }

    /// A fresh constant of `sort` (each call is a distinct symbol, whatever its name).
    pub fn declare(&mut self, name: &str, sort: Sort) -> Term {
        self.variable(Some(name), sort)
    }

    /// Private scalar, used only inside the solver, never a model input.
    pub(crate) fn auxiliary(&mut self, sort: Sort) -> Term {
        debug_assert!(!sort.is_array());
        self.variable(None, sort)
    }

    /// Called only during search, outside speculative rewrite scopes. A
    /// witness is never returned to the caller or shared by different pairs.
    pub(crate) fn online_witness(&mut self, equality: Term, width: u32) -> Term {
        debug_assert!(!self.log.active);
        if let Some(&k) = self.online_witnesses.get(&equality) {
            return k;
        }
        let k = self.auxiliary(Sort::BitVec(width));
        self.online_witnesses.insert(equality, k);
        k
    }

    fn variable(&mut self, name: Option<&str>, sort: Sort) -> Term {
        match sort {
            Sort::BitVec(w) | Sort::Array { value: w, .. } => assert!((1..=MAX_WIDTH).contains(&w), "width {w}"),
            Sort::Fp(f) => assert_eq!(Format::new(f.eb, f.sb), Some(f), "floating-point format {f:?}"),
            Sort::Bool | Sort::RoundingMode => {}
        }
        if let Sort::Array { index, .. } = sort {
            assert!((1..=64).contains(&index), "array index width {index} outside 1..=64");
        }
        let id = self.vars.len() as u32;
        if let Some(index) = &mut self.proof_ordinals {
            index.vars.record((name.map(|n| Cow::Owned(n.to_owned())), sort));
        }
        self.vars.push(name.map(str::to_owned));
        self.intern(Kind::Var(id), sort, &[])
    }

    pub fn declare_bool(&mut self, name: &str) -> Term {
        self.declare(name, Sort::Bool)
    }

    pub fn declare_bv(&mut self, name: &str, width: u32) -> Term {
        self.declare(name, Sort::BitVec(width))
    }

    pub fn declare_array(&mut self, name: &str, index: u32, value: u32) -> Term {
        self.declare(name, Sort::Array { index, value })
    }

    /// An uninterpreted function with at least one Bool or bit-vector argument.
    pub fn declare_fun(&mut self, name: &str, domain: &[Sort], range: Sort) -> FunId {
        assert!(!domain.is_empty(), "nullary functions are constants: use `declare`");
        assert!(domain.iter().chain([&range]).all(|s| !s.is_array()), "function sorts must be Bool or BitVec");
        let id = FunId(self.funs.len() as u32);
        let fun = FunDecl { name: name.to_owned(), domain: domain.to_vec(), range };
        if let Some(index) = &mut self.proof_ordinals {
            index.funs.record(Cow::Owned(fun.clone()));
        }
        self.funs.push(fun);
        id
    }

    /// `f(args)`. Floating-point arguments are canonicalized, so every NaN is one
    /// argument value.
    pub fn apply(&mut self, f: FunId, args: &[Term]) -> Term {
        let decl = self.fun(f);
        assert_eq!(decl.domain.len(), args.len(), "arity of {}", decl.name);
        for (s, &a) in decl.domain.iter().zip(args) {
            assert_eq!(*s, self.sort(a), "argument sort of {}", decl.name);
        }
        let range = decl.range;
        let args: Vec<Term> = args.iter().map(|&a| if self.sort(a).is_fp() { self.fp_canon(a) } else { a }).collect();
        self.intern(Kind::Apply(f), range, &args)
    }

    pub fn add_rom(&mut self, table: RomTable) -> RomId {
        let id = RomId(self.roms.len() as u32);
        self.roms.push(table);
        id
    }

    // ------------------------------------------------------------------
    // Boolean structure

    fn expect_bool(&self, t: Term) {
        assert!(self.sort(t).is_bool(), "expected a Bool term, got {:?}", self.sort(t));
    }

    fn expect_bv(&self, t: Term) -> u32 {
        match self.sort(t) {
            Sort::BitVec(w) => w,
            other => panic!("expected a bit-vector term, got {other:?}"),
        }
    }

    fn expect_same_bv(&self, a: Term, b: Term) -> u32 {
        let w = self.expect_bv(a);
        assert_eq!(w, self.expect_bv(b), "bit-vector widths differ");
        w
    }

    pub fn not(&mut self, a: Term) -> Term {
        self.expect_bool(a);
        match self.kind(a) {
            Kind::Bool(b) => self.bool_val(!b),
            Kind::Not => self.arg(a, 0),
            _ => self.intern(Kind::Not, Sort::Bool, &[a]),
        }
    }

    /// The literal's atom and polarity: `not x` is `(x, false)`.
    pub(crate) fn polarity(&self, t: Term) -> (Term, bool) {
        if self.kind(t) == Kind::Not { (self.arg(t, 0), false) } else { (t, true) }
    }

    fn nary(&mut self, conjunction: bool, items: &[Term]) -> Term {
        let (kind, unit, zero) = if conjunction { (Kind::And, true, false) } else { (Kind::Or, false, true) };
        let mut flat = Vec::with_capacity(items.len());
        let mut stack: Vec<Term> = items.iter().rev().copied().collect();
        while let Some(t) = stack.pop() {
            self.expect_bool(t);
            match self.kind(t) {
                Kind::Bool(b) if b == unit => {}
                Kind::Bool(_) => return self.bool_val(zero),
                // Merging only short nested runs keeps a conjunction built one operand at
                // a time linear in size (rather than one flattened copy per prefix).
                k if k == kind && self.args(t).len() <= FLATTEN_ARGS => {
                    stack.extend(self.args(t).iter().rev().copied())
                }
                _ => flat.push(t),
            }
        }
        flat.sort_unstable();
        flat.dedup();
        // Operands already among the (sorted) operands of the largest retained run add
        // nothing, as full flattening would have merged them.
        if let Some(&run) = flat.iter().filter(|&&t| self.kind(t) == kind).max_by_key(|&&t| self.args(t).len()) {
            let inner = self.args(run);
            flat.retain(|&t| t == run || inner.binary_search(&t).is_err());
        }
        // `x` and `not x` together decide the result.
        for &t in &flat {
            let (atom, positive) = self.polarity(t);
            if !positive && flat.binary_search(&atom).is_ok() {
                return self.bool_val(zero);
            }
        }
        match flat.len() {
            0 => self.bool_val(unit),
            1 => flat[0],
            _ => self.intern(kind, Sort::Bool, &flat),
        }
    }

    pub fn and(&mut self, items: &[Term]) -> Term {
        self.nary(true, items)
    }

    pub fn or(&mut self, items: &[Term]) -> Term {
        self.nary(false, items)
    }

    pub fn and2(&mut self, a: Term, b: Term) -> Term {
        self.nary(true, &[a, b])
    }

    pub fn or2(&mut self, a: Term, b: Term) -> Term {
        self.nary(false, &[a, b])
    }

    pub fn implies(&mut self, a: Term, b: Term) -> Term {
        let na = self.not(a);
        self.or2(na, b)
    }

    pub fn xor(&mut self, a: Term, b: Term) -> Term {
        self.expect_bool(a);
        self.expect_bool(b);
        let (a, pa) = self.polarity(a);
        let (b, pb) = self.polarity(b);
        let flip = pa != pb;
        let core = match (self.kind(a), self.kind(b)) {
            (Kind::Bool(x), Kind::Bool(y)) => self.bool_val(x != y),
            (Kind::Bool(false), _) => b,
            (_, Kind::Bool(false)) => a,
            (Kind::Bool(true), _) => self.not(b),
            (_, Kind::Bool(true)) => self.not(a),
            _ if a == b => self.ff(),
            _ => {
                let (x, y) = if a <= b { (a, b) } else { (b, a) };
                self.intern(Kind::Xor, Sort::Bool, &[x, y])
            }
        };
        if flip { self.not(core) } else { core }
    }

    /// `if c then t else e` over any sort.
    pub fn ite(&mut self, c: Term, t: Term, e: Term) -> Term {
        self.expect_bool(c);
        let sort = self.sort(t);
        assert_eq!(sort, self.sort(e), "ite branch sorts differ");
        if let Some(b) = self.bool_value(c) {
            return if b { t } else { e };
        }
        if t == e {
            return t;
        }
        if self.kind(c) == Kind::Not {
            let c = self.arg(c, 0);
            return self.ite(c, e, t);
        }
        if sort.is_bool() {
            return match (self.bool_value(t), self.bool_value(e)) {
                (Some(true), Some(false)) => c,
                (Some(false), Some(true)) => self.not(c),
                (Some(true), None) => self.or2(c, e),
                (Some(false), None) => {
                    let nc = self.not(c);
                    self.and2(nc, e)
                }
                (None, Some(true)) => {
                    let nc = self.not(c);
                    self.or2(nc, t)
                }
                (None, Some(false)) => self.and2(c, t),
                _ if c == t => self.or2(c, e),
                _ if c == e => self.and2(c, t),
                _ => self.intern(Kind::Ite, sort, &[c, t, e]),
            };
        }
        // ite(c, ite(c, a, b), d) = ite(c, a, d) and ite(c, a, ite(c, b, d)) = ite(c, a, d).
        if self.kind(t) == Kind::Ite && self.arg(t, 0) == c {
            let t = self.arg(t, 1);
            return self.ite(c, t, e);
        }
        if self.kind(e) == Kind::Ite && self.arg(e, 0) == c {
            let e = self.arg(e, 2);
            return self.ite(c, t, e);
        }
        if sort.is_bv()
            && self.depth_left() > 0
            && let Some(factored) = self.factor_ite(c, t, e)
        {
            return factored;
        }
        self.intern(Kind::Ite, sort, &[c, t, e])
    }

    /// `if c then t else e` with trivial simplifications only (no `factor_ite`),
    /// interning at most one node.
    pub(crate) fn ite_direct(&mut self, c: Term, t: Term, e: Term) -> Term {
        self.expect_bool(c);
        let sort = self.sort(t);
        assert_eq!(sort, self.sort(e), "ite branch sorts differ");
        if let Some(b) = self.bool_value(c) {
            return if b { t } else { e };
        }
        if t == e {
            return t;
        }
        let (c, t, e) = if self.kind(c) == Kind::Not { (self.arg(c, 0), e, t) } else { (c, t, e) };
        self.intern(Kind::Ite, sort, &[c, t, e])
    }

    /// Pull a shared base outside the branches, treating a bare base as offset zero.
    /// Inner ites have already been factored by their own constructors.
    fn factor_ite(&mut self, c: Term, t: Term, e: Term) -> Option<Term> {
        // Constant ORs of a cleared suffix are already split by bitwise_split.
        // Keep their shared high part outside the conditional too.
        if self.kind(t) == Kind::Concat && self.kind(e) == Kind::Concat && self.arg(t, 0) == self.arg(e, 0) {
            let (high, low_t, low_e) = (self.arg(t, 0), self.arg(t, 1), self.arg(e, 1));
            if let Some(leaves) = self.const_tree_leaves(low_t, LIFT_LEAVES - 1)
                && self.const_tree_leaves(low_e, LIFT_LEAVES - leaves).is_some()
            {
                let low = self.ite(c, low_t, low_e);
                return Some(self.concat(high, low));
            }
        }
        for (lhs, rhs) in [(t, e), (e, t)] {
            let kind = self.kind(lhs);
            let Some((base, offset, leaves)) = self.delta_operands(lhs, LIFT_LEAVES - 1) else { continue };
            let other = if rhs == base {
                self.bv_zero(self.width(base))
            } else if self.kind(rhs) == kind {
                let Some((x, k, _)) = self.delta_operands(rhs, LIFT_LEAVES - leaves) else { continue };
                if x != base {
                    continue;
                }
                k
            } else {
                continue;
            };
            let (then, else_) = if lhs == t { (offset, other) } else { (other, offset) };
            self.descent += 1;
            let mut delta = self.ite(c, then, else_);
            let mut base = base;
            // Consecutive conditional updates can accumulate in the same delta,
            // but never form more than LIFT_LEAVES combinations.
            if self.kind(base) == kind
                && let Some((x, previous, _)) = self.delta_operands(base, LIFT_LEAVES)
            {
                let combined = if kind == Kind::BvAdd {
                    self.fold2(previous, delta, BvVal::add)
                } else {
                    self.fold2(previous, delta, BvVal::or)
                };
                if let Some(k) = combined {
                    base = x;
                    delta = k;
                }
            }
            let result = if kind == Kind::BvAdd { self.bvadd(base, delta) } else { self.bvor(base, delta) };
            self.descent -= 1;
            return Some(result);
        }
        None
    }

    /// A sum or OR of a symbolic base and a bounded constant-leaf delta.
    fn delta_operands(&self, t: Term, limit: usize) -> Option<(Term, Term, usize)> {
        if !matches!(self.kind(t), Kind::BvAdd | Kind::BvOr) {
            return None;
        }
        let (a, b) = (self.arg(t, 0), self.arg(t, 1));
        for (base, delta) in [(a, b), (b, a)] {
            if let Some(leaves) = self.const_tree_leaves(delta, limit) {
                return Some((base, delta, leaves));
            }
        }
        None
    }

    /// Equality over any sort (`iff` on Booleans).
    pub fn eq(&mut self, a: Term, b: Term) -> Term {
        let sort = self.sort(a);
        assert_eq!(sort, self.sort(b), "equality operand sorts differ");
        if a == b {
            return self.tt();
        }
        match sort {
            Sort::Bool => {
                let x = self.xor(a, b);
                self.not(x)
            }
            Sort::BitVec(w) => self.bv_eq(a, b, w),
            Sort::Fp(f) if self.const_value(a).is_some() && self.const_value(b).is_some() => {
                let same = crate::fp::soft::same(
                    f,
                    self.const_value(a).expect("constant"),
                    self.const_value(b).expect("constant"),
                );
                self.bool_val(same)
            }
            Sort::RoundingMode if self.const_value(a).is_some() && self.const_value(b).is_some() => {
                let same = self.const_value(a) == self.const_value(b);
                self.bool_val(same)
            }
            Sort::Array { .. } | Sort::Fp(_) | Sort::RoundingMode => {
                let (x, y) = if a <= b { (a, b) } else { (b, a) };
                self.intern(Kind::Eq, Sort::Bool, &[x, y])
            }
        }
    }

    /// `a = b` for operands that are already blasted: bit-vector equalities fold when
    /// constants, constant trees or domains decide them, but chains are not peeled and
    /// concatenations not split, so each costs constant work however deep its operands.
    pub(crate) fn eq_plain(&mut self, a: Term, b: Term) -> Term {
        let Sort::BitVec(w) = self.sort(a) else { return self.eq(a, b) };
        assert_eq!(self.sort(b), Sort::BitVec(w), "equality operand sorts differ");
        if a == b {
            return self.tt();
        }
        if let Some(t) = self.bv_eq_decided(a, b, w) {
            return t;
        }
        let (a, b) = if self.bv_value(a).is_some() { (b, a) } else { (a, b) };
        let (x, y) = if a <= b || self.bv_value(b).is_some() { (a, b) } else { (b, a) };
        self.intern(Kind::Eq, Sort::Bool, &[x, y])
    }

    /// `a == b` when constants, constant trees or domains decide it.
    fn bv_eq_decided(&mut self, a: Term, b: Term, w: u32) -> Option<Term> {
        if let (Some(x), Some(y)) = (self.bv_value(a), self.bv_value(b)) {
            let r = x == y;
            return Some(self.bool_val(r));
        }
        if let Some(t) = self.lift2(a, b, &|s, x, y| s.bool_val(x == y)) {
            return Some(t);
        }
        if w <= 64
            && let Some(r) = domain::eq(&self.domains[a.index()], &self.domains[b.index()])
        {
            return Some(self.bool_val(r));
        }
        None
    }

    /// How `a == bit` splits for a one-bit `a` built by not, negation, a constant xor or
    /// add, and, or or; `None` for any other term.
    fn bit_eq_parts(&self, a: Term, bit: bool) -> Option<BitEq> {
        if self.width(a) != 1 {
            return None;
        }
        let x = || self.arg(a, 0);
        match self.kind(a) {
            Kind::BvNot => Some(BitEq::Same((x(), !bit))),
            Kind::BvNeg => Some(BitEq::Same((x(), bit))),
            Kind::BvAdd | Kind::BvXor => self.bv_value(self.arg(a, 1)).map(|k| BitEq::Same((x(), bit ^ k.is_one()))),
            Kind::BvAnd | Kind::BvOr => {
                let parts = ((x(), bit), (self.arg(a, 1), bit));
                Some(if (self.kind(a) == Kind::BvAnd) == bit { BitEq::And(parts) } else { BitEq::Or(parts) })
            }
            _ => None,
        }
    }

    /// `a == bit` for a one-bit `a`, as Boolean structure through the terms
    /// [`Terms::bit_eq_parts`] splits: once per shared node, without recursion.
    fn bit_eq(&mut self, root: Term, root_bit: bool) -> Term {
        let mut stack = vec![(root, root_bit, false)];
        while let Some((a, bit, expanded)) = stack.pop() {
            if self.over_limit() {
                // Past the term limit the tree stays one equality.
                let constant = self.bv(BvVal::from_bool(root_bit));
                return self.intern(Kind::Eq, Sort::Bool, &[root, constant]);
            }
            if self.bit_eqs.contains_key(&(a, bit)) {
                continue;
            }
            let constant = self.bv(BvVal::from_bool(bit));
            if !expanded && let Some(t) = self.bv_eq_decided(a, constant, 1) {
                self.log.insert(&mut self.bit_eqs, (a, bit), t, CacheWrite::BitEq);
                continue;
            }
            let t = match self.bit_eq_parts(a, bit) {
                None => self.bv_eq(a, constant, 1),
                Some(parts) if !expanded => {
                    stack.push((a, bit, true));
                    stack.extend(parts.operands().map(|(t, b)| (t, b, false)));
                    continue;
                }
                Some(BitEq::Same(x)) => self.bit_eqs[&x],
                Some(BitEq::And((x, y))) => {
                    let (ex, ey) = (self.bit_eqs[&x], self.bit_eqs[&y]);
                    self.and2(ex, ey)
                }
                Some(BitEq::Or((x, y))) => {
                    let (ex, ey) = (self.bit_eqs[&x], self.bit_eqs[&y]);
                    self.or2(ex, ey)
                }
            };
            self.log.insert(&mut self.bit_eqs, (a, bit), t, CacheWrite::BitEq);
        }
        self.bit_eqs[&(root, root_bit)]
    }

    fn bv_eq(&mut self, a: Term, b: Term, w: u32) -> Term {
        // Constants go second.
        let (mut a, mut b) = if self.bv_value(a).is_some() { (b, a) } else { (a, b) };
        // Peeling a complement, negation or constant offset off `a = c` loops: chains of
        // them can be long.
        loop {
            if let Some(t) = self.bv_eq_decided(a, b, w) {
                return t;
            }
            let Some(c) = self.bv_value(b).cloned() else { break };
            if self.depth_left() > 0
                && let Some(borrow) = self.wide_borrow(a)
            {
                return if c.is_one() { borrow } else { self.not(borrow) };
            }
            // One-bit trees become Boolean ones (so their conjuncts are seen as such,
            // e.g. as definitions), unless the store is over its limit.
            if !self.over_limit() && self.bit_eq_parts(a, c.is_one()).is_some() {
                return self.bit_eq(a, c.is_one());
            }
            let peeled = match self.kind(a) {
                _ if self.over_limit() => None,
                Kind::BvNot => Some(c.not()),
                Kind::BvNeg => Some(c.neg()),
                Kind::BvAdd | Kind::BvXor => {
                    self.bv_value(self.arg(a, 1)).map(|k| if self.kind(a) == Kind::BvAdd { c.sub(k) } else { c.xor(k) })
                }
                _ => None,
            };
            if let Some(target) = peeled {
                a = self.arg(a, 0);
                b = self.bv(target);
                continue;
            }
            if self.kind(a) == Kind::Concat && self.depth_left() == 0 {
                self.cut = true;
            } else if self.kind(a) == Kind::Concat {
                let (hi, lo) = (self.arg(a, 0), self.arg(a, 1));
                let lw = self.width(lo);
                let (ch, cl) = (c.extract(w - 1, lw), c.extract(lw - 1, 0));
                let (ch, cl) = (self.bv(ch), self.bv(cl));
                self.descent += 1;
                let eh = self.bv_eq(hi, ch, w - lw);
                let el = self.bv_eq(lo, cl, lw);
                self.descent -= 1;
                return self.and2(eh, el);
            }
            break;
        }
        let split = self.kind(a) == Kind::Concat
            && self.kind(b) == Kind::Concat
            && self.width(self.arg(a, 1)) == self.width(self.arg(b, 1));
        if split && self.depth_left() == 0 {
            self.cut = true;
        } else if split {
            let (ah, al, bh, bl) = (self.arg(a, 0), self.arg(a, 1), self.arg(b, 0), self.arg(b, 1));
            self.descent += 1;
            let eh = self.eq(ah, bh);
            let el = self.eq(al, bl);
            self.descent -= 1;
            return self.and2(eh, el);
        }
        if self.depth_left() > 0 {
            for (start, sum) in [(a, b), (b, a)] {
                if let Some((delta, spent)) = self.guarded_sum(start, sum) {
                    self.descent += 1;
                    let eq = self.eq(delta, spent);
                    self.descent -= 1;
                    return eq;
                }
            }
        }
        let (x, y) = if a <= b || self.bv_value(b).is_some() { (a, b) } else { (b, a) };
        self.intern(Kind::Eq, Sort::Bool, &[x, y])
    }

    fn zero_extension_input(&self, t: Term) -> Option<Term> {
        (self.kind(t) == Kind::Concat && self.bv_value(self.arg(t, 0)).is_some_and(BvVal::is_zero))
            .then(|| self.arg(t, 1))
    }

    /// `zext(initial) = zext(residual) + delta` can compare `delta` with just the
    /// amounts selected by a bounded chain of non-wrapping subtractions.
    fn guarded_sum(&mut self, start: Term, sum: Term) -> Option<(Term, Term)> {
        if self.kind(sum) != Kind::BvAdd {
            return None;
        }
        let w = self.width(start);
        let start = self.zero_extension_input(start)?;
        let narrow = self.width(start);
        for (residual, delta) in [(self.arg(sum, 0), self.arg(sum, 1)), (self.arg(sum, 1), self.arg(sum, 0))] {
            let Some(mut current) = self.zero_extension_input(residual) else { continue };
            const MAX_SUBTRACTIONS: usize = LIFT_LEAVES.ilog2() as usize;
            let mut steps = [(start, start); MAX_SUBTRACTIONS];
            let mut n = 0;
            while current != start && self.kind(current) == Kind::Ite && n < steps.len() {
                let [borrow, keep, sub] = [self.arg(current, 0), self.arg(current, 1), self.arg(current, 2)];
                if self.kind(sub) != Kind::BvSub || self.arg(sub, 0) != keep {
                    break;
                }
                let amount = self.arg(sub, 1);
                if self.kind(borrow) != Kind::BvUlt || self.args(borrow) != [keep, amount] {
                    break;
                }
                steps[n] = (borrow, amount);
                n += 1;
                current = keep;
            }
            if current == start && n != 0 {
                let zero = self.bv_zero(w);
                let mut spent = zero;
                for &(borrow, amount) in &steps[..n] {
                    if self.over_limit() {
                        return None;
                    }
                    let amount = self.zext(amount, w - narrow);
                    let used = self.ite(borrow, zero, amount);
                    spent = self.bvadd(spent, used);
                }
                return Some((delta, spent));
            }
        }
        None
    }

    /// The top bit of a difference of two zero-extended operands is their borrow.
    fn wide_borrow(&mut self, bit: Term) -> Option<Term> {
        let Kind::Extract { hi, lo } = self.kind(bit) else { return None };
        let diff = self.arg(bit, 0);
        let w = self.width(diff);
        if w < 2 || hi != lo || hi != w - 1 || self.kind(diff) != Kind::BvSub {
            return None;
        }
        let (x, y) = (self.arg(diff, 0), self.arg(diff, 1));
        self.zero_extension_input(x)?;
        self.zero_extension_input(y)?;
        let (x, y) = (self.extract(x, w - 2, 0), self.extract(y, w - 2, 0));
        Some(self.bvult(x, y))
    }

    /// Pairwise distinctness.
    pub fn distinct(&mut self, items: &[Term]) -> Term {
        let mut parts = Vec::new();
        for (i, &a) in items.iter().enumerate() {
            for &b in &items[i + 1..] {
                let e = self.eq(a, b);
                parts.push(self.not(e));
            }
        }
        self.and(&parts)
    }

    // ------------------------------------------------------------------
    // Bit-vector arithmetic and logic

    fn konst(&self, t: Term) -> Option<BvVal> {
        self.bv_value(t).cloned()
    }

    fn fold2(&mut self, a: Term, b: Term, f: impl Fn(&BvVal, &BvVal) -> BvVal) -> Option<Term> {
        if let (Some(x), Some(y)) = (self.bv_value(a), self.bv_value(b)) {
            let v = f(x, y);
            return Some(self.bv(v));
        }
        self.lift2(a, b, &|s, x, y| s.bv(f(x, y)))
    }

    /// Leaves of `t` as an ite tree over bit-vector constants (a constant is one leaf),
    /// if there are at most `limit`.
    fn const_tree_leaves(&self, t: Term, limit: usize) -> Option<usize> {
        if limit == 0 {
            return None;
        }
        if self.bv_value(t).is_some() {
            return Some(1);
        }
        if self.kind(t) != Kind::Ite || limit < 2 {
            return None;
        }
        let then = self.const_tree_leaves(self.arg(t, 1), limit - 1)?;
        let other = self.const_tree_leaves(self.arg(t, 2), limit - then)?;
        Some(then + other)
    }

    /// `f` applied leaf by leaf to operands that are constants or ite trees of constants,
    /// at least one a tree: the ite tree of the results. Folds per branch what folds on
    /// each branch alone, e.g. `ite(c, 5, 7) * ite(c, 9, 11)` to `ite(c, 45, 77)`.
    fn lift2(&mut self, a: Term, b: Term, f: &dyn Fn(&mut Terms, &BvVal, &BvVal) -> Term) -> Option<Term> {
        if self.over_limit() || (self.kind(a) != Kind::Ite && self.kind(b) != Kind::Ite) {
            return None;
        }
        let leaves = self.const_tree_leaves(a, LIFT_LEAVES)?;
        self.const_tree_leaves(b, LIFT_LEAVES / leaves)?;
        Some(self.lift2_tree(a, b, f))
    }

    fn lift2_tree(&mut self, a: Term, b: Term, f: &dyn Fn(&mut Terms, &BvVal, &BvVal) -> Term) -> Term {
        if let (Some(x), Some(y)) = (self.bv_value(a), self.bv_value(b)) {
            let (x, y) = (x.clone(), y.clone());
            return f(self, &x, &y);
        }
        let c = if self.kind(a) == Kind::Ite { self.arg(a, 0) } else { self.arg(b, 0) };
        let (a_then, a_else) = self.cofactors(a, c);
        let (b_then, b_else) = self.cofactors(b, c);
        let then = self.lift2_tree(a_then, b_then, f);
        let other = self.lift2_tree(a_else, b_else, f);
        self.ite(c, then, other)
    }

    /// `t` when `c` holds and when it does not, as far as `t` branches on `c` itself.
    fn cofactors(&self, t: Term, c: Term) -> (Term, Term) {
        if self.kind(t) == Kind::Ite && self.arg(t, 0) == c { (self.arg(t, 1), self.arg(t, 2)) } else { (t, t) }
    }

    /// `f` applied to each leaf of an ite tree of constants (see [`Terms::lift2`]).
    fn lift1(&mut self, a: Term, f: &dyn Fn(&mut Terms, &BvVal) -> Term) -> Option<Term> {
        if self.kind(a) != Kind::Ite || self.over_limit() {
            return None;
        }
        self.const_tree_leaves(a, LIFT_LEAVES)?;
        Some(self.lift1_tree(a, f))
    }

    fn lift1_tree(&mut self, a: Term, f: &dyn Fn(&mut Terms, &BvVal) -> Term) -> Term {
        if let Some(x) = self.bv_value(a) {
            let x = x.clone();
            return f(self, &x);
        }
        let (c, t, e) = (self.arg(a, 0), self.arg(a, 1), self.arg(a, 2));
        let then = self.lift1_tree(t, f);
        let other = self.lift1_tree(e, f);
        self.ite(c, then, other)
    }

    /// Commutative operands: constants second, otherwise by id.
    fn order(&self, a: Term, b: Term) -> (Term, Term) {
        match (self.bv_value(a).is_some(), self.bv_value(b).is_some()) {
            (true, false) => (b, a),
            (false, true) => (a, b),
            _ if a <= b => (a, b),
            _ => (b, a),
        }
    }

    pub fn bvnot(&mut self, a: Term) -> Term {
        let w = self.expect_bv(a);
        if let Some(v) = self.konst(a) {
            return self.bv(v.not());
        }
        if let Some(t) = self.lift1(a, &|s, x| s.bv(x.not())) {
            return t;
        }
        if self.kind(a) == Kind::BvNot {
            return self.arg(a, 0);
        }
        self.intern(Kind::BvNot, Sort::BitVec(w), &[a])
    }

    pub fn bvneg(&mut self, a: Term) -> Term {
        let w = self.expect_bv(a);
        if let Some(v) = self.konst(a) {
            return self.bv(v.neg());
        }
        if let Some(t) = self.lift1(a, &|s, x| s.bv(x.neg())) {
            return t;
        }
        if self.kind(a) == Kind::BvNeg {
            return self.arg(a, 0);
        }
        self.intern(Kind::BvNeg, Sort::BitVec(w), &[a])
    }

    fn is_complement(&self, a: Term, b: Term) -> bool {
        (self.kind(a) == Kind::BvNot && self.arg(a, 0) == b) || (self.kind(b) == Kind::BvNot && self.arg(b, 0) == a)
    }

    pub fn bvand(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_same_bv(a, b);
        if let Some(t) = self.fold2(a, b, BvVal::and) {
            return t;
        }
        let (a, b) = self.order(a, b);
        if a == b {
            return a;
        }
        if self.is_complement(a, b) {
            return self.bv_zero(w);
        }
        if let Some(c) = self.konst(b) {
            if c.is_zero() {
                return b;
            }
            if c.is_ones() {
                return a;
            }
            // Known bits of `a` already decide the mask.
            if w <= 64 {
                let d = self.domains[a.index()];
                if c.low_u64() & !d.zeros & mask64(w) == !d.zeros & mask64(w) {
                    return a;
                }
            }
        }
        if w > 1
            && let Some(t) = self.bitwise_split(Kind::BvAnd, a, b, w)
        {
            return t;
        }
        self.intern(Kind::BvAnd, Sort::BitVec(w), &[a, b])
    }

    pub fn bvor(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_same_bv(a, b);
        if let Some(t) = self.fold2(a, b, BvVal::or) {
            return t;
        }
        let (a, b) = self.order(a, b);
        if a == b {
            return a;
        }
        if self.is_complement(a, b) {
            return self.bv_ones(w);
        }
        if let Some(c) = self.konst(b) {
            if c.is_zero() {
                return a;
            }
            if c.is_ones() {
                return b;
            }
        }
        if w > 1
            && let Some(t) = self.bitwise_split(Kind::BvOr, a, b, w)
        {
            return t;
        }
        self.intern(Kind::BvOr, Sort::BitVec(w), &[a, b])
    }

    pub fn bvxor(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_same_bv(a, b);
        if let Some(t) = self.fold2(a, b, BvVal::xor) {
            return t;
        }
        let (a, b) = self.order(a, b);
        if a == b {
            return self.bv_zero(w);
        }
        if let Some(c) = self.konst(b) {
            if c.is_zero() {
                return a;
            }
            if c.is_ones() {
                return self.bvnot(a);
            }
        }
        self.intern(Kind::BvXor, Sort::BitVec(w), &[a, b])
    }

    /// `op(concat(h, l), c)` with a constant `c` splits into the two halves, so masks
    /// that keep or clear whole halves vanish (down to `REWRITE_DEPTH` nested halves).
    fn bitwise_split(&mut self, kind: Kind, a: Term, b: Term, w: u32) -> Option<Term> {
        if self.kind(a) != Kind::Concat {
            return None;
        }
        let c = self.konst(b)?;
        if self.depth_left() == 0 {
            self.cut = true;
            return None;
        }
        let (hi, lo) = (self.arg(a, 0), self.arg(a, 1));
        let lw = self.width(lo);
        let (ch, cl) = (self.bv(c.extract(w - 1, lw)), self.bv(c.extract(lw - 1, 0)));
        self.descent += 1;
        let (h, l) = match kind {
            Kind::BvAnd => (self.bvand(hi, ch), self.bvand(lo, cl)),
            _ => (self.bvor(hi, ch), self.bvor(lo, cl)),
        };
        self.descent -= 1;
        Some(self.concat(h, l))
    }

    pub fn bvadd(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_same_bv(a, b);
        if let Some(t) = self.fold2(a, b, BvVal::add) {
            return t;
        }
        let (a, b) = self.order(a, b);
        if let Some(c) = self.konst(b) {
            if c.is_zero() {
                return a;
            }
            // (x + c1) + c2 = x + (c1 + c2).
            if self.kind(a) == Kind::BvAdd
                && let Some(c1) = self.konst(self.arg(a, 1))
            {
                let x = self.arg(a, 0);
                let sum = self.bv(c1.add(&c));
                return self.bvadd(x, sum);
            }
        }
        if self.kind(b) == Kind::BvNeg && self.arg(b, 0) == a || self.kind(a) == Kind::BvNeg && self.arg(a, 0) == b {
            return self.bv_zero(w);
        }
        self.intern(Kind::BvAdd, Sort::BitVec(w), &[a, b])
    }

    pub fn bvsub(&mut self, a: Term, b: Term) -> Term {
        let mut visits = ADD_VISITS;
        self.bvsub_bounded(a, b, &mut visits)
    }

    fn bvsub_bounded(&mut self, a: Term, b: Term, visits: &mut usize) -> Term {
        let w = self.expect_same_bv(a, b);
        if let Some(t) = self.fold2(a, b, BvVal::sub) {
            return t;
        }
        if a == b {
            return self.bv_zero(w);
        }
        if let Some(c) = self.konst(b) {
            let neg = self.bv(c.neg());
            return self.bvadd(a, neg);
        }
        // A binary tree with LIFT_LEAVES leaves has 2 * LIFT_LEAVES - 1 nodes.
        let mut nodes = 2 * LIFT_LEAVES - 1;
        if let Some(t) = self.offset_difference(a, b, &mut nodes) {
            return t;
        }
        // Constant offsets move outward: x - (y + c) = (x - y) - c and
        // (x + c) - y = (x - y) + c, so differences of shifted values meet.
        let ((x, c1), (y, c2)) = (self.base_offset(a), self.base_offset(b));
        if !c1.is_zero() || !c2.is_zero() {
            let inner = self.bvsub_bounded(x, y, visits);
            let offset = self.bv(c1.sub(&c2));
            return self.bvadd(inner, offset);
        }
        if self.kind(a) == Kind::BvAdd || self.kind(b) == Kind::BvAdd {
            let mut right = Some(b);
            let left = self.cancel_summands(a, &mut right, visits);
            match (left, right) {
                (None, None) => return self.bv_zero(w),
                (Some(l), None) => return l,
                (None, Some(r)) => return self.bvneg(r),
                // Both residuals lost at least one summand. Normalize any
                // constants exposed by rebuilding without resetting the budget.
                (Some(l), Some(r)) if r != b => return self.bvsub_bounded(l, r, visits),
                _ => {}
            }
        }
        self.intern(Kind::BvSub, Sort::BitVec(w), &[a, b])
    }

    /// Remove one occurrence of `shared` from a proper sum, by syntactic
    /// identity only. Also used for equalities under a solver-side anchor.
    pub(crate) fn remove_summand(&mut self, sum: Term, shared: Term, visits: &mut usize) -> Option<Term> {
        *visits = visits.checked_sub(1)?;
        if self.kind(sum) != Kind::BvAdd {
            return None;
        }
        if self.depth_left() == 0 || self.at_limit() {
            self.cut = true;
            return None;
        }
        let (a, b) = (self.arg(sum, 0), self.arg(sum, 1));
        for (x, y) in [(a, b), (b, a)] {
            if x == shared {
                return Some(y);
            }
        }
        self.descent += 1;
        let result = self
            .remove_summand(a, shared, visits)
            .map(|r| self.bvadd(r, b))
            .or_else(|| self.remove_summand(b, shared, visits).map(|r| self.bvadd(a, r)));
        self.descent -= 1;
        result
    }

    /// Cancel a multiset one occurrence at a time. `None` is an empty sum.
    /// Only same-width additions are transparent; in particular a wrapped
    /// sum inside an extension is a single atom, not a sum at the new width.
    fn cancel_summands(&mut self, left: Term, right: &mut Option<Term>, visits: &mut usize) -> Option<Term> {
        let Some(sum) = *right else { return Some(left) };
        if *visits == 0 {
            return Some(left);
        }
        *visits -= 1;
        if self.depth_left() == 0 || self.at_limit() {
            self.cut = true;
            return Some(left);
        }
        if left == sum {
            *right = None;
            return None;
        }
        if self.kind(sum) == Kind::BvAdd
            && let Some(rest) = self.remove_summand(sum, left, visits)
        {
            *right = Some(rest);
            return None;
        }
        if self.kind(left) != Kind::BvAdd {
            return Some(left);
        }
        let (a, b) = (self.arg(left, 0), self.arg(left, 1));
        self.descent += 1;
        let x = self.cancel_summands(a, right, visits);
        let y = self.cancel_summands(b, right, visits);
        self.descent -= 1;
        match (x, y) {
            (Some(x), Some(y)) if x == a && y == b => Some(left),
            (Some(x), Some(y)) => Some(self.bvadd(x, y)),
            (rest, None) | (None, rest) => rest,
        }
    }

    /// `(x + c1) - (x + c2) = c1 - c2`, where a missing offset is zero; through ite
    /// operands branch by branch (as [`Terms::lift2`] does) when every pair of branches
    /// cancels, visiting at most `nodes` operand pairs.
    fn offset_difference(&mut self, a: Term, b: Term, nodes: &mut usize) -> Option<Term> {
        *nodes = nodes.checked_sub(1)?;
        for (sum, other, reversed) in [(a, b, false), (b, a, true)] {
            if self.kind(sum) == Kind::BvAdd
                && let Some((x, delta, _)) = self.delta_operands(sum, LIFT_LEAVES)
                && self.kind(delta) == Kind::Ite
            {
                if x == other {
                    return Some(if reversed { self.bvneg(delta) } else { delta });
                }
                if let Some((y, offset, _)) = self.delta_operands(other, LIFT_LEAVES)
                    && self.kind(other) == Kind::BvAdd
                    && x == y
                {
                    let (left, right) = if reversed { (offset, delta) } else { (delta, offset) };
                    return self.fold2(left, right, BvVal::sub);
                }
            }
        }
        let ((x, c1), (y, c2)) = (self.base_offset(a), self.base_offset(b));
        if x == y {
            return Some(self.bv(c1.sub(&c2)));
        }
        let c = match (self.kind(a), self.kind(b)) {
            (Kind::Ite, _) => self.arg(a, 0),
            (_, Kind::Ite) => self.arg(b, 0),
            _ => return None,
        };
        let ((a_then, a_else), (b_then, b_else)) = (self.cofactors(a, c), self.cofactors(b, c));
        let then = self.offset_difference(a_then, b_then, nodes)?;
        let other = self.offset_difference(a_else, b_else, nodes)?;
        Some(self.ite(c, then, other))
    }

    /// `t` as `x + c` for a constant `c` (zero when `t` is no such sum).
    fn base_offset(&self, t: Term) -> (Term, BvVal) {
        if self.kind(t) == Kind::BvAdd
            && let Some(c) = self.konst(self.arg(t, 1))
        {
            return (self.arg(t, 0), c);
        }
        (t, BvVal::zero(self.width(t)))
    }

    /// The product in a canonical form: constant factors fold into one constant
    /// operand (second) and negations into one outer `bvneg`; an operand with known
    /// low zero bits (`h ++ 0`) multiplies only the other operand's low bits; up to
    /// [`MUL_FACTORS`] non-constant factors are flattened into a left-deep chain sorted
    /// by term id, so association and order do not matter: `(a * b) * c` and
    /// `a * (c * b)` meet, and so do `(a << k) * b` and `(a * b) << k`. Rewrites that
    /// rebuild operand products descend at most `REWRITE_DEPTH` nested levels.
    pub fn bvmul(&mut self, a: Term, b: Term) -> Term {
        let descend = self.depth_left() > 0;
        self.cut |= !descend;
        self.descent += 1;
        let t = self.bvmul_rewrite(a, b, descend);
        self.descent -= 1;
        t
    }

    fn bvmul_rewrite(&mut self, a: Term, b: Term, descend: bool) -> Term {
        let w = self.expect_same_bv(a, b);
        if let Some(t) = self.fold2(a, b, BvVal::mul) {
            return t;
        }
        let (a, b) = self.order(a, b);
        if let Some(c) = self.konst(b) {
            if c.is_zero() {
                return b;
            }
            if c.is_one() {
                return a;
            }
            if let Some(k) = c.power_of_two() {
                return self.shl_const(a, k);
            }
            if c.is_ones() {
                return self.bvneg(a);
            }
            // (x * c1) * c = x * (c1 * c) and -x * c = x * -c.
            if descend
                && self.kind(a) == Kind::BvMul
                && let Some(c1) = self.konst(self.arg(a, 1))
            {
                let x = self.arg(a, 0);
                let k = self.bv(c1.mul(&c));
                return self.bvmul(x, k);
            }
            if descend && self.kind(a) == Kind::BvNeg {
                let x = self.arg(a, 0);
                let k = self.bv(c.neg());
                return self.bvmul(x, k);
            }
        } else if descend {
            for (p, q) in [(a, b), (b, a)] {
                // -x * y = -(x * y).
                if self.kind(p) == Kind::BvNeg {
                    let x = self.arg(p, 0);
                    let inner = self.bvmul(x, q);
                    return self.bvneg(inner);
                }
                // (x * c) * y = (x * y) * c.
                if self.kind(p) == Kind::BvMul
                    && let Some(c) = self.konst(self.arg(p, 1))
                {
                    let x = self.arg(p, 0);
                    let inner = self.bvmul(x, q);
                    let k = self.bv(c);
                    return self.bvmul(inner, k);
                }
            }
        }
        if !descend {
            return self.intern(Kind::BvMul, Sort::BitVec(w), &[a, b]);
        }
        for (delta, factor) in [(a, b), (b, a)] {
            if self.kind(delta) == Kind::Ite
                && self.const_tree_leaves(delta, LIFT_LEAVES).is_some()
                && self.const_tree_leaves(factor, LIFT_LEAVES).is_none()
            {
                return self.sparse_delta_product(delta, factor).unwrap_or_else(|| self.mul_delta_tree(delta, factor));
            }
        }
        // (x + c) * y = x * y + c * y for a non-constant y: products of shifted values
        // (loop counters, offsets) share the base product. A disjoint `x | c` is
        // `x + c`, and so is a zero-extended sum that cannot carry out.
        if self.konst(b).is_none() {
            for (p, q) in [(a, b), (b, a)] {
                if let Some((x, k)) = self.offset_sum(p, self.depth_left()) {
                    let base = self.bvmul(x, q);
                    let scaled = self.bvmul(q, k);
                    return self.bvadd(base, scaled);
                }
            }
        }
        // (h ++ 0_k) * y = (h * y[w-k-1:0]) ++ 0_k.
        for (p, q) in [(a, b), (b, a)] {
            if self.kind(p) == Kind::Concat && self.konst(self.arg(p, 1)).is_some_and(|z| z.is_zero()) {
                let (h, zeros) = (self.arg(p, 0), self.arg(p, 1));
                let low = self.extract(q, w - self.width(zeros) - 1, 0);
                let product = self.bvmul(h, low);
                return self.concat(product, zeros);
            }
        }
        if self.konst(b).is_none() {
            let mut factors = Vec::new();
            if self.mul_factors(a, &mut factors) && self.mul_factors(b, &mut factors) && factors.len() > 2 {
                factors.sort_unstable();
                let mut acc = factors[0];
                for &f in &factors[1..] {
                    acc = if self.bv_value(acc).is_some() {
                        self.bvmul(acc, f)
                    } else {
                        self.intern(Kind::BvMul, Sort::BitVec(w), &[acc, f])
                    };
                }
                return acc;
            }
        }
        self.intern(Kind::BvMul, Sort::BitVec(w), &[a, b])
    }

    /// Multiply a bounded constant-leaf tree branchwise, including shift rewrites.
    fn mul_delta_tree(&mut self, delta: Term, factor: Term) -> Term {
        if self.kind(delta) != Kind::Ite || self.over_limit() {
            return self.bvmul(factor, delta);
        }
        let [c, t, e] = [self.arg(delta, 0), self.arg(delta, 1), self.arg(delta, 2)];
        let then = self.mul_delta_tree(t, factor);
        let other = self.mul_delta_tree(e, factor);
        self.ite(c, then, other)
    }

    /// Share partial rows across branches when the coefficients together use only a
    /// few bits. Single-bit coefficients alone are already cheap in the branch form.
    fn sparse_delta_product(&mut self, delta: Term, factor: Term) -> Option<Term> {
        const BITS: usize = LIFT_LEAVES.ilog2() as usize;
        let mut positions = [0; BITS];
        let (mut n, mut compound) = (0, false);
        self.collect_delta_bits(delta, &mut positions, &mut n, &mut compound)?;
        if !compound || self.over_limit() {
            return None;
        }
        positions[..n].sort_unstable();
        let zero = self.bv_zero(self.width(delta));
        let one = self.bv_u64(1, 1);
        let mut sum = zero;
        for &bit in &positions[..n] {
            if self.over_limit() {
                return None;
            }
            let flag = self.extract(delta, bit, bit);
            let set = self.eq(flag, one);
            let row = self.shl_const(factor, bit);
            let part = self.ite(set, row, zero);
            sum = self.bvadd(sum, part);
        }
        Some(sum)
    }

    fn collect_delta_bits(&self, delta: Term, positions: &mut [u32], n: &mut usize, compound: &mut bool) -> Option<()> {
        if let Some(value) = self.bv_value(delta) {
            let mut count = 0;
            for (i, &limb) in value.limbs().iter().enumerate() {
                let mut bits = limb;
                while bits != 0 {
                    let position = i as u32 * 64 + bits.trailing_zeros();
                    if !positions[..*n].contains(&position) {
                        *positions.get_mut(*n)? = position;
                        *n += 1;
                    }
                    bits &= bits - 1;
                    count += 1;
                }
            }
            *compound |= count > 1;
        } else {
            self.collect_delta_bits(self.arg(delta, 1), positions, n, compound)?;
            self.collect_delta_bits(self.arg(delta, 2), positions, n, compound)?;
        }
        Some(())
    }

    /// `(x, k)` with a constant-leaf `k` and `t = x + k`: a sum itself, a disjoint
    /// OR, a concatenation with a constant suffix, or a zero-extended carry-free sum.
    fn offset_sum(&mut self, t: Term, depth: u32) -> Option<(Term, Term)> {
        if depth == 0 || self.over_limit() {
            return None;
        }
        match self.kind(t) {
            Kind::BvAdd | Kind::BvOr => {
                let (x, k, _) = self.delta_operands(t, LIFT_LEAVES)?;
                (self.kind(t) == Kind::BvAdd || self.disjoint_delta(x, k)).then_some((x, k))
            }
            Kind::Concat => {
                let (h, low) = (self.arg(t, 0), self.arg(t, 1));
                if !self.bv_value(low).is_some_and(BvVal::is_zero) && self.const_tree_leaves(low, LIFT_LEAVES).is_some()
                {
                    let zeros = self.bv_zero(self.width(low));
                    let x = self.concat(h, zeros);
                    return Some((x, self.zext(low, self.width(h))));
                }
                if !self.bv_value(h).is_some_and(BvVal::is_zero) {
                    return None;
                }
                let (zeros, inner) = (h, low);
                let (x, c) = self.offset_sum(inner, depth - 1)?;
                // OR and concatenation already guarantee no carry. Addition needs
                // either a narrow interval proof or disjointness of every delta.
                if self.kind(inner) == Kind::BvAdd {
                    let n = self.width(inner);
                    let no_carry = n <= 64
                        && self.domains[x.index()]
                            .hi
                            .checked_add(self.domains[c.index()].hi)
                            .is_some_and(|top| top <= mask64(n));
                    if !no_carry && !self.disjoint_delta(x, c) {
                        return None;
                    }
                }
                let extra = self.width(zeros);
                Some((self.zext(x, extra), self.zext(c, extra)))
            }
            _ => None,
        }
    }

    /// Every possible delta sets only bits known zero in the base.
    fn disjoint_delta(&self, base: Term, delta: Term) -> bool {
        if let Some(mask) = self.bv_value(delta) {
            return self.known_zero(base, mask);
        }
        if self.width(base) <= 64 {
            return !self.domains[delta.index()].zeros & mask64(self.width(base)) & !self.domains[base.index()].zeros
                == 0;
        }
        self.disjoint_delta(base, self.arg(delta, 1)) && self.disjoint_delta(base, self.arg(delta, 2))
    }

    /// Whether every bit set in `mask` is known to be zero in `t`. Wide terms are split
    /// at concatenations down to pieces of at most 64 bits, visiting at most
    /// `KNOWN_ZERO_PIECES` pieces (beyond that the answer is a conservative no).
    fn known_zero(&self, t: Term, mask: &BvVal) -> bool {
        const KNOWN_ZERO_PIECES: usize = 64;
        // `(piece, lowest bit of the piece in t)`.
        let mut pending = vec![(t, 0u32)];
        let mut visited = 0;
        while let Some((u, at)) = pending.pop() {
            visited += 1;
            if visited > KNOWN_ZERO_PIECES {
                return false;
            }
            let w = self.width(u);
            let bits = mask.extract(at + w - 1, at);
            if bits.is_zero() {
                continue;
            }
            if let Some(v) = self.bv_value(u) {
                if !v.and(&bits).is_zero() {
                    return false;
                }
            } else if w <= 64 {
                let m = bits.low_u64();
                if self.domains[u.index()].zeros & m != m {
                    return false;
                }
            } else if self.kind(u) == Kind::Concat {
                let (hi, lo) = (self.arg(u, 0), self.arg(u, 1));
                pending.push((hi, at + self.width(lo)));
                pending.push((lo, at));
            } else {
                return false;
            }
        }
        true
    }

    /// Appends the non-constant factors of the product chain `t` (or `t` itself) to
    /// `out`; false once more than [`MUL_FACTORS`] are collected.
    fn mul_factors(&self, t: Term, out: &mut Vec<Term>) -> bool {
        let mut stack = vec![t];
        while let Some(u) = stack.pop() {
            if self.kind(u) == Kind::BvMul && self.bv_value(self.arg(u, 1)).is_none() {
                stack.extend_from_slice(self.args(u));
            } else {
                out.push(u);
            }
            if out.len() + stack.len() > MUL_FACTORS {
                return false;
            }
        }
        true
    }

    /// Whether the sign bit of `t` is known to be zero.
    fn sign_clear(&self, mut t: Term) -> bool {
        loop {
            let w = self.width(t);
            if w <= 64 {
                let d = self.domains[t.index()];
                return d.zeros >> (w - 1) & 1 == 1 || d.hi >> (w - 1) == 0;
            }
            match self.kind(t) {
                Kind::Concat => t = self.arg(t, 0),
                Kind::Const(_) => return self.bv_value(t).is_some_and(|v| !v.msb()),
                _ => return false,
            }
        }
    }

    /// `ite(y = 0, ~0, other)`: the quotient of a zero divisor.
    fn unless_zero_divisor(&mut self, y: Term, other: Term) -> Term {
        let w = self.width(y);
        let zero = self.bv_zero(w);
        let is_zero = self.eq(y, zero);
        let ones = self.bv_ones(w);
        self.ite(is_zero, ones, other)
    }

    fn is_negative(&mut self, a: Term) -> Term {
        let zero = self.bv_zero(self.width(a));
        self.bvslt(a, zero)
    }

    /// `a mod 2^k` for `0 < k < width`: the low `k` bits.
    fn low_bits(&mut self, a: Term, k: u32) -> Term {
        let w = self.width(a);
        let low = self.extract(a, k - 1, 0);
        self.zext(low, w - k)
    }

    pub fn bvudiv(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_same_bv(a, b);
        if let Some(t) = self.fold2(a, b, BvVal::udiv) {
            return t;
        }
        if let Some(c) = self.konst(b) {
            if c.is_zero() {
                return self.bv_ones(w);
            }
            if let Some(k) = c.power_of_two() {
                return self.lshr_const(a, k);
            }
        }
        if a == b {
            let one = self.bv_u64(1, w);
            return self.unless_zero_divisor(b, one);
        }
        if self.konst(a).is_some_and(|c| c.is_zero()) {
            return self.unless_zero_divisor(b, a);
        }
        if w <= 64 {
            let (da, db) = (self.domains[a.index()], self.domains[b.index()]);
            // a < b: b is nonzero and the quotient is 0.
            if domain::ult(&da, &db) == Some(true) {
                return self.bv_zero(w);
            }
        }
        self.intern(Kind::BvUdiv, Sort::BitVec(w), &[a, b])
    }

    pub fn bvurem(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_same_bv(a, b);
        if let Some(t) = self.fold2(a, b, BvVal::urem) {
            return t;
        }
        if a == b || self.konst(a).is_some_and(|c| c.is_zero()) {
            return self.bv_zero(w);
        }
        if let Some(c) = self.konst(b) {
            if c.is_zero() {
                return a;
            }
            if let Some(k) = c.power_of_two() {
                if k == 0 {
                    return self.bv_zero(w);
                }
                return self.low_bits(a, k);
            }
        }
        if w <= 64 {
            let (da, db) = (self.domains[a.index()], self.domains[b.index()]);
            if domain::ult(&da, &db) == Some(true) {
                return a;
            }
        }
        self.intern(Kind::BvUrem, Sort::BitVec(w), &[a, b])
    }

    pub fn bvsdiv(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_same_bv(a, b);
        if let Some(t) = self.fold2(a, b, BvVal::sdiv) {
            return t;
        }
        if let Some(c) = self.konst(b) {
            // At one bit, 1 is -1 and -a = a.
            if c.is_one() {
                return a;
            }
            // Exact for INT_MIN too: -INT_MIN = INT_MIN.
            if c.is_ones() {
                return self.bvneg(a);
            }
            // A positive power of two: truncation toward zero shifts the magnitude.
            if let Some(k) = c.power_of_two().filter(|&k| k + 1 < w) {
                let negative = self.is_negative(a);
                let magnitude = self.bvneg(a);
                let shifted = self.lshr_const(magnitude, k);
                let below = self.bvneg(shifted);
                let above = self.lshr_const(a, k);
                return self.ite(negative, below, above);
            }
        }
        // x / x is 1 (INT_MIN included) and 0 / y is 0, except with a zero divisor.
        if a == b {
            let one = self.bv_u64(1, w);
            return self.unless_zero_divisor(b, one);
        }
        if self.konst(a).is_some_and(|c| c.is_zero()) {
            return self.unless_zero_divisor(b, a);
        }
        if self.sign_clear(a) && self.sign_clear(b) {
            return self.bvudiv(a, b);
        }
        self.intern(Kind::BvSdiv, Sort::BitVec(w), &[a, b])
    }

    pub fn bvsrem(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_same_bv(a, b);
        if let Some(t) = self.fold2(a, b, BvVal::srem) {
            return t;
        }
        if a == b || self.konst(a).is_some_and(|c| c.is_zero()) {
            return self.bv_zero(w);
        }
        if let Some(c) = self.konst(b) {
            if c.is_zero() {
                return a;
            }
            if c.is_one() || c.is_ones() {
                return self.bv_zero(w);
            }
            // A positive power of two: the low bits of the magnitude, with a's sign.
            if let Some(k) = c.power_of_two().filter(|&k| k + 1 < w) {
                let negative = self.is_negative(a);
                let magnitude = self.bvneg(a);
                let low = self.low_bits(magnitude, k);
                let below = self.bvneg(low);
                let above = self.low_bits(a, k);
                return self.ite(negative, below, above);
            }
        }
        if self.sign_clear(a) && self.sign_clear(b) {
            return self.bvurem(a, b);
        }
        self.intern(Kind::BvSrem, Sort::BitVec(w), &[a, b])
    }

    pub fn bvsmod(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_same_bv(a, b);
        if let Some(t) = self.fold2(a, b, BvVal::smod) {
            return t;
        }
        if a == b || self.konst(a).is_some_and(|c| c.is_zero()) {
            return self.bv_zero(w);
        }
        if let Some(c) = self.konst(b) {
            if c.is_zero() {
                return a;
            }
            if c.is_one() || c.is_ones() {
                return self.bv_zero(w);
            }
            // A positive power of two: the result is in [0, 2^k), the low bits of a.
            if let Some(k) = c.power_of_two().filter(|&k| k + 1 < w) {
                return self.low_bits(a, k);
            }
        }
        if self.sign_clear(a) && self.sign_clear(b) {
            return self.bvurem(a, b);
        }
        self.intern(Kind::BvSmod, Sort::BitVec(w), &[a, b])
    }

    fn shl_const(&mut self, a: Term, k: u32) -> Term {
        let w = self.width(a);
        if k == 0 {
            return a;
        }
        if k >= w {
            return self.bv_zero(w);
        }
        let low = self.extract(a, w - 1 - k, 0);
        let zeros = self.bv_zero(k);
        self.concat(low, zeros)
    }

    fn lshr_const(&mut self, a: Term, k: u32) -> Term {
        let w = self.width(a);
        if k == 0 {
            return a;
        }
        if k >= w {
            return self.bv_zero(w);
        }
        let high = self.extract(a, w - 1, k);
        self.zext(high, k)
    }

    fn ashr_const(&mut self, a: Term, k: u32) -> Term {
        let w = self.width(a);
        let k = k.min(w - 1);
        if k == 0 {
            return a;
        }
        let high = self.extract(a, w - 1, k);
        self.sext(high, k)
    }

    /// The shift amount, when constant (saturated at `u32::MAX`).
    fn const_amount(&self, b: Term) -> Option<u32> {
        let c = self.bv_value(b)?;
        Some(c.to_u64().map_or(u32::MAX, |v| u32::try_from(v).unwrap_or(u32::MAX)))
    }

    pub fn bvshl(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_same_bv(a, b);
        if let Some(k) = self.const_amount(b) {
            return self.shl_const(a, k);
        }
        if self.konst(a).is_some_and(|c| c.is_zero()) {
            return a;
        }
        self.intern(Kind::BvShl, Sort::BitVec(w), &[a, b])
    }

    pub fn bvlshr(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_same_bv(a, b);
        if let Some(k) = self.const_amount(b) {
            return self.lshr_const(a, k);
        }
        if self.konst(a).is_some_and(|c| c.is_zero()) {
            return a;
        }
        self.intern(Kind::BvLshr, Sort::BitVec(w), &[a, b])
    }

    pub fn bvashr(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_same_bv(a, b);
        if let Some(k) = self.const_amount(b) {
            return self.ashr_const(a, k);
        }
        if self.konst(a).is_some_and(|c| c.is_zero() || c.is_ones()) {
            return a;
        }
        self.intern(Kind::BvAshr, Sort::BitVec(w), &[a, b])
    }

    /// Rotation left by a constant (`(_ rotate_left k)`).
    pub fn rotate_left(&mut self, a: Term, k: u32) -> Term {
        let w = self.expect_bv(a);
        let k = k % w;
        if k == 0 {
            return a;
        }
        let low = self.extract(a, w - 1 - k, 0);
        let high = self.extract(a, w - 1, w - k);
        self.concat(low, high)
    }

    pub fn rotate_right(&mut self, a: Term, k: u32) -> Term {
        let w = self.expect_bv(a);
        self.rotate_left(a, (w - k % w) % w)
    }

    fn rotate_amount(&self, b: Term, w: u32) -> Option<u32> {
        let c = self.bv_value(b)?;
        let wide = c.width().max(33);
        Some(c.resize(wide).urem(&BvVal::from_u64(u64::from(w), wide)).low_u64() as u32)
    }

    /// Rotation left by `b mod width` (a variable amount).
    pub fn bvrol(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_bv(a);
        self.expect_bv(b);
        if let Some(k) = self.rotate_amount(b, w) {
            return self.rotate_left(a, k);
        }
        self.intern(Kind::BvRol, Sort::BitVec(w), &[a, b])
    }

    pub fn bvror(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_bv(a);
        self.expect_bv(b);
        if let Some(k) = self.rotate_amount(b, w) {
            return self.rotate_right(a, k);
        }
        self.intern(Kind::BvRor, Sort::BitVec(w), &[a, b])
    }

    // ------------------------------------------------------------------
    // Comparisons

    pub fn bvult(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_same_bv(a, b);
        if let (Some(x), Some(y)) = (self.bv_value(a), self.bv_value(b)) {
            let r = x.ult(y);
            return self.bool_val(r);
        }
        if let Some(t) = self.lift2(a, b, &|s, x, y| s.bool_val(x.ult(y))) {
            return t;
        }
        if a == b {
            return self.ff();
        }
        if w <= 64
            && let Some(r) = domain::ult(&self.domains[a.index()], &self.domains[b.index()])
        {
            return self.bool_val(r);
        }
        if self.konst(b).is_some_and(|c| c.is_one()) {
            let zero = self.bv_zero(w);
            return self.eq(a, zero);
        }
        if self.konst(a).is_some_and(|c| c.is_zero()) {
            let zero = self.bv_zero(w);
            let e = self.eq(b, zero);
            return self.not(e);
        }
        self.intern(Kind::BvUlt, Sort::Bool, &[a, b])
    }

    pub fn bvule(&mut self, a: Term, b: Term) -> Term {
        let r = self.bvult(b, a);
        self.not(r)
    }

    pub fn bvugt(&mut self, a: Term, b: Term) -> Term {
        self.bvult(b, a)
    }

    pub fn bvuge(&mut self, a: Term, b: Term) -> Term {
        let r = self.bvult(a, b);
        self.not(r)
    }

    pub fn bvslt(&mut self, a: Term, b: Term) -> Term {
        let w = self.expect_same_bv(a, b);
        if let (Some(x), Some(y)) = (self.bv_value(a), self.bv_value(b)) {
            let r = x.slt(y);
            return self.bool_val(r);
        }
        if let Some(t) = self.lift2(a, b, &|s, x, y| s.bool_val(x.slt(y))) {
            return t;
        }
        if a == b {
            return self.ff();
        }
        if w <= 64
            && let Some(r) = domain::slt(&self.domains[a.index()], &self.domains[b.index()], w)
        {
            return self.bool_val(r);
        }
        self.intern(Kind::BvSlt, Sort::Bool, &[a, b])
    }

    pub fn bvsle(&mut self, a: Term, b: Term) -> Term {
        let r = self.bvslt(b, a);
        self.not(r)
    }

    pub fn bvsgt(&mut self, a: Term, b: Term) -> Term {
        self.bvslt(b, a)
    }

    pub fn bvsge(&mut self, a: Term, b: Term) -> Term {
        let r = self.bvslt(a, b);
        self.not(r)
    }

    // ------------------------------------------------------------------
    // Slicing

    /// A slice that construction has already visited, without interning anything.
    pub(crate) fn cached_extract(&self, t: Term, hi: u32, lo: u32) -> Option<Term> {
        self.extracts.get(&(t, hi, lo)).map(|&(slice, _)| slice)
    }

    /// Bits `hi..=lo` of `a`.
    pub fn extract(&mut self, a: Term, hi: u32, lo: u32) -> Term {
        let w = self.expect_bv(a);
        assert!(lo <= hi && hi < w, "extract [{hi}:{lo}] of a {w}-bit term");
        if lo == 0 && hi == w - 1 {
            return a;
        }
        let budget = self.depth_left();
        if let Some(&(t, built)) = self.extracts.get(&(a, hi, lo))
            && built >= budget
        {
            self.cut |= built != u32::MAX;
            return t;
        }
        let descend = budget > 0;
        // Cuts below this slice are tracked apart from those of enclosing rewrites.
        let outer = std::mem::replace(&mut self.cut, !descend);
        self.descent += 1;
        let t = self.slice(a, hi, lo, w, descend);
        self.descent -= 1;
        // A slice cut short by the term limit is reused only without depth to spare.
        let built = if self.over_limit() {
            0
        } else if self.cut {
            budget
        } else {
            u32::MAX
        };
        self.log.insert(&mut self.extracts, (a, hi, lo), (t, built), CacheWrite::Extract);
        self.cut |= outer;
        t
    }

    fn slice(&mut self, a: Term, hi: u32, lo: u32, w: u32, descend: bool) -> Term {
        if let Some(v) = self.konst(a) {
            return self.bv(v.extract(hi, lo));
        }
        if let Some(t) = self.lift1(a, &|s, x| s.bv(x.extract(hi, lo))) {
            return t;
        }
        let width = hi - lo + 1;
        let kind = self.kind(a);
        // Past the depth bound only the one-level extract-of-extract rule applies.
        if descend || matches!(kind, Kind::Extract { .. }) {
            match kind {
                Kind::Extract { lo: inner, .. } => {
                    let x = self.arg(a, 0);
                    return self.extract(x, hi + inner, lo + inner);
                }
                Kind::Concat => {
                    let (high, low) = (self.arg(a, 0), self.arg(a, 1));
                    let lw = self.width(low);
                    if hi < lw {
                        return self.extract(low, hi, lo);
                    }
                    if lo >= lw {
                        return self.extract(high, hi - lw, lo - lw);
                    }
                    let h = self.extract(high, hi - lw, 0);
                    let l = self.extract(low, lw - 1, lo);
                    return self.concat(h, l);
                }
                Kind::SignExt(k) => {
                    let x = self.arg(a, 0);
                    let xw = w - k;
                    if hi < xw {
                        return self.extract(x, hi, lo);
                    }
                    if lo >= xw - 1 {
                        // Only copies of the sign bit.
                        let sign = self.extract(x, xw - 1, xw - 1);
                        return self.sext(sign, width - 1);
                    }
                }
                Kind::BvNot => {
                    let x = self.arg(a, 0);
                    let inner = self.extract(x, hi, lo);
                    return self.bvnot(inner);
                }
                Kind::BvAnd | Kind::BvOr | Kind::BvXor => {
                    let (x, y) = (self.arg(a, 0), self.arg(a, 1));
                    let (x, y) = (self.extract(x, hi, lo), self.extract(y, hi, lo));
                    return match self.kind(a) {
                        Kind::BvAnd => self.bvand(x, y),
                        Kind::BvOr => self.bvor(x, y),
                        _ => self.bvxor(x, y),
                    };
                }
                Kind::BvAdd | Kind::BvSub | Kind::BvMul if lo == 0 => {
                    // Low bits of a ring operation depend only on the operands' low bits.
                    let (x, y) = (self.arg(a, 0), self.arg(a, 1));
                    let (x, y) = (self.extract(x, hi, 0), self.extract(y, hi, 0));
                    return match self.kind(a) {
                        Kind::BvAdd => self.bvadd(x, y),
                        Kind::BvSub => self.bvsub(x, y),
                        _ => self.bvmul(x, y),
                    };
                }
                Kind::BvNeg if lo == 0 => {
                    let x = self.arg(a, 0);
                    let x = self.extract(x, hi, 0);
                    return self.bvneg(x);
                }
                Kind::Ite => {
                    let (c, t, e) = (self.arg(a, 0), self.arg(a, 1), self.arg(a, 2));
                    if self.bv_value(t).is_some() && self.bv_value(e).is_some() {
                        let t = self.extract(t, hi, lo);
                        let e = self.extract(e, hi, lo);
                        return self.ite(c, t, e);
                    }
                }
                _ => {}
            }
        }
        if w <= 64 {
            let d = domain::extract(&self.domains[a.index()], hi, lo);
            if let Some(v) = d.value() {
                return self.bv_u64(v, width);
            }
        }
        self.intern(Kind::Extract { hi, lo }, Sort::BitVec(width), &[a])
    }

    /// `high` above `low`.
    pub fn concat(&mut self, high: Term, low: Term) -> Term {
        let hw = self.expect_bv(high);
        let lw = self.expect_bv(low);
        let w = hw + lw;
        assert!(w <= MAX_WIDTH, "concat width {w}");
        if let (Some(x), Some(y)) = (self.bv_value(high), self.bv_value(low)) {
            let v = x.concat(y);
            return self.bv(v);
        }
        if let Some(t) = self.lift2(high, low, &|s, x, y| s.bv(x.concat(y))) {
            return t;
        }
        // Adjacent slices of one term rejoin.
        if let (Kind::Extract { hi: h1, lo: l1 }, Kind::Extract { hi: h2, lo: l2 }) = (self.kind(high), self.kind(low))
            && self.arg(high, 0) == self.arg(low, 0)
            && l1 == h2 + 1
        {
            let x = self.arg(high, 0);
            return self.extract(x, h1, l2);
        }
        // Leading constants merge: c1 ++ (c2 ++ x) = (c1 ++ c2) ++ x.
        if let Some(c1) = self.konst(high)
            && self.kind(low) == Kind::Concat
            && let Some(c2) = self.konst(self.arg(low, 0))
        {
            let x = self.arg(low, 1);
            let merged = self.bv(c1.concat(&c2));
            return self.concat(merged, x);
        }
        // (x ++ c1) ++ c2 = x ++ (c1 ++ c2).
        if let Some(c2) = self.konst(low)
            && self.kind(high) == Kind::Concat
            && let Some(c1) = self.konst(self.arg(high, 1))
        {
            let x = self.arg(high, 0);
            let merged = self.bv(c1.concat(&c2));
            return self.concat(x, merged);
        }
        if let Some(t) = self.merge_rom_reads(high, low) {
            return t;
        }
        self.intern(Kind::Concat, Sort::BitVec(w), &[high, low])
    }

    /// Two adjacent reads of one table join into one read of at most eight bytes. A
    /// one-byte read fits either byte order.
    fn merge_rom_reads(&mut self, high: Term, low: Term) -> Option<Term> {
        let (Kind::RomRead { rom: r1, bytes: n1, endian: e1 }, Kind::RomRead { rom: r2, bytes: n2, endian: e2 }) =
            (self.kind(high), self.kind(low))
        else {
            return None;
        };
        let (ah, al) = (self.arg(high, 0), self.arg(low, 0));
        let aw = self.width(al);
        if r1 != r2 || n1 + n2 > 8 || self.width(ah) != aw {
            return None;
        }
        for endian in [Endian::Little, Endian::Big] {
            if (e1 != endian && n1 > 1) || (e2 != endian && n2 > 1) {
                continue;
            }
            // Little endian: the low read comes first in memory. Big endian: the high read does.
            let (first, n_first, second) = match endian {
                Endian::Little => (al, n2, ah),
                Endian::Big => (ah, n1, al),
            };
            let step = self.bv_u64(u64::from(n_first), aw);
            if self.bvadd(first, step) == second {
                return Some(self.rom_read(r1, first, n1 + n2, endian));
            }
        }
        None
    }

    pub fn zext(&mut self, a: Term, extra: u32) -> Term {
        self.expect_bv(a);
        if extra == 0 {
            return a;
        }
        let zeros = self.bv_zero(extra);
        self.concat(zeros, a)
    }

    pub fn sext(&mut self, a: Term, extra: u32) -> Term {
        let w = self.expect_bv(a);
        if extra == 0 {
            return a;
        }
        if let Some(v) = self.konst(a) {
            return self.bv(v.sign_extend(extra));
        }
        if let Some(t) = self.lift1(a, &|s, x| s.bv(x.sign_extend(extra))) {
            return t;
        }
        if let Kind::SignExt(k) = self.kind(a) {
            let x = self.arg(a, 0);
            return self.sext(x, k + extra);
        }
        if w <= 64 && self.domains[a.index()].zeros & (1u64 << (w - 1)) != 0 {
            return self.zext(a, extra);
        }
        assert!(w + extra <= MAX_WIDTH, "sign_extend width");
        self.intern(Kind::SignExt(extra), Sort::BitVec(w + extra), &[a])
    }

    pub fn repeat(&mut self, a: Term, count: u32) -> Term {
        assert!(count >= 1, "repeat count");
        let mut out = a;
        for _ in 1..count {
            out = self.concat(out, a);
        }
        out
    }

    // ------------------------------------------------------------------
    // Arrays

    fn expect_array(&self, t: Term) -> (u32, u32) {
        match self.sort(t) {
            Sort::Array { index, value } => (index, value),
            other => panic!("expected an array term, got {other:?}"),
        }
    }

    /// Statically different indices: distinct constants, disjoint domains, or `j + c`
    /// against `j` with `c != 0`.
    pub fn indices_differ(&self, i: Term, j: Term) -> bool {
        const MAX_CONCAT_PAIRS: usize = 64;
        let mut stack = vec![(i, j)];
        let mut visited = 0usize;
        while let Some((a, b)) = stack.pop() {
            if a == b {
                continue;
            }
            if let (Some(x), Some(y)) = (self.bv_value(a), self.bv_value(b)) {
                if x != y {
                    return true;
                }
                continue;
            }
            let width = self.width(a);
            if width <= 64 && domain::eq(&self.domains[a.index()], &self.domains[b.index()]) == Some(false) {
                return true;
            }
            let offset = |x: Term, y: Term| {
                self.kind(x) == Kind::BvAdd
                    && self.arg(x, 0) == y
                    && self.bv_value(self.arg(x, 1)).is_some_and(|c| !c.is_zero())
            };
            if offset(a, b) || offset(b, a) {
                return true;
            }
            // (y + c1) against (y + c2).
            if self.kind(a) == Kind::BvAdd
                && self.kind(b) == Kind::BvAdd
                && self.arg(a, 0) == self.arg(b, 0)
                && let (Some(c1), Some(c2)) = (self.bv_value(self.arg(a, 1)), self.bv_value(self.arg(b, 1)))
                && c1 != c2
            {
                return true;
            }
            // zext(y + c1) + d1 against zext(y + c2) + d2, whichever way the inner sums wrap.
            if width <= 64 {
                let (b1, w1, i1, o1) = self.offset_form(a);
                let (b2, w2, i2, o2) = self.offset_form(b);
                if b1 == b2 && w1 == w2 {
                    let diff = i128::from(i1) - i128::from(i2) + i128::from(o1) - i128::from(o2);
                    let wraps: &[i128] = if w1 < width { &[-1, 0, 1] } else { &[0] };
                    let modulus = 1i128 << width;
                    if wraps.iter().all(|m| (diff + m * (1i128 << w1)).rem_euclid(modulus) != 0) {
                        return true;
                    }
                }
            }
            // Concatenations split alike (zero extensions included) differ if a part does.
            if self.kind(a) == Kind::Concat
                && self.kind(b) == Kind::Concat
                && self.width(self.arg(a, 1)) == self.width(self.arg(b, 1))
            {
                visited += 1;
                if visited > MAX_CONCAT_PAIRS {
                    return false;
                }
                stack.push((self.arg(a, 0), self.arg(b, 0)));
                stack.push((self.arg(a, 1), self.arg(b, 1)));
            }
        }
        false
    }

    /// `t` (at most 64 bits) as `zext(base + inner) + outer`: `(base, width of base, inner,
    /// outer)`, with zero constants and no extension where the shape is absent.
    fn offset_form(&self, t: Term) -> (Term, u32, u64, u64) {
        let split = |x: Term| match self.kind(x) {
            Kind::BvAdd => self.bv_value(self.arg(x, 1)).map(|c| (self.arg(x, 0), c.low_u64())),
            _ => None,
        };
        let (u, outer) = split(t).unwrap_or((t, 0));
        if self.kind(u) == Kind::Concat && self.bv_value(self.arg(u, 0)).is_some_and(BvVal::is_zero) {
            let v = self.arg(u, 1);
            let (base, inner) = split(v).unwrap_or((v, 0));
            return (base, self.width(v), inner, outer);
        }
        (u, self.width(u), 0, outer)
    }

    pub fn select(&mut self, array: Term, index: Term) -> Term {
        let (iw, vw) = self.expect_array(array);
        assert_eq!(self.expect_bv(index), iw, "select index width");
        let mut a = array;
        loop {
            match self.kind(a) {
                Kind::Store => {
                    let (inner, j, v) = (self.arg(a, 0), self.arg(a, 1), self.arg(a, 2));
                    if j == index {
                        return v;
                    }
                    if self.indices_differ(index, j) {
                        a = inner;
                        continue;
                    }
                    break;
                }
                Kind::ConstArray => return self.arg(a, 0),
                Kind::RomArray { values, free } => {
                    let fixed = self.rom_read(values, index, 1, Endian::Little);
                    let Some(free) = free else { return fixed };
                    let base = self.arg(a, 0);
                    let sym = self.select(base, index);
                    let mask = self.rom_read(free, index, 1, Endian::Little);
                    let overlay = self.bvand(sym, mask);
                    return self.bvor(fixed, overlay);
                }
                Kind::Ite if !self.over_limit() => {
                    if let Some(&read) = self.ite_reads.get(&(a, index)) {
                        return read;
                    }
                    let (c, t, e) = (self.arg(a, 0), self.arg(a, 1), self.arg(a, 2));
                    let t = self.select(t, index);
                    let e = self.select(e, index);
                    let read = self.ite(c, t, e);
                    self.log.insert(&mut self.ite_reads, (a, index), read, CacheWrite::IteRead);
                    return read;
                }
                _ => break,
            }
        }
        self.intern(Kind::Select, Sort::BitVec(vw), &[a, index])
    }

    /// Reads `array[index]` without expanding `Store` or `Ite` nodes, while preserving
    /// normal lowering for `ConstArray` and `RomArray` (iteratively over nested overlays).
    pub(crate) fn select_unexpanded(&mut self, array: Term, index: Term) -> Term {
        self.select_unexpanded_with(array, index, |_| Some(())).expect("unmetered read")
    }

    /// Charge each overlay on both descent and reconstruction. A metered
    /// caller can discard a partial lowering before visiting the next layer.
    pub(crate) fn select_unexpanded_with(
        &mut self,
        array: Term,
        index: Term,
        mut step: impl FnMut(&Self) -> Option<()>,
    ) -> Option<Term> {
        let (iw, vw) = self.expect_array(array);
        assert_eq!(self.expect_bv(index), iw, "select index width");
        let mut overlays: Vec<(RomId, RomId)> = Vec::new();
        let mut cur = array;
        let mut acc = loop {
            match self.kind(cur) {
                Kind::ConstArray => break self.arg(cur, 0),
                Kind::RomArray { values, free: None } => break self.rom_read(values, index, 1, Endian::Little),
                Kind::RomArray { values, free: Some(free) } => {
                    step(self)?;
                    if self.over_limit() {
                        return Some(self.intern(Kind::Select, Sort::BitVec(vw), &[array, index]));
                    }
                    overlays.push((values, free));
                    cur = self.arg(cur, 0);
                }
                _ => break self.intern(Kind::Select, Sort::BitVec(vw), &[cur, index]),
            }
        };
        for (values, free) in overlays.into_iter().rev() {
            step(self)?;
            if self.over_limit() {
                return Some(self.intern(Kind::Select, Sort::BitVec(vw), &[array, index]));
            }
            let fixed = self.rom_read(values, index, 1, Endian::Little);
            let mask = self.rom_read(free, index, 1, Endian::Little);
            let overlay = self.bvand(acc, mask);
            acc = self.bvor(fixed, overlay);
        }
        Some(acc)
    }

    pub fn store(&mut self, array: Term, index: Term, value: Term) -> Term {
        let (iw, vw) = self.expect_array(array);
        assert_eq!(self.expect_bv(index), iw, "store index width");
        assert_eq!(self.expect_bv(value), vw, "store value width");
        // Overwriting the same index drops the older store.
        let base =
            if self.kind(array) == Kind::Store && self.arg(array, 1) == index { self.arg(array, 0) } else { array };
        // Writing back the value just read at that index changes nothing.
        if self.kind(value) == Kind::Select && self.arg(value, 0) == base && self.arg(value, 1) == index {
            return base;
        }
        self.has_stores = true;
        self.intern(Kind::Store, Sort::Array { index: iw, value: vw }, &[base, index, value])
    }

    pub fn const_array(&mut self, index_width: u32, value: Term) -> Term {
        let vw = self.expect_bv(value);
        assert!((1..=64).contains(&index_width), "array index width");
        self.intern(Kind::ConstArray, Sort::Array { index: index_width, value: vw }, &[value])
    }

    /// A byte array over `index_width`-bit addresses holding `values` (zero elsewhere).
    /// With `overlay = Some((free, base))`, bit `k` of byte `a` comes from the byte array
    /// `base` wherever bit `k` of `free[a]` is set: `values[a] | (base[a] & free[a])`.
    pub fn rom_array(&mut self, values: RomId, index_width: u32, overlay: Option<(RomId, Term)>) -> Term {
        assert!((1..=64).contains(&index_width), "array index width");
        let sort = Sort::Array { index: index_width, value: 8 };
        match overlay {
            None => self.intern(Kind::RomArray { values, free: None }, sort, &[]),
            Some((free, base)) => {
                assert_eq!(self.sort(base), sort, "overlay array sort");
                self.intern(Kind::RomArray { values, free: Some(free) }, sort, &[base])
            }
        }
    }

    // ------------------------------------------------------------------
    // ROM tables

    /// `bytes` bytes of `rom` at `address` (see [`RomTable`] for the total semantics).
    pub fn rom_read(&mut self, rom: RomId, address: Term, bytes: u32, endian: Endian) -> Term {
        let aw = self.expect_bv(address);
        assert!(aw <= 64, "ROM address width {aw} exceeds 64");
        assert!((1..=8).contains(&bytes), "ROM reads take 1..=8 bytes");
        let width = 8 * bytes;
        if let Some(a) = self.konst(address) {
            let v = self.roms[rom.index()].read_u64(a.low_u64(), bytes, endian, aw);
            return self.bv_u64(v, width);
        }
        let endian = if bytes == 1 { Endian::Little } else { endian };
        let t = self.intern(Kind::RomRead { rom, bytes, endian }, Sort::BitVec(width), &[address]);
        if let Some(v) = self.domains[t.index()].value() {
            return self.bv_u64(v, width);
        }
        t
    }

    /// Every byte of a `bytes`-byte read at `address` is inside `rom` (no wrap-around).
    pub fn rom_in_bounds(&mut self, rom: RomId, address: Term, bytes: u32) -> Term {
        let aw = self.expect_bv(address);
        let table = &self.roms[rom.index()];
        let (base, len) = (table.base, table.len() as u64);
        // A read wider than the address space always wraps around.
        let span = u64::from(bytes) - 1;
        if len < u64::from(bytes) || base > mask64(aw) || span > mask64(aw) {
            return self.ff();
        }
        let last = base.saturating_add(len - u64::from(bytes)).min(mask64(aw) - span);
        if last < base {
            return self.ff();
        }
        let lo = self.bv_u64(base, aw);
        let hi = self.bv_u64(last, aw);
        let above = self.bvule(lo, address);
        let below = self.bvule(address, hi);
        self.and2(above, below)
    }

    /// `address` is a multiple of `align` (a power of two).
    pub fn aligned(&mut self, address: Term, align: u64) -> Term {
        let aw = self.expect_bv(address);
        assert!(align.is_power_of_two(), "alignment must be a power of two");
        let k = align.trailing_zeros();
        if k == 0 {
            return self.tt();
        }
        if k >= aw {
            let zero = self.bv_zero(aw);
            return self.eq(address, zero);
        }
        let low = self.extract(address, k - 1, 0);
        let zero = self.bv_zero(k);
        self.eq(low, zero)
    }

    // ------------------------------------------------------------------
    // Rebuilding

    /// Rebuilds `t` with new operands through the simplifying constructors.
    pub(crate) fn rebuild(&mut self, t: Term, a: &[Term]) -> Term {
        self.rebuild_metered(t, a, |_, _| true).expect("unbounded rebuild always completes")
    }

    /// Metered rebuild entry point shared by forwarding and substitution.
    /// `Select` charges every masked-ROM overlay step via the same callback.
    pub(crate) fn rebuild_metered(
        &mut self,
        t: Term,
        a: &[Term],
        mut charge: impl FnMut(&Self, usize) -> bool,
    ) -> Option<Term> {
        if !charge(self, 1) {
            return None;
        }
        let rebuilt = match self.kind(t) {
            Kind::Bool(_) | Kind::Const(_) | Kind::Var(_) => t,
            Kind::Not => self.not(a[0]),
            Kind::And => self.and(a),
            Kind::Or => self.or(a),
            Kind::Xor => self.xor(a[0], a[1]),
            Kind::Ite => self.ite(a[0], a[1], a[2]),
            Kind::Eq => self.eq(a[0], a[1]),
            Kind::BvNot => self.bvnot(a[0]),
            Kind::BvNeg => self.bvneg(a[0]),
            Kind::BvAnd => self.bvand(a[0], a[1]),
            Kind::BvOr => self.bvor(a[0], a[1]),
            Kind::BvXor => self.bvxor(a[0], a[1]),
            Kind::BvAdd => self.bvadd(a[0], a[1]),
            Kind::BvSub => self.bvsub(a[0], a[1]),
            Kind::BvMul => self.bvmul(a[0], a[1]),
            Kind::BvUdiv => self.bvudiv(a[0], a[1]),
            Kind::BvUrem => self.bvurem(a[0], a[1]),
            Kind::BvSdiv => self.bvsdiv(a[0], a[1]),
            Kind::BvSrem => self.bvsrem(a[0], a[1]),
            Kind::BvSmod => self.bvsmod(a[0], a[1]),
            Kind::BvShl => self.bvshl(a[0], a[1]),
            Kind::BvLshr => self.bvlshr(a[0], a[1]),
            Kind::BvAshr => self.bvashr(a[0], a[1]),
            Kind::BvRol => self.bvrol(a[0], a[1]),
            Kind::BvRor => self.bvror(a[0], a[1]),
            Kind::BvUlt => self.bvult(a[0], a[1]),
            Kind::BvSlt => self.bvslt(a[0], a[1]),
            Kind::Extract { hi, lo } => self.extract(a[0], hi, lo),
            Kind::Concat => self.concat(a[0], a[1]),
            Kind::SignExt(k) => self.sext(a[0], k),
            Kind::Select => self.select_unexpanded_with(a[0], a[1], |ts| charge(ts, 1).then_some(()))?,
            Kind::Store => self.store(a[0], a[1], a[2]),
            Kind::ConstArray => {
                let index = self.expect_array(t).0;
                self.const_array(index, a[0])
            }
            Kind::RomArray { values, free } => {
                let index = self.expect_array(t).0;
                self.rom_array(values, index, free.map(|f| (f, a[0])))
            }
            Kind::Apply(f) => self.apply(f, a),
            Kind::RomRead { rom, bytes, endian } => self.rom_read(rom, a[0], bytes, endian),
            Kind::Fp(FpOp::ToIeee) => self.fp_to_ieee(a[0]),
            Kind::Fp(op) => {
                let sort = self.sort(t);
                self.fp_make(op, sort, a)
            }
        };
        Some(rebuilt)
    }

    /// Replaces each `from` by its `to` below `roots`, rebuilding (and simplifying)
    /// every term above a replacement.
    pub fn substitute_pairs(&mut self, roots: &[Term], pairs: &[(Term, Term)]) -> Vec<Term> {
        let map: FxMap<Term, Term> = pairs.iter().copied().collect();
        self.substitute(roots, &map)
    }

    /// Replaces subterms by `map` (bottom-up, simplifying). Terms absent from `map` keep
    /// their identity unless an operand changed.
    pub(crate) fn substitute(&mut self, roots: &[Term], map: &FxMap<Term, Term>) -> Vec<Term> {
        self.substitute_impl::<false>(roots, map).expect("unbounded substitution always completes")
    }

    pub(crate) fn substitute_bounded(&mut self, roots: &[Term], map: &FxMap<Term, Term>) -> Option<Vec<Term>> {
        self.substitute_impl::<true>(roots, map)
    }

    fn substitute_impl<const BOUNDED: bool>(&mut self, roots: &[Term], map: &FxMap<Term, Term>) -> Option<Vec<Term>> {
        let mut memo: FxMap<Term, Term> = map.clone();
        roots.iter().map(|&r| self.substitute_one::<BOUNDED>(r, &mut memo)).collect()
    }

    pub(crate) fn substitute_one<const BOUNDED: bool>(
        &mut self,
        root: Term,
        memo: &mut FxMap<Term, Term>,
    ) -> Option<Term> {
        self.substitute_one_metered::<BOUNDED>(root, memo, |_, _| true)
    }

    /// Charge the traversal before expanding each frame, and poll again
    /// before entering a simplifying constructor. The caller owns the memo
    /// and must not publish a partial substitution after an interruption.
    pub(crate) fn substitute_one_metered<const BOUNDED: bool>(
        &mut self,
        root: Term,
        memo: &mut FxMap<Term, Term>,
        mut charge: impl FnMut(&Self, usize) -> bool,
    ) -> Option<Term> {
        let mut stack = vec![(root, false)];
        let mut scratch = Vec::new();
        while let Some((t, expanded)) = stack.pop() {
            if !charge(self, 1) {
                return None;
            }
            if memo.contains_key(&t) {
                continue;
            }
            if !charge(self, self.args(t).len()) {
                return None;
            }
            if !expanded {
                stack.push((t, true));
                for &a in self.args(t).iter().rev() {
                    if !memo.contains_key(&a) {
                        stack.push((a, false));
                    }
                }
                continue;
            }
            scratch.clear();
            scratch.extend(self.args(t).iter().map(|a| memo[a]));
            let new = if scratch.as_slice() == self.args(t) {
                t
            } else {
                let rewritten = self.rebuild_metered(t, &scratch, &mut charge)?;
                if BOUNDED && self.over_limit() {
                    return None;
                }
                rewritten
            };
            memo.insert(t, new);
        }
        Some(memo[&root])
    }

    /// Every term reachable from `roots`, operands before their users.
    pub fn topological(&self, roots: &[Term]) -> Vec<Term> {
        let mut seen = vec![false; self.len()];
        let mut order = Vec::new();
        let mut stack: Vec<(Term, bool)> = roots.iter().rev().map(|&r| (r, false)).collect();
        while let Some((t, expanded)) = stack.pop() {
            if expanded {
                order.push(t);
                continue;
            }
            if seen[t.index()] {
                continue;
            }
            seen[t.index()] = true;
            stack.push((t, true));
            for &a in self.args(t).iter().rev() {
                if !seen[a.index()] {
                    stack.push((a, false));
                }
            }
        }
        order
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtraction_cancels_one_occurrence_at_a_time_in_either_order() {
        let mut t = Terms::new();
        for width in [1, 8, 64, 129] {
            let [x, y, z] = ["x", "y", "z"].map(|name| t.declare_bv(name, width));
            let xx = t.bvadd(x, x);
            let xy = t.bvadd(x, y);
            let xz = t.bvadd(x, z);
            let yz = t.bvadd(y, z);
            let xyz = t.bvadd(xy, z);
            let neg_y = t.bvneg(y);
            let diff = t.bvsub(y, z);
            assert_eq!(t.bvsub(xx, x), x);
            assert_eq!(t.bvsub(xy, x), y);
            assert_eq!(t.bvsub(x, xy), neg_y);
            assert_eq!(t.bvsub(xy, xz), diff);
            assert_eq!(t.bvsub(xyz, x), yz);
            assert_eq!(t.bvsub(xyz, xz), y);
            let one = t.bv_u64(1, width);
            let shifted = t.bvadd(xy, one);
            let expected = t.bvadd(diff, one);
            assert_eq!(t.bvsub(shifted, xz), expected);
        }
    }

    #[test]
    fn subtraction_visit_cap_counts_repeated_dag_paths_and_honors_rewrite_limits() {
        let mut t = Terms::new();
        let x = t.declare_bv("x", 32);
        let y = t.declare_bv("y", 32);
        let mut repeated = x;
        for _ in 0..28 {
            repeated = t.bvadd(repeated, repeated);
        }
        for (a, b) in [(repeated, y), (y, repeated)] {
            let mut visits = ADD_VISITS;
            let diff = t.bvsub_bounded(a, b, &mut visits);
            assert_eq!(visits, 0);
            assert_eq!(t.kind(diff), Kind::BvSub);
            assert_eq!(t.args(diff), &[a, b]);
        }
        let xy = t.bvadd(x, y);
        t.set_limit(Some(t.len()));
        let raw = t.bvsub(xy, x);
        assert!(t.cut && t.kind(raw) == Kind::BvSub);
        t.set_limit(None);
        assert_eq!(t.bvsub(xy, x), y);
    }

    #[test]
    fn subtraction_does_not_distribute_over_wrapping_extensions() {
        let mut t = Terms::new();
        let x = t.declare_bv("x", 4);
        let y = t.declare_bv("y", 4);
        let xy = t.bvadd(x, y);
        let wide = t.zext(xy, 4);
        let wide_x = t.zext(x, 4);
        let wide_y = t.zext(y, 4);
        let diff = t.bvsub(wide, wide_x);
        assert_eq!(t.kind(wide), Kind::Concat);
        assert_eq!(t.kind(diff), Kind::BvSub);
        let mut model = crate::Model::default();
        for (v, value) in [(x, 15), (y, 1)] {
            model.vars.insert(v, crate::Value::Bv(BvVal::from_u64(value, 4)));
        }
        assert_eq!(model.eval_bv(&t, diff), Some(BvVal::from_u64(241, 8)));
        assert_ne!(model.eval_bv(&t, diff), model.eval_bv(&t, wide_y));
        let with_atom = t.bvadd(wide, wide_x);
        assert_eq!(t.bvsub(with_atom, wide), wide_x);
    }

    #[test]
    fn symbolic_differences_match_modular_subtraction_exhaustively() {
        for width in 1..=4 {
            let mut t = Terms::new();
            let [x, y, z] = ["x", "y", "z"].map(|name| t.declare_bv(name, width));
            let xx = t.bvadd(x, x);
            let xy = t.bvadd(x, y);
            let xz = t.bvadd(x, z);
            let xxy = t.bvadd(x, xy);
            let xxz = t.bvadd(xx, z);
            let k = t.bv_u64(3, width);
            let shifted = t.bvadd(xxy, k);
            let pairs = [(xx, x), (x, xy), (xy, xz), (xxy, xxz), (xxz, xy), (shifted, xz), (xxz, shifted)];
            let diffs = pairs.map(|(a, b)| t.bvsub(a, b));
            let mut model = crate::Model::default();
            for bits in 0..(1u64 << (3 * width)) {
                for (v, n) in [(x, 0), (y, width), (z, 2 * width)] {
                    model.vars.insert(v, crate::Value::Bv(BvVal::from_u64(bits >> n, width)));
                }
                let mut eval = model.evaluator(&t);
                for ((a, b), diff) in pairs.into_iter().zip(diffs) {
                    let expected = eval.eval_bv(a).expect("word").sub(&eval.eval_bv(b).expect("word"));
                    assert_eq!(eval.eval_bv(diff), Some(expected), "width={width}, bits={bits}");
                }
            }
        }
    }

    #[test]
    fn ordinary_declarations_and_unindexed_snapshots_keep_no_proof_index() {
        let mut s = crate::Solver::new();
        let x = s.declare_bool("x");
        let f = s.declare_fun("f", &[Sort::Bool], Sort::Bool);
        let fx = s.apply(f, &[x]);
        // Original declaration payloads, plus one nullable pointer per store.
        assert_eq!(size_of_val(&s.vars[0]), size_of::<Option<String>>());
        assert_eq!(size_of_val(&s.funs[0]), size_of::<FunDecl>());
        assert_eq!(size_of_val(&s.proof_ordinals), size_of::<usize>());
        assert!(s.proof_ordinals.is_none());
        s.proof_query(&[fx], &[], crate::proof::ProofProfile::default()).unwrap();
        assert!(s.proof_ordinals.is_none());
        s.set_proof_origin_index(true);
        assert!(s.proof_ordinals.is_some());
        assert!(s.encoding_fork(None).proof_ordinals.is_none());
        s.set_proof_origin_index(false);
        assert!(s.proof_ordinals.is_none());
    }

    #[test]
    fn solve_forwarding_bounds_one_bit_alias_expansion_before_rollback() {
        use crate::array::{SOLVE_TERMS, forward_roots};
        use crate::{Config, Reason, SolveForwardStats, SolveResult, Solver};

        // Stop at the engine boundary so theory refinement cannot add terms
        // after preparation has declined the speculative rewrite.
        let mut s = Solver::with_config(Config {
            gate_limit: 0,
            exhaustive_limit: 0,
            prop_steps: 0,
            linear: None,
            eliminate_unconstrained: false,
            ..Config::default()
        });
        let mut layer: Vec<_> = (0..8192).map(|_| s.declare_bv("bit", 1)).collect();
        while layer.len() > 1 {
            let n = layer.len() / 2;
            for i in 0..n {
                layer[i] = s.bvand(layer[2 * i], layer[2 * i + 1]);
            }
            layer.truncate(n);
        }
        let m = s.declare_array("m", 1, 8);
        let v = s.declare_bv("v", 8);
        let stored = s.store(m, layer[0], v);
        let one = s.bv_u64(1, 1);
        let read = s.select(stored, one);
        let expected = s.bv_u64(42, 8);
        let root = s.eq(read, expected);
        s.assert(root);
        let sizes = |t: &Terms| (t.len(), t.consts.len(), t.const_ids.len(), t.bit_eqs.len());
        let before = sizes(s.terms());
        let stop = Arc::new(AtomicBool::new(true));
        s.set_terminate_flag(Arc::clone(&stop));
        assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::Incomplete(msg)) if msg == "cancelled"));
        // Also exercise forwarding itself, independently of check_sat's preflight.
        let mut cancelled = SolveForwardStats::default();
        assert_eq!(forward_roots(s.terms_mut(), &[root], Some(&stop), &mut cancelled), None);
        assert_eq!((cancelled.visits, cancelled.cap_exits), (0, 1));
        assert_eq!(s.terms().log.aborted_nodes, 0);
        assert_eq!(sizes(s.terms()), before);

        stop.store(false, Ordering::Relaxed);
        assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::GateLimit)));
        let work = &s.last_check_telemetry().solve_forward;
        assert_eq!((work.alias.may_alias, work.cap_exits, work.new_terms), (1, 1, 0));
        // One in-flight node can cross the ceiling, then bit_eq emits a raw equality.
        assert!((SOLVE_TERMS..=SOLVE_TERMS + 2).contains(&s.terms().log.aborted_nodes));
        assert_eq!(sizes(s.terms()), before);
        assert!(!s.terms().over_limit());
    }

    #[test]
    fn nested_rewrites_tighten_limits_and_interrupt_equality_peeling() {
        let mut t = Terms::new();
        let x = t.declare_bv("x", 16);
        let mut chain = x;
        for _ in 0..128 {
            let inv = t.bvnot(chain);
            chain = t.bvneg(inv);
        }
        let k = t.bv_u64(0x1234, 16);
        let pair = t.concat(x, x);
        let target = t.bv_u64(0, 32);
        let start = t.len();
        let constants = (t.consts.len(), t.const_ids.len());
        t.set_limit(Some(start + 16));
        let outer = Arc::new(AtomicBool::new(false));
        let inner = Arc::new(AtomicBool::new(false));
        let result = t.try_rewrite_bounded(start + 4, Some(&outer), |t| {
            let peeled = t.try_rewrite_bounded(start + 64, None, |t| {
                let eq = t.eq(chain, k);
                assert!(t.len() <= start + 6, "peeling must obey the outer ceiling");
                Some(eq)
            });
            assert_eq!(peeled, None);
            assert_eq!(t.len(), start);
            assert_eq!((t.consts.len(), t.const_ids.len()), constants);
            t.try_rewrite_bounded(start + 1, Some(&inner), |_| Some(()))?;
            inner.store(true, Ordering::Relaxed);
            assert!(!t.over_limit());
            assert_eq!(t.limit, Some(start + 4));

            outer.store(true, Ordering::Relaxed);
            t.eq(chain, k);
            t.eq(pair, target);
            assert_eq!(t.len(), start + 2, "cancelled equalities stay opaque");
            assert!(t.over_limit());
            Some(())
        });
        assert_eq!(result, None);
        assert_eq!(t.len(), start);
        assert_eq!((t.consts.len(), t.const_ids.len()), constants);
        assert_eq!(t.limit, Some(start + 16));
        assert!(!t.over_limit() && !t.cut);
    }

    #[test]
    fn aborted_probes_do_not_accumulate_constant_payloads() {
        let mut t = Terms::new();
        let kept = t.bv_u64(0, 64);
        for value in 1..=128 {
            let aborted = t.try_rewrite(|t| {
                t.bv_u64(value, 64);
                None::<()>
            });
            assert_eq!(aborted, None);
            assert_eq!((t.consts.len(), t.const_ids.len()), (1, 1));
            assert_eq!(t.bv_u64(0, 64), kept);
        }
        let next = t.bv_u64(1, 64);
        assert_eq!(t.bv_value(next).map(BvVal::low_u64), Some(1));
    }

    #[test]
    fn restoring_an_overwrite_at_the_growth_boundary_does_not_resize_the_cache() {
        let mut map = FxMap::default();
        map.reserve(32);
        let full = map.capacity();
        // Cluster the keys so undoing the final insert can leave a tombstone.
        let key = |i: usize| (i as u64) << 16;
        for i in 0..full - 1 {
            map.insert(key(i), i);
        }
        let old = map.insert(key(0), full);
        let last = key(full - 1);
        let fresh = map.insert(last, full);
        assert_eq!(map.len(), map.capacity());

        restore(&mut map, last, fresh);
        let capacity = map.capacity();
        restore(&mut map, key(0), old);
        assert_eq!(map.capacity(), capacity);
        assert_eq!(map.get(&key(0)), Some(&0));
        assert!(!map.contains_key(&last));
    }

    #[test]
    fn rollback_restores_overwritten_slices_and_discards_speculative_cache_entries() {
        let mut t = Terms::new();
        let x = t.declare_bv("x", 8);
        let y = t.declare_bv("y", 8);
        let xy = t.bvxor(x, y);
        t.descent = REWRITE_DEPTH;
        let shallow = t.extract(xy, 3, 0);
        t.descent = 0;
        t.cut = false;
        let bit = t.declare_bv("bit", 1);
        let cond = t.declare_bool("cond");
        let a = t.declare_array("a", 8, 8);
        let b = t.declare_array("b", 8, 8);
        let array = t.ite(cond, a, b);
        let fp = t.declare("fp", Sort::Fp(Format::F32));
        t.set_proof_origin_index(true);
        let start = (t.len(), t.vars.len(), t.funs.len(), t.fp_domains.len());
        let extracts = t.extracts.clone();
        let payloads = (t.consts.clone(), t.const_ids.clone());
        let aborted = t.try_rewrite(|t| {
            let deep = t.try_rewrite(|t| Some(t.extract(xy, 3, 0)))?;
            assert_ne!(deep, shallow);
            assert_eq!(t.cached_extract(xy, 3, 0), Some(deep));
            t.select(array, x);
            t.bit_eq(bit, true);
            t.fp_to_ieee(fp);
            t.fp_min(fp, fp);
            assert!(!t.ite_reads.is_empty() && !t.bit_eqs.is_empty());
            assert!(!t.fp_nans.is_empty() && !t.fp_hidden.is_empty());
            None::<()>
        });
        assert_eq!(aborted, None);
        assert_eq!(t.extracts, extracts);
        assert!(t.ite_reads.is_empty() && t.bit_eqs.is_empty());
        assert!(t.fp_nans.is_empty() && t.fp_hidden.is_empty());
        assert_eq!((t.len(), t.vars.len(), t.funs.len(), t.fp_domains.len()), start);
        assert_eq!((&t.consts, &t.const_ids), (&payloads.0, &payloads.1));
        let recycled = t.declare_bool("recycled");
        assert_eq!(recycled.index(), start.0);
        let rebuilt = t.extract(xy, 3, 0);
        assert_ne!(rebuilt, shallow);
        assert_eq!(t.width(rebuilt), 4);
        t.fp_to_ieee(fp);
        t.fp_min(fp, fp);
        let ordinals = t.proof_ordinals.as_ref().expect("indexed declarations");
        assert_eq!(ordinals.vars.occurrences.len(), t.vars.len());
        assert_eq!(ordinals.vars.occurrences.last(), Some(&0));
        assert_eq!(ordinals.funs.occurrences, [0]);
    }

    #[test]
    fn unwinding_and_inner_abort_undo_even_cache_only_writes() {
        let mut t = Terms::new();
        let x = t.declare_bv("x", 8);
        let y = t.declare_bv("y", 8);
        let xy = t.concat(x, y);
        let start = t.len();
        let stop = Arc::new(AtomicBool::new(false));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            t.try_rewrite_bounded::<()>(start + 1, Some(&stop), |t| {
                t.extract(xy, 7, 0);
                stop.store(true, Ordering::Relaxed);
                panic!("interrupted rewrite")
            })
        }));
        assert!(result.is_err());
        assert!(t.limit.is_none() && !t.over_limit());
        assert_eq!(t.len(), start);
        assert_eq!(t.cached_extract(xy, 7, 0), None);
        let committed = t.try_rewrite(|t| {
            let low = t.extract(xy, 7, 0);
            let aborted = t.try_rewrite(|t| {
                t.extract(xy, 15, 8);
                None::<()>
            });
            assert_eq!(aborted, None);
            Some(low)
        });
        assert_eq!(committed, Some(y));
        assert_eq!(t.cached_extract(xy, 7, 0), Some(y));
        assert_eq!(t.cached_extract(xy, 15, 8), None);
        assert!(!t.log.active && t.log.writes.is_empty());
    }

    #[test]
    fn abandoned_distributed_slice_does_not_leave_recycled_ids_in_caches() {
        let mut t = Terms::new();
        let x = t.declare_bv("x", 8);
        let y = t.declare_bv("y", 8);
        let xy = t.bvxor(x, y);
        let start = t.len();
        t.set_limit(Some(start + 1));
        assert_eq!(t.try_rewrite(|t| Some(t.extract(xy, 3, 0))), None);
        assert_eq!(t.len(), start);
        t.set_limit(None);
        let z = t.declare_bv("z", 8);
        let low_x = t.extract(x, 3, 0);
        let low_y = t.extract(y, 3, 0);
        assert_ne!(low_x, z);
        assert_eq!(t.width(low_x), 4);
        let low_xy = t.bvxor(low_x, low_y);
        assert_eq!(t.extract(xy, 3, 0), low_xy);
    }

    #[test]
    fn cancellation_during_substitution_stops_before_the_next_rebuild() {
        use crate::linear_bridge::Meter;
        use std::sync::atomic::{AtomicBool, Ordering};
        let mut t = Terms::new();
        let x = t.declare_bv("x", 8);
        let three = t.bv_u64(3, 8);
        let f = t.declare_fun("f", &[Sort::BitVec(8)], Sort::BitVec(8));
        let mut root = x;
        for _ in 0..128 {
            root = t.apply(f, &[root]);
        }
        let stop = AtomicBool::new(false);
        let meter = Meter { limit: Some(u64::MAX), stop: Some(&stop), ..Meter::default() };
        let start = t.len();
        let mut memo = FxMap::default();
        memo.insert(x, three);
        let result = t.substitute_one_metered::<true>(root, &mut memo, |t, n| {
            if t.len() > start {
                stop.store(true, Ordering::Relaxed);
            }
            meter.charge(n)
        });
        assert!(result.is_none() && meter.cancelled.get());
        assert_eq!(t.len(), start + 1);
        assert!(!memo.contains_key(&root));
    }

    #[test]
    fn indices_differ_handles_deep_concats_iteratively_and_conservatively() {
        let mut t = Terms::new();
        let mut a = t.declare_bv("a0", 1);
        let mut b = t.declare_bv("b0", 1);
        // Deep like-split concat chain (> MAX_CONCAT_PAIRS = 64) with a difference at the root leaf.
        let one = t.bv_u64(1, 1);
        let zero = t.bv_zero(1);
        a = t.concat(a, zero);
        b = t.concat(b, one);
        for i in 1..256 {
            let ai = t.declare_bv(&format!("a{i}"), 1);
            let bi = t.declare_bv(&format!("b{i}"), 1);
            a = t.concat(ai, a);
            b = t.concat(bi, b);
        }
        assert!(!t.indices_differ(a, b), "deep concat past MAX_CONCAT_PAIRS must return false conservatively");

        // Shallow like-split concat with differing low bit still proves difference.
        let x0 = t.declare_bv("x0", 8);
        let y0 = t.declare_bv("y0", 8);
        let lo0 = t.bv_zero(1);
        let lo1 = t.bv_u64(1, 1);
        let cx = t.concat(x0, lo0);
        let cy = t.concat(y0, lo1);
        assert!(t.indices_differ(cx, cy));
    }
}
