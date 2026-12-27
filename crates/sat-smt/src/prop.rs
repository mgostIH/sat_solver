//! Bounded word-level propagation search. It can propose a model, never a proof:
//! the caller validates it against the original assertions after model recovery.

use crate::bv::{mask64, narrow};
use crate::domain::Domain;
use crate::fp::{Format, FpOp};
use crate::model::Model;
use crate::solver::scalar;
use crate::term::{FxMap, Sort, Term, Terms};
use crate::word_eval::{Instr, Op, Program};

const MAX_INSTRS: usize = 2048;
const ROM_SCAN: u32 = 256;

pub(crate) struct Probe {
    pub steps: u64,
    /// Static `program.instrs.len()` compiled for this probe run.
    pub program_ops: u64,
    pub model: Option<Model>,
}

pub(crate) fn run(terms: &Terms, roots: &[Term], domains: &FxMap<Term, Domain>, budget: u64) -> Option<Probe> {
    if roots.is_empty() || roots.len() > MAX_INSTRS {
        return None;
    }
    let program = Program::compile_bounded(terms, roots, MAX_INSTRS)?;
    let program_ops = program.instrs.len() as u64;
    let mut bounds = Vec::with_capacity(program.inputs.len());
    let mut inputs = Vec::with_capacity(program.inputs.len());
    // These very small spaces are cheaper to leave to the exhaustive or CDCL paths.
    let mut free_bits = 0u32;
    for &x in &program.inputs {
        let sort = terms.sort(x);
        let w = sort.width();
        let d = if sort == Sort::RoundingMode {
            Domain { hi: 4, ..Domain::top(w) }
        } else {
            domains.get(&x).copied().unwrap_or_else(|| Domain::top(w))
        };
        let lo = d.min_member(w)?;
        free_bits = free_bits.saturating_add((mask64(w) & !(d.ones | d.zeros)).count_ones());
        inputs.push(lo);
        bounds.push(d);
    }
    if free_bits <= 8 {
        return None;
    }
    let mut search = Search::new(program, bounds, inputs);
    let mut steps = 0;
    loop {
        let start = (search.rng.next() % search.program.checks.len() as u64) as usize;
        let (first, last) = search.program.checks.split_at(start);
        let Some(&(_, root)) = last.iter().chain(first).find(|&&(_, r)| search.regs[r as usize] == 0) else {
            let mut model = Model::default();
            for (&x, &v) in search.program.inputs.iter().zip(&search.inputs) {
                model.vars.insert(x, scalar(terms.sort(x), v));
            }
            // Some domain variables no longer occur in the prepared DAG.
            for (&x, d) in domains {
                if let std::collections::hash_map::Entry::Vacant(slot) = model.vars.entry(x) {
                    slot.insert(scalar(terms.sort(x), d.min_member(terms.width(x))?));
                }
            }
            return Some(Probe { steps, program_ops, model: Some(model) });
        };
        if steps == budget || !search.changes[root as usize] {
            return Some(Probe { steps, program_ops, model: None });
        }
        steps += 1;
        // A periodic perturbation breaks propagation cycles on shared inputs. It
        // changes at most one input, just like a propagated move.
        if steps % 16 == 0 {
            search.perturb();
        } else {
            search.propagate(root as usize);
        }
    }
}

/// xorshift64* with a fixed, nonzero seed (no process-global state).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
}

struct Search {
    program: Program,
    bounds: Vec<Domain>,
    inputs: Vec<u64>,
    regs: Vec<u64>,
    /// Whether a register depends on at least one changeable input.
    changes: Vec<bool>,
    /// Registers whose values changed in the current forward pass.
    dirty: Vec<bool>,
    rng: Rng,
}

