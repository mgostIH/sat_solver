//! Bounded, iterative GF(2)-linear bit-level identity proving.
//!
//! Normalizes individual bits of Bool and bit-vector expressions into canonical
//! affine forms over opaque bit atoms (`c ^ a_1 ^ ... ^ a_k` with strictly sorted,
//! duplicate-free atoms). Nonlinear operations remain opaque `BitAtom(term, bit)`.
//!
//! Soundness contract:
//! - Read-only over [`Terms`]; never mutates the term store or affects certified CNF
//!   generation or model validation.
//! - Exhausting any traversal, atom-set, memory, or Boolean cap fails closed
//!   (`Err(Limit)` / `false`) so the caller falls back to the ordinary solver.
//! - Two expressions are proved equal only when every bit has an identical normalized
//!   [`AffineBit`]; differing normalized forms never imply inequality (except when
//!   identical atom sets differ only in their constant bit).
//! - Positive/negative anchors store only top-level asserted `(dis)equalities` of a
//!   prepared base; sibling probe checks pass `cache: None` so nothing leaks.

use crate::bv::{BvVal, mask64};
use crate::gf2_packed;
use crate::obligation::ExactEq;
use crate::term::{FxMap, Kind, Sort, Term, Terms};
use std::rc::Rc;

/// Hard cap on distinct `(Term, bit)` nodes entered per tautology pass.
const MAX_NODES: usize = 32_768;
/// Hard cap on distinct `(Term, bit)` nodes entered per anchor/equality pass.
const MAX_ANCHOR_NODES: usize = 16_384;
/// Hard cap on DFS loop iterations relative to `node_limit`.
const STEP_FACTOR: usize = 4;
/// Hard cap on opaque atoms in a single normalized [`AffineBit`].
const MAX_ATOMS_PER_BIT: usize = 256;
/// Hard cap on cumulative newly allocated atom entries across one normalizer.
const MAX_TOTAL_ATOMS: usize = 1_048_576;
/// Hard cap on cumulative sorted-merge work across one normalizer.
const MAX_XOR_WORK: usize = 2_097_152;
/// Hard cap on cumulative bit-pair comparisons across one normalizer.
const MAX_BIT_COMPARISONS: usize = 65_536;
/// Hard cap on Boolean nodes visited per `forced_bool` query.
const MAX_BOOL_NODES: usize = 256;
/// Hard cap on top-level conjuncts expanded from asserted roots.
const MAX_CONJUNCTS: usize = 4_096;
/// Hard cap on root/node visits performed while splitting top-level conjunctions.
const MAX_CONJUNCT_VISITS: usize = 16_384;
/// Hard cap on retained base anchors per polarity.
const MAX_ANCHORS: usize = 16;
/// Hard cap on bit width stored in an equality anchor.
const MAX_ANCHOR_WIDTH: u32 = 256;
/// Hard cap on cumulative atom entries retained across all anchors in one [`Anchors`].
const MAX_ANCHOR_TOTAL_ATOMS: usize = 16_384;

#[derive(Copy, Clone, Debug)]
pub(crate) struct Limit;

/// A Boolean or one little-endian bit of a bit-vector in its originating term store.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct BitAtom {
    pub term: Term,
    pub bit: u32,
}

/// Strictly sorted, duplicate-free set of opaque atoms with GF(2) coefficient 1.
#[derive(Clone, PartialEq, Eq, Debug)]
enum AtomSet {
    Empty,
    One(BitAtom),
    /// Invariant: length >= 2, strictly ascending.
    Many(Rc<[BitAtom]>),
}

impl AtomSet {
    fn len(&self) -> usize {
        match self {
            AtomSet::Empty => 0,
            AtomSet::One(_) => 1,
            AtomSet::Many(items) => items.len(),
        }
    }

    fn is_empty(&self) -> bool {
        matches!(self, AtomSet::Empty)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct AffineBit {
    pub(crate) constant: bool,
    atoms: AtomSet,
}

impl AffineBit {
    pub(crate) fn atoms(&self) -> &[BitAtom] {
        match &self.atoms {
            AtomSet::Empty => &[],
            AtomSet::One(atom) => std::slice::from_ref(atom),
            AtomSet::Many(atoms) => atoms,
        }
    }

    fn constant(value: bool) -> AffineBit {
        AffineBit { constant: value, atoms: AtomSet::Empty }
    }

    fn atom(term: Term, bit: u32) -> AffineBit {
        AffineBit { constant: false, atoms: AtomSet::One(BitAtom { term, bit }) }
    }

    fn flipped(&self, flip: bool) -> AffineBit {
        if !flip { self.clone() } else { AffineBit { constant: !self.constant, atoms: self.atoms.clone() } }
    }

    fn constant_value(&self) -> Option<bool> {
        self.atoms.is_empty().then_some(self.constant)
    }

    fn is_false(&self) -> bool {
        !self.constant && self.atoms.is_empty()
    }

    fn is_true(&self) -> bool {
        self.constant && self.atoms.is_empty()
    }

    fn differs_by_one(&self, other: &AffineBit) -> bool {
        self.constant != other.constant && self.atoms == other.atoms
    }
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) struct Key(pub Term, pub u32);

impl std::hash::Hash for Key {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.hash(state);
        self.1.hash(state);
    }
}

/// One demand step shared by the sparse and packed engines. Only ITE needs
/// information from its children to decide whether to introduce an atom.
#[derive(Clone, Copy)]
pub(crate) enum BitOp {
    Constant(bool),
    Atom,
    Unary(Key, bool),
    Xor(Key, Key, bool),
    Ite { cond: Term, then_key: Key, else_key: Key },
}

pub(crate) fn bit_op(terms: &Terms, Key(t, bit): Key) -> BitOp {
    use BitOp::*;
    let sort = terms.sort(t);
    if !sort.is_bool() && !sort.is_bv() {
        return Atom;
    }
    debug_assert!(bit < sort.width());
    let args = terms.args(t);
    let kind = terms.kind(t);
    match kind {
        Kind::Bool(b) => Constant(b),
        Kind::Const(_) => Constant(terms.bv_value(t).expect("bv const").bit(bit)),
        Kind::Not | Kind::BvNot => Unary(Key(args[0], bit), true),
        Kind::Xor | Kind::BvXor => Xor(Key(args[0], bit), Key(args[1], bit), false),
        // Terms::nary already eliminates Boolean constants, including in
        // n-ary And/Or. A remaining unmasked conjunction/disjunction is opaque.
        Kind::BvAnd | Kind::BvOr => {
            let forced = kind == Kind::BvOr;
            for (x, mask) in [(args[0], args[1]), (args[1], args[0])] {
                if let Some(c) = terms.bv_value(mask) {
                    return if c.bit(bit) == forced { Constant(forced) } else { Unary(Key(x, bit), false) };
                }
            }
            Atom
        }
        Kind::Extract { hi, lo } => {
            debug_assert!(lo + bit <= hi && hi < terms.width(args[0]));
            Unary(Key(args[0], lo + bit), false)
        }
        // Includes zero extension and the builder's constant shift rewrites.
        Kind::Concat => {
            let low = terms.width(args[1]);
            let src = if bit < low { Key(args[1], bit) } else { Key(args[0], bit - low) };
            Unary(src, false)
        }
        Kind::SignExt(_) => Unary(Key(args[0], bit.min(terms.width(args[0]) - 1)), false),
        Kind::BvShl | Kind::BvLshr | Kind::BvAshr => {
            let Some(c) = terms.bv_value(args[1]) else { return Atom };
            match const_shift_source(kind, terms.width(args[0]), bit, c) {
                Some(src) => Unary(Key(args[0], src), false),
                None => Constant(false),
            }
        }
        // Bit zero has no carry-in. For x in {0, 1}, -x replicates bit zero.
        Kind::BvAdd | Kind::BvSub if bit == 0 => Xor(Key(args[0], 0), Key(args[1], 0), false),
        Kind::BvNeg if bit == 0 || is_bool_valued_bv(terms, args[0]) => Unary(Key(args[0], 0), false),
        Kind::BvSlt if terms.bv_value(args[1]).is_some_and(BvVal::is_zero) => {
            Unary(Key(args[0], terms.width(args[0]) - 1), false)
        }
        Kind::Eq => match single_varying_bit(terms, args[0], args[1]) {
            Some(k) => Xor(Key(args[0], k), Key(args[1], k), true),
            None => Atom,
        },
        Kind::Ite => {
            let (cond, then_t, else_t) = (args[0], args[1], args[2]);
            match terms.bool_value(cond) {
                Some(true) => Unary(Key(then_t, bit), false),
                Some(false) => Unary(Key(else_t, bit), false),
                None if then_t == else_t => Unary(Key(else_t, bit), false),
                None => Ite { cond, then_key: Key(then_t, bit), else_key: Key(else_t, bit) },
            }
        }
        _ => Atom,
    }
}

enum Phase {
    Enter,
    Unary { child: Key, flip: bool },
    Xor2 { a: Key, b: Key, flip: bool },
    IteBranches { cond: Term, then_key: Key, else_key: Key },
    IteCond { else_key: Key, cond_key: Key },
}

struct Frame {
    key: Key,
    phase: Phase,
}

/// Cumulative per-check GF(2) work budget shared across equality leaves.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Gf2WorkBudget {
    pub nodes: usize,
    pub steps: usize,
    pub total_atoms: usize,
    pub xor_work: usize,
    pub bit_comparisons: usize,
    pub cap_hit: bool,
}

