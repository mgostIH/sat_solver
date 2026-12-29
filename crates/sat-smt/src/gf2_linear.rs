//! Bounded GF(2) factorization, either directly on packed rows or on one scope of
//! typed assertions. No CNF, search state or probe cache is involved.
//!
//! [`solve_gf2`] and [`Gf2System::solve`] compute RREF in private-first column
//! order. [`solve_assertions`] maps exact affine forms to the same matrix. Every
//! concrete model induces a solution, including the actual values of opaque bits.
//! Forgetting their definitions is a *relaxation*: a checked contradiction still
//! refutes the scope, but a solution need not be realizable. Only a closed block
//! can produce a direct model, checked again on the original assertions.

pub use crate::gf2::BitAtom;
use crate::gf2::Normalizer;
use crate::linear_bridge::Meter;
use crate::proof::Links;
use crate::{BvVal, Kind, Model, Sort, Term, Terms, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Packed binary vector, low columns in low bits of little-endian words. Unlike
/// an SMT bit-vector, this may have width zero and has no term-width limit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gf2Vector {
    width: usize,
    words: Vec<u64>,
}

impl Gf2Vector {
    pub fn zero(width: usize) -> Self {
        Self { width, words: vec![0; width.div_ceil(64)] }
    }

    /// Takes exactly `ceil(width / 64)` words and clears padding bits.
    pub fn from_words(width: usize, mut words: Vec<u64>) -> Self {
        assert_eq!(words.len(), width.div_ceil(64));
        if !width.is_multiple_of(64) {
            *words.last_mut().expect("nonempty partial word") &= (1 << (width % 64)) - 1;
        }
        Self { width, words }
    }

    /// Sum of unit vectors at the given indices. Repeated indices cancel.
    pub fn from_indices(width: usize, indices: impl IntoIterator<Item = usize>) -> Self {
        let mut v = Self::zero(width);
        for i in indices {
            v.toggle(i);
        }
        v
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn words(&self) -> &[u64] {
        &self.words
    }

    pub fn bit(&self, i: usize) -> bool {
        assert!(i < self.width);
        self.words[i / 64] >> (i % 64) & 1 != 0
    }

    fn widened(&self, width: usize) -> Self {
        debug_assert!(width >= self.width);
        let mut v = Self::zero(width);
        v.words[..self.words.len()].copy_from_slice(&self.words);
        v
    }

    pub(crate) fn toggle(&mut self, i: usize) {
        assert!(i < self.width);
        self.words[i / 64] ^= 1 << (i % 64);
    }

    pub fn xor_assign(&mut self, rhs: &Self) {
        assert_eq!(self.width, rhs.width);
        for (x, y) in self.words.iter_mut().zip(&rhs.words) {
            *x ^= y;
        }
    }

    pub fn weight(&self) -> usize {
        self.words.iter().map(|w| w.count_ones() as usize).sum()
    }

    /// Set indices in strictly ascending order.
    pub fn ones(&self) -> impl Iterator<Item = usize> + '_ {
        self.words.iter().enumerate().flat_map(|(i, &word)| {
            let mut bits = word;
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let index = 64 * i + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                Some(index)
            })
        })
    }
}

/// Hard, per-call limits. A cap aborts the entire pass, never a prefix answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gf2Options {
    pub max_rows: usize,
    pub max_cols: usize,
    pub max_row_ops: usize,
    pub max_fill_in: usize,
    /// Packed matrix, reduction copy, row provenance and one output vector.
    /// DAG traversal, sparse forms and metadata have separate limits.
    pub max_words: usize,
    /// Distinct normalized (term, bit) nodes. The normalizer also retains its
    /// cumulative atom-allocation, merge, comparison and traversal caps.
    pub max_nodes: usize,
    /// Term edges/roots visited and sparse entries exported by extraction.
    pub max_visits: usize,
}

impl Default for Gf2Options {
    fn default() -> Self {
        Self {
            max_rows: 4096,
            max_cols: 4096,
            max_row_ops: 1 << 20,
            max_fill_in: 1 << 24,
            max_words: 1 << 21,
            max_nodes: 1 << 17,
            max_visits: 1 << 20,
        }
    }
}

/// Deterministic work counters, including the first rejected charge on a cap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gf2WorkStats {
    pub rows: usize,
    pub cols: usize,
    /// XORs of two rows, including the identical operation on provenance.
    pub row_ops: usize,
    /// Cumulative zero-to-one coefficient transitions during row XORs.
    pub fill_in: usize,
    /// Required packed words, checked before allocating the reduction.
    pub words: usize,
    pub visits: usize,
    pub normalized_nodes: usize,
    pub atom_entries: usize,
    pub xor_work: usize,
    pub skipped_wide: usize,
    pub skipped_dependent: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gf2Limit {
    InvalidShape,
    Rows,
    Columns,
    RowOps,
    FillIn,
    Words,
    Visits,
    Normalization,
}