/// Operand registers, in operand order (not a set: a register may occur twice).
fn operands(program: &Program, i: Instr) -> ([usize; 3], usize) {
    let len = match i.op {
        Op::Const(_) | Op::Input(_) => 0,
        Op::Not | Op::BvNot | Op::BvNeg | Op::Extract { .. } | Op::SignExt { .. } | Op::RomRead { .. } => 1,
        Op::Ite => 3,
        Op::Fp { signature, .. } => program.signatures[signature as usize].1.len(),
        _ => 2,
    };
    ([i.a as usize, i.b as usize, i.c as usize], len)
}

impl Search {
    fn new(program: Program, bounds: Vec<Domain>, inputs: Vec<u64>) -> Self {
        let n = program.instrs.len();
        let mut regs = vec![0; n];
        let mut changes = vec![false; n];
        for (r, &i) in program.instrs.iter().enumerate() {
            regs[r] = program.step(&i, &inputs, &regs);
            let (args, len) = operands(&program, i);
            changes[r] = match i.op {
                Op::Input(x) => bounds[x as usize].value().is_none(),
                _ => args[..len].iter().any(|&a| changes[a]),
            };
        }
        Self { program, bounds, inputs, regs, changes, dirty: vec![false; n], rng: Rng(0xd1b5_4a32_d192_ed03) }
    }

    fn assign(&mut self, r: usize, slot: usize, value: u64) {
        if self.inputs[slot] == value {
            return;
        }
        self.inputs[slot] = value;
        self.regs[r] = value;
        self.dirty.fill(false);
        self.dirty[r] = true;
        // The instruction order is topological. A node outside the changed cone
        // is not evaluated, and propagation stops on edges whose value is unchanged.
        for (r, &i) in self.program.instrs.iter().enumerate().skip(r + 1) {
            let (args, len) = operands(&self.program, i);
            if args[..len].iter().any(|&a| self.dirty[a]) {
                let value = self.program.step(&i, &self.inputs, &self.regs);
                self.dirty[r] = self.regs[r] != value;
                self.regs[r] = value;
            }
        }
    }

    fn choice(&self, r: usize, seed: u64) -> Choice {
        let i = self.program.instrs[r];
        let w = i.out;
        let domain = match i.op {
            Op::Input(slot) => self.bounds[slot as usize],
            _ => Domain::top(w),
        };
        Choice { w, domain, old: self.regs[r], seed }
    }

    fn perturb(&mut self) {
        let seed = self.rng.next();
        let start = (seed % self.regs.len() as u64) as usize;
        for r in (start..self.regs.len()).chain(0..start) {
            if let Op::Input(slot) = self.program.instrs[r].op
                && self.changes[r]
            {
                let c = self.choice(r, self.rng.0);
                if let Some(v) = c.random() {
                    self.assign(r, slot as usize, v);
                    return;
                }
            }
        }
    }

    fn propagate(&mut self, mut r: usize) {
        let mut target = 1;
        loop {
            let i = self.program.instrs[r];
            if let Op::Input(slot) = i.op {
                self.assign(r, slot as usize, target);
                return;
            }
            let seed = self.rng.next();
            let (args, len) = operands(&self.program, i);
            if len == 0 {
                return;
            }
            // If changing one side can reach the target and changing another cannot,
            // the former is essential. Try inverses first; randomize ties (and the
            // order of consistent moves). A consistent value need not fix this node
            // on its own, but should enable a later move on a sibling.
            let start = (seed % len as u64) as usize;
            let mut selected = None;
            for exact in [true, false] {
                for j in (start..len).chain(0..start) {
                    let a = args[j];
                    if !self.changes[a] {
                        continue;
                    }
                    let c = self.choice(a, seed);
                    let value = if exact { self.inverse(i, j, target, c) } else { self.consistent(i, j, target, c) };
                    if let Some(value) = value {
                        selected = Some((a, value));
                        break;
                    }
                }
                if selected.is_some() {
                    break;
                }
            }
            let Some((a, value)) = selected else { return };
            (r, target) = (a, value);
        }
    }

