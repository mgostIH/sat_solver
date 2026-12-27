//! Exact linear systems over `Z/(2^w)`. The reduction logs elementary operations,
//! not a dense pair of change-of-basis matrices. In particular no row is ever
//! divided by a nonunit. [`solve_assertions`] is a read-only, scope-local client.

use crate::affine::trailing_zeros;
use crate::linear_bridge::Meter;
use crate::{BvVal, MAX_WIDTH};

mod extract;
pub(crate) use extract::solve_linked;
pub use extract::{ModBlock, ModGroup, solve_assertions};

/// Aggregate caps over all width groups in one call. Limbs count the original
/// and working matrices, sparse coefficients, logs and vector scratch; metadata
/// and term traversal are separately bounded by dimensions, ops and visits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModOptions {
    pub max_rows: usize,
    pub max_cols: usize,
    pub max_width: u32,
    pub max_row_ops: usize,
    pub max_col_ops: usize,
    pub max_limb_work: usize,
    pub max_limbs: usize,
    pub max_visits: usize,
}

impl Default for ModOptions {
    fn default() -> Self {
        Self {
            max_rows: 512,
            max_cols: 512,
            max_width: MAX_WIDTH,
            max_row_ops: 1 << 17,
            max_col_ops: 1 << 17,
            max_limb_work: 1 << 26,
            max_limbs: 1 << 20,
            max_visits: 1 << 18,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModWorkStats {
    pub rows: usize,
    pub cols: usize,
    pub widest: u32,
    pub row_ops: usize,
    pub col_ops: usize,
    pub limb_work: usize,
    pub limbs: usize,
    pub visits: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModLimit {
    InvalidShape,
    Rows,
    Columns,
    Width,
    RowOps,
    ColOps,
    LimbWork,
    Limbs,
    Visits,
    Verification,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModFallback {
    pub reason: ModLimit,
    pub work: ModWorkStats,
}

struct Work<'a> {
    meter: &'a Meter<'a>,
    options: ModOptions,
    stats: ModWorkStats,
}

impl<'a> Work<'a> {
    fn new(options: ModOptions, meter: &'a Meter) -> Self {
        Self { meter, options, stats: ModWorkStats::default() }
    }

    fn fail(&self, reason: ModLimit) -> ModFallback {
        ModFallback { reason, work: self.stats }
    }

    fn dimensions(&mut self, w: u32, rows: usize, cols: usize) -> Result<(), ModFallback> {
        self.stats.widest = self.stats.widest.max(w);
        self.stats.rows = self.stats.rows.saturating_add(rows);
        self.stats.cols = self.stats.cols.saturating_add(cols);
        if !(1..=MAX_WIDTH).contains(&w) {
            return Err(self.fail(ModLimit::InvalidShape));
        }
        if w > self.options.max_width {
            return Err(self.fail(ModLimit::Width));
        }
        if self.stats.rows > self.options.max_rows {
            return Err(self.fail(ModLimit::Rows));
        }
        if self.stats.cols > self.options.max_cols {
            return Err(self.fail(ModLimit::Columns));
        }
        Ok(())
    }

    fn visit(&mut self, n: usize) -> Result<(), ModFallback> {
        self.stats.visits = self.stats.visits.saturating_add(n);
        if self.stats.visits > self.options.max_visits || !self.meter.charge(n) {
            return Err(self.fail(ModLimit::Visits));
        }
        Ok(())
    }

    fn store(&mut self, w: u32, cells: usize) -> Result<(), ModFallback> {
        let n = cells.saturating_mul(limbs(w));
        self.stats.limbs = self.stats.limbs.saturating_add(n);
        if self.stats.limbs > self.options.max_limbs || self.stats.limbs == usize::MAX || !self.meter.charge(n) {
            return Err(self.fail(ModLimit::Limbs));
        }
        Ok(())
    }

    fn storage(&mut self, w: u32, rows: usize, cols: usize) -> Result<(), ModFallback> {
        let matrix = rows.saturating_mul(cols).saturating_mul(2);
        let vectors = rows.saturating_add(cols).saturating_mul(4);
        self.store(w, matrix.saturating_add(vectors).saturating_add(12))
    }

    fn charge(&mut self, units: usize) -> Result<(), ModFallback> {
        self.stats.limb_work = self.stats.limb_work.saturating_add(units);
        if self.stats.limb_work > self.options.max_limb_work
            || self.stats.limb_work == usize::MAX
            || !self.meter.charge(units)
        {
            return Err(self.fail(ModLimit::LimbWork));
        }
        Ok(())
    }

    // One multiply-accumulate including linear scans and shift/subtract work.
    fn arithmetic(&mut self, w: u32, count: usize) -> Result<(), ModFallback> {
        let l = limbs(w);
        self.charge(count.saturating_mul(l * (l + 6)))
    }

    fn row(&mut self, w: u32) -> Result<(), ModFallback> {
        self.stats.row_ops += 1;
        if self.stats.row_ops > self.options.max_row_ops {
            return Err(self.fail(ModLimit::RowOps));
        }
        self.store(w, 1)
    }

    fn column(&mut self, w: u32) -> Result<(), ModFallback> {
        self.stats.col_ops += 1;
        if self.stats.col_ops > self.options.max_col_ops {
            return Err(self.fail(ModLimit::ColOps));
        }
        self.store(w, 1)
    }
}

fn limbs(w: u32) -> usize {
    (w as usize).div_ceil(64)
}

/// One chronological elementary operation, on either rows or columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModOp {
    Swap(usize, usize),
    Scale {
        index: usize,
        unit: BvVal,
    },
    /// `target -= factor * source`.
    Sub {
        target: usize,
        source: usize,
        factor: BvVal,
    },
}

impl ModOp {
    /// Apply a column operation to a row vector, or a row operation to a column.
    fn direct(&self, v: &mut [BvVal]) {
        match self {
            Self::Swap(a, b) => v.swap(*a, *b),
            Self::Scale { index, unit } => v[*index] = v[*index].mul(unit),
            Self::Sub { target, source, factor } => v[*target] = v[*target].sub(&factor.mul(&v[*source])),
        }
    }

    /// Apply `V` to y, or a row vector to `U`. Both traverse the corresponding
    /// chronological log backwards, with source and target interchanged.
    fn dual(ops: &[Self], v: &mut [BvVal]) {
        for op in ops.iter().rev() {
            if let Self::Sub { target, source, factor } = op {
                v[*source] = v[*source].sub(&factor.mul(&v[*target]));
            } else {
                op.direct(v);
            }
        }
    }
}

/// `lambda` is an unscaled row of U in input row order. `valuation == w`
/// denotes a zero row. The verifier needs neither the logs nor the diagonal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModContradiction {
    pub lambda: Vec<BvVal>,
    pub valuation: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModStatus {
    Consistent { particular: Vec<BvVal> },
    Inconsistent { witness: ModContradiction },
}

/// `D = U A V`, `reduced_rhs = U b`, `x = V y`. A diagonal entry is
/// represented by its exponent; omitted rows/columns are zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModFactorization {
    width: u32,
    cols: usize,
    diagonal: Vec<u32>,
    reduced_rhs: Vec<BvVal>,
    row_ops: Vec<ModOp>,
    col_ops: Vec<ModOp>,
    pub status: ModStatus,
    /// Cumulative through this width group for a scoped solve.
    pub work: ModWorkStats,
}

impl ModFactorization {
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn diagonal(&self) -> &[u32] {
        &self.diagonal
    }

    pub fn reduced_rhs(&self) -> &[BvVal] {
        &self.reduced_rhs
    }

    pub fn row_ops(&self) -> &[ModOp] {
        &self.row_ops
    }

    pub fn col_ops(&self) -> &[ModOp] {
        &self.col_ops
    }

    /// Number of independent high bits of each y coordinate. For a consistent
    /// system the solution count is exactly two to the sum of these counts.
    pub fn free_bits(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.cols).map(|i| self.diagonal.get(i).copied().unwrap_or(self.width))
    }

    /// One w-bit parameter per column, using only its low `free_bits()[i]`
    /// bits. Reject out-of-range parameters rather than aliasing two points.
    pub fn solution(&self, parameters: &[BvVal]) -> Option<Vec<BvVal>> {
        if !matches!(self.status, ModStatus::Consistent { .. }) || parameters.len() != self.cols {
            return None;
        }
        let mut y = Vec::with_capacity(self.cols);
        for (i, (h, t)) in parameters.iter().zip(self.free_bits()).enumerate() {
            if h.width() != self.width || !h.lshr_const(t).is_zero() {
                return None;
            }
            y.push(if t == self.width {
                h.clone()
            } else {
                self.reduced_rhs[i].lshr_const(t).or(&h.shl_const(self.width - t))
            });
        }
        ModOp::dual(&self.col_ops, &mut y);
        Some(y)
    }
}

/// Explicit dimensions also support a zero-row system with free variables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModSystem {
    width: u32,
    cols: usize,
    matrix: Vec<Vec<BvVal>>,
    rhs: Vec<BvVal>,
}