/// No partially reduced matrix or partially extracted scope escapes on failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gf2Fallback {
    pub reason: Gf2Limit,
    pub work: Gf2WorkStats,
}

struct Work<'a> {
    meter: &'a Meter<'a>,
    limits: Gf2Options,
    stats: Gf2WorkStats,
}

impl<'a> Work<'a> {
    fn new(limits: Gf2Options, meter: &'a Meter) -> Self {
        Self { meter, limits, stats: Gf2WorkStats::default() }
    }

    fn charge(&self, n: usize) -> Result<(), Gf2Fallback> {
        if self.meter.charge(n) { Ok(()) } else { Err(self.fail(Gf2Limit::Visits)) }
    }

    fn fail(&self, reason: Gf2Limit) -> Gf2Fallback {
        Gf2Fallback { reason, work: self.stats }
    }

    fn visit(&mut self, n: usize) -> Result<(), Gf2Fallback> {
        self.stats.visits = self.stats.visits.saturating_add(n);
        if self.stats.visits > self.limits.max_visits {
            return Err(self.fail(Gf2Limit::Visits));
        }
        self.charge(n)
    }

    /// Projection is all-or-nothing. For a probe only, a local visit cap
    /// can discard the candidate without discarding the checked matrix.
    /// A rejected check-wide tick or cancellation charge still propagates.
    fn for_recovery<T>(
        &mut self,
        output: &Output,
        build: impl FnOnce(&mut Self) -> Result<T, Gf2Fallback>,
    ) -> Result<Option<T>, Gf2Fallback> {
        match build(self) {
            Err(e)
                if matches!(output, Output::ClosedModel)
                    && e.reason == Gf2Limit::Visits
                    && e.work.visits > self.limits.max_visits =>
            {
                Ok(None)
            }
            result => result.map(Some),
        }
    }

    fn dimensions(&mut self, rows: usize, cols: usize) -> Result<(), Gf2Fallback> {
        self.stats.rows = rows;
        self.stats.cols = cols;
        if rows > self.limits.max_rows {
            return Err(self.fail(Gf2Limit::Rows));
        }
        if cols > self.limits.max_cols {
            return Err(self.fail(Gf2Limit::Columns));
        }
        let width = cols.div_ceil(64);
        let row_words = 2 * width + rows.div_ceil(64);
        self.stats.words = rows.saturating_mul(row_words).saturating_add(width);
        if self.stats.words > self.limits.max_words {
            return Err(self.fail(Gf2Limit::Words));
        }
        Ok(())
    }
}

/// A system with an explicit column count (including for an empty matrix).
/// Build with sparse [`Self::add_equation`] or packed [`Self::add_row`] rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gf2System {
    cols: usize,
    matrix: Vec<Gf2Vector>,
    rhs: Vec<bool>,
    boundary: BTreeSet<usize>,
}

impl Gf2System {
    pub fn new(cols: usize) -> Self {
        Self { cols, matrix: Vec::new(), rhs: Vec::new(), boundary: BTreeSet::new() }
    }

    pub fn columns(&self) -> usize {
        self.cols
    }

    pub fn matrix(&self) -> &[Gf2Vector] {
        &self.matrix
    }

    pub fn rhs(&self) -> &[bool] {
        &self.rhs
    }

    /// This column is shared with other constraints. Prefer private pivots.
    pub fn mark_boundary(&mut self, column: usize) {
        assert!(column < self.cols);
        self.boundary.insert(column);
    }

    pub fn is_boundary(&self, column: usize) -> bool {
        self.boundary.contains(&column)
    }

    pub fn add_row(&mut self, row: Gf2Vector, rhs: bool) {
        assert_eq!(row.width, self.cols);
        self.matrix.push(row);
        self.rhs.push(rhs);
    }

    /// Assert `xor(x[i] for i in indices) == rhs`. Repeated indices cancel.
    pub fn add_equation(&mut self, indices: impl IntoIterator<Item = usize>, rhs: bool) {
        self.add_row(Gf2Vector::from_indices(self.cols, indices), rhs);
    }

