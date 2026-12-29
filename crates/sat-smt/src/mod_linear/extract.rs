use super::*;
use crate::gf2_linear::assignable;
use crate::linear_bridge::WordFact;
use crate::proof::{Links, Trace};
use crate::{Kind, Model, Term, Terms, Value};
use std::collections::{BTreeMap, BTreeSet};

/// One width, with columns in term order and input rows in assertion order.
/// A narrower opaque column denotes its unsigned value resized to this width.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModGroup {
    columns: Vec<Term>,
    sources: Vec<Term>,
    system: ModSystem,
    factorization: ModFactorization,
}

impl ModGroup {
    pub fn columns(&self) -> &[Term] {
        &self.columns
    }

    pub fn sources(&self) -> &[Term] {
        &self.sources
    }

    pub fn system(&self) -> &ModSystem {
        &self.system
    }

    pub fn factorization(&self) -> &ModFactorization {
        &self.factorization
    }

    pub fn verified_contradiction(&self) -> bool {
        matches!(&self.factorization.status, ModStatus::Inconsistent { witness } if self.system.verify_contradiction(witness))
    }

    /// For c = e_i or e_i - e_j, determine the maximal fixed prefix of c*x.
    /// A free top t bits in y_l can change that result only at or above bit
    /// w-t+v2((c*V)_l). For equality also require a zero particular difference.
    /// Prove the result independently by combining the *original* rows.
    fn prefix(
        &self,
        i: usize,
        j: Option<usize>,
        work: &mut Work,
        trace: Option<&mut Trace>,
    ) -> Result<Option<WordFact>, ModFallback> {
        let f = &self.factorization;
        let ModStatus::Consistent { particular } = &f.status else { return Ok(None) };
        let w = f.width;
        work.arithmetic(w, f.cols + f.col_ops.len() + 1)?;
        let mut z = vec![BvVal::zero(w); f.cols];
        z[i].set_bit(0, true);
        if let Some(j) = j {
            z[j] = BvVal::ones(w);
        }
        for op in &f.col_ops {
            op.direct(&mut z);
        }
        let mut bits = j.map_or(w, |j| trailing_zeros(&particular[i].sub(&particular[j])));
        for (v, t) in z.iter().zip(f.free_bits()) {
            bits = bits.min(w - t + trailing_zeros(v));
        }
        if bits == 0 {
            return Ok(None);
        }
        // r*D = 2^(w-bits) c*V, hence (r*U)*A = 2^(w-bits) c.
        let rows = self.system.rhs.len();
        work.arithmetic(w, f.row_ops.len() + (rows + 1) * (f.cols + 1))?;
        let shift = w - bits;
        let mut lambda = vec![BvVal::zero(w); rows];
        for (k, &t) in f.diagonal.iter().enumerate() {
            lambda[k] = z[k].shl_const(shift).lshr_const(t);
        }
        ModOp::dual(&f.row_ops, &mut lambda);
        let scale = BvVal::from_u64(1, w).shl_const(shift);
        for col in 0..f.cols {
            let sum = dot(w, self.system.matrix.iter().map(|row| &row[col]), &lambda);
            let valid = if col == i {
                sum == scale
            } else if Some(col) == j {
                sum == scale.neg()
            } else {
                sum.is_zero()
            };
            if !valid {
                return Err(work.fail(ModLimit::Verification));
            }
        }
        let rhs = dot(w, self.system.rhs.iter(), &lambda);
        let term = self.columns[i];
        let fact = if let Some(j) = j {
            if !rhs.is_zero() {
                return Err(work.fail(ModLimit::Verification));
            }
            WordFact::Equal { left: term, right: self.columns[j], bits }
        } else {
            if rhs != particular[i].shl_const(shift) {
                return Err(work.fail(ModLimit::Verification));
            }
            WordFact::Constant { term, value: particular[i].resize(bits) }
        };
        work.store(w, 1)?;
        if let Some(proof) = trace {
            proof.mod_prefix(self, &fact, lambda).ok_or_else(|| work.fail(ModLimit::Verification))?;
        }
        Ok(Some(fact))
    }

