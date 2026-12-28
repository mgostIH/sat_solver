//! Assertion-independent fallback for a sparse GF(2) equality that hit a cap.
//!
//! Plan just the demanded (term, bit) DAG in postorder, counting incoming edges.
//! Each node is evaluated once. Its row slot can be overwritten by its last user;
//! only the small use count and slot index persist for historical nodes. Both
//! sides share one deterministic column order. Column zero is the constant.

use crate::gf2::{BitAtom, BitOp, Key, bit_op};
use crate::linear_bridge::Meter;
use crate::obligation::ExactEq;
use crate::term::FxMap;
use crate::{BvVal, Kind, Model, Term, Terms, Value};
use std::collections::hash_map::Entry;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Scratch limits per packed equality, and an aggregate work limit per check.
/// A local cap leaves the original obligation for the ordinary solver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gf2PackedOptions {
    /// Distinct variable or opaque bits, not counting the constant column.
    pub max_atoms: usize,
    /// Distinct demanded (term, bit) nodes, including both sides.
    pub max_packed_nodes: usize,
    /// Peak packed row storage, in u64s, including slots awaiting reuse.
    pub max_packed_words: usize,
    /// Traversal, packed words and speculative model validation across all
    /// attempts. Zero disables the pass.
    pub max_work: u64,
}

impl Default for Gf2PackedOptions {
    fn default() -> Self {
        Self { max_atoms: 4096, max_packed_nodes: 1 << 22, max_packed_words: 1 << 21, max_work: 1 << 27 }
    }
}

/// Why the last packed attempt did not classify its equality.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gf2PackedDecline {
    AtomCap,
    NodeCap,
    WordCap,
    WorkCap,
    /// Different coefficient rows in a cone containing opaque operations.
    NonAffine,
    /// Different coefficient rows. This is *not* a proof of disequality.
    NotEqual,
    /// Hard solver stops, unlike the optional pass caps above.
    TickLimit,
    Cancelled,
}

use Gf2PackedDecline as Decline;

/// No bit set means try the default assignment. Neither kind of hint
/// stands as a model without validation against the original query.
struct Hint {
    one: Option<BitAtom>,
}

/// Local to one check, even in a family. Only context-free classifications are
/// memoized, so an obligation and the later contradiction scan can share them.
#[derive(Default)]
pub(crate) struct Pass<'q> {
    options: Gf2PackedOptions,
    ticks: Option<u64>,
    stop: Option<Arc<AtomicBool>>,
    original: &'q [Term],
    memo: FxMap<(Term, Term), ExactEq>,
    /// An operand can be too large by itself. After definition substitution
    /// thousands of distinct pairs may still share this one failed cone.
    oversized: FxMap<Term, ()>,
    hint: Option<Hint>,
    // The latest proof may match a probe beyond both Boolean scans.
    last_difference: Option<(Term, Term)>,
    // Uncached proofs at negated equality leaves, not assertions or hints.
    // Only the metered original-query scan determines eligibility.
    uncached_differences: FxMap<(Term, Term), ()>,
    pub attempts: u64,
    pub proofs: u64,
    pub work: u64,
    pub last_decline: Option<Decline>,
}

impl<'q> Pass<'q> {
    pub(crate) fn new(
        options: Gf2PackedOptions,
        ticks: Option<u64>,
        stop: Option<Arc<AtomicBool>>,
        original: &'q [Term],
    ) -> Self {
        Self { options, ticks, stop, original, ..Self::default() }
    }

    pub(crate) fn stopped(&self) -> bool {
        matches!(self.last_decline, Some(Decline::TickLimit | Decline::Cancelled))
    }