    pub fn solve(&self, options: Gf2Options) -> Result<Gf2Factorization, Gf2Fallback> {
        let meter = Meter::default();
        let mut work = Work::new(options, &meter);
        work.dimensions(self.matrix.len(), self.cols)?;
        reduce(&self.matrix, Some(&self.rhs), &self.boundary, &mut work, None, None)
    }

    pub fn verify_solution(&self, x: &Gf2Vector) -> bool {
        x.width == self.cols && verify_solution(&self.matrix, &self.rhs, x)
    }

    pub fn verify_contradiction(&self, lambda: &Gf2Vector) -> bool {
        verify_contradiction(&self.matrix, &self.rhs, lambda)
    }
}

/// Check `Mx = b` against the input, without using the reduction.
pub fn verify_solution(matrix: &[Gf2Vector], rhs: &[bool], x: &Gf2Vector) -> bool {
    matrix.len() == rhs.len()
        && matrix.iter().zip(rhs).all(|(row, &b)| {
            row.width == x.width
                && (row.words.iter().zip(&x.words).fold(0u64, |p, (a, v)| p ^ (a & v)).count_ones() & 1 != 0) == b
        })
}

/// Independently check `lambda^T M = 0` and `lambda^T b = 1` in original row order.
pub fn verify_contradiction(matrix: &[Gf2Vector], rhs: &[bool], lambda: &Gf2Vector) -> bool {
    if lambda.width != matrix.len() || matrix.len() != rhs.len() {
        return false;
    }
    let width = matrix.first().map_or(0, Gf2Vector::width);
    if matrix.iter().any(|r| r.width != width) {
        return false;
    }
    let mut sum = Gf2Vector::zero(width);
    let mut parity = false;
    for i in lambda.ones() {
        sum.xor_assign(&matrix[i]);
        parity ^= rhs[i];
    }
    parity && sum.words.iter().all(|&w| w == 0)
}

/// A reduced equation `x[column] = constant ^ dot(rhs, x)`. Only free
/// columns occur on the right, even if a boundary pivot must be retained.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gf2Pivot {
    pub column: usize,
    pub boundary: bool,
    pub constant: bool,
    pub rhs: Gf2Vector,
}

/// Status of the **matrix**, not necessarily of its originating assertions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gf2Status {
    /// The particular solution sets all free coordinates to zero.
    Consistent { particular: Gf2Vector },
    /// Original row indices whose XOR gives `0 = 1`.
    Inconsistent { lambda: Gf2Vector },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gf2Factorization {
    pivots: Vec<Gf2Pivot>,
    pivot_rows: Vec<Option<usize>>,
    pub status: Gf2Status,
    pub work: Gf2WorkStats,
}

impl Gf2Factorization {
    /// Rank of M, not of the augmented matrix.
    pub fn rank(&self) -> usize {
        self.pivots.len()
    }

    pub fn pivots(&self) -> &[Gf2Pivot] {
        &self.pivots
    }

    /// Index into [`Self::pivots`] for this column, or `None` for a free bit.
    pub fn pivot_row(&self, column: usize) -> Option<usize> {
        self.pivot_rows[column]
    }

    fn basis_vector(&self, free: usize) -> Option<Gf2Vector> {
        if self.pivot_rows[free].is_some() {
            return None;
        }
        let mut v = Gf2Vector::from_indices(self.pivot_rows.len(), [free]);
        for p in &self.pivots {
            if p.rhs.bit(free) {
                v.toggle(p.column);
            }
        }
        Some(v)
    }

    /// Columns of K in `x = particular ^ K*t`, in ascending free-column order.
    /// Generated one at a time; no quadratic basis allocation on the SMT path.
    pub fn kernel_basis(&self) -> impl Iterator<Item = Gf2Vector> + '_ {
        (0..self.pivot_rows.len()).filter_map(|i| self.basis_vector(i))
    }
}

/// Factor a packed matrix in natural column order. An empty slice is 0-by-0;
/// use [`Gf2System::new`] to specify a nonzero width with no equations.
pub fn solve_gf2(matrix: &[Gf2Vector], rhs: &[bool], options: Gf2Options) -> Result<Gf2Factorization, Gf2Fallback> {
    let meter = Meter::default();
    let mut work = Work::new(options, &meter);
    work.dimensions(matrix.len(), matrix.first().map_or(0, Gf2Vector::width))?;
    reduce(matrix, Some(rhs), &BTreeSet::new(), &mut work, None, None)
}