    fn consequences(
        &self,
        terms: &Terms,
        work: &mut Work,
        out: &mut Vec<WordFact>,
        active: Option<&BTreeSet<Term>>,
        mut trace: Option<&mut Trace>,
    ) -> Result<(), ModFallback> {
        work.charge(self.columns.len())?;
        for (i, &left) in self.columns.iter().enumerate() {
            if terms.width(left) != self.system.width || active.is_some_and(|terms| !terms.contains(&left)) {
                continue;
            }
            if let Some(fact) = self.prefix(i, None, work, trace.as_deref_mut())? {
                out.push(fact);
            }
            work.charge(self.columns.len() - i - 1)?;
            for (j, &right) in self.columns.iter().enumerate().skip(i + 1) {
                if terms.width(right) == self.system.width
                    && active.is_none_or(|terms| terms.contains(&right))
                    && let Some(fact) = self.prefix(i, Some(j), work, trace.as_deref_mut())?
                {
                    out.push(fact);
                }
            }
        }
        Ok(())
    }
}

/// Scope-local relaxation. A model is exposed only for fully extracted scopes
/// whose surviving columns are all declared inputs of the exact group width.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModBlock {
    arena_id: u64,
    original: Vec<Term>,
    groups: BTreeMap<u32, ModGroup>,
    unextracted: Vec<Term>,
    pub(crate) opaque_sources: BTreeSet<Term>,
    pub work: ModWorkStats,
}

impl ModBlock {
    /// Optional bridge work only. Tighten the existing limb meter *before*
    /// scanning any group, so each candidate and its verification must fit
    /// both caps. Preserve the rejected charge for the caller on failure.
    pub(crate) fn consequences(
        &mut self,
        terms: &Terms,
        mut options: ModOptions,
        remaining: usize,
        meter: &Meter,
        active: Option<&BTreeSet<Term>>,
        mut trace: Option<&mut Trace>,
    ) -> Result<Vec<WordFact>, ModLimit> {
        options.max_limb_work = options.max_limb_work.min(self.work.limb_work.saturating_add(remaining));
        let mut work = Work { meter, options, stats: self.work };
        let mut out = Vec::new();
        let result = self
            .groups
            .values()
            .try_for_each(|group| group.consequences(terms, &mut work, &mut out, active, trace.as_deref_mut()));
        self.work = work.stats;
        result.map_err(|e| e.reason)?;
        Ok(out)
    }

    pub fn groups(&self) -> &BTreeMap<u32, ModGroup> {
        &self.groups
    }

    pub fn unextracted(&self) -> &[Term] {
        &self.unextracted
    }

    pub fn is_closed(&self) -> bool {
        self.unextracted.is_empty() && self.opaque_sources.is_empty()
    }

    pub fn verified_contradiction(&self) -> bool {
        self.groups.values().any(ModGroup::verified_contradiction)
    }

    pub fn closed_model(&self, terms: &Terms) -> Option<Model> {
        if !self.is_closed() || terms.arena_id() != self.arena_id {
            return None;
        }
        let mut model = Model::default();
        for group in self.groups.values() {
            let ModStatus::Consistent { particular } = &group.factorization.status else { return None };
            for (&term, v) in group.columns.iter().zip(particular) {
                debug_assert!(assignable(terms, term) && terms.width(term) == v.width());
                model.vars.insert(term, Value::Bv(v.clone()));
            }
        }
        let mut evaluator = model.evaluator(terms);
        self.original.iter().all(|&root| evaluator.eval_bool(root) == Some(true)).then_some(model)
    }
}

struct SparseRow {
    coefficients: BTreeMap<Term, BvVal>,
    rhs: BvVal,
    opaque: bool,
}