    pub(crate) fn classify(&mut self, terms: &Terms, a: Term, b: Term) -> ExactEq {
        debug_assert_eq!(terms.sort(a), terms.sort(b));
        debug_assert!(terms.sort(a).is_bool() || terms.sort(a).is_bv());
        if self.options.max_work == 0 || self.stopped() {
            return ExactEq::Unknown;
        }
        let pair = (a.min(b), a.max(b));
        if let Some(&answer) = self.memo.get(&pair) {
            return answer;
        }
        if self.oversized.contains_key(&a) || self.oversized.contains_key(&b) {
            return ExactEq::Unknown;
        }
        self.attempts += 1;
        let ticks = self.ticks.unwrap_or(u64::MAX).saturating_sub(self.work);
        let local = self.options.max_work.saturating_sub(self.work);
        let meter = Meter { limit: Some(ticks.min(local)), stop: self.stop.as_deref(), ..Meter::default() };
        let mut witness = None;
        let result = compare(terms, pair, self.options, &meter, &mut self.oversized, &mut witness);
        // Keep a single eligible witness even after the bounded memo fills.
        // Eligibility never participates in an equality proof.
        if self.hint.is_none()
            && let Some(hint) = witness
        {
            for &r in self.original {
                if !meter.charge(1) {
                    break;
                }
                if negated_pair(terms, r) == Some(pair) {
                    self.hint = Some(hint);
                    break;
                }
            }
        }
        self.work += meter.spent.get();
        let answer = match result {
            Ok(eq) => {
                self.proofs += 1;
                if eq == ExactEq::Different {
                    self.last_difference = Some(pair);
                }
                eq
            }
            Err(reason) => {
                self.last_decline = Some(reason);
                ExactEq::Unknown
            }
        };
        if let Some(reason) = meter_stop(&meter, ticks, local) {
            self.last_decline = Some(reason);
        }
        if self.memo.len() < crate::obligation::DEFAULT_MAX_EQ_CALLS {
            self.memo.insert(pair, answer);
        }
        answer
    }

    /// Prepared roots may have been split or rewritten. Retain the proof, not
    /// a claim about its origin. At most one pair per obligation equality call
    /// or first-pass conjunct (256 + 3 × 4096 per check, including family probes).
    pub(crate) fn note_disequality(&mut self, terms: &Terms, root: Term) {
        if let Some(last) = self.last_difference
            && negated_pair(terms, root) == Some(last)
            && !self.memo.contains_key(&last)
        {
            self.uncached_differences.insert(last, ());
        }
    }

    /// Search the full original query only on the candidate path. A matching
    /// disequality may be beyond both bounded Boolean scans.
    fn default_hint(&self, terms: &Terms, meter: &Meter) -> Option<Hint> {
        let last = self.last_difference?;
        for &root in self.original {
            if !meter.charge(1) {
                return None;
            }
            let Some(pair) = negated_pair(terms, root) else {
                continue;
            };
            if pair == last
                || self.uncached_differences.contains_key(&pair)
                || self.memo.get(&pair) == Some(&ExactEq::Different)
            {
                return Some(Hint { one: None });
            }
        }
        None
    }

    /// A family may have spent additional solver ticks building its base since
    /// classification. The caller supplies the remaining allowance, not the
    /// original check limit.
    pub(crate) fn candidate(&mut self, terms: &Terms, ticks: u64) -> Option<Model> {
        if self.hint.is_none() && self.last_difference.is_none() {
            return None;
        }
        let local = self.options.max_work.saturating_sub(self.work);
        let meter = Meter { limit: Some(ticks.min(local)), stop: self.stop.as_deref(), ..Meter::default() };
        let validate = |hint: &Hint| hint.validate(terms, self.original, |n| meter.charge(n));
        let mut model = self.hint.as_ref().and_then(validate);
        if model.is_none()
            && self.hint.as_ref().is_none_or(|hint| hint.one.is_some() && meter.spent.get() < ticks.min(local))
            && meter_stop(&meter, ticks, local).is_none()
            && let Some(default) = self.default_hint(terms, &meter)
        {
            model = validate(&default);
        }
        self.work += meter.spent.get();
        if let Some(reason) = meter_stop(&meter, ticks, local) {
            self.last_decline = Some(reason);
            return None;
        }
        model
    }
}