/// Factor `M` with zero RHS and yield an independent spanning set of its kernel.
pub fn nullspace(
    matrix: &[Gf2Vector],
    options: Gf2Options,
) -> Result<impl Iterator<Item = Gf2Vector> + use<>, Gf2Fallback> {
    let meter = Meter::default();
    let mut work = Work::new(options, &meter);
    work.dimensions(matrix.len(), matrix.first().map_or(0, Gf2Vector::width))?;
    let factor = reduce(matrix, None, &BTreeSet::new(), &mut work, None, None)?;
    Ok((0..factor.pivot_rows.len()).filter_map(move |i| factor.basis_vector(i)))
}

struct Row {
    coefficients: Gf2Vector,
    constant: bool,
    combination: Gf2Vector,
}

impl Row {
    fn add(&mut self, pivot: &Row, work: &mut Work) -> Result<(), Gf2Fallback> {
        work.stats.row_ops += 1;
        if work.stats.row_ops > work.limits.max_row_ops {
            return Err(work.fail(Gf2Limit::RowOps));
        }
        work.charge(self.coefficients.words.len() + self.combination.words.len())?;
        for (dst, src) in self.coefficients.words.iter_mut().zip(&pivot.coefficients.words) {
            work.stats.fill_in += (!*dst & src).count_ones() as usize;
            *dst ^= src;
        }
        if work.stats.fill_in > work.limits.max_fill_in {
            return Err(work.fail(Gf2Limit::FillIn));
        }
        self.constant ^= pivot.constant;
        self.combination.xor_assign(&pivot.combination);
        Ok(())
    }
}

/// `work.dimensions` has already checked the complete packed storage charge.
fn reduce(
    matrix: &[Gf2Vector],
    rhs: Option<&[bool]>,
    boundary: &BTreeSet<usize>,
    work: &mut Work,
    mut proofs: Option<&mut Vec<Gf2Vector>>,
    base: Option<&Basis>,
) -> Result<Gf2Factorization, Gf2Fallback> {
    let cols = work.stats.cols;
    if rhs.is_some_and(|b| b.len() != matrix.len()) || matrix.iter().any(|row| row.width != cols) {
        return Err(work.fail(Gf2Limit::InvalidShape));
    }
    // Seed [M | b | I] with copies of the consistent base pivots. Their
    // provenance still names the original rows, including dependent ones.
    // Append-only coordinates keep both those indices and the base columns
    // stable when a probe introduces new atoms.
    work.charge(work.stats.words)?;
    let mut rows = Vec::with_capacity(matrix.len());
    let mut pivot_rows = vec![None; cols];
    let mut order = Vec::new();
    let mut first = 0;
    if let Some(base) = base {
        first = base.system.rhs.len();
        for (p, proof) in base.pivots.iter().zip(&base.proofs) {
            let mut coefficients = p.rhs.widened(cols);
            coefficients.toggle(p.column);
            pivot_rows[p.column] = Some(rows.len());
            order.push((p.column, boundary.contains(&p.column)));
            rows.push(Row { coefficients, constant: p.constant, combination: proof.widened(matrix.len()) });
        }
    }
    for (i, original) in matrix.iter().enumerate().skip(first) {
        let mut row = Row {
            coefficients: original.clone(),
            constant: rhs.is_some_and(|b| b[i]),
            combination: Gf2Vector::from_indices(matrix.len(), [i]),
        };
        work.charge(order.len())?;
        for (pivot, &(col, _)) in rows.iter().zip(&order) {
            if row.coefficients.bit(col) {
                row.add(pivot, work)?;
            }
        }
        rows.push(row);
    }
    'columns: for shared in [false, true] {
        for (col, slot) in pivot_rows.iter_mut().enumerate() {
            let rank = order.len();
            if rank == rows.len() {
                break 'columns;
            }
            if slot.is_some() || boundary.contains(&col) != shared {
                continue;
            }
            work.charge(rows.len())?;
            let Some(found) = (rank..rows.len()).find(|&r| rows[r].coefficients.bit(col)) else {
                continue;
            };
            rows.swap(rank, found);
            let (before, rest) = rows.split_at_mut(rank);
            let (pivot, after) = rest.split_first_mut().expect("pivot at rank");
            for row in before.iter_mut().chain(after) {
                if row.coefficients.bit(col) {
                    row.add(pivot, work)?;
                }
            }
            *slot = Some(rank);
            order.push((col, shared));
        }
    }
    // Finish the full rank even for inconsistent systems. Remaining rows have
    // zero coefficients; any set RHS is a refutation, not an extra pivot of M.
    let mut rows = rows.into_iter();
    let mut pivots = Vec::with_capacity(order.len());
    for (column, boundary) in order {
        let mut row = rows.next().expect("one row per pivot");
        row.coefficients.toggle(column);
        if let Some(proofs) = &mut proofs {
            proofs.push(row.combination);
        }
        pivots.push(Gf2Pivot { column, boundary, constant: row.constant, rhs: row.coefficients });
    }
    let status = if let Some(row) = rows.find(|r| r.constant) {
        Gf2Status::Inconsistent { lambda: row.combination }
    } else {
        let particular = Gf2Vector::from_indices(cols, pivots.iter().filter(|p| p.constant).map(|p| p.column));
        Gf2Status::Consistent { particular }
    };
    Ok(Gf2Factorization { pivots, pivot_rows, status, work: work.stats })
}