/// Structural, cache-independent check matching the distributive `lo == 0`
/// rules of `Terms::slice`. Bounded so deeply shared DAGs cannot blow up.
fn is_low_slice(terms: &Terms, slice: Term, full: Term, hi: u32, budget: &mut usize) -> bool {
    *budget = match budget.checked_sub(1) {
        Some(left) => left,
        None => return false,
    };
    let width = hi + 1;
    if terms.width(slice) != width {
        return false;
    }
    if terms.width(full) == width && slice == full {
        return true;
    }
    if matches!(terms.kind(slice), Kind::Extract { lo: 0, hi: sh } if sh == hi && terms.arg(slice, 0) == full) {
        return true;
    }
    if let Some(c) = terms.bv_value(full) {
        return terms.bv_value(slice).is_some_and(|sv| *sv == c.extract(hi, 0));
    }
    match terms.kind(full) {
        Kind::Extract { lo: inner, .. } => {
            inner == 0 && is_low_slice(terms, slice, terms.arg(full, 0), hi, budget)
        }
        Kind::Concat => {
            let low = terms.arg(full, 1);
            hi < terms.width(low) && is_low_slice(terms, slice, low, hi, budget)
        }
        Kind::SignExt(k) => {
            let x = terms.arg(full, 0);
            hi < terms.width(full) - k && is_low_slice(terms, slice, x, hi, budget)
        }
        Kind::BvNot | Kind::BvNeg => {
            terms.kind(slice) == terms.kind(full)
                && is_low_slice(terms, terms.arg(slice, 0), terms.arg(full, 0), hi, budget)
        }
        Kind::BvAdd | Kind::BvSub => {
            let (f0, f1) = (terms.arg(full, 0), terms.arg(full, 1));
            if let Some(c) = terms.bv_value(f1)
                && c.extract(hi, 0).is_zero()
            {
                return is_low_slice(terms, slice, f0, hi, budget);
            }
            if let Some(c) = terms.bv_value(f0)
                && c.extract(hi, 0).is_zero()
            {
                if terms.kind(full) == Kind::BvAdd {
                    return is_low_slice(terms, slice, f1, hi, budget);
                }
                return terms.kind(slice) == Kind::BvNeg
                    && is_low_slice(terms, terms.arg(slice, 0), f1, hi, budget);
            }
            if terms.kind(slice) != terms.kind(full) {
                return false;
            }
            let (s0, s1) = (terms.arg(slice, 0), terms.arg(slice, 1));
            let mut sub = *budget;
            if is_low_slice(terms, s0, f0, hi, &mut sub) && is_low_slice(terms, s1, f1, hi, &mut sub) {
                *budget = sub;
                return true;
            }
            *budget = sub;
            if terms.kind(full) == Kind::BvAdd {
                let mut alt = *budget;
                if is_low_slice(terms, s0, f1, hi, &mut alt) && is_low_slice(terms, s1, f0, hi, &mut alt) {
                    *budget = alt;
                    return true;
                }
                *budget = alt;
            }
            false
        }
        Kind::BvMul => {
            let (f0, f1) = (terms.arg(full, 0), terms.arg(full, 1));
            // Match `Terms::bvmul_rewrite` when truncating a multiplier constant
            // collapses `c.extract(hi, 0)` to 0, 1, -1, or a power of two
            // (e.g. `low7(129 * u) == low7(u)` and `low7(130 * u) == concat(low6(u), 0)`).
            for (other, maybe_c) in [(f0, f1), (f1, f0)] {
                if let Some(c) = terms.bv_value(maybe_c) {
                    let k = c.extract(hi, 0);
                    if k.is_zero() {
                        return terms.bv_value(slice).is_some_and(|sv| sv.is_zero());
                    }
                    if k.is_one() {
                        return is_low_slice(terms, slice, other, hi, budget);
                    }
                    if k.is_ones() {
                        return terms.kind(slice) == Kind::BvNeg
                            && is_low_slice(terms, terms.arg(slice, 0), other, hi, budget);
                    }
                    if let Some(shift) = k.power_of_two()
                        && shift > 0
                        && shift <= hi
                    {
                        return terms.kind(slice) == Kind::Concat
                            && terms.width(terms.arg(slice, 1)) == shift
                            && terms.bv_value(terms.arg(slice, 1)).is_some_and(|sv| sv.is_zero())
                            && is_low_slice(terms, terms.arg(slice, 0), other, hi - shift, budget);
                    }
                }
            }
            if terms.kind(slice) != Kind::BvMul {
                return false;
            }
            let (s0, s1) = (terms.arg(slice, 0), terms.arg(slice, 1));
            let mut sub = *budget;
            if is_low_slice(terms, s0, f0, hi, &mut sub) && is_low_slice(terms, s1, f1, hi, &mut sub) {
                *budget = sub;
                return true;
            }
            *budget = sub;
            let mut alt = *budget;
            if is_low_slice(terms, s0, f1, hi, &mut alt) && is_low_slice(terms, s1, f0, hi, &mut alt) {
                *budget = alt;
                return true;
            }
            *budget = alt;
            false
        }
        Kind::BvAnd | Kind::BvOr | Kind::BvXor => {
            if terms.kind(slice) != terms.kind(full) {
                return false;
            }
            let (s0, s1) = (terms.arg(slice, 0), terms.arg(slice, 1));
            let (f0, f1) = (terms.arg(full, 0), terms.arg(full, 1));
            let mut sub = *budget;
            if is_low_slice(terms, s0, f0, hi, &mut sub) && is_low_slice(terms, s1, f1, hi, &mut sub) {
                *budget = sub;
                return true;
            }
            *budget = sub;
            let mut alt = *budget;
            if is_low_slice(terms, s0, f1, hi, &mut alt) && is_low_slice(terms, s1, f0, hi, &mut alt) {
                *budget = alt;
                return true;
            }
            *budget = alt;
            false
        }
        _ => false,
    }
}