    fn inverse(&mut self, i: Instr, j: usize, t: u64, c: Choice) -> Option<u64> {
        let a = self.regs[i.a as usize];
        let b = self.regs[i.b as usize];
        let other = if j == 0 { b } else { a };
        let m = mask64(c.w);
        match i.op {
            Op::Not => c.value(t ^ 1),
            Op::And | Op::BvAnd => (t & !other == 0).then(|| c.bits(other, t)).flatten(),
            Op::Or | Op::BvOr => (t & other == other).then(|| c.bits(!other & m, t & !other)).flatten(),
            Op::Xor | Op::BvXor => c.value(t ^ other),
            Op::Ite => match j {
                0 if self.regs[if a == 0 { i.b } else { i.c } as usize] == t => c.value(a ^ 1),
                1 if a == 1 => c.value(t),
                2 if a == 0 => c.value(t),
                _ => None,
            },
            Op::Eq if t == 1 => c.value(other),
            Op::Eq => c
                .range(0, other.saturating_sub(1))
                .filter(|&v| v != other)
                .or_else(|| c.range(other.saturating_add(1), m).filter(|&v| v != other)),
            Op::BvNot => c.value(!t & m),
            Op::BvNeg => c.value(t.wrapping_neg() & m),
            Op::BvAdd => c.value(t.wrapping_sub(other) & m),
            Op::BvSub => c.value(if j == 0 { t.wrapping_add(b) } else { a.wrapping_sub(t) } & m),
            Op::BvMul => mul(c, other, t),
            Op::BvUdiv => quotient(c, j, other, t),
            Op::BvUrem => remainder(c, j, other, t),
            Op::BvSdiv => signed_quotient(c, j, other, t),
            Op::BvSrem => signed_remainder(c, j, other, t, false),
            Op::BvSmod => signed_remainder(c, j, other, t, true),
            Op::BvShl | Op::BvLshr | Op::BvAshr | Op::BvRol | Op::BvRor => shift(i.op, c, j, other, t, i.out),
            Op::BvUlt | Op::BvSlt => compare(c, j, other, t != 0, i.op == Op::BvSlt),
            Op::Extract { lo } => c.bits(mask64(i.out) << lo, t << lo),
            Op::Concat { low_width } if j == 0 && b == t & mask64(low_width) => c.value(t >> low_width),
            Op::Concat { low_width } if j == 1 && a == t >> low_width => c.value(t & m),
            Op::Concat { .. } => None,
            Op::SignExt { from } => {
                let v = t & m;
                (narrow::sext(v, from) as u64 & mask64(i.out) == t).then(|| c.value(v)).flatten()
            }
            Op::RomRead { table, bytes, endian, addr_width } => {
                let table = &self.program.tables[table as usize];
                let matches = |v| table.read_u64(v, bytes, endian, addr_width) == t;
                let end = table.base.saturating_add(table.len().saturating_sub(1) as u64).min(m);
                let start = table.base.saturating_sub(u64::from(bytes - 1));
                // For a nonzero result, a read must touch the table. Include the
                // possible wrapped addresses preceding a table near address zero.
                let wrapped = (u64::from(bytes - 1)).saturating_sub(table.base).min(m);
                let mut left = ROM_SCAN;
                for (lo, hi) in
                    [(start, end), (m - wrapped + u64::from(wrapped != 0), if wrapped == 0 { 0 } else { m })]
                {
                    let mut d = Domain { lo: lo.max(c.domain.lo), hi: hi.min(c.domain.hi), ..c.domain };
                    while left != 0 {
                        let Some(v) = d.min_member(c.w) else { break };
                        left -= 1;
                        if v != c.old && matches(v) {
                            return Some(v);
                        }
                        let Some(lo) = v.checked_add(1) else { break };
                        d.lo = lo;
                    }
                }
                if t != 0 {
                    return None;
                }
                [c.range(0, start.saturating_sub(1)), c.range(end.saturating_add(1), m), c.random()]
                    .into_iter()
                    .flatten()
                    .find(|&v| matches(v))
            }
            Op::Fp { .. } | Op::FpEq { .. } => self.fp_inverse(i, j, t, c),
            Op::Const(_) | Op::Input(_) => None,
        }
    }