/// A safe simultaneous substitution for a symbol bit, never an opaque atom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gf2Substitution {
    /// Index of the defining row in [`Gf2Factorization::pivots`].
    pub pivot_row: usize,
    pub target: BitAtom,
    pub constant: bool,
    pub inputs: Vec<BitAtom>,
}

/// Recovery for a projection of this scope only. Keep every non-substituted
/// pivot equation and every unextracted conjunct, rewriting *both* with these
/// simultaneous substitutions. Do not project a base away from future probes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gf2Recovery {
    arena_id: u64,
    substitutions: Vec<Gf2Substitution>,
}

impl Gf2Recovery {
    pub fn substitutions(&self) -> &[Gf2Substitution] {
        &self.substitutions
    }

    pub(crate) fn exclude_targets(&mut self, words: &BTreeSet<Term>) {
        self.substitutions.retain(|s| !words.contains(&s.target.term));
    }

    /// Recover eliminated symbol bits without disturbing other bits of the same
    /// word. This is not a verdict: validate the model on the original roots.
    pub fn apply(&self, terms: &Terms, model: &mut Model) {
        assert_eq!(terms.arena_id(), self.arena_id);
        let mut evaluator = model.evaluator(terms);
        let mut values = BTreeMap::new();
        let mut updates = Vec::with_capacity(self.substitutions.len());
        for eq in &self.substitutions {
            let mut bit = eq.constant;
            for atom in &eq.inputs {
                bit ^= match values.entry(atom.term).or_insert_with(|| evaluator.eval(atom.term)) {
                    Value::Bool(v) => *v,
                    Value::Bv(v) => v.bit(atom.bit),
                    Value::Array(_) => unreachable!("array bit in GF(2) equation"),
                };
            }
            updates.push((eq.target, bit));
        }
        for (target, bit) in updates {
            assign(terms, model, target, bit);
        }
    }
}

// Match Model::discard_auxiliaries: only named inputs live in model.vars
// throughout recovery. In particular a saved NaN encoding must never be
// shadowed by a newly zero-initialized variable with the same term ID.
pub(crate) fn assignable(terms: &Terms, term: Term) -> bool {
    terms.var_name(term).is_some()
}

fn assign(terms: &Terms, model: &mut Model, atom: BitAtom, bit: bool) {
    debug_assert!(assignable(terms, atom.term));
    let value = model.vars.entry(atom.term).or_insert_with(|| match terms.sort(atom.term) {
        Sort::Bool => Value::Bool(false),
        Sort::BitVec(w) => Value::Bv(BvVal::zero(w)),
        _ => unreachable!("non-scalar GF(2) target"),
    });
    match value {
        Value::Bool(v) => *v = bit,
        Value::Bv(v) => v.set_bit(atom.bit, bit),
        Value::Array(_) => unreachable!("array GF(2) target"),
    }
}

/// One complete extraction and reduction. Column and source arrays index the
/// *original* matrix, not its reduced rows. No state is shared across calls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gf2Block {
    original: Vec<Term>,
    unextracted: Vec<Term>,
    sources: Vec<(Term, u32)>,
    columns: Vec<BitAtom>,
    system: Gf2System,
    factorization: Gf2Factorization,
    recovery: Gf2Recovery,
    closed: bool,
}

/// An immutable prefix, deliberately without the base's projection or model.
pub(crate) struct Basis {
    roots: Vec<Term>,
    unextracted: Vec<Term>,
    sources: Vec<(Term, u32)>,
    columns: Vec<BitAtom>,
    system: Gf2System,
    pivots: Vec<Gf2Pivot>,
    proofs: Vec<Gf2Vector>,
}

impl Basis {
    pub(crate) fn new(block: Gf2Block, proofs: Vec<Gf2Vector>) -> Self {
        debug_assert_eq!(block.factorization.rank(), proofs.len());
        Self {
            roots: block.original,
            unextracted: block.unextracted,
            sources: block.sources,
            columns: block.columns,
            system: block.system,
            pivots: block.factorization.pivots,
            proofs,
        }
    }
}