// Recognize the carry term only together with its matching XOR. The builder
// represents 2*(x&y) as (low(x)&low(y)) ++ 0 and may order the pair either way.
fn mba_sum(terms: &Terms, a: Term, b: Term, allow_distributed: bool) -> Option<(Term, Term)> {
    let (xor, carry) = if terms.kind(a) == Kind::BvXor { (a, b) } else { (b, a) };
    if terms.kind(xor) != Kind::BvXor {
        return None;
    }
    let x = terms.arg(xor, 0);
    let y = terms.arg(xor, 1);
    let same_pair = |u, v| (x == u && y == v) || (x == v && y == u);
    match terms.kind(carry) {
        Kind::BvAdd if terms.arg(carry, 0) == terms.arg(carry, 1) => {
            let and = terms.arg(carry, 0);
            if terms.kind(and) == Kind::BvAnd && same_pair(terms.arg(and, 0), terms.arg(and, 1)) {
                return Some((x, y));
            }
        }
        Kind::Concat if terms.bv_value(terms.arg(carry, 1)).is_some_and(|v| v.width() == 1 && v.is_zero()) => {
            let high = terms.arg(carry, 0);
            let low_input = |t| matches!(terms.kind(t), Kind::Extract { lo: 0, .. }).then(|| terms.arg(t, 0));
            if terms.kind(high) == Kind::BvAnd {
                // The builder may distribute low(3*y) into 3*low(y). Match
                // purely on the immutable DAG (never mutable extract caches);
                // portable proofs still require the literal Extract node.
                let hi = terms.width(high) - 1;
                let is_low = |slice, full| {
                    low_input(slice) == Some(full)
                        || (allow_distributed && is_low_slice(terms, slice, full, hi, &mut 32))
                };
                let (u, v) = (terms.arg(high, 0), terms.arg(high, 1));
                if (is_low(u, x) && is_low(v, y)) || (is_low(u, y) && is_low(v, x)) {
                    return Some((x, y));
                }
            } else if let Some(and) = low_input(high)
                && terms.kind(and) == Kind::BvAnd
                && same_pair(terms.arg(and, 0), terms.arg(and, 1))
            {
                return Some((x, y));
            }
        }
        _ => {}
    }
    None
}