    fn consistent(&self, i: Instr, j: usize, t: u64, c: Choice) -> Option<u64> {
        let m = mask64(c.w);
        match i.op {
            Op::And | Op::Or => c.value(t),
            Op::BvAnd => c.bits(t, t),
            Op::BvOr => c.bits(!t & m, 0),
            Op::Ite if j == 0 => c.value(c.old ^ 1),
            Op::Ite => c.value(t),
            Op::BvMul if t != 0 => c.bits(1, 1),
            Op::BvMul => c.random(),
            Op::BvUdiv if j == 0 && t == m => c.random(),
            Op::BvUdiv if j == 0 => c.range(t, m),
            Op::BvUdiv if t == m => c.range(0, 1),
            Op::BvUdiv if t == 0 => c.range(1, m),
            Op::BvUdiv => c.range(1, m / t),
            Op::BvUrem if j == 0 => c.range(t, m),
            Op::BvUrem => c.value(0).or_else(|| c.range(t.saturating_add(1), m).filter(|&v| v > t)),
            Op::BvSdiv if j == 0 => c.value(t).or_else(|| c.value(t.wrapping_neg() & m)),
            Op::BvSdiv => c.value(1).or_else(|| c.value(m)),
            Op::BvSrem | Op::BvSmod if j == 0 => c.value(t),
            Op::BvSrem | Op::BvSmod => c.value(0),
            Op::BvShl | Op::BvLshr | Op::BvAshr | Op::BvRol | Op::BvRor if j == 0 => c.value(t),
            Op::BvShl | Op::BvLshr | Op::BvAshr | Op::BvRol | Op::BvRor => c.value(0),
            Op::BvUlt | Op::BvSlt => {
                let sign = if i.op == Op::BvSlt { 1 << (c.w - 1) } else { 0 };
                if t == 0 { c.random() } else { c.value(if j == 0 { sign } else { m ^ sign }) }
            }
            Op::Concat { low_width } => c.value(if j == 0 { t >> low_width } else { t & m }),
            Op::Fp { signature, .. } | Op::FpEq { signature } => {
                let sort = self.program.signatures[signature as usize].1[j];
                if let Sort::Fp(f) = sort {
                    let samples = fp_samples(f);
                    c.value(samples[c.seed as usize % samples.len()]).or_else(|| c.random())
                } else {
                    c.random()
                }
            }
            _ => None,
        }
    }

    fn fp_inverse(&mut self, i: Instr, j: usize, t: u64, c: Choice) -> Option<u64> {
        let (op, signature) = match i.op {
            Op::Fp { op, signature } => (Some(op), signature),
            Op::FpEq { signature } => (None, signature),
            _ => unreachable!(),
        };
        let (sort, sorts) = &self.program.signatures[signature as usize];
        let (args, _) = operands(&self.program, i);
        let x = args[j];
        let other = self.regs[args[usize::from(j == 0)]];
        let f = match (*sort, sorts[j]) {
            (_, Sort::Fp(f)) | (Sort::Fp(f), _) => Some(f),
            _ => None,
        };
        let sign = 1 << (c.w - 1);
        let seed = match op {
            None | Some(FpOp::Eq | FpOp::Lt | FpOp::Leq) => other,
            Some(FpOp::Neg) => t ^ sign,
            Some(FpOp::IsNegative | FpOp::IsPositive) => c.old ^ sign,
            _ => t,
        };
        // Try cheap witnesses for encodings, equality, comparisons and classifications.
        // Arithmetic itself uses soft-float re-evaluation, not hand-written inverses.
        if !matches!(
            op,
            None | Some(
                FpOp::Abs
                    | FpOp::Neg
                    | FpOp::FromIeee
                    | FpOp::Canon
                    | FpOp::Bits
                    | FpOp::RmBits
                    | FpOp::IsNormal
                    | FpOp::IsSubnormal
                    | FpOp::IsZero
                    | FpOp::IsInfinite
                    | FpOp::IsNaN
                    | FpOp::IsNegative
                    | FpOp::IsPositive
                    | FpOp::Eq
                    | FpOp::Lt
                    | FpOp::Leq
            )
        ) {
            return None;
        }
        let samples = f.map(fp_samples);
        [seed, seed ^ sign]
            .into_iter()
            .chain(samples.iter().flatten().map(|&v| v ^ (c.old & sign)))
            .chain(samples.iter().flatten().copied())
            .filter_map(|v| c.value(v))
            .find(|&v| {
                self.regs[x] = v;
                let holds = self.program.step(&i, &self.inputs, &self.regs) == t;
                self.regs[x] = c.old;
                holds
            })
    }
}