impl Gf2WorkBudget {
    pub(crate) fn new(nodes: usize) -> Gf2WorkBudget {
        Gf2WorkBudget {
            nodes,
            steps: nodes.saturating_mul(STEP_FACTOR),
            total_atoms: MAX_TOTAL_ATOMS,
            xor_work: MAX_XOR_WORK,
            bit_comparisons: MAX_BIT_COMPARISONS,
            cap_hit: false,
        }
    }

    fn exhausted(&self) -> bool {
        self.nodes == 0 || self.steps == 0 || self.total_atoms == 0 || self.xor_work == 0 || self.bit_comparisons == 0
    }
}

pub(crate) struct Normalizer<'a> {
    terms: &'a Terms,
    meter: Option<&'a crate::linear_bridge::Meter<'a>>,
    query_limit: Option<usize>,
    memo: FxMap<Key, AffineBit>,
    stack: Vec<Frame>,
    scratch: Vec<BitAtom>,
    eq_memo: FxMap<(Term, Term), bool>,
    neq_memo: FxMap<(Term, Term), bool>,
    node_limit: usize,
    step_limit: usize,
    atoms_per_bit_limit: usize,
    total_atoms_limit: usize,
    xor_work_limit: usize,
    bit_comparisons_limit: usize,
    visited: usize,
    steps: usize,
    total_atoms: usize,
    xor_work: usize,
    bit_comparisons: usize,
}