impl Gf2Block {
    pub fn columns(&self) -> &[BitAtom] {
        &self.columns
    }

    /// `(asserted conjunct, little-endian equality bit)` for each input row.
    pub fn sources(&self) -> &[(Term, u32)] {
        &self.sources
    }

    /// Conjuncts outside the matrix. Retained pivot equations are additional.
    pub fn unextracted(&self) -> &[Term] {
        &self.unextracted
    }

    pub fn system(&self) -> &Gf2System {
        &self.system
    }

    pub fn factorization(&self) -> &Gf2Factorization {
        &self.factorization
    }

    pub fn recovery(&self) -> &Gf2Recovery {
        &self.recovery
    }

    pub fn into_recovery(self) -> Gf2Recovery {
        self.recovery
    }

    /// No dropped conjuncts; every surviving atom is a declared input bit.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Also sound for an open block: any model would supply concrete bits for
    /// all opaque columns and would therefore satisfy this refuted subsystem.
    pub fn verified_contradiction(&self) -> bool {
        match &self.factorization.status {
            Gf2Status::Inconsistent { lambda } => self.system.verify_contradiction(lambda),
            Gf2Status::Consistent { .. } => false,
        }
    }

    /// Validate an arbitrary point of a closed block, e.g. after adding kernel vectors.
    pub fn checked_model(&self, terms: &Terms, x: &Gf2Vector) -> Option<Model> {
        if !self.closed || terms.arena_id() != self.recovery.arena_id || !self.system.verify_solution(x) {
            return None;
        }
        let mut model = Model::default();
        for (i, &atom) in self.columns.iter().enumerate() {
            assign(terms, &mut model, atom, x.bit(i));
        }
        let mut evaluator = model.evaluator(terms);
        self.original.iter().all(|&root| evaluator.eval_bool(root) == Some(true)).then_some(model)
    }

    /// Checked particular model; an open block can never return direct SAT.
    pub fn closed_model(&self, terms: &Terms) -> Option<Model> {
        match &self.factorization.status {
            Gf2Status::Consistent { particular } => self.checked_model(terms, particular),
            Gf2Status::Inconsistent { .. } => None,
        }
    }
}

/// Split *only* positive conjunctions. Unlike a one-sided identity probe, a
/// model-producing pass cannot silently truncate a conjunction on a cap.
fn conjuncts(terms: &Terms, roots: &[Term], work: &mut Work) -> Result<Vec<Term>, Gf2Fallback> {
    work.visit(roots.len())?;
    let mut stack: Vec<_> = roots.iter().rev().copied().collect();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    while let Some(t) = stack.pop() {
        if !seen.insert(t) {
            continue;
        }
        match terms.kind(t) {
            Kind::And => {
                let args = terms.args(t);
                work.visit(args.len())?;
                stack.extend(args.iter().rev());
            }
            Kind::Bool(true) => {}
            _ => out.push(t),
        }
    }
    Ok(out)
}

/// Mark symbol dependencies of all opaque atoms and unextracted constraints.
/// A direct slice of a variable touches just that slice; otherwise conservatively
/// mark the whole symbol. Include hidden evaluation operands, not only public args.
fn mark_boundary(
    terms: &Terms,
    unextracted: &[Term],
    indices: &BTreeMap<BitAtom, usize>,
    system: &mut Gf2System,
    work: &mut Work,
) -> Result<BTreeSet<Term>, Gf2Fallback> {
    let mut cone = BTreeSet::new();
    let mut stack = unextracted.to_vec();
    for (&atom, &col) in indices {
        if !assignable(terms, atom.term) {
            system.mark_boundary(col);
            stack.push(atom.term);
        }
    }
    work.visit(stack.len())?;
    while let Some(t) = stack.pop() {
        if !cone.insert(t) {
            continue;
        }
        if let Kind::Extract { hi, lo } = terms.kind(t)
            && terms.is_var(terms.arg(t, 0))
        {
            let var = terms.arg(t, 0);
            let slice = BitAtom { term: var, bit: lo }..=BitAtom { term: var, bit: hi };
            for (_, &col) in indices.range(slice) {
                work.visit(1)?;
                system.mark_boundary(col);
            }
        } else {
            let args = terms.eval_args(t);
            work.visit(args.len())?;
            stack.extend_from_slice(args);
        }
    }
    for (&atom, &col) in indices {
        if cone.contains(&atom.term) {
            system.mark_boundary(col);
        }
    }
    Ok(cone)
}