fn negated_pair(terms: &Terms, root: Term) -> Option<(Term, Term)> {
    if terms.kind(root) != Kind::Not {
        return None;
    }
    let eq = terms.arg(root, 0);
    if terms.kind(eq) != Kind::Eq {
        return None;
    }
    let (a, b) = (terms.arg(eq, 0), terms.arg(eq, 1));
    Some((a.min(b), a.max(b)))
}

fn meter_stop(meter: &Meter, ticks: u64, local: u64) -> Option<Decline> {
    if meter.cancelled.get() {
        Some(Decline::Cancelled)
    } else if meter.exhausted.get() {
        Some(if ticks <= local { Decline::TickLimit } else { Decline::WorkCap })
    } else {
        None
    }
}

impl Hint {
    /// Try zero or one differing column only for an asserted disequality.
    /// This model contains at most one named input, never auxiliaries or
    /// projected variables. Check *all* original roots with the reference
    /// evaluator, without any recovery or assumptions about other predicates.
    fn validate(&self, terms: &Terms, original: &[Term], mut charge: impl FnMut(usize) -> bool) -> Option<Model> {
        let mut model = Model::default();
        if let Some(BitAtom { term, bit }) = self.one {
            terms.var_name(term)?;
            if !charge(1 + (terms.width(term) as usize).div_ceil(64)) {
                return None;
            }
            let value = if terms.sort(term).is_bool() {
                Value::Bool(true)
            } else {
                let mut value = BvVal::zero(terms.width(term));
                value.set_bit(bit, true);
                Value::Bv(value)
            };
            model.vars.insert(term, value);
        }
        let mut evaluator = model.evaluator(terms);
        let mut visit = |t| {
            // Account for value copies as well as visits. Bound quadratic
            // arithmetic conservatively. Array extensionality and soft FP
            // aren't bounded by result width, so leave those to the solver.
            let width = terms.width(t) as usize;
            let words = width.div_ceil(64);
            let cost = match terms.kind(t) {
                Kind::BvMul => words.saturating_mul(words),
                Kind::BvUdiv | Kind::BvUrem | Kind::BvSdiv | Kind::BvSrem | Kind::BvSmod => width.saturating_mul(words),
                Kind::BvRol | Kind::BvRor => {
                    // Unlike shifts, rotations reduce an independently sized
                    // amount modulo the data width. A wide amount may need
                    // one restoring-division step per bit, over its own limbs.
                    let amount = terms.width(terms.arg(t, 1)) as usize;
                    if amount > 64 { words.saturating_add(amount.saturating_mul(amount.div_ceil(64))) } else { words }
                }
                _ => words,
            };
            charge(cost.saturating_add(1)) && !terms.sort(t).is_array() && !matches!(terms.kind(t), Kind::Fp(_))
        };
        for &root in original {
            if evaluator.eval_while(root, &mut visit)?.as_bool() != Some(true) {
                return None;
            }
        }
        Some(model)
    }
}

fn charge(meter: &Meter, n: usize) -> Result<(), Decline> {
    if meter.charge(n) { Ok(()) } else { Err(Decline::WorkCap) }
}

/// Handle the common constant-leaf selectors without scheduling either leaf,
/// or the selector itself when this bit agrees. Nested ITEs still need a full
/// comparison of branch coefficients at evaluation time.
fn operation(terms: &Terms, key: Key, meter: &Meter) -> Result<BitOp, Decline> {
    let Key(t, bit) = key;
    // These sparse decoder rules may scan a wide constant, not just one bit.
    if matches!(terms.kind(t), Kind::Eq | Kind::BvSlt | Kind::BvNeg | Kind::BvShl | Kind::BvLshr | Kind::BvAshr) {
        let operand = terms.arg(t, 0);
        if terms.sort(operand).is_bv() {
            charge(meter, (terms.width(operand) as usize).div_ceil(64))?;
        }
    }
    let op = bit_op(terms, key);
    if let BitOp::Ite { cond, then_key, else_key } = op
        && let (Some(t), Some(e)) = (terms.bv_value(then_key.0), terms.bv_value(else_key.0))
    {
        let base = e.bit(bit);
        return Ok(if t.bit(bit) == base { BitOp::Constant(base) } else { BitOp::Unary(Key(cond, 0), base) });
    }
    Ok(op)
}