impl<'a> Normalizer<'a> {
    fn new(terms: &'a Terms, node_limit: usize) -> Normalizer<'a> {
        Normalizer {
            terms,
            meter: None,
            query_limit: None,
            memo: FxMap::default(),
            stack: Vec::new(),
            scratch: Vec::new(),
            eq_memo: FxMap::default(),
            neq_memo: FxMap::default(),
            node_limit,
            step_limit: node_limit.saturating_mul(STEP_FACTOR),
            atoms_per_bit_limit: MAX_ATOMS_PER_BIT,
            total_atoms_limit: MAX_TOTAL_ATOMS,
            xor_work_limit: MAX_XOR_WORK,
            bit_comparisons_limit: MAX_BIT_COMPARISONS,
            visited: 0,
            steps: 0,
            total_atoms: 0,
            xor_work: 0,
            bit_comparisons: 0,
        }
    }

    /// System rows need not fit the small anchor width. Cumulative atom and
    /// merge limits still apply even when a very wide form later cancels.
    pub(crate) fn for_system(terms: &'a Terms, node_limit: usize, meter: &'a crate::linear_bridge::Meter) -> Self {
        let mut norm = Self::new(terms, node_limit);
        norm.meter = Some(meter);
        norm.atoms_per_bit_limit = MAX_TOTAL_ATOMS;
        norm
    }

    pub(crate) fn system_work(&self) -> (usize, usize, usize) {
        (self.visited, self.total_atoms, self.xor_work)
    }

    // Each entered node is already one DFS step. Count all steps (including
    // revisits), intermediate allocations, merges and comparisons exactly once.
    fn cost(&self) -> usize {
        self.steps.saturating_add(self.total_atoms).saturating_add(self.xor_work).saturating_add(self.bit_comparisons)
    }

    fn charge(&self, amount: usize) -> bool {
        self.meter.is_none_or(|m| m.charge(amount)) && self.query_limit.is_none_or(|limit| self.cost() <= limit)
    }

    /// The bridge shares an aggregate allowance between queries and proof
    /// work. Return this query's delta even if the last charge was rejected.
    pub(crate) fn query_bit(
        &mut self,
        a: Term,
        b: Option<Term>,
        bit: u32,
        remaining: usize,
    ) -> (Result<AffineBit, Limit>, usize) {
        let before = self.cost();
        self.query_limit = Some(before.saturating_add(remaining));
        let result = self.equation_bit(a, b, bit);
        self.query_limit = None;
        (result, self.cost() - before)
    }

    /// One bit of `a ^ b` (or `a ^ true` for a Boolean assertion).
    pub(crate) fn equation_bit(&mut self, a: Term, b: Option<Term>, bit: u32) -> Result<AffineBit, Limit> {
        let lhs = self.normalize_bit(a, bit)?;
        let Some(b) = b else {
            return Ok(lhs.flipped(true));
        };
        let rhs = self.normalize_bit(b, bit)?;
        self.xor_bits(&lhs, &rhs, false)
    }

    fn with_budget(terms: &'a Terms, budget: &Gf2WorkBudget) -> Normalizer<'a> {
        let mut norm = Normalizer::new(terms, MAX_NODES.min(budget.nodes));
        norm.step_limit = MAX_NODES.saturating_mul(STEP_FACTOR).min(budget.steps);
        norm.total_atoms_limit = MAX_TOTAL_ATOMS.min(budget.total_atoms);
        norm.xor_work_limit = MAX_XOR_WORK.min(budget.xor_work);
        norm.bit_comparisons_limit = MAX_BIT_COMPARISONS.min(budget.bit_comparisons);
        norm
    }

    fn charge_cmp(&mut self, amount: usize) -> Result<(), Limit> {
        let Some(next) = self.bit_comparisons.checked_add(amount) else {
            self.bit_comparisons = usize::MAX;
            return Err(Limit);
        };
        self.bit_comparisons = next;
        if !self.charge(amount) || self.bit_comparisons > self.bit_comparisons_limit {
            return Err(Limit);
        }
        Ok(())
    }

    fn charge_work(&mut self, amount: usize) -> Result<(), Limit> {
        let Some(next) = self.xor_work.checked_add(amount) else {
            self.xor_work = usize::MAX;
            return Err(Limit);
        };
        self.xor_work = next;
        if !self.charge(amount) || self.xor_work > self.xor_work_limit {
            return Err(Limit);
        }
        Ok(())
    }

    fn charge_atoms(&mut self, amount: usize) -> Result<(), Limit> {
        let Some(next) = self.total_atoms.checked_add(amount) else {
            self.total_atoms = usize::MAX;
            return Err(Limit);
        };
        self.total_atoms = next;
        if !self.charge(amount) || self.total_atoms > self.total_atoms_limit {
            return Err(Limit);
        }
        Ok(())
    }

    fn xor_atoms(&mut self, a: &AtomSet, b: &AtomSet) -> Result<AtomSet, Limit> {
        match (a, b) {
            (AtomSet::Empty, other) | (other, AtomSet::Empty) => Ok(other.clone()),
            (AtomSet::One(x), AtomSet::One(y)) => {
                self.charge_work(2)?;
                if x == y {
                    return Ok(AtomSet::Empty);
                }
                self.charge_atoms(2)?;
                let pair = if x < y { [*x, *y] } else { [*y, *x] };
                Ok(AtomSet::Many(Rc::from(pair)))
            }
            (AtomSet::One(x), AtomSet::Many(items)) | (AtomSet::Many(items), AtomSet::One(x)) => {
                self.charge_work(items.len() + 1)?;
                match items.binary_search(x) {
                    Ok(idx) => {
                        if items.len() == 2 {
                            return Ok(AtomSet::One(items[1 - idx]));
                        }
                        let new_len = items.len() - 1;
                        self.charge_atoms(new_len)?;
                        self.scratch.clear();
                        self.scratch.extend_from_slice(&items[..idx]);
                        self.scratch.extend_from_slice(&items[idx + 1..]);
                        Ok(AtomSet::Many(Rc::from(self.scratch.as_slice())))
                    }
                    Err(idx) => {
                        let new_len = items.len() + 1;
                        if new_len > self.atoms_per_bit_limit {
                            return Err(Limit);
                        }
                        self.charge_atoms(new_len)?;
                        self.scratch.clear();
                        self.scratch.extend_from_slice(&items[..idx]);
                        self.scratch.push(*x);
                        self.scratch.extend_from_slice(&items[idx..]);
                        Ok(AtomSet::Many(Rc::from(self.scratch.as_slice())))
                    }
                }
            }
            (AtomSet::Many(sa), AtomSet::Many(sb)) => {
                if Rc::ptr_eq(sa, sb) {
                    self.charge_work(1)?;
                    return Ok(AtomSet::Empty);
                }
                self.charge_work(sa.len() + sb.len())?;
                self.scratch.clear();
                let (mut i, mut j) = (0usize, 0usize);
                while i < sa.len() && j < sb.len() {
                    match sa[i].cmp(&sb[j]) {
                        std::cmp::Ordering::Less => {
                            if self.scratch.len() == self.atoms_per_bit_limit {
                                return Err(Limit);
                            }
                            self.scratch.push(sa[i]);
                            i += 1;
                        }
                        std::cmp::Ordering::Greater => {
                            if self.scratch.len() == self.atoms_per_bit_limit {
                                return Err(Limit);
                            }
                            self.scratch.push(sb[j]);
                            j += 1;
                        }
                        std::cmp::Ordering::Equal => {
                            i += 1;
                            j += 1;
                        }
                    }
                }
                let rem_a = sa.len() - i;
                let rem_b = sb.len() - j;
                if self.scratch.len() + rem_a + rem_b > self.atoms_per_bit_limit {
                    return Err(Limit);
                }
                self.scratch.extend_from_slice(&sa[i..]);
                self.scratch.extend_from_slice(&sb[j..]);
                debug_assert!(self.scratch.windows(2).all(|w| w[0] < w[1]));
                match self.scratch.len() {
                    0 => Ok(AtomSet::Empty),
                    1 => Ok(AtomSet::One(self.scratch[0])),
                    len => {
                        self.charge_atoms(len)?;
                        Ok(AtomSet::Many(Rc::from(self.scratch.as_slice())))
                    }
                }
            }
        }
    }

    fn xor_bits(&mut self, a: &AffineBit, b: &AffineBit, flip: bool) -> Result<AffineBit, Limit> {
        let constant = a.constant ^ b.constant ^ flip;
        let atoms = self.xor_atoms(&a.atoms, &b.atoms)?;
        Ok(AffineBit { constant, atoms })
    }

    fn push_enter(&mut self, key: Key) {
        if !self.memo.contains_key(&key) {
            self.stack.push(Frame { key, phase: Phase::Enter });
        }
    }

    fn normalize_bit(&mut self, term: Term, bit: u32) -> Result<AffineBit, Limit> {
        let root = Key(term, bit);
        if let Some(cached) = self.memo.get(&root) {
            return Ok(cached.clone());
        }
        self.stack.clear();
        self.stack.push(Frame { key: root, phase: Phase::Enter });
        while let Some(frame) = self.stack.pop() {
            self.steps += 1;
            if !self.charge(1) || self.steps > self.step_limit {
                self.stack.clear();
                return Err(Limit);
            }
            let key = frame.key;
            match frame.phase {
                Phase::Enter => {
                    if self.memo.contains_key(&key) {
                        continue;
                    }
                    if self.visited >= self.node_limit {
                        self.stack.clear();
                        return Err(Limit);
                    }
                    self.visited += 1;
                    self.enter(key);
                }
                Phase::Unary { child, flip } => {
                    let value = self.memo[&child].flipped(flip);
                    self.memo.insert(key, value);
                }
                Phase::Xor2 { a, b, flip } => {
                    let va = self.memo[&a].clone();
                    let vb = self.memo[&b].clone();
                    let value = match self.xor_bits(&va, &vb, flip) {
                        Ok(v) => v,
                        Err(err) => {
                            self.stack.clear();
                            return Err(err);
                        }
                    };
                    self.memo.insert(key, value);
                }
                Phase::IteBranches { cond, then_key, else_key } => {
                    let a_len = self.memo[&then_key].atoms.len();
                    let b_len = self.memo[&else_key].atoms.len();
                    if let Err(err) = self.charge_cmp(1).and_then(|()| self.charge_work(a_len + b_len)) {
                        self.stack.clear();
                        return Err(err);
                    }
                    let same_atoms = self.memo[&then_key].atoms == self.memo[&else_key].atoms;
                    if !same_atoms {
                        self.memo.insert(key, AffineBit::atom(key.0, key.1));
                        continue;
                    }
                    let same_const = self.memo[&then_key].constant == self.memo[&else_key].constant;
                    if same_const {
                        let value = self.memo[&else_key].clone();
                        self.memo.insert(key, value);
                        continue;
                    }
                    // `d_i == 1`, so `ite(cond, a, b)_i = b_i ^ cond`.
                    let cond_key = Key(cond, 0);
                    if let Some(cv) = self.memo.get(&cond_key).cloned() {
                        let bv = self.memo[&else_key].clone();
                        let value = match self.xor_bits(&bv, &cv, false) {
                            Ok(v) => v,
                            Err(err) => {
                                self.stack.clear();
                                return Err(err);
                            }
                        };
                        self.memo.insert(key, value);
                    } else {
                        self.stack.push(Frame { key, phase: Phase::IteCond { else_key, cond_key } });
                        self.push_enter(cond_key);
                    }
                }
                Phase::IteCond { else_key, cond_key } => {
                    let bv = self.memo[&else_key].clone();
                    let cv = self.memo[&cond_key].clone();
                    let value = match self.xor_bits(&bv, &cv, false) {
                        Ok(v) => v,
                        Err(err) => {
                            self.stack.clear();
                            return Err(err);
                        }
                    };
                    self.memo.insert(key, value);
                }
            }
        }
        Ok(self.memo[&root].clone())
    }

    fn insert_const(&mut self, key: Key, value: bool) {
        self.memo.insert(key, AffineBit::constant(value));
    }

    fn insert_opaque(&mut self, key: Key) {
        self.memo.insert(key, AffineBit::atom(key.0, key.1));
    }

    fn push_unary(&mut self, key: Key, child: Key, flip: bool) {
        debug_assert!(child.0.index() < key.0.index());
        if let Some(cached) = self.memo.get(&child) {
            let value = cached.flipped(flip);
            self.memo.insert(key, value);
            return;
        }
        self.stack.push(Frame { key, phase: Phase::Unary { child, flip } });
        self.push_enter(child);
    }

    fn push_xor2(&mut self, key: Key, a: Key, b: Key, flip: bool) {
        debug_assert!(a.0.index() < key.0.index());
        debug_assert!(b.0.index() < key.0.index());
        if a == b {
            self.insert_const(key, flip);
            return;
        }
        self.stack.push(Frame { key, phase: Phase::Xor2 { a, b, flip } });
        self.push_enter(b);
        self.push_enter(a);
    }

    fn enter(&mut self, key: Key) {
        match bit_op(self.terms, key) {
            BitOp::Constant(b) => self.insert_const(key, b),
            BitOp::Atom => self.insert_opaque(key),
            BitOp::Unary(child, flip) => self.push_unary(key, child, flip),
            BitOp::Xor(a, b, flip) => self.push_xor2(key, a, b, flip),
            BitOp::Ite { cond, then_key, else_key } => {
                self.stack.push(Frame { key, phase: Phase::IteBranches { cond, then_key, else_key } });
                self.push_enter(else_key);
                self.push_enter(then_key);
            }
        }
    }

    fn prove_equal(&mut self, a: Term, b: Term) -> Result<bool, Limit> {
        let sa = self.terms.sort(a);
        if sa != self.terms.sort(b) || (!sa.is_bool() && !sa.is_bv()) {
            return Ok(false);
        }
        let pair = if a <= b { (a, b) } else { (b, a) };
        if let Some(&cached) = self.eq_memo.get(&pair) {
            self.charge_cmp(1)?;
            return Ok(cached);
        }
        let w = sa.width();
        // Check MSB down to LSB so nonlinear arithmetic mismatches bail out on bit w-1.
        for bit in (0..w).rev() {
            self.charge_cmp(1)?;
            let na = self.normalize_bit(a, bit)?;
            let nb = self.normalize_bit(b, bit)?;
            self.charge_work(na.atoms.len() + nb.atoms.len())?;
            if na != nb {
                self.eq_memo.insert(pair, false);
                return Ok(false);
            }
        }
        self.eq_memo.insert(pair, true);
        Ok(true)
    }

    fn prove_unequal(&mut self, a: Term, b: Term) -> Result<bool, Limit> {
        let sa = self.terms.sort(a);
        if sa != self.terms.sort(b) || (!sa.is_bool() && !sa.is_bv()) {
            return Ok(false);
        }
        let pair = if a <= b { (a, b) } else { (b, a) };
        if let Some(&cached) = self.neq_memo.get(&pair) {
            self.charge_cmp(1)?;
            return Ok(cached);
        }
        let w = sa.width();
        for bit in (0..w).rev() {
            self.charge_cmp(1)?;
            let na = self.normalize_bit(a, bit)?;
            let nb = self.normalize_bit(b, bit)?;
            self.charge_work(na.atoms.len() + nb.atoms.len())?;
            if na.differs_by_one(&nb) {
                self.neq_memo.insert(pair, true);
                return Ok(true);
            }
        }
        self.neq_memo.insert(pair, false);
        Ok(false)
    }

    /// Computes `a ^ b` bit-by-bit (`[0..w]`) for Bool or bounded-width BitVec terms.
    fn difference(&mut self, a: Term, b: Term) -> Result<Option<(Sort, Vec<AffineBit>)>, Limit> {
        let sa = self.terms.sort(a);
        if sa != self.terms.sort(b) || (!sa.is_bool() && !sa.is_bv()) {
            return Ok(None);
        }
        let w = sa.width();
        if w > MAX_ANCHOR_WIDTH {
            return Ok(None);
        }
        let mut bits = Vec::with_capacity(w as usize);
        for bit in 0..w {
            self.charge_cmp(1)?;
            let na = self.normalize_bit(a, bit)?;
            let nb = self.normalize_bit(b, bit)?;
            self.charge_work(na.atoms.len() + nb.atoms.len())?;
            bits.push(self.xor_bits(&na, &nb, false)?);
        }
        Ok(Some((sa, bits)))
    }

    /// Checks whether `a ^ b` matches any anchor in `anchors` without allocating
    /// a full difference vector when no anchor shares the same sort.
    fn matches_any_anchor(&mut self, anchors: &[Anchor], a: Term, b: Term) -> Result<bool, Limit> {
        let sa = self.terms.sort(a);
        if sa != self.terms.sort(b) || (!sa.is_bool() && !sa.is_bv()) {
            return Ok(false);
        }
        let mut candidates: Vec<usize> =
            anchors.iter().enumerate().filter_map(|(i, anc)| (anc.sort == sa).then_some(i)).collect();
        if candidates.is_empty() {
            return Ok(false);
        }
        let w = sa.width();
        for bit in (0..w).rev() {
            self.charge_cmp(candidates.len())?;
            let na = self.normalize_bit(a, bit)?;
            let nb = self.normalize_bit(b, bit)?;
            let diff = self.xor_bits(&na, &nb, false)?;
            let mut write = 0usize;
            for read in 0..candidates.len() {
                let idx = candidates[read];
                let target = &anchors[idx].bits[bit as usize];
                self.charge_work(diff.atoms.len() + target.atoms.len())?;
                if *target == diff {
                    candidates[write] = idx;
                    write += 1;
                }
            }
            candidates.truncate(write);
            if candidates.is_empty() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Budgeted membership check charging every anchor bit comparison and atom scan.
    fn contains_anchor(&mut self, anchors: &[Anchor], target: &Anchor) -> Result<bool, Limit> {
        for anc in anchors {
            if anc.sort != target.sort || anc.bits.len() != target.bits.len() {
                self.charge_cmp(1)?;
                continue;
            }
            let mut equal = true;
            for (a, b) in anc.bits.iter().zip(&target.bits) {
                self.charge_cmp(1)?;
                self.charge_work(a.atoms.len() + b.atoms.len())?;
                if a != b {
                    equal = false;
                    break;
                }
            }
            if equal {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Source bit index for a constant-shift bit-vector operator (`None` means constant `0`).
fn const_shift_source(kind: Kind, w: u32, bit: u32, shift: &BvVal) -> Option<u32> {
    match kind {
        Kind::BvShl => shift.to_u64().filter(|&k| k <= u64::from(bit)).map(|k| bit - k as u32),
        Kind::BvLshr => shift
            .to_u64()
            .and_then(|k| u64::from(bit).checked_add(k))
            .filter(|&src| src < u64::from(w))
            .map(|src| src as u32),
        Kind::BvAshr => {
            let src = match shift.to_u64().and_then(|k| u64::from(bit).checked_add(k)) {
                Some(s) if s < u64::from(w) => s as u32,
                _ => w - 1,
            };
            Some(src)
        }
        _ => None,
    }
}

/// True when every concrete value of `t` is guaranteed to lie in `{0, 1}`.
fn is_bool_valued_bv(terms: &Terms, t: Term) -> bool {
    let w = terms.width(t);
    if w == 1 {
        return true;
    }
    if w <= 64 && terms.domain(t).is_some_and(|d| !d.is_empty() && d.hi <= 1) {
        return true;
    }
    match terms.kind(t) {
        Kind::Concat => {
            terms.bv_value(terms.arg(t, 0)).is_some_and(BvVal::is_zero) && terms.width(terms.arg(t, 1)) == 1
        }
        Kind::BvAnd => {
            terms.bv_value(terms.arg(t, 0)).is_some_and(BvVal::is_one)
                || terms.bv_value(terms.arg(t, 1)).is_some_and(BvVal::is_one)
        }
        _ => false,
    }
}

/// If `a` and `b` (same Bool or BitVec sort) are statically known equal at every bit
/// position except exactly one position `k`, returns `Some(k)`.
fn single_varying_bit(terms: &Terms, a: Term, b: Term) -> Option<u32> {
    let sa = terms.sort(a);
    if sa != terms.sort(b) {
        return None;
    }
    if sa.is_bool() || sa == Sort::BitVec(1) {
        return Some(0);
    }
    if !sa.is_bv() {
        return None;
    }
    let w = terms.width(a);
    if w <= 64 {
        let da = terms.raw_domain(a);
        let db = terms.raw_domain(b);
        let fixed_equal = (da.zeros & db.zeros) | (da.ones & db.ones);
        let varying = !fixed_equal & mask64(w);
        if varying.is_power_of_two() {
            return Some(varying.trailing_zeros());
        }
        return None;
    }
    // Wide terms lack `Domain` tracking; handle single-bit masks and `zext(bv1)`.
    for (x, y) in [(a, b), (b, a)] {
        let Some(k) = terms.bv_value(y) else { continue };
        match terms.kind(x) {
            Kind::Concat
                if terms.bv_value(terms.arg(x, 0)).is_some_and(BvVal::is_zero)
                    && terms.width(terms.arg(x, 1)) == 1
                    && (k.is_zero() || k.is_one()) =>
            {
                return Some(0);
            }
            Kind::BvAnd => {
                let mask = terms.bv_value(terms.arg(x, 1)).or_else(|| terms.bv_value(terms.arg(x, 0)));
                if let Some(m) = mask
                    && let Some(bit) = m.power_of_two()
                    && (k.is_zero() || k == m)
                {
                    return Some(bit);
                }
            }
            _ => {}
        }
    }
    None
}

/// A normalized equality constraint `diff == 0` (positive) or `diff != 0` (negative).
/// Over GF(2), `a ^ b == b ^ a`, so there is no sign ambiguity.
#[derive(Clone, PartialEq, Eq)]
struct Anchor {
    sort: Sort,
    bits: Vec<AffineBit>,
}

impl Anchor {
    fn atom_count(&self) -> usize {
        self.bits.iter().map(|b| b.atoms.len()).sum()
    }
}

/// Cached GF(2) equality/disequality anchors from a prepared base.
#[derive(Default)]
pub(crate) struct Anchors {
    positive: Vec<Anchor>,
    negative: Vec<Anchor>,
}

fn apply_norm_budget(budget: &mut Gf2WorkBudget, norm: &Normalizer<'_>, hit_limit: bool) {
    budget.nodes = budget.nodes.saturating_sub(norm.visited.max(1));
    budget.steps = budget.steps.saturating_sub(norm.steps);
    budget.total_atoms = budget.total_atoms.saturating_sub(norm.total_atoms);
    budget.xor_work = budget.xor_work.saturating_sub(norm.xor_work);
    budget.bit_comparisons = budget.bit_comparisons.saturating_sub(norm.bit_comparisons);
    if hit_limit {
        budget.cap_hit = true;
    }
}

/// Bounded, read-only GF(2) equality classification against immutable base anchors.
/// Deducts actual spent nodes, steps, atoms, XOR work, and bit comparisons from
/// `budget` even when a limit is hit.
pub(crate) fn classify_equality(
    terms: &Terms,
    lhs: Term,
    rhs: Term,
    ctx: &Anchors,
    budget: &mut Gf2WorkBudget,
    packed: &mut gf2_packed::Pass,
) -> ExactEq {
    budget.cap_hit = false;
    if lhs == rhs {
        return ExactEq::Equal;
    }
    let sa = terms.sort(lhs);
    if sa != terms.sort(rhs) || (!sa.is_bool() && !sa.is_bv()) {
        return ExactEq::Unknown;
    }
    if !budget.exhausted() {
        let mut norm = Normalizer::with_budget(terms, budget);
        let outcome = classify_with_norm(&mut norm, lhs, rhs, ctx);
        apply_norm_budget(budget, &norm, outcome.is_err());
        if let Ok(eq) = outcome {
            return eq;
        }
    }
    // Drop the sparse scratch before entering the independent packed pass.
    budget.cap_hit = true;
    packed.classify(terms, lhs, rhs)
}

/// Bounded, read-only GF(2) constant classification for a Boolean term.
/// Deducts spent work identically to [`classify_equality`].
pub(crate) fn classify_bool_constant(terms: &Terms, term: Term, budget: &mut Gf2WorkBudget) -> Option<bool> {
    budget.cap_hit = false;
    if let Some(b) = terms.bool_value(term) {
        return Some(b);
    }
    if !terms.sort(term).is_bool() {
        return None;
    }
    if budget.exhausted() {
        budget.cap_hit = true;
        return None;
    }
    let mut norm = Normalizer::with_budget(terms, budget);
    let outcome = norm.normalize_bit(term, 0);
    apply_norm_budget(budget, &norm, outcome.is_err());
    match outcome {
        Ok(bit) => bit.constant_value(),
        Err(Limit) => None,
    }
}

fn classify_with_norm(norm: &mut Normalizer<'_>, lhs: Term, rhs: Term, ctx: &Anchors) -> Result<ExactEq, Limit> {
    if norm.prove_equal(lhs, rhs)? {
        return Ok(ExactEq::Equal);
    }
    if norm.prove_unequal(lhs, rhs)? {
        return Ok(ExactEq::Different);
    }
    if !ctx.positive.is_empty() && norm.matches_any_anchor(&ctx.positive, lhs, rhs)? {
        return Ok(ExactEq::Equal);
    }
    if !ctx.negative.is_empty() && norm.matches_any_anchor(&ctx.negative, lhs, rhs)? {
        return Ok(ExactEq::Different);
    }
    Ok(ExactEq::Unknown)
}

impl Anchors {
    /// Checks whether `roots` (together with base anchors in `self`) are provably
    /// unsatisfiable via bounded GF(2) reasoning. When `cache` is `Some`, saves the
    /// prepared base's anchors into `*cache`; sibling probe checks pass `None`.
    pub(crate) fn contradiction(
        &self,
        terms: &Terms,
        roots: &[Term],
        cache: Option<&mut Self>,
        packed: &mut gf2_packed::Pass,
    ) -> bool {
        let conjuncts = split_conjuncts(terms, roots);
        if conjuncts.is_empty() {
            if let Some(cache) = cache {
                *cache = Self::default();
            }
            return false;
        }
        // Pass 1: fast tautology / base-anchor refutation on each root (stops at the
        // first mismatching bit; allocates zero anchor storage on hits).
        let mut norm = Normalizer::new(terms, MAX_NODES);
        // One triggering equality per distinct conjunct (at most MAX_CONJUNCTS).
        // Replaying the root will also reach children short-circuited here.
        let mut deferred = vec![None; conjuncts.len()];
        for (i, &(root, direct)) in conjuncts.iter().enumerate() {
            if forced_bool(
                &mut norm,
                root,
                false,
                &self.positive,
                &[],
                &self.negative,
                &[],
                packed,
                Wide::Collect(&mut deferred[i]),
            ) {
                return true;
            }
            if direct {
                packed.note_disequality(terms, root);
            }
            if packed.stopped() {
                return false;
            }
        }
        drop(norm);
        // Pass 2: bounded anchor extraction, base-vs-probe cross-matching, and
        // constant-1 equality refutation (e.g. `eq(a, a ^ 1)`).
        let mut anorm = Normalizer::new(terms, MAX_ANCHOR_NODES);
        let mut local = Self::default();
        let mut local_atoms = 0usize;
        let need_positive = cache.is_some()
            || conjuncts.iter().any(|&(r, _)| matches!(terms.kind(r), Kind::Not | Kind::Or | Kind::Ite | Kind::Xor));

        // Only direct, anchor-width positive equalities strictly before this
        // index have completed the sparse pass. Both budget exits exclude i.
        let mut checked_until = conjuncts.len();
        for (i, &(root, _)) in conjuncts.iter().enumerate() {
            if terms.kind(root) != Kind::Eq {
                continue;
            }
            let (a, b) = (terms.arg(root, 0), terms.arg(root, 1));
            let diff = match anorm.difference(a, b) {
                Ok(Some(pair)) => pair,
                Ok(None) => continue,
                Err(Limit) => {
                    checked_until = i;
                    break;
                }
            };
            if diff.1.iter().any(AffineBit::is_true) {
                return true;
            }
            if diff.1.iter().all(AffineBit::is_false) {
                continue;
            }
            let anchor = Anchor { sort: diff.0, bits: diff.1 };
            match anorm.contains_anchor(&self.negative, &anchor) {
                Ok(true) => return true,
                Ok(false) => {}
                Err(Limit) => {
                    checked_until = i;
                    break;
                }
            }
            if need_positive && local.positive.len() < MAX_ANCHORS {
                let cost = anchor.atom_count();
                if local_atoms + cost <= MAX_ANCHOR_TOTAL_ATOMS {
                    local_atoms += cost;
                    local.positive.push(anchor);
                }
            }
        }

        for &(root, _) in &conjuncts {
            if terms.kind(root) != Kind::Not {
                continue;
            }
            let inner = terms.arg(root, 0);
            if terms.kind(inner) != Kind::Eq {
                continue;
            }
            let (a, b) = (terms.arg(inner, 0), terms.arg(inner, 1));
            let diff = match anorm.difference(a, b) {
                Ok(Some(pair)) => pair,
                Ok(None) => continue,
                Err(Limit) => break,
            };
            if diff.1.iter().all(AffineBit::is_false) {
                return true;
            }
            if diff.1.iter().any(AffineBit::is_true) {
                continue;
            }
            let anchor = Anchor { sort: diff.0, bits: diff.1 };
            match anorm.contains_anchor(&self.positive, &anchor) {
                Ok(true) => return true,
                Ok(false) => {}
                Err(Limit) => break,
            }
            match anorm.contains_anchor(&local.positive, &anchor) {
                Ok(true) => return true,
                Ok(false) => {}
                Err(Limit) => break,
            }
            if cache.is_some() && local.negative.len() < MAX_ANCHORS {
                let cost = anchor.atom_count();
                if local_atoms + cost <= MAX_ANCHOR_TOTAL_ATOMS {
                    local_atoms += cost;
                    local.negative.push(anchor);
                }
            }
        }

        // Handle compound mismatch roots that reference local positive anchors.
        if !local.positive.is_empty() {
            for (i, &(root, _)) in conjuncts.iter().enumerate() {
                if matches!(terms.kind(root), Kind::Or | Kind::Not | Kind::Ite | Kind::Xor)
                    && forced_bool(
                        &mut anorm,
                        root,
                        false,
                        &self.positive,
                        &local.positive,
                        &self.negative,
                        &local.negative,
                        packed,
                        Wide::Collect(&mut deferred[i]),
                    )
                {
                    return true;
                }
                if packed.stopped() {
                    return false;
                }
            }
        }

        drop(anorm);
        // A false disjunct is not a refutation. Replay the enclosing Boolean
        // proof, with a separate bounded sparse allowance for wide comparisons.
        let mut wide_norm = Normalizer::new(terms, MAX_NODES);
        let mut checked = FxMap::default();
        for (i, trigger) in deferred.into_iter().enumerate() {
            let Some(eq) = trigger else { continue };
            let (root, _) = conjuncts[i];
            if root == eq && i < checked_until && terms.width(terms.arg(eq, 0)) <= MAX_ANCHOR_WIDTH {
                continue;
            }
            if forced_bool(
                &mut wide_norm,
                root,
                false,
                &self.positive,
                &local.positive,
                &self.negative,
                &local.negative,
                packed,
                Wide::Resolve(&mut checked),
            ) {
                return true;
            }
            if packed.stopped() {
                return false;
            }
        }

        if let Some(cache) = cache {
            *cache = local;
        }
        false
    }
}

/// Splits top-level `Kind::And` conjuncts lazily and iteratively with deduplication
/// and hard caps on both collected conjuncts and total traversal visits.
/// The flag distinguishes a direct root from an And child for witness pinning.
fn split_conjuncts(terms: &Terms, roots: &[Term]) -> Vec<(Term, bool)> {
    use std::collections::hash_map::Entry;

    let mut out: Vec<(Term, bool)> = Vec::new();
    // Expanded And nodes have no output slot.
    let mut seen: FxMap<Term, Option<usize>> = FxMap::default();
    let mut stack = Vec::new();
    let mut visits = 0usize;
    for &root in roots {
        if out.len() >= MAX_CONJUNCTS || visits >= MAX_CONJUNCT_VISITS {
            break;
        }
        stack.push(root);
        while let Some(t) = stack.pop() {
            if out.len() >= MAX_CONJUNCTS || visits >= MAX_CONJUNCT_VISITS {
                stack.clear();
                break;
            }
            visits += 1;
            let slot = match seen.entry(t) {
                Entry::Occupied(entry) => {
                    if let Some(i) = *entry.get() {
                        out[i].1 |= t == root;
                    }
                    continue;
                }
                Entry::Vacant(entry) => entry.insert(None),
            };
            if terms.kind(t) == Kind::And {
                let args = terms.args(t);
                let room = MAX_CONJUNCT_VISITS.saturating_sub(visits).saturating_sub(stack.len());
                if args.len() <= room && stack.len() + args.len() <= MAX_CONJUNCTS {
                    stack.extend(args.iter().rev().copied());
                    continue;
                }
            }
            *slot = Some(out.len());
            out.push((t, t == root));
        }
    }
    debug_assert!(out.len() <= MAX_CONJUNCTS);
    out
}

enum BoolFrame {
    Enter {
        term: Term,
        target: bool,
    },
    /// Waiting for `inner == !target`.
    Not {
        term: Term,
        target: bool,
        inner: Term,
    },
    /// Short-circuiting `All` (`And` at `true`, `Or` at `false`) or `Any`
    /// (`And` at `false`, `Or` at `true`).
    List {
        term: Term,
        target: bool,
        child_target: bool,
        is_all: bool,
        next: usize,
    },
    /// Waiting for `(x, true)`, `(x, false)`, `(y, true)`, `(y, false)`.
    Xor {
        term: Term,
        target: bool,
        x: Term,
        y: Term,
    },
    /// Waiting for `(c, true)`, `(c, false)`, `(tb, target)`, `(eb, target)`.
    Ite {
        term: Term,
        target: bool,
        c: Term,
        tb: Term,
        eb: Term,
    },
}

/// The fast scans only record the first wide-positive Eq reached in a root.
/// On replay, memoize the context-free result for each distinct equality;
/// anchor matches remain local to the Boolean proof.
enum Wide<'a> {
    Collect(&'a mut Option<Term>),
    Resolve(&'a mut FxMap<Term, bool>),
}

impl Wide<'_> {
    fn different(&mut self, norm: &mut Normalizer<'_>, eq: Term, packed: &mut gf2_packed::Pass) -> bool {
        match self {
            Self::Collect(first) => {
                first.get_or_insert(eq);
                false
            }
            Self::Resolve(checked) => {
                if let Some(&known) = checked.get(&eq) {
                    return known;
                }
                if checked.len() >= MAX_CONJUNCTS {
                    return false;
                }
                let terms = norm.terms;
                let (a, b) = (terms.arg(eq, 0), terms.arg(eq, 1));
                let different = match norm.prove_unequal(a, b) {
                    Ok(proved) => proved,
                    Err(Limit) => packed.classify(terms, a, b) == ExactEq::Different,
                };
                checked.insert(eq, different);
                different
            }
        }
    }
}

/// Sound one-sided Boolean prover: returns `true` only when `root == target` is forced
/// under all assignments consistent with `pos_a ∪ pos_b` and `neg_a ∪ neg_b`.
#[allow(clippy::too_many_arguments)]
fn forced_bool(
    norm: &mut Normalizer<'_>,
    root: Term,
    root_target: bool,
    pos_a: &[Anchor],
    pos_b: &[Anchor],
    neg_a: &[Anchor],
    neg_b: &[Anchor],
    packed: &mut gf2_packed::Pass,
    wide: Wide<'_>,
) -> bool {
    forced_bool_counted(norm, root, root_target, pos_a, pos_b, neg_a, neg_b, packed, wide).0
}

#[allow(clippy::too_many_arguments)]
fn forced_bool_counted(
    norm: &mut Normalizer<'_>,
    root: Term,
    root_target: bool,
    pos_a: &[Anchor],
    pos_b: &[Anchor],
    neg_a: &[Anchor],
    neg_b: &[Anchor],
    packed: &mut gf2_packed::Pass,
    mut wide: Wide<'_>,
) -> (bool, usize) {
    let terms = norm.terms;
    if !terms.sort(root).is_bool() {
        return (false, 0);
    }
    let mut memo: FxMap<(Term, bool), bool> = FxMap::default();
    let mut stack = vec![BoolFrame::Enter { term: root, target: root_target }];
    let mut visits = 0usize;

    while let Some(frame) = stack.pop() {
        if packed.stopped() {
            return (false, visits);
        }
        match frame {
            BoolFrame::Enter { term, target } => {
                visits += 1;
                if visits > MAX_BOOL_NODES {
                    return (false, visits);
                }
                if memo.contains_key(&(term, target)) {
                    continue;
                }
                match terms.kind(term) {
                    Kind::Bool(b) => {
                        memo.insert((term, target), b == target);
                    }
                    Kind::Not => {
                        let inner = terms.arg(term, 0);
                        if let Some(&val) = memo.get(&(inner, !target)) {
                            visits += 1;
                            if visits > MAX_BOOL_NODES {
                                return (false, visits);
                            }
                            memo.insert((term, target), val);
                        } else {
                            stack.push(BoolFrame::Not { term, target, inner });
                            stack.push(BoolFrame::Enter { term: inner, target: !target });
                        }
                    }
                    Kind::And => {
                        let is_all = target;
                        stack.push(BoolFrame::List { term, target, child_target: target, is_all, next: 0 });
                    }
                    Kind::Or => {
                        let is_all = !target;
                        stack.push(BoolFrame::List { term, target, child_target: target, is_all, next: 0 });
                    }
                    Kind::Xor => {
                        if let Ok(bit) = norm.normalize_bit(term, 0)
                            && let Some(val) = bit.constant_value()
                        {
                            memo.insert((term, target), val == target);
                            continue;
                        }
                        let (x, y) = (terms.arg(term, 0), terms.arg(term, 1));
                        stack.push(BoolFrame::Xor { term, target, x, y });
                        stack.push(BoolFrame::Enter { term: y, target: false });
                        stack.push(BoolFrame::Enter { term: y, target: true });
                        stack.push(BoolFrame::Enter { term: x, target: false });
                        stack.push(BoolFrame::Enter { term: x, target: true });
                    }
                    Kind::Ite => {
                        if let Ok(bit) = norm.normalize_bit(term, 0)
                            && let Some(val) = bit.constant_value()
                        {
                            memo.insert((term, target), val == target);
                            continue;
                        }
                        let (c, tb, eb) = (terms.arg(term, 0), terms.arg(term, 1), terms.arg(term, 2));
                        stack.push(BoolFrame::Ite { term, target, c, tb, eb });
                        stack.push(BoolFrame::Enter { term: eb, target });
                        stack.push(BoolFrame::Enter { term: tb, target });
                        stack.push(BoolFrame::Enter { term: c, target: false });
                        stack.push(BoolFrame::Enter { term: c, target: true });
                    }
                    Kind::Eq => {
                        let (a, b) = (terms.arg(term, 0), terms.arg(term, 1));
                        let sa = terms.sort(a);
                        let is_bit_sort = sa == terms.sort(b) && (sa.is_bool() || sa.is_bv());
                        let ok = if !is_bit_sort {
                            false
                        } else {
                            // A negated Eq needs an equality proof. Only defer
                            // multi-bit leaves where we need to prove Eq false.
                            let (proof, expected, first, second) = if target {
                                (norm.prove_equal(a, b), ExactEq::Equal, pos_a, pos_b)
                            } else {
                                let proof = if sa.width() == 1 {
                                    norm.prove_unequal(a, b)
                                } else {
                                    Ok(wide.different(norm, term, packed))
                                };
                                (proof, ExactEq::Different, neg_a, neg_b)
                            };
                            match proof {
                                Ok(true) => true,
                                Ok(false) => match norm.matches_any_anchor(first, a, b) {
                                    Ok(true) => true,
                                    Ok(false) => match norm.matches_any_anchor(second, a, b) {
                                        Ok(v) => v,
                                        Err(Limit) => return (false, visits),
                                    },
                                    Err(Limit) => return (false, visits),
                                },
                                Err(Limit) => packed.classify(terms, a, b) == expected,
                            }
                        };
                        memo.insert((term, target), ok);
                    }
                    _ => {
                        let ok = norm
                            .normalize_bit(term, 0)
                            .ok()
                            .and_then(|bit| bit.constant_value())
                            .is_some_and(|val| val == target);
                        memo.insert((term, target), ok);
                    }
                }
            }
            BoolFrame::Not { term, target, inner } => {
                let val = memo.get(&(inner, !target)).copied().unwrap_or(false);
                memo.insert((term, target), val);
            }
            BoolFrame::List { term, target, child_target, is_all, next } => {
                let args = terms.args(term);
                if next > 0 {
                    let prev = memo.get(&(args[next - 1], child_target)).copied().unwrap_or(false);
                    if is_all && !prev {
                        memo.insert((term, target), false);
                        continue;
                    }
                    if !is_all && prev {
                        memo.insert((term, target), true);
                        continue;
                    }
                }
                if next >= args.len() {
                    memo.insert((term, target), is_all);
                    continue;
                }
                let child = args[next];
                if let Some(&val) = memo.get(&(child, child_target)) {
                    visits += 1;
                    if visits > MAX_BOOL_NODES {
                        return (false, visits);
                    }
                    if is_all && !val {
                        memo.insert((term, target), false);
                    } else if !is_all && val {
                        memo.insert((term, target), true);
                    } else {
                        stack.push(BoolFrame::List { term, target, child_target, is_all, next: next + 1 });
                    }
                } else {
                    stack.push(BoolFrame::List { term, target, child_target, is_all, next: next + 1 });
                    stack.push(BoolFrame::Enter { term: child, target: child_target });
                }
            }
            BoolFrame::Xor { term, target, x, y } => {
                let xt = memo.get(&(x, true)).copied().unwrap_or(false);
                let xf = memo.get(&(x, false)).copied().unwrap_or(false);
                let yt = memo.get(&(y, true)).copied().unwrap_or(false);
                let yf = memo.get(&(y, false)).copied().unwrap_or(false);
                let ok = if target { (xt && yf) || (xf && yt) } else { (xt && yt) || (xf && yf) };
                memo.insert((term, target), ok);
            }
            BoolFrame::Ite { term, target, c, tb, eb } => {
                let ct = memo.get(&(c, true)).copied().unwrap_or(false);
                let cf = memo.get(&(c, false)).copied().unwrap_or(false);
                let tt = memo.get(&(tb, target)).copied().unwrap_or(false);
                let ee = memo.get(&(eb, target)).copied().unwrap_or(false);
                let ok = (ct && tt) || (cf && ee) || (tt && ee);
                memo.insert((term, target), ok);
            }
        }
    }
    (memo.get(&(root, root_target)).copied().unwrap_or(false), visits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_varying_bit_wide_concat_and_mask_branches() {
        let mut t = Terms::new();
        let x = t.declare_bv("x", 128);
        let y = t.declare_bv("y", 128);
        let b1 = {
            let x0 = t.extract(x, 0, 0);
            let y0 = t.extract(y, 0, 0);
            t.bvxor(x0, y0)
        };
        let zext_b1 = t.zext(b1, 127);
        let zero128 = t.bv_zero(128);
        let one128 = t.bv_u64(1, 128);
        let two128 = t.bv_u64(2, 128);
        assert_eq!(single_varying_bit(&t, zext_b1, zero128), Some(0));
        assert_eq!(single_varying_bit(&t, zext_b1, one128), Some(0));
        assert_eq!(single_varying_bit(&t, one128, zext_b1), Some(0));
        assert_eq!(single_varying_bit(&t, zext_b1, two128), None);

        let bit70 = t.bv(BvVal::from_u128(1u128 << 70, 128));
        let bit69 = t.bv(BvVal::from_u128(1u128 << 69, 128));
        let masked = t.bvand(x, bit70);
        assert_eq!(single_varying_bit(&t, masked, zero128), Some(70));
        assert_eq!(single_varying_bit(&t, masked, bit70), Some(70));
        assert_eq!(single_varying_bit(&t, bit70, masked), Some(70));
        assert_eq!(single_varying_bit(&t, masked, bit69), None);
    }

    #[test]
    fn bv256_anchor_comparisons_are_charged() {
        let mut t = Terms::new();
        let w = MAX_ANCHOR_WIDTH;
        let a = t.declare_bv("a", w);
        let b = t.declare_bv("b", w);
        let sort = Sort::BitVec(w);
        // 16 distinct 256-bit anchors sharing the same upper 255 bits (`b[i]`) and
        // differing only in bit 0 (`a[0] ^ b[0]` vs constant flip / distinct atoms).
        let mut anchors = Vec::with_capacity(MAX_ANCHORS);
        let probe_eq = t.bv_zero(w);
        let mut norm = Normalizer::new(&t, MAX_ANCHOR_NODES);
        for i in 0..MAX_ANCHORS {
            let mut bits = Vec::with_capacity(w as usize);
            for bit in 0..w {
                let ab = if bit == 0 {
                    let atom = if i == 0 { BitAtom { term: a, bit: 0 } } else { BitAtom { term: b, bit: i as u32 } };
                    AffineBit { constant: (i & 1) == 1, atoms: AtomSet::One(atom) }
                } else {
                    AffineBit::atom(a, bit)
                };
                bits.push(ab);
            }
            anchors.push(Anchor { sort, bits });
        }
        // Check `matches_any_anchor` charges all 16 candidates per surviving bit (255 * 16 = 4,080+).
        let _ = norm.matches_any_anchor(&anchors, a, probe_eq).expect("within budget");
        let cmp_after_match = norm.bit_comparisons;
        let work_after_match = norm.xor_work;
        eprintln!("[gf2-unit] bv256 matches_any_anchor: cmps={cmp_after_match} work={work_after_match}");
        assert_eq!(cmp_after_match, MAX_ANCHORS * w as usize);
        assert!(work_after_match >= MAX_ANCHORS * w as usize * 2);

        // Check `contains_anchor` charges every bit comparison and atom scan on a miss
        // (matching `anchors[15]` on bits `0..255` and differing only at bit `255`).
        let mut target_bits = anchors[MAX_ANCHORS - 1].bits.clone();
        target_bits[(w - 1) as usize].constant = !target_bits[(w - 1) as usize].constant;
        let target = Anchor { sort, bits: target_bits };
        let mut cnorm = Normalizer::new(&t, MAX_ANCHOR_NODES);
        let found = cnorm.contains_anchor(&anchors, &target).expect("within budget");
        assert!(!found);
        eprintln!("[gf2-unit] bv256 contains_anchor miss: cmps={} work={}", cnorm.bit_comparisons, cnorm.xor_work);
        assert_eq!(cnorm.bit_comparisons, (MAX_ANCHORS - 1) + w as usize);
        assert!(cnorm.xor_work >= ((MAX_ANCHORS - 1) + w as usize) * 2);

        // Verify exhausting `MAX_BIT_COMPARISONS` fails closed with `Err(Limit)`.
        let mut exhausted = Normalizer::new(&t, MAX_ANCHOR_NODES);
        exhausted.bit_comparisons = MAX_BIT_COMPARISONS - 10;
        assert!(exhausted.matches_any_anchor(&anchors, a, probe_eq).is_err());
        let mut exhausted_c = Normalizer::new(&t, MAX_ANCHOR_NODES);
        exhausted_c.bit_comparisons = MAX_BIT_COMPARISONS - 10;
        assert!(exhausted_c.contains_anchor(&anchors, &target).is_err());
    }

    #[test]
    fn const_shift_source_semantics_including_overshift() {
        let s = |v: u64| BvVal::from_u64(v, 8);
        let huge64 = BvVal::from_u128(1u128 << 64, 128);
        let huge100 = BvVal::from_u128(1u128 << 100, 128);

        assert_eq!(const_shift_source(Kind::BvShl, 8, 5, &s(0)), Some(5));
        assert_eq!(const_shift_source(Kind::BvShl, 8, 5, &s(5)), Some(0));
        assert_eq!(const_shift_source(Kind::BvShl, 8, 5, &s(6)), None);
        assert_eq!(const_shift_source(Kind::BvShl, 8, 7, &s(8)), None);
        assert_eq!(const_shift_source(Kind::BvShl, 128, 127, &huge64), None);
        assert_eq!(const_shift_source(Kind::BvShl, 128, 127, &huge100), None);
        assert_eq!(const_shift_source(Kind::BvShl, 1, 0, &BvVal::from_u64(0, 1)), Some(0));
        assert_eq!(const_shift_source(Kind::BvShl, 1, 0, &BvVal::from_u64(1, 1)), None);

        assert_eq!(const_shift_source(Kind::BvLshr, 8, 2, &s(0)), Some(2));
        assert_eq!(const_shift_source(Kind::BvLshr, 8, 2, &s(5)), Some(7));
        assert_eq!(const_shift_source(Kind::BvLshr, 8, 2, &s(6)), None);
        assert_eq!(const_shift_source(Kind::BvLshr, 8, 0, &s(8)), None);
        assert_eq!(const_shift_source(Kind::BvLshr, 128, 0, &huge64), None);
        assert_eq!(const_shift_source(Kind::BvLshr, 128, 0, &huge100), None);
        assert_eq!(const_shift_source(Kind::BvLshr, 1, 0, &BvVal::from_u64(0, 1)), Some(0));
        assert_eq!(const_shift_source(Kind::BvLshr, 1, 0, &BvVal::from_u64(1, 1)), None);

        assert_eq!(const_shift_source(Kind::BvAshr, 8, 2, &s(0)), Some(2));
        assert_eq!(const_shift_source(Kind::BvAshr, 8, 2, &s(5)), Some(7));
        assert_eq!(const_shift_source(Kind::BvAshr, 8, 2, &s(6)), Some(7));
        assert_eq!(const_shift_source(Kind::BvAshr, 8, 0, &s(8)), Some(7));
        assert_eq!(const_shift_source(Kind::BvAshr, 128, 0, &huge64), Some(127));
        assert_eq!(const_shift_source(Kind::BvAshr, 128, 0, &huge100), Some(127));
        assert_eq!(const_shift_source(Kind::BvAshr, 1, 0, &BvVal::from_u64(0, 1)), Some(0));
        assert_eq!(const_shift_source(Kind::BvAshr, 1, 0, &BvVal::from_u64(1, 1)), Some(0));
    }

    #[test]
    fn ite_branch_comparison_is_charged() {
        let mut t = Terms::new();
        let vars: Vec<Term> = (0..256).map(|i| t.declare_bv(&format!("p{i}"), 1)).collect();
        let mut p = vars[0];
        for &v in &vars[1..] {
            p = t.bvxor(p, v);
        }
        // Build `T_9000 = ite(c_i, P, T_{i-1})` where each branch compare sees a 256-atom `P`.
        let mut acc = t.declare_bv("seed", 1);
        for i in 0..9_000 {
            let c = t.declare_bool(&format!("ic{i}"));
            acc = t.ite(c, p, acc);
        }
        let mut norm = Normalizer::new(&t, MAX_NODES);
        let res = norm.normalize_bit(acc, 0);
        eprintln!(
            "[gf2-unit] ite_9000_256atoms: err={} visited={} cmps={} work={}",
            res.is_err(),
            norm.visited,
            norm.bit_comparisons,
            norm.xor_work
        );
        assert!(res.is_err(), "9,000 ITE compares against 256-atom branch must hit MAX_XOR_WORK");
        assert!(norm.xor_work > MAX_XOR_WORK);
        assert!(norm.bit_comparisons > 0);
    }

    #[test]
    fn anchor_extraction_bit_pairs_are_charged() {
        let mut t = Terms::new();
        let w = MAX_ANCHOR_WIDTH;
        let bit255 = t.bv(BvVal::from_limbs(w, &[0, 0, 0, 1u64 << 63]));
        let us: Vec<Term> = (0..40)
            .map(|i| {
                let x = t.declare_bv(&format!("x{i}"), w);
                t.bvand(x, bit255)
            })
            .collect();
        let mut anorm = Normalizer::new(&t, MAX_ANCHOR_NODES);
        let mut pairs = 0usize;
        let mut stopped = false;
        'outer: for i in 0..us.len() {
            for j in (i + 1)..us.len() {
                pairs += 1;
                if anorm.difference(us[i], us[j]).is_err() {
                    stopped = true;
                    break 'outer;
                }
            }
        }
        eprintln!(
            "[gf2-unit] bv256_780_pairs: stopped={stopped} pairs={pairs}/780 cmps={} work={}",
            anorm.bit_comparisons, anorm.xor_work
        );
        assert!(stopped, "780 BV256 pairs (199,680 bits) must stop at MAX_BIT_COMPARISONS");
        assert!(pairs < 780);
        assert!(anorm.bit_comparisons > MAX_BIT_COMPARISONS);
    }

    #[test]
    fn bool_enter_memo_hits_are_charged() {
        let mut t = Terms::new();
        let (a, b) = (t.declare_bv("a", 8), t.declare_bv("b", 8));
        let k = t.declare_bool("k");
        let mut x = t.eq(a, b);
        for _ in 1..=99 {
            x = t.xor(x, k);
        }
        let mut norm = Normalizer::new(&t, MAX_NODES);
        let mut packed = gf2_packed::Pass::default();
        let (proved, visits) =
            forced_bool_counted(&mut norm, x, false, &[], &[], &[], &[], &mut packed, Wide::Collect(&mut None));
        eprintln!("[gf2-unit] bool_xor_99_enter_hits: proved={proved} visits={visits}");
        assert!(!proved);
        assert_eq!(visits, MAX_BOOL_NODES + 1);
    }
}