fn fp_samples(f: Format) -> [u64; 8] {
    let sign = 1 << (f.width() - 1);
    let inf = f.max_field() << f.frac_bits();
    let one = (f.bias() as u64) << f.frac_bits();
    [0, sign, 1, one, one | sign, inf, inf | sign, inf | (1 << (f.frac_bits() - 1))]
}

/// A local target domain. Preserve unspecified bits when possible, and use
/// interval endpoints when those bits conflict with an input's known domain.
#[derive(Clone, Copy)]
struct Choice {
    w: u32,
    domain: Domain,
    old: u64,
    seed: u64,
}

impl Choice {
    fn value(self, v: u64) -> Option<u64> {
        (v != self.old && v <= mask64(self.w) && self.domain.contains(v)).then_some(v)
    }

    fn range(self, lo: u64, hi: u64) -> Option<u64> {
        self.member(Domain { lo: lo.max(self.domain.lo), hi: hi.min(self.domain.hi), ..self.domain })
    }

    fn bits(self, mask: u64, bits: u64) -> Option<u64> {
        let d = Domain { ones: self.domain.ones | bits, zeros: self.domain.zeros | (mask & !bits), ..self.domain };
        let preferred = (self.old & !mask) | bits;
        if preferred != self.old && d.contains(preferred) { Some(preferred) } else { self.member(d) }
    }

    fn member(self, d: Domain) -> Option<u64> {
        let min = d.min_member(self.w).filter(|&v| v != self.old);
        let max = || d.max_member(self.w).filter(|&v| v != self.old);
        if self.seed & 7 == 0 { max().or(min) } else { min.or_else(max) }
    }

    fn random(self) -> Option<u64> {
        let bits = ((self.seed & mask64(self.w)) | self.domain.ones) & !self.domain.zeros;
        self.value(bits).or_else(|| self.member(self.domain))
    }
}

/// Solve `k*x = t (mod 2^w)`: factor out the powers of two, then invert
/// the odd part by Newton iteration (each round doubles the good low bits).
fn mul(c: Choice, k: u64, t: u64) -> Option<u64> {
    let z = k.trailing_zeros();
    if k == 0 || t & mask64(z) != 0 {
        return None;
    }
    let odd = k >> z;
    let mut inverse = odd;
    for _ in 0..5 {
        inverse = inverse.wrapping_mul(2u64.wrapping_sub(odd.wrapping_mul(inverse)));
    }
    let mask = mask64(c.w - z);
    c.bits(mask, (t >> z).wrapping_mul(inverse) & mask)
}

/// Bounds on the numerator and divisor of a nonzero-divisor unsigned quotient.
fn dividend(d: u64, q: u64, max: u64) -> Option<(u64, u64)> {
    let lo = d.checked_mul(q)?;
    Some((lo, lo.saturating_add(d - 1).min(max)))
}