#[derive(Default)]
struct Node {
    uses: u32,
    slot: u32,
}

#[derive(Default)]
struct Plan {
    nodes: FxMap<Key, Node>,
    stack: Vec<(Key, bool)>,
    order: Vec<Key>,
    atoms: usize,
    conditional_atoms: usize,
}

impl Plan {
    fn demand(&mut self, terms: &Terms, root: Key, limits: Gf2PackedOptions, meter: &Meter) -> Result<(), Decline> {
        self.stack.push((root, false));
        while let Some((key, ready)) = self.stack.pop() {
            charge(meter, 1)?;
            if ready {
                self.order.push(key);
                continue;
            }
            let count = self.nodes.len();
            match self.nodes.entry(key) {
                Entry::Occupied(mut entry) => {
                    let uses = &mut entry.get_mut().uses;
                    *uses = uses.checked_add(1).ok_or(Decline::NodeCap)?;
                    continue;
                }
                Entry::Vacant(entry) => {
                    if count >= limits.max_packed_nodes {
                        return Err(Decline::NodeCap);
                    }
                    entry.insert(Node { uses: 1, slot: 0 });
                }
            }
            self.stack.push((key, true));
            match operation(terms, key, meter)? {
                BitOp::Constant(_) => {}
                BitOp::Atom => {
                    self.atoms += 1;
                    if self.atoms > limits.max_atoms {
                        return Err(Decline::AtomCap);
                    }
                }
                BitOp::Unary(x, _) => self.stack.push((x, false)),
                BitOp::Xor(a, b, _) => {
                    self.stack.push((b, false));
                    self.stack.push((a, false));
                }
                BitOp::Ite { cond, then_key, else_key } => {
                    self.conditional_atoms += 1;
                    self.stack.push((Key(cond, 0), false));
                    self.stack.push((else_key, false));
                    self.stack.push((then_key, false));
                }
            }
        }
        Ok(())
    }
}

/// Slots are offsets into one fixed-stride slab. Read all operand offsets
/// before taking a destination: it can alias any child used for the last time.
struct Rows {
    words: Vec<u64>,
    free: Vec<u32>,
    stride: usize,
    columns: Vec<BitAtom>,
    opaque: bool,
    limits: Gf2PackedOptions,
}

impl Rows {
    fn new(plan: &Plan, limits: Gf2PackedOptions) -> Self {
        // A non-affine ITE can introduce one additional opaque atom. Reserve
        // space in the stride, but count only actual atoms against max_atoms.
        let columns = plan.atoms.saturating_add(plan.conditional_atoms).min(limits.max_atoms);
        Self {
            words: Vec::new(),
            free: Vec::new(),
            stride: columns / 64 + 1, // include column zero without overflowing
            columns: Vec::with_capacity(plan.atoms),
            opaque: false,
            limits,
        }
    }

    fn take(&mut self, nodes: &mut FxMap<Key, Node>, key: Key) -> usize {
        let node = nodes.get_mut(&key).expect("scheduled child");
        debug_assert!(node.uses > 0);
        node.uses -= 1;
        if node.uses == 0 {
            self.free.push(node.slot);
        }
        node.slot as usize
    }