impl ModSystem {
    pub fn new(width: u32, cols: usize) -> Self {
        Self { width, cols, matrix: Vec::new(), rhs: Vec::new() }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn columns(&self) -> usize {
        self.cols
    }

    pub fn matrix(&self) -> &[Vec<BvVal>] {
        &self.matrix
    }

    pub fn rhs(&self) -> &[BvVal] {
        &self.rhs
    }

    pub fn add_row(&mut self, row: Vec<BvVal>, rhs: BvVal) {
        assert_eq!(row.len(), self.cols);
        assert_eq!(rhs.width(), self.width);
        assert!(row.iter().all(|a| a.width() == self.width));
        self.matrix.push(row);
        self.rhs.push(rhs);
    }

    pub fn solve(&self, options: ModOptions) -> Result<ModFactorization, ModFallback> {
        let meter = Meter::default();
        let mut work = Work::new(options, &meter);
        work.dimensions(self.width, self.matrix.len(), self.cols)?;
        work.storage(self.width, self.matrix.len(), self.cols)?;
        reduce(self.width, self.cols, &self.matrix, &self.rhs, &mut work, None)
    }

    pub fn verify_solution(&self, x: &[BvVal]) -> bool {
        x.len() == self.cols
            && x.iter().all(|v| v.width() == self.width)
            && verify_mod_solution(&self.matrix, &self.rhs, x)
    }

    pub fn verify_contradiction(&self, witness: &ModContradiction) -> bool {
        verify_mod_contradiction(&self.matrix, &self.rhs, witness)
    }
}

fn valid(matrix: &[Vec<BvVal>], rhs: &[BvVal], w: u32, cols: usize) -> bool {
    matrix.len() == rhs.len()
        && rhs.iter().all(|b| b.width() == w)
        && matrix.iter().all(|row| row.len() == cols && row.iter().all(|v| v.width() == w))
}

fn dot<'a>(w: u32, a: impl Iterator<Item = &'a BvVal>, b: &[BvVal]) -> BvVal {
    a.zip(b).fold(BvVal::zero(w), |acc, (u, v)| if u.is_zero() || v.is_zero() { acc } else { acc.add(&u.mul(v)) })
}