fn divisor(a: u64, q: u64, max: u64) -> Option<(u64, u64)> {
    if q == 0 {
        Some((a.checked_add(1)?, max))
    } else {
        Some((a.checked_div(q.wrapping_add(1)).unwrap_or(0) + 1, (a / q).min(max)))
    }
}

fn quotient(c: Choice, j: usize, other: u64, t: u64) -> Option<u64> {
    let m = mask64(c.w);
    match j {
        0 if other == 0 => None,
        0 => dividend(other, t, m).and_then(|(lo, hi)| c.range(lo, hi)),
        _ => {
            (t == m).then(|| c.value(0)).flatten().or_else(|| divisor(other, t, m).and_then(|(lo, hi)| c.range(lo, hi)))
        }
    }
}

/// An interval of magnitudes represented as signed bit patterns.
fn signed_range(c: Choice, negative: bool, lo: u64, hi: u64) -> Option<u64> {
    let sign = 1 << (c.w - 1);
    if negative {
        let (lo, hi) = (lo.max(1), hi.min(sign));
        if lo > hi {
            return None;
        }
        c.range(encode_magnitude(hi, true, c.w), encode_magnitude(lo, true, c.w))
    } else {
        c.range(lo, hi.min(sign - 1))
    }
}

fn encode_magnitude(magnitude: u64, negative: bool, w: u32) -> u64 {
    if negative { magnitude.wrapping_neg() & mask64(w) } else { magnitude }
}

fn signed_quotient(c: Choice, j: usize, other: u64, t: u64) -> Option<u64> {
    let m = mask64(c.w);
    let x = narrow::sext(other, c.w);
    if j == 0 && other == 0 {
        return ((t == 1).then(|| signed_range(c, true, 1, m)).flatten())
            .or_else(|| (t == m).then(|| signed_range(c, false, 0, m)).flatten());
    }
    if j == 1
        && narrow::sdiv(other, 0, c.w) == t
        && let Some(v) = c.value(0)
    {
        return Some(v);
    }
    let q = narrow::sext(t, c.w);
    let (a, qmag) = (x.unsigned_abs(), q.unsigned_abs());
    let (lo, hi) = if j == 0 { dividend(a, qmag, m)? } else { divisor(a, qmag, m)? };
    let negative = (x < 0) != (q < 0);
    signed_range(c, negative, lo, hi).or_else(|| {
        // Zero has either quotient sign. INT_MIN can also be the modular encoding
        // of the positive overflow quotient INT_MIN / -1.
        (q == 0 || qmag == 1 << (c.w - 1)).then(|| signed_range(c, !negative, lo, hi)).flatten()
    })
}

/// Search the end points and a bounded prefix of an arithmetic progression within
/// the operand domain. The modular progression is in *magnitude* order for signed rem.
fn progression(c: Choice, negative: bool, first: u64, step: u64, max: u64) -> Option<u64> {
    if first > max {
        return None;
    }
    let (lo, hi) = if negative {
        let lo = c.domain.lo.max(1 << (c.w - 1));
        let hi = c.domain.hi.min(mask64(c.w));
        if lo > hi {
            return None;
        }
        (encode_magnitude(hi, true, c.w), encode_magnitude(lo, true, c.w).min(max))
    } else {
        (c.domain.lo, c.domain.hi.min(max))
    };
    let k = lo.saturating_sub(first).div_ceil(step);
    let value = |k: u64| {
        let mag = first.checked_add(k.checked_mul(step)?)?;
        (mag <= hi && (!negative || mag != 0)).then(|| c.value(encode_magnitude(mag, negative, c.w))).flatten()
    };
    if hi < first {
        return None;
    }
    let old_mag = if negative { encode_magnitude(c.old, true, c.w) } else { c.old };
    // Keep the previous quotient when repairing a remainder, if possible:
    // a separate root may already constrain that quotient.
    let near = old_mag / step;
    value(near).or_else(|| (0..8).find_map(|i| k.checked_add(i).and_then(value)).or_else(|| value((hi - first) / step)))
}