    fn allocate(&mut self) -> Result<usize, Decline> {
        if let Some(slot) = self.free.pop() {
            return Ok(slot as usize);
        }
        let slot = self.words.len();
        let end = slot.checked_add(self.stride).ok_or(Decline::WordCap)?;
        if end > self.limits.max_packed_words || slot > u32::MAX as usize {
            return Err(Decline::WordCap);
        }
        // `resize` alone may double the allocation beyond the storage cap.
        // Keep geometric growth, but request exactly the bounded capacity.
        let capacity = self.words.capacity();
        if end > capacity {
            let target = capacity.saturating_mul(2).max(end).min(self.limits.max_packed_words);
            self.words.try_reserve_exact(target - slot).map_err(|_| Decline::WordCap)?;
            if self.words.capacity() > self.limits.max_packed_words {
                return Err(Decline::WordCap);
            }
        }
        self.words.resize(end, 0);
        Ok(slot)
    }

    fn single(&mut self, column: Option<usize>) -> Result<usize, Decline> {
        let slot = self.allocate()?;
        self.words[slot..slot + self.stride].fill(0);
        if let Some(col) = column {
            debug_assert!(col / 64 < self.stride);
            self.words[slot + col / 64] = 1 << (col % 64);
        }
        Ok(slot)
    }

    fn atom(&mut self, terms: &Terms, Key(term, bit): Key) -> Result<usize, Decline> {
        if self.columns.len() >= self.limits.max_atoms {
            return Err(Decline::AtomCap);
        }
        // Each (term, bit) occurs exactly once in postorder, even if both
        // expressions reach it through different extraction/extension paths.
        self.columns.push(BitAtom { term, bit });
        self.opaque |= !terms.is_var(term);
        self.single(Some(self.columns.len()))
    }

    fn unary(&mut self, x: usize, flip: bool) -> Result<usize, Decline> {
        let out = self.allocate()?;
        if out != x {
            self.words.copy_within(x..x + self.stride, out);
        }
        self.words[out] ^= u64::from(flip);
        Ok(out)
    }

    fn xor(&mut self, a: usize, b: usize, flip: bool) -> Result<usize, Decline> {
        let out = self.allocate()?;
        for i in 0..self.stride {
            self.words[out + i] = self.words[a + i] ^ self.words[b + i];
        }
        self.words[out] ^= u64::from(flip);
        Ok(out)
    }

    /// First differing coefficient, excluding the constant in column zero.
    fn mismatch(&self, a: usize, b: usize) -> Option<BitAtom> {
        for i in 0..self.stride {
            let mut delta = self.words[a + i] ^ self.words[b + i];
            if i == 0 {
                delta &= !1;
            }
            if delta != 0 {
                let col = i * 64 + delta.trailing_zeros() as usize;
                return Some(self.columns[col - 1]);
            }
        }
        None
    }

    fn evaluate(&mut self, terms: &Terms, plan: &mut Plan, meter: &Meter) -> Result<(), Decline> {
        for &key in &plan.order {
            charge(meter, 1 + self.stride)?;
            let slot = match operation(terms, key, meter)? {
                BitOp::Constant(value) => self.single(value.then_some(0))?,
                BitOp::Atom => self.atom(terms, key)?,
                BitOp::Unary(x, flip) => {
                    let x = self.take(&mut plan.nodes, x);
                    self.unary(x, flip)?
                }
                BitOp::Xor(a, b, flip) => {
                    let a = self.take(&mut plan.nodes, a);
                    let b = self.take(&mut plan.nodes, b);
                    self.xor(a, b, flip)?
                }
                BitOp::Ite { cond, then_key, else_key } => {
                    charge(meter, self.stride)?;
                    let c = self.take(&mut plan.nodes, Key(cond, 0));
                    let t = self.take(&mut plan.nodes, then_key);
                    let e = self.take(&mut plan.nodes, else_key);
                    // e XOR (cond AND (t XOR e)). A nonconstant difference
                    // is not linearized, even if cond is itself affine.
                    if self.mismatch(t, e).is_some() {
                        self.atom(terms, key)?
                    } else if self.words[t] == self.words[e] {
                        self.unary(e, false)?
                    } else {
                        self.xor(e, c, false)?
                    }
                }
            };
            plan.nodes.get_mut(&key).expect("scheduled result").slot = slot as u32;
        }
        Ok(())
    }
}