fn recovery(
    terms: &Terms,
    columns: &[BitAtom],
    cone: &BTreeSet<Term>,
    factor: &Gf2Factorization,
    work: &mut Work,
) -> Result<Gf2Recovery, Gf2Fallback> {
    let mut plan = Gf2Recovery { arena_id: terms.arena_id(), substitutions: Vec::new() };
    if matches!(factor.status, Gf2Status::Inconsistent { .. }) {
        return Ok(plan);
    }
    let mut candidates = Vec::new();
    let mut dependent = BTreeSet::new();
    for (i, p) in factor.pivots.iter().enumerate() {
        let target = columns[p.column];
        if !assignable(terms, target.term) {
            continue;
        }
        let weight = p.rhs.weight();
        if p.boundary && weight > 2 {
            work.stats.skipped_wide += 1;
            continue;
        }
        work.visit(weight)?;
        dependent.insert(target.term);
        candidates.push((i, target));
    }
    // RREF excludes direct dependencies on pivot *bits*, not hidden ones like
    // x = f(y), y = g(x). Propagate candidate symbols up the entire opaque DAG
    // in term-id order (children precede parents). Reject every hidden edge to
    // a candidate, hence every cycle, even through multiple different atoms.
    // Also rejecting acyclic hidden chains makes one simultaneous rewrite safe.
    for &t in cone {
        if terms.eval_args(t).iter().any(|arg| dependent.contains(arg)) {
            dependent.insert(t);
        }
    }
    for (pivot_row, target) in candidates {
        let p = &factor.pivots[pivot_row];
        let inputs = || p.rhs.ones().map(|col| columns[col]);
        if inputs().any(|atom| !terms.is_var(atom.term) && dependent.contains(&atom.term)) {
            work.stats.skipped_dependent += 1;
            continue;
        }
        plan.substitutions.push(Gf2Substitution {
            pivot_row,
            target,
            constant: p.constant,
            inputs: inputs().collect(),
        });
    }
    Ok(plan)
}

/// Also used to classify probe deltas. Only positive conjuncts may be passed
/// here. Modular extraction recognizes a subset of these same roots.
pub(crate) fn equation(terms: &Terms, t: Term) -> Option<(Term, Option<Term>)> {
    match terms.kind(t) {
        Kind::Eq if terms.sort(terms.arg(t, 0)).is_bv() => Some((terms.arg(t, 0), Some(terms.arg(t, 1)))),
        // Terms::eq on Bool constructs not(xor(a,b)); after simplification
        // a parity constraint may also be a literal or a Boolean constant.
        Kind::Xor | Kind::Var(_) | Kind::Bool(false) => Some((t, None)),
        Kind::Not if matches!(terms.kind(terms.arg(t, 0)), Kind::Xor | Kind::Var(_)) => Some((t, None)),
        _ => None,
    }
}

/// A reusable basis and an implication check need pivots and provenance,
/// never a projection. Probes can use recovery only for a closed model.
pub(crate) enum Output {
    Projection,
    ClosedModel,
    Queries,
}

pub(crate) struct Reduction<'a> {
    pub output: Output,
    pub proofs: Option<&'a mut Vec<Gf2Vector>>,
    pub base: Option<&'a Basis>,
}

/// Extract top-level BV equalities and canonical Boolean parity assertions from
/// this scope only. Other conjuncts remain external constraints. In particular
/// `not(eq(...))`, disjunctions and conditional branches are never split.
pub fn solve_assertions(terms: &Terms, roots: &[Term], options: Gf2Options) -> Result<Gf2Block, Gf2Fallback> {
    let meter = Meter::default();
    solve_linked(
        terms,
        roots,
        options,
        Links::default(),
        Reduction { output: Output::Projection, proofs: None, base: None },
        &meter,
        &mut Normalizer::for_system(terms, options.max_nodes, &meter),
    )
}