/// For `a % d = t` and `a != t`, `d` divides `a - t` and must exceed `t`.
/// Try small quotients without attempting to factor an arbitrary 64-bit integer.
fn rem_divisor(diff: u64, t: u64, mut accept: impl FnMut(u64, u64) -> Option<u64>) -> Option<u64> {
    if diff == 0 {
        return t.checked_add(1).and_then(|lo| accept(lo, u64::MAX));
    }
    (1..=16).find_map(|q| {
        let d = diff / q;
        (d > t && diff.is_multiple_of(q)).then(|| accept(d, d)).flatten()
    })
}

fn remainder(c: Choice, j: usize, other: u64, t: u64) -> Option<u64> {
    match j {
        0 if other == 0 => c.value(t),
        0 if t < other => progression(c, false, t, other, mask64(c.w)),
        0 => None,
        _ => (other == t)
            .then(|| c.value(0))
            .flatten()
            .or_else(|| rem_divisor(other.checked_sub(t)?, t, |lo, hi| c.range(lo, hi))),
    }
}

fn signed_remainder(c: Choice, j: usize, other: u64, t: u64, modulo: bool) -> Option<u64> {
    let x = narrow::sext(other, c.w);
    let signed_t = narrow::sext(t, c.w);
    let (a, r) = (x.unsigned_abs(), signed_t.unsigned_abs());
    let limit = 1 << (c.w - 1);
    if j == 0 {
        if a == 0 {
            return c.value(t);
        }
        if r >= a || (modulo && t != 0 && (x < 0) != (signed_t < 0)) {
            return None;
        }
        return [false, true].into_iter().find_map(|negative| {
            let first = if t == 0 || negative == (signed_t < 0) {
                r
            } else if modulo {
                a - r
            } else {
                return None;
            };
            progression(c, negative, first, a, limit - u64::from(!negative))
        });
    }
    if other == t
        && let Some(v) = c.value(0)
    {
        return Some(v);
    }
    [false, true].into_iter().find_map(|negative| {
        let diff = if t == 0 || (x < 0) == (signed_t < 0) {
            a.checked_sub(r)?
        } else if modulo {
            a.checked_add(r)?
        } else {
            return None;
        };
        if modulo && t != 0 && negative != (signed_t < 0) {
            return None;
        }
        rem_divisor(diff, r, |lo, hi| signed_range(c, negative, lo, hi))
    })
}

/// The operand `j` of a shift or rotation of a `width`-bit value giving `t`: the
/// value (`j == 0`, `width` bits) or the amount (`j == 1`, which may be narrower or
/// wider than the value for rotations).
fn shift(op: Op, c: Choice, j: usize, other: u64, t: u64, width: u32) -> Option<u64> {
    let eval = match op {
        Op::BvShl => narrow::shl,
        Op::BvLshr => narrow::lshr,
        Op::BvAshr => narrow::ashr,
        Op::BvRol => narrow::rotl,
        Op::BvRor => narrow::rotr,
        _ => unreachable!(),
    };
    if j == 1 {
        let w = u64::from(width);
        if matches!(op, Op::BvRol | Op::BvRor) {
            return (0..w)
                .filter(|&k| eval(other, k, width) == t)
                .find_map(|k| progression(c, false, k, w, mask64(c.w)));
        }
        return (0..w)
            .find_map(|k| c.value(k).filter(|&k| eval(other, k, width) == t))
            .or_else(|| (eval(other, w, width) == t).then(|| c.range(w, mask64(c.w))).flatten());
    }
    let m = mask64(c.w);
    match op {
        Op::BvRol => c.value(narrow::rotr(t, other, c.w)),
        Op::BvRor => c.value(narrow::rotl(t, other, c.w)),
        Op::BvShl if other < u64::from(c.w) => {
            let bits = t >> other;
            (eval(bits, other, c.w) == t).then(|| c.bits(m >> other, bits)).flatten()
        }
        Op::BvLshr | Op::BvAshr => {
            let k = other.min(u64::from(c.w) - 1);
            let bits = (t << k) & m;
            (eval(bits, other, c.w) == t).then(|| c.bits((m << k) & m, bits)).flatten()
        }
        _ => None,
    }
}