fn compare(
    terms: &Terms,
    pair: (Term, Term),
    limits: Gf2PackedOptions,
    meter: &Meter,
    oversized: &mut FxMap<Term, ()>,
    witness: &mut Option<Hint>,
) -> Result<ExactEq, Decline> {
    let (a, b) = pair;
    let width = terms.width(a);
    let mut plan = Plan::default();
    // Plan a compound operand before a leaf. Only a failure on this side
    // alone implies the same cap for every pair containing it. In particular
    // a joint atom overflow must never poison a later smaller comparison.
    let (first, second) = if terms.args(a).is_empty() { (b, a) } else { (a, b) };
    for bit in (0..width).rev() {
        if let Err(reason) = plan.demand(terms, Key(first, bit), limits, meter) {
            if matches!(reason, Decline::AtomCap | Decline::NodeCap)
                && oversized.len() < crate::obligation::DEFAULT_MAX_EQ_CALLS
            {
                oversized.insert(first, ());
            }
            return Err(reason);
        }
    }
    for bit in (0..width).rev() {
        plan.demand(terms, Key(second, bit), limits, meter)?;
    }
    let mut rows = Rows::new(&plan, limits);
    rows.evaluate(terms, &mut plan, meter)?;
    let mut unconditional_diff = false;
    let mut first_mismatch = None;
    for bit in (0..width).rev() {
        charge(meter, rows.stride)?;
        let left = plan.nodes[&Key(a, bit)].slot as usize;
        let right = plan.nodes[&Key(b, bit)].slot as usize;
        let flip = (rows.words[left] ^ rows.words[right]) & 1 != 0;
        if let Some(atom) = rows.mismatch(left, right) {
            first_mismatch.get_or_insert((atom, flip));
        } else {
            // One identically flipped bit refutes word equality even when
            // other bits depend on unknown or nonlinear expressions.
            unconditional_diff |= flip;
        }
    }
    if unconditional_diff {
        return Ok(ExactEq::Different);
    }
    let Some((atom, flip)) = first_mismatch else {
        return Ok(ExactEq::Equal);
    };
    if rows.opaque {
        return Err(Decline::NonAffine);
    }
    // A flipped constant works at zero, otherwise toggle a differing column.
    *witness = Some(Hint { one: (!flip).then_some(atom) });
    Err(Decline::NotEqual)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn geometric_growth_respects_a_three_row_word_cap() {
        let limits = Gf2PackedOptions { max_packed_words: 15, ..Gf2PackedOptions::default() };
        let plan = Plan { atoms: 256, ..Plan::default() };
        let mut rows = Rows::new(&plan, limits);
        for offset in [0, 5, 10] {
            assert_eq!(rows.allocate(), Ok(offset));
            assert!(rows.words.capacity() <= limits.max_packed_words);
        }
        assert_eq!(rows.allocate(), Err(Decline::WordCap));
        assert!(rows.words.capacity() <= limits.max_packed_words);
    }

    #[test]
    fn a_flipped_constant_bit_dominates_a_mismatching_row_in_either_order() {
        let mut terms = Terms::new();
        let zero = terms.bv_zero(2);
        let one = terms.bv_u64(1, 1);
        let x = terms.declare_bv("x", 1);
        for diff in [terms.concat(one, x), terms.concat(x, one)] {
            let mut pass = Pass::default();
            assert_eq!(pass.classify(&terms, zero, diff), ExactEq::Different);
            assert_eq!(pass.last_decline, None);
            let mut short = Pass::new(Gf2PackedOptions::default(), Some(pass.work - 1), None, &[]);
            assert_eq!(short.classify(&terms, zero, diff), ExactEq::Unknown);
            assert_eq!(short.last_decline, Some(Decline::TickLimit));
        }
        // A flipped constant in the mismatching row itself proves nothing.
        let not_x = terms.bvnot(x);
        let mut pass = Pass::default();
        assert_eq!(pass.classify(&terms, one, x), ExactEq::Unknown);
        assert_eq!(pass.classify(&terms, one, not_x), ExactEq::Unknown);
        assert_eq!(pass.last_decline, Some(Decline::NotEqual));
    }

    #[test]
    fn exact_comparison_budget_preserves_the_positive_refutation() {
        use crate::{Config, Reason, SolveResult, Solver};

        let mut s = Solver::with_config(Config {
            gate_limit: 0,
            linear: None,
            exhaustive_limit: 0,
            prop_steps: 0,
            ..Config::default()
        });
        let xs: Vec<_> = (0..257).map(|i| s.declare_bv(&format!("v{i}"), 2)).collect();
        let lhs = xs.iter().copied().reduce(|a, b| s.bvxor(a, b)).unwrap();
        let rhs = xs.iter().rev().copied().reduce(|a, b| s.bvxor(a, b)).unwrap();
        let mask = s.bv_u64(1, 2);
        let flipped = s.bvxor(rhs, mask);
        let eq = s.eq(lhs, flipped);
        s.assert(eq);
        let mut bare = Pass::default();
        assert_eq!(bare.classify(&s, lhs, flipped), ExactEq::Different);
        s.set_tick_limit(Some(bare.work - 1));
        assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::TickLimit)));
        s.set_tick_limit(Some(bare.work));
        assert!(matches!(s.check_sat(), SolveResult::Unsat(_)));
        let t = s.last_check_telemetry();
        assert_eq!((t.gf2_packed_work, t.gf2_packed_proofs, t.fresh_gates), (bare.work, 1, 0));
        assert_eq!(t.gf2_packed_last_decline, None);
    }

    #[test]
    fn a_one_bit_miss_on_the_last_funded_visit_does_not_start_a_retry() {
        let mut terms = Terms::new();
        let x = terms.declare_bv("x", 1);
        let zero = terms.bv_zero(1);
        let one = terms.bv_u64(1, 1);
        let word = terms.declare_bv("word", 2);
        let delta = terms.concat(x, one);
        let rhs = terms.bvxor(word, delta);
        let fixed = terms.eq(word, rhs);
        let low = terms.declare_bv("low", 1);
        let symbolic = terms.concat(x, low);
        let other = terms.bvxor(word, symbolic);
        let eq = terms.eq(word, other);
        let original = [terms.not(fixed), terms.not(eq), terms.eq(x, zero)];
        let mut pass = Pass::new(Gf2PackedOptions::default(), None, None, &original);
        assert_eq!(pass.classify(&terms, word, rhs), ExactEq::Different);
        assert_eq!(pass.classify(&terms, word, other), ExactEq::Unknown);
        let meter = Meter { limit: Some(1000), ..Meter::default() };
        let hint = pass.hint.as_ref().unwrap();
        assert!(hint.validate(&terms, &original, |n| meter.charge(n)).is_none());
        let before = pass.work;
        assert!(pass.candidate(&terms, meter.spent.get()).is_none());
        assert_eq!(pass.work - before, meter.spent.get());
        assert_eq!(pass.last_decline, Some(Decline::NotEqual));
    }

    #[test]
    fn candidate_charges_rotations_for_remainder_at_the_amount_width() {
        let mut terms = Terms::new();
        let data = terms.declare_bv("data", 13);
        let zero = terms.bv_zero(13);
        let a = terms.declare_bv("a", 1);
        let b = terms.declare_bv("b", 1);
        let eq = terms.eq(a, b);
        let mutant = terms.not(eq);
        for width in [64, 4096] {
            let input = terms.declare_bv(&format!("amount{width}"), width);
            // The default assignment makes the amount all ones. It cannot
            // take the u64 remainder fast path in the wide case.
            let amount = terms.bvnot(input);
            for rotated in [terms.bvrol(data, amount), terms.bvror(data, amount)] {
                let predicate = terms.eq(rotated, zero);
                let original = [mutant, predicate];
                let mut pass = Pass::new(Gf2PackedOptions::default(), None, None, &original);
                assert_eq!(pass.classify(&terms, a, b), ExactEq::Unknown);
                let before = pass.work;
                let candidate = pass.candidate(&terms, 10_000);
                if width == 64 {
                    let model = candidate.expect("word-sized rotation");
                    assert_eq!(model.eval_bool(&terms, predicate), Some(true));
                } else {
                    assert!(candidate.is_none());
                    assert_eq!(pass.last_decline, Some(Decline::TickLimit));
                    assert_eq!(pass.work - before, 10_000);
                }
            }
        }
    }

    #[test]
    fn candidate_polls_during_wide_original_validation_and_reports_hard_stops() {
        let mut terms = Terms::new();
        let a = terms.declare_bv("a", 1);
        let b = terms.declare_bv("b", 1);
        let eq = terms.eq(a, b);
        let mutant = terms.not(eq);
        let wide = terms.declare_bv("wide", 4096);
        let bound = terms.bv_u64(42, 4096);
        let predicate = terms.bvult(wide, bound);
        let original = [mutant, predicate];
        let stop = Arc::new(AtomicBool::new(false));
        let mut pass = Pass::new(Gf2PackedOptions::default(), None, Some(stop.clone()), &original);
        assert_eq!(pass.classify(&terms, a, b), ExactEq::Unknown);
        assert_eq!(pass.last_decline, Some(Decline::NotEqual));
        let meter = Meter { limit: Some(10_000), stop: Some(&stop), ..Meter::default() };
        // Cancel only once the evaluator reaches the separate wide cone.
        let model = pass.hint.as_ref().unwrap().validate(&terms, &original, |n| {
            if n >= 64 {
                stop.store(true, Ordering::Relaxed);
            }
            meter.charge(n)
        });
        assert!(model.is_none());
        assert!(meter.cancelled.get() && meter.spent.get() > 0);
        let before = pass.work;
        assert!(pass.candidate(&terms, 1000).is_none());
        assert_eq!(pass.last_decline, Some(Decline::Cancelled));
        assert_eq!(pass.work, before);
        stop.store(false, Ordering::Relaxed);
        let mut pass = Pass::new(Gf2PackedOptions::default(), None, None, &original);
        assert_eq!(pass.classify(&terms, a, b), ExactEq::Unknown);
        let before = pass.work;
        assert!(pass.candidate(&terms, 0).is_none());
        assert_eq!(pass.last_decline, Some(Decline::TickLimit));
        assert_eq!(pass.work, before);
    }

    #[test]
    fn cancellation_between_planning_and_evaluation_stops_before_row_allocation() {
        let mut terms = Terms::new();
        let x = terms.declare_bv("x", 1);
        let y = terms.declare_bv("y", 1);
        let xor = terms.bvxor(x, y);
        let stop = AtomicBool::new(false);
        let meter = Meter { limit: Some(1000), stop: Some(&stop), ..Meter::default() };
        let mut plan = Plan::default();
        let limits = Gf2PackedOptions::default();
        plan.demand(&terms, Key(xor, 0), limits, &meter).unwrap();
        let before = meter.spent.get();
        let mut rows = Rows::new(&plan, limits);
        stop.store(true, Ordering::Relaxed);
        assert!(rows.evaluate(&terms, &mut plan, &meter).is_err());
        assert!(meter.cancelled.get());
        assert_eq!(meter.spent.get(), before);
        assert!(rows.words.is_empty());
    }
}