// Append checked prefix constraints through the same normalizer, not as fresh
// variables. `sources` indexes original rows only; imported rows follow them
// in fact/bit order. Retain the already budgeted pivot proofs only on request.
pub(crate) fn solve_linked(
    terms: &Terms,
    roots: &[Term],
    options: Gf2Options,
    mut links: Links<'_, '_>,
    Reduction { output, proofs, base }: Reduction<'_>,
    meter: &Meter,
    norm: &mut Normalizer<'_>,
) -> Result<Gf2Block, Gf2Fallback> {
    let mut work = Work::new(options, meter);
    let mut forms = Vec::new();
    let mut sources = Vec::new();
    let mut unextracted = Vec::new();
    let mut indices = BTreeMap::new();
    let mut columns = Vec::new();
    let mut delta = roots;
    if let Some(base) = base {
        debug_assert!(roots.starts_with(&base.roots));
        delta = &roots[base.roots.len()..];
        work.dimensions(base.sources.len(), base.columns.len())?;
        work.visit(base.sources.len() + base.columns.len() + base.unextracted.len())?;
        sources.extend_from_slice(&base.sources);
        unextracted.extend_from_slice(&base.unextracted);
        columns.extend_from_slice(&base.columns);
        indices.extend(columns.iter().copied().enumerate().map(|(i, atom)| (atom, i)));
    }
    let base_rows = sources.len();
    enum Source<'a> {
        Input(Term),
        Exchange(&'a crate::linear_bridge::WordFact),
    }
    let original = conjuncts(terms, delta, &mut work)?.into_iter().filter_map(|t| {
        assert!(terms.sort(t).is_bool(), "assertion must be Boolean");
        let Some((a, b)) = equation(terms, t) else {
            unextracted.push(t);
            return None;
        };
        Some((Source::Input(t), (a, b, None, terms.width(a))))
    });
    let imports = links.facts.iter().map(|f| (Source::Exchange(f), f.parts()));
    for (source, (a, b, value, bits)) in original.chain(imports) {
        work.dimensions(base_rows + forms.len() + bits as usize, indices.len())?;
        for bit in 0..bits {
            let result = norm.equation_bit(a, b, bit);
            (work.stats.normalized_nodes, work.stats.atom_entries, work.stats.xor_work) = norm.system_work();
            let mut form = result.map_err(|_| work.fail(Gf2Limit::Normalization))?;
            if let Some(c) = value {
                // With no RHS term equation_bit compares a to true.
                form.constant ^= !c.bit(bit);
            }
            work.visit(form.atoms().len())?;
            for &atom in form.atoms() {
                indices.entry(atom).or_insert(usize::MAX);
                if indices.len() > options.max_cols {
                    work.stats.cols = indices.len();
                    return Err(work.fail(Gf2Limit::Columns));
                }
            }
            if let Some(proof) = links.trace.as_deref_mut() {
                match source {
                    Source::Input(t) => proof.gf2_input(t, bit),
                    Source::Exchange(fact) => proof.gf2_import(fact, bit),
                }
                .ok_or_else(|| work.fail(Gf2Limit::InvalidShape))?;
            }
            forms.push(form);
            if let Source::Input(t) = source {
                sources.push((t, bit));
            }
        }
    }
    work.dimensions(base_rows + forms.len(), indices.len())?;
    // Prefer declared inputs to opaque values and private witnesses, which
    // can constrain a residual but must never become recovery targets.
    let prefix = columns.len();
    columns.extend(indices.iter().filter_map(|(&atom, &i)| (i == usize::MAX).then_some(atom)));
    columns[prefix..].sort_unstable_by_key(|a| (!assignable(terms, a.term), *a));
    for (i, atom) in columns.iter().enumerate().skip(prefix) {
        indices.insert(*atom, i);
    }
    let closed = unextracted.is_empty() && columns.iter().all(|a| assignable(terms, a.term));
    work.charge(work.stats.rows * columns.len().div_ceil(64))?;
    let mut system = Gf2System::new(columns.len());
    if let Some(base) = base {
        for (row, &rhs) in base.system.matrix.iter().zip(&base.system.rhs) {
            system.add_row(row.widened(columns.len()), rhs);
        }
    }
    for form in forms {
        system.add_equation(form.atoms().iter().map(|a| indices[a]), form.constant);
    }
    let cone = match output {
        Output::Queries => None,
        Output::ClosedModel if !unextracted.is_empty() => None,
        _ => work.for_recovery(&output, |w| mark_boundary(terms, &unextracted, &indices, &mut system, w))?,
    };
    if cone.is_none() {
        // Do not let a partial boundary traversal change pivot order.
        system.boundary.clear();
    }
    let mut factorization = reduce(&system.matrix, Some(&system.rhs), &system.boundary, &mut work, proofs, base)?;
    let recovery = match cone {
        Some(cone) => work.for_recovery(&output, |w| recovery(terms, &columns, &cone, &factorization, w))?,
        None => None,
    }
    .unwrap_or_else(|| Gf2Recovery { arena_id: terms.arena_id(), substitutions: Vec::new() });
    factorization.work = work.stats;
    Ok(Gf2Block { original: roots.to_vec(), unextracted, sources, columns, system, factorization, recovery, closed })
}

#[cfg(test)]
mod tests;