fn equation(
    terms: &Terms,
    root: Term,
    w: u32,
    work: &mut Work,
    mut trace: Option<&mut Trace>,
) -> Result<SparseRow, ModFallback> {
    work.store(w, 3)?;
    let mut row = SparseRow { coefficients: BTreeMap::new(), rhs: BvVal::zero(w), opaque: false };
    let mut pending = BTreeMap::new();
    pending.insert(terms.arg(root, 0), BvVal::from_u64(1, w));
    pending.insert(terms.arg(root, 1), BvVal::ones(w));
    // Parents follow children in the arena. Combining path weights before
    // descending prevents exponential work even on a shared arithmetic DAG.
    while let Some((t, scale)) = pending.pop_last() {
        work.visit(1)?;
        work.arithmetic(w, 3)?;
        // Traverse even a cancelled subexpression: a hidden private witness
        // still disqualifies this scope from direct model construction.
        let args = terms.args(t);
        let fits = terms.width(t) + trailing_zeros(&scale) >= w;
        let carry =
            if fits && terms.kind(t) == Kind::BvAdd { mba_sum(terms, args[0], args[1], trace.is_none()) } else { None };
        if let Some(proof) = trace.as_deref_mut() {
            proof.mod_step(t, &scale, carry).ok_or_else(|| work.fail(ModLimit::Verification))?;
        }
        let mut add = |term: Term, value: BvVal| -> Result<(), ModFallback> {
            work.store(w, 1)?;
            pending.entry(term).and_modify(|v| *v = v.add(&value)).or_insert(value);
            Ok(())
        };
        // Only distribute narrower arithmetic when its wraparound vanishes
        // at the current scale, including below an explicit zero extension.
        match terms.kind(t) {
            Kind::Const(_) if let Some(c) = terms.bv_value(t) => {
                row.rhs = row.rhs.sub(&scale.mul(&c.resize(w)));
            }
            Kind::BvAdd | Kind::BvSub if fits => {
                let sub = terms.kind(t) == Kind::BvSub;
                let (x, y) = carry.unwrap_or((args[0], args[1]));
                add(x, scale.clone())?;
                add(y, if sub { scale.neg() } else { scale })?;
            }
            Kind::BvNeg | Kind::BvNot if fits => {
                if terms.kind(t) == Kind::BvNot {
                    row.rhs = row.rhs.add(&scale);
                }
                add(args[0], scale.neg())?;
            }
            Kind::BvMul if fits && let Some(c) = terms.bv_value(args[1]) => {
                add(args[0], scale.mul(&c.resize(w)))?;
            }
            Kind::BvMul if fits && let Some(c) = terms.bv_value(args[0]) => {
                add(args[1], scale.mul(&c.resize(w)))?;
            }
            Kind::BvShl if fits && let Some(c) = terms.bv_value(args[1]) => {
                add(args[0], scale.shl(c))?;
            }
            Kind::Concat if fits && terms.bv_value(args[1]).is_some_and(BvVal::is_zero) => {
                add(args[0], scale.shl_const(terms.width(args[1])))?;
            }
            // Portable rows name the actual narrow value and its resize.
            // Removing a zero high part preserves the scale; recheck fits below.
            Kind::Concat if trace.is_some() && terms.bv_value(args[0]).is_some_and(BvVal::is_zero) => {
                add(args[1], scale)?;
            }
            Kind::Extract { lo: 0, .. } if fits && terms.width(args[0]) == w => add(args[0], scale)?,
            _ => {
                row.opaque |= !assignable(terms, t) || terms.width(t) != w;
                if !scale.is_zero() {
                    row.coefficients.insert(t, scale);
                }
            }
        }
    }
    Ok(row)
}

#[derive(Default)]
struct GroupBuilder {
    rows: Vec<SparseRow>,
    sources: Vec<Term>,
    columns: BTreeSet<Term>,
}

impl GroupBuilder {
    fn build(mut self, w: u32, work: &mut Work, base: Option<&ModGroup>) -> Result<ModGroup, ModFallback> {
        let prefix = base.map_or(&[][..], |g| g.columns.as_slice());
        let rows = base.map_or(0, |g| g.system.rhs.len()) + self.rows.len();
        work.storage(w, rows, self.columns.len())?;
        let mut columns = Vec::with_capacity(self.columns.len());
        let mut system = ModSystem::new(w, self.columns.len());
        if let Some(group) = base {
            columns.extend_from_slice(prefix);
            for t in prefix {
                self.columns.remove(t);
            }
            for (row, rhs) in group.system.matrix.iter().zip(&group.system.rhs) {
                let mut dense = Vec::with_capacity(system.cols);
                dense.extend_from_slice(row);
                dense.resize_with(system.cols, || BvVal::zero(w));
                system.add_row(dense, rhs.clone());
            }
        }
        columns.extend(self.columns);
        for row in self.rows {
            let mut dense = vec![BvVal::zero(w); columns.len()];
            for (t, v) in row.coefficients {
                let i = prefix
                    .binary_search(&t)
                    .or_else(|_| columns[prefix.len()..].binary_search(&t).map(|i| prefix.len() + i))
                    .map_err(|_| work.fail(ModLimit::Verification))?;
                dense[i] = v;
            }
            system.add_row(dense, row.rhs);
        }
        let factorization =
            reduce(w, columns.len(), &system.matrix, &system.rhs, work, base.map(|g| &g.factorization))?;
        Ok(ModGroup { columns, sources: self.sources, system, factorization })
    }
}