fn compare(c: Choice, j: usize, other: u64, target: bool, signed: bool) -> Option<u64> {
    let m = mask64(c.w);
    let sign = if signed { 1 << (c.w - 1) } else { 0 };
    let pivot = other ^ sign;
    let (lo, hi) = match (j, target) {
        (0, true) => (0, pivot.checked_sub(1)?),
        (0, false) => (pivot, m),
        (_, true) => (pivot.checked_add(1)?, m),
        (_, false) => (0, pivot),
    };
    if sign == 0 || hi < sign || lo >= sign {
        c.range(lo ^ sign, hi ^ sign)
    } else {
        c.range(lo ^ sign, m).or_else(|| c.range(0, hi ^ sign))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_inverses_hit_the_local_target() {
        type Eval = fn(u64, u64, u32) -> u64;
        type Invert = fn(Choice, usize, u64, u64) -> Option<u64>;
        let ops: [(Eval, Invert); 11] = [
            (|a, b, w| a.wrapping_mul(b) & mask64(w), |c, _, k, t| mul(c, k, t)),
            (narrow::udiv, quotient),
            (|a, b, _| narrow::urem(a, b), remainder),
            (narrow::sdiv, signed_quotient),
            (narrow::srem, |c, j, k, t| signed_remainder(c, j, k, t, false)),
            (narrow::smod, |c, j, k, t| signed_remainder(c, j, k, t, true)),
            (narrow::shl, |c, j, k, t| shift(Op::BvShl, c, j, k, t, c.w)),
            (narrow::lshr, |c, j, k, t| shift(Op::BvLshr, c, j, k, t, c.w)),
            (narrow::ashr, |c, j, k, t| shift(Op::BvAshr, c, j, k, t, c.w)),
            (narrow::rotl, |c, j, k, t| shift(Op::BvRol, c, j, k, t, c.w)),
            (narrow::rotr, |c, j, k, t| shift(Op::BvRor, c, j, k, t, c.w)),
        ];
        for w in 1..=4 {
            let m = mask64(w);
            for (op, (eval, invert)) in ops.iter().enumerate() {
                for other in 0..=m {
                    for target in 0..=m {
                        for old in [0, m / 2, m] {
                            let c = Choice { w, domain: Domain::top(w), old, seed: 1 };
                            for j in 0..2 {
                                let f = |v| if j == 0 { eval(v, other, w) } else { eval(other, v, w) };
                                if f(old) == target {
                                    continue;
                                }
                                if let Some(v) = invert(c, j, other, target) {
                                    assert_ne!(v, old);
                                    assert_eq!(
                                        f(v),
                                        target,
                                        "op {op}, width {w}, operand {j}, fixed {other}, picked {v}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn rotation_amounts_invert_modulo_the_rotated_width() {
        // An 8-bit value rotated by a 9-bit amount: the period is 8, not 512.
        let c = Choice { w: 9, domain: Domain::top(9), old: 0, seed: 1 };
        for (op, eval) in [(Op::BvRol, narrow::rotl as fn(u64, u64, u32) -> u64), (Op::BvRor, narrow::rotr)] {
            for target in [1u64, 2, 0x40] {
                let k = shift(op, c, 1, 0x80, target, 8).expect("an amount exists");
                assert!(k <= mask64(9));
                assert_eq!(eval(0x80, k % 8, 8), target, "{op:?} by {k}");
            }
        }
    }
}