/// Check the unreduced equations, including dimensions and all operand widths.
pub fn verify_mod_solution(matrix: &[Vec<BvVal>], rhs: &[BvVal], x: &[BvVal]) -> bool {
    let w = rhs.first().or(x.first()).map_or(1, BvVal::width);
    valid(matrix, rhs, w, x.len())
        && x.iter().all(|v| v.width() == w)
        && matrix.iter().zip(rhs).all(|(row, b)| dot(w, row.iter(), x) == *b)
}

/// Independently check `2^(w-t) lambda^T A = 0`, `2^(w-t) lambda^T b != 0`.
/// Equivalently all coefficient sums are divisible by `2^t` but the RHS is not.
pub fn verify_mod_contradiction(matrix: &[Vec<BvVal>], rhs: &[BvVal], witness: &ModContradiction) -> bool {
    let Some(b) = rhs.first() else { return false };
    let w = b.width();
    let cols = matrix.first().map_or(0, Vec::len);
    let t = witness.valuation;
    let lambda = &witness.lambda;
    (1..=w).contains(&t)
        && valid(matrix, rhs, w, cols)
        && lambda.len() == rhs.len()
        && lambda.iter().all(|v| v.width() == w)
        && trailing_zeros(&dot(w, rhs.iter(), lambda)) < t
        && (0..cols).all(|j| trailing_zeros(&dot(w, matrix.iter().map(|r| &r[j]), lambda)) >= t)
}