/// Only positive conjunctions are split. A term with a non-ring interpretation
/// is one shared opaque column, never an independently assignable model input.
pub fn solve_assertions(terms: &Terms, roots: &[Term], options: ModOptions) -> Result<ModBlock, ModFallback> {
    solve_linked(terms, roots, options, Links::default(), None, &Meter::default())
}

pub(crate) fn solve_linked(
    terms: &Terms,
    roots: &[Term],
    options: ModOptions,
    mut links: Links<'_, '_>,
    base: Option<&ModBlock>,
    meter: &Meter,
) -> Result<ModBlock, ModFallback> {
    let mut work = Work::new(options, meter);
    work.visit(roots.len())?;
    let mut seen = BTreeSet::new();
    let mut builders = BTreeMap::<u32, GroupBuilder>::new();
    let mut unextracted = Vec::new();
    let mut opaque_sources = BTreeSet::new();
    let mut delta = roots;
    if let Some(base) = base {
        debug_assert!(roots.starts_with(&base.original));
        delta = &roots[base.original.len()..];
        unextracted.extend_from_slice(&base.unextracted);
        opaque_sources.clone_from(&base.opaque_sources);
        for (&w, group) in &base.groups {
            work.dimensions(w, group.system.rhs.len(), group.columns.len())?;
            let builder = builders.entry(w).or_default();
            builder.sources.extend_from_slice(&group.sources);
            builder.columns.extend(&group.columns);
        }
    }
    let mut stack: Vec<_> = delta.iter().rev().copied().collect();
    while let Some(t) = stack.pop() {
        if !seen.insert(t) {
            continue;
        }
        assert!(terms.sort(t).is_bool(), "assertion must be Boolean");
        match terms.kind(t) {
            Kind::And => {
                work.visit(terms.args(t).len())?;
                stack.extend(terms.args(t).iter().rev());
            }
            Kind::Bool(true) => {}
            Kind::Eq if terms.sort(terms.arg(t, 0)).is_bv() => {
                let w = terms.width(terms.arg(t, 0));
                work.dimensions(w, 1, 0)?;
                let row = equation(terms, t, w, &mut work, links.trace.as_deref_mut())?;
                let group = builders.entry(w).or_default();
                if row.opaque {
                    opaque_sources.insert(t);
                }
                for &term in row.coefficients.keys() {
                    if group.columns.insert(term) {
                        work.dimensions(w, 0, 1)?;
                    }
                }
                if let Some(proof) = links.trace.as_deref_mut() {
                    proof.mod_input(t, w).ok_or_else(|| work.fail(ModLimit::Verification))?;
                }
                group.sources.push(t);
                group.rows.push(row);
            }
            _ => unextracted.push(t),
        }
    }
    // Imports are consequences on existing same-width columns. A low-k
    // congruence is a single equation after multiplying by 2^(w-k).
    for fact in links.facts {
        let (a, b, value, bits) = fact.parts();
        let w = terms.width(a);
        let group = builders
            .get_mut(&w)
            .filter(|g| g.columns.contains(&a) && b.is_none_or(|t| g.columns.contains(&t)))
            .ok_or_else(|| work.fail(ModLimit::Verification))?;
        work.dimensions(w, 1, 0)?;
        work.store(w, 3)?;
        work.arithmetic(w, 2)?;
        let mut coefficients = BTreeMap::new();
        let scale = BvVal::from_u64(1, w).shl_const(w - bits);
        if let Some(b) = b {
            coefficients.insert(b, scale.neg());
        }
        coefficients.insert(a, scale);
        let rhs = value.map_or_else(|| BvVal::zero(w), |v| v.resize(w).shl_const(w - bits));
        if let Some(proof) = links.trace.as_deref_mut() {
            proof.mod_import(fact, w).ok_or_else(|| work.fail(ModLimit::Verification))?;
        }
        group.rows.push(SparseRow { coefficients, rhs, opaque: false });
    }
    let mut groups = BTreeMap::new();
    for (w, builder) in builders {
        groups.insert(w, builder.build(w, &mut work, base.and_then(|b| b.groups.get(&w)))?);
    }
    Ok(ModBlock {
        arena_id: terms.arena_id(),
        original: roots.to_vec(),
        groups,
        unextracted,
        opaque_sources,
        work: work.stats,
    })
}