/// Factor a dense matrix. An empty input denotes a 0-by-0 system over Z/2;
/// use [`ModSystem::new`] to specify a different empty shape.
pub fn solve_mod(matrix: &[Vec<BvVal>], rhs: &[BvVal], options: ModOptions) -> Result<ModFactorization, ModFallback> {
    let w = rhs.first().map_or(1, BvVal::width);
    let cols = matrix.first().map_or(0, Vec::len);
    let meter = Meter::default();
    let mut work = Work::new(options, &meter);
    work.dimensions(w, matrix.len(), cols)?;
    if !valid(matrix, rhs, w, cols) {
        return Err(work.fail(ModLimit::InvalidShape));
    }
    work.storage(w, matrix.len(), cols)?;
    reduce(w, cols, matrix, rhs, &mut work, None)
}

// 1 - u*x' = (1 - u*x)^2. Start correct mod 2; all products use the
// original width, including the last step when w is not a power of two.
fn inverse(u: &BvVal, work: &mut Work) -> Result<BvVal, ModFallback> {
    debug_assert!(u.bit(0));
    let w = u.width();
    let mut x = BvVal::from_u64(1, w);
    let two = BvVal::from_u64(2, w);
    let mut precision = 1;
    while precision < w {
        work.arithmetic(w, 2)?;
        x = x.mul(&two.sub(&u.mul(&x)));
        precision *= 2;
    }
    Ok(x)
}

fn pivot(a: &[Vec<BvVal>], k: usize, w: u32, work: &mut Work) -> Result<Option<(usize, usize, u32)>, ModFallback> {
    let mut best = None;
    let mut min = w;
    for (i, row) in a.iter().enumerate().skip(k) {
        for (j, v) in row.iter().enumerate().skip(k) {
            work.charge(limbs(w))?;
            let t = trailing_zeros(v);
            if t < min {
                best = Some((i, j, t));
                if t == 0 {
                    return Ok(best);
                }
                min = t;
            }
        }
    }
    Ok(best)
}

fn reduce(
    w: u32,
    cols: usize,
    matrix: &[Vec<BvVal>],
    rhs: &[BvVal],
    work: &mut Work,
    base: Option<&ModFactorization>,
) -> Result<ModFactorization, ModFallback> {
    let rows = matrix.len();
    work.charge((rows * (cols + 1) + cols) * limbs(w))?;
    let mut a = Vec::with_capacity(rows);
    let mut d = Vec::with_capacity(rows);
    let mut row_ops = Vec::new();
    let mut col_ops = Vec::new();
    if let Some(base) = base {
        // Start from [D 0; delta*V] and [U*b; delta_rhs]. New columns
        // follow the base columns. Re-pivot from zero: a delta can have
        // lower valuation than any old pivot. Keeping U,V as log prefixes
        // makes all witnesses and prefix checks refer to the raw equations.
        work.store(w, base.row_ops.len() + base.col_ops.len())?;
        work.arithmetic(w, (rows - base.reduced_rhs.len()).saturating_mul(base.col_ops.len()))?;
        row_ops.extend_from_slice(&base.row_ops);
        col_ops.extend_from_slice(&base.col_ops);
        d.extend_from_slice(&base.reduced_rhs);
        for i in 0..d.len() {
            let mut row = vec![BvVal::zero(w); cols];
            if let Some(&t) = base.diagonal.get(i) {
                row[i].set_bit(t, true);
            }
            a.push(row);
        }
    }
    for row in &matrix[a.len()..] {
        let mut row = row.clone();
        for op in &col_ops {
            op.direct(&mut row);
        }
        a.push(row);
    }
    d.extend_from_slice(&rhs[d.len()..]);
    let mut diagonal = Vec::new();
    for k in 0..rows.min(cols) {
        let Some((i, j, t)) = pivot(&a, k, w, work)? else { break };
        if i != k {
            work.row(w)?;
            a.swap(i, k);
            d.swap(i, k);
            row_ops.push(ModOp::Swap(i, k));
        }
        if j != k {
            work.column(w)?;
            work.charge(rows - k)?;
            for row in &mut a[k..] {
                row.swap(j, k);
            }
            col_ops.push(ModOp::Swap(j, k));
        }
        let odd = a[k][k].lshr_const(t);
        if !odd.is_one() {
            work.row(w)?;
            let unit = inverse(&odd, work)?;
            work.arithmetic(w, cols - k + 1)?;
            for v in &mut a[k][k..] {
                *v = v.mul(&unit);
            }
            d[k] = d[k].mul(&unit);
            row_ops.push(ModOp::Scale { index: k, unit });
        }
        // Every remaining coefficient is a multiple of 2^t by minimality.
        // Right shifts compute elimination multipliers, never row divisions.
        let (head, tail) = a.split_at_mut(k + 1);
        let p = &mut head[k];
        work.charge((cols - k + rows - k) * limbs(w))?;
        for (i, row) in (k + 1..).zip(tail) {
            if row[k].is_zero() {
                continue;
            }
            work.row(w)?;
            work.arithmetic(w, cols - k + 1)?;
            let factor = row[k].lshr_const(t);
            for (dst, src) in row[k..].iter_mut().zip(&p[k..]) {
                if !src.is_zero() {
                    *dst = dst.sub(&factor.mul(src));
                }
            }
            d[i] = d[i].sub(&factor.mul(&d[k]));
            row_ops.push(ModOp::Sub { target: i, source: k, factor });
        }
        // Column k is now zero everywhere else: clearing this row changes
        // only the pivot row. Record even these single-cell column operations.
        for (j, v) in p.iter_mut().enumerate().skip(k + 1) {
            if !v.is_zero() {
                work.column(w)?;
                let factor = v.lshr_const(t);
                *v = BvVal::zero(w);
                col_ops.push(ModOp::Sub { target: j, source: k, factor });
            }
        }
        diagonal.push(t);
    }
    let exponent = |i: usize| diagonal.get(i).copied().unwrap_or(w);
    work.arithmetic(w, rows * (cols + 1) + rows + cols)?;
    let status = if let Some(i) = (0..rows).find(|&i| trailing_zeros(&d[i]) < exponent(i)) {
        work.arithmetic(w, row_ops.len())?;
        let mut lambda = vec![BvVal::zero(w); rows];
        lambda[i].set_bit(0, true);
        ModOp::dual(&row_ops, &mut lambda);
        let witness = ModContradiction { lambda, valuation: exponent(i) };
        if !verify_mod_contradiction(matrix, rhs, &witness) {
            return Err(work.fail(ModLimit::Verification));
        }
        ModStatus::Inconsistent { witness }
    } else {
        work.arithmetic(w, col_ops.len())?;
        let mut particular = vec![BvVal::zero(w); cols];
        for (i, &t) in diagonal.iter().enumerate() {
            particular[i] = d[i].lshr_const(t);
        }
        ModOp::dual(&col_ops, &mut particular);
        if !verify_mod_solution(matrix, rhs, &particular) {
            return Err(work.fail(ModLimit::Verification));
        }
        ModStatus::Consistent { particular }
    };
    Ok(ModFactorization { width: w, cols, diagonal, reduced_rhs: d, row_ops, col_ops, status, work: work.stats })
}

#[cfg(test)]
mod tests;
