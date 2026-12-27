//! Bit-blasting of Bool and bit-vector terms into CNF.
//!
//! Every gate is one of AND (three clauses), XOR (four) or ITE (four), the clause shapes
//! that `sat-cdcl`'s congruence closure, cut sweeping and SAT sweeping extract as gates.
//! Gates are structurally hashed after normalisation (constants folded, negations pushed
//! to the output), so equal subcircuits share variables.
//!
//! Terms that the theories handle lazily (array reads, function applications, large ROM
//! reads, array equalities) get fresh variables and are recorded for the refinement loop.

use crate::bv::BvVal;
use crate::rom::Endian;
use crate::term::{FxMap, Kind, Sort, Term, Terms};
use sat_types::{Cnf, Lit, Var};

mod fp;

/// Where clauses go: the incremental CDCL solver or a CNF for certified solving.
pub(crate) trait Sink {
    fn new_var(&mut self) -> Var;
    fn add_clause(&mut self, lits: &[Lit]);
}

/// Incremental sink over `sat-cdcl`.
pub(crate) struct CdclSink {
    pub solver: sat_cdcl::Solver,
    next: u32,
}

impl CdclSink {
    pub fn new(solver: sat_cdcl::Solver) -> CdclSink {
        CdclSink { solver, next: 0 }
    }
}

impl Sink for CdclSink {
    fn new_var(&mut self) -> Var {
        let v = Var::from_index(self.next);
        self.next += 1;
        self.solver.ensure_vars(self.next);
        v
    }

    fn add_clause(&mut self, lits: &[Lit]) {
        self.solver.add_clause(lits);
    }
}

/// Collects the exact clauses handed to a proof-producing solve.
#[derive(Default)]
pub(crate) struct CnfSink {
    pub cnf: Cnf,
    next: u32,
}

impl Sink for CnfSink {
    fn new_var(&mut self) -> Var {
        let v = Var::from_index(self.next);
        self.next += 1;
        self.cnf.ensure_vars(self.next);
        v
    }

    fn add_clause(&mut self, lits: &[Lit]) {
        self.cnf.add_clause(lits);
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Hash)]
enum Gate {
    And(Lit, Lit),
    Xor(Lit, Lit),
    Ite(Lit, Lit, Lit),
}

/// Budget exhaustion while blasting: too many gates for the configured limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GateLimit;

const NONE: u32 = u32::MAX;

/// Two words: a divider's operands or its quotient and remainder.
type WordPair = (Vec<Lit>, Vec<Lit>);

pub(crate) struct Blaster<S> {
    pub sink: S,
    t: Lit,
    gates: FxMap<Gate, Lit>,
    pub gate_count: u64,
    pub gate_limit: u64,
    slots: Vec<u32>,
    arena: Vec<Lit>,
    words: Vec<(u32, u32)>,
    /// `select` terms with fresh value bits.
    pub selects: Vec<Term>,
    /// `apply` terms with fresh result bits.
    pub applies: Vec<Term>,
    /// ROM reads left to lazy refinement.
    pub lazy_roms: Vec<Term>,
    /// Array equalities with a fresh literal.
    pub array_eqs: Vec<Term>,
    /// ROM reads with at most this many possible addresses become muxes.
    pub rom_inline_limit: u64,
    /// Index terms of every store below a blasted read or array equality.
    pub store_indices: Vec<Term>,
    /// Divider outputs by operand bits: `bvudiv` and `bvurem` (and the signed operations,
    /// through their absolute values) on equal operands share one divider.
    divs: FxMap<WordPair, WordPair>,
    /// Division terms at least this wide with a non-constant divisor get fresh result
    /// bits; [`Blaster::refine_lazy`] adds the divider when a model contradicts them.
    pub lazy_div_width: usize,
    /// Multiplications at least this wide with two non-constant operands get fresh
    /// result bits; [`Blaster::refine_lazy`] adds the multiplier on demand.
    pub lazy_mul_width: usize,
    /// Division, remainder and multiplication terms with fresh result bits whose
    /// circuit is not encoded yet.
    pub lazy: Vec<Term>,
    /// Demand-slice narrow `extract(hi, lo, shift(src, sh))` cones instead of
    /// blasting the full barrel shifter.
    pub slice_shifts: bool,
    /// Number of narrow extracted shifts encoded via demand-slicing.
    pub sliced_shifts: u64,
}

impl<S: Sink> Blaster<S> {
    pub fn new(mut sink: S, gate_limit: u64, rom_inline_limit: u64) -> Blaster<S> {
        let v = sink.new_var();
        let t = v.positive();
        sink.add_clause(&[t]);
        Blaster {
            sink,
            t,
            gates: FxMap::default(),
            gate_count: 0,
            gate_limit,
            slots: Vec::new(),
            arena: Vec::new(),
            words: Vec::new(),
            selects: Vec::new(),
            store_indices: Vec::new(),
            applies: Vec::new(),
            lazy_roms: Vec::new(),
            array_eqs: Vec::new(),
            rom_inline_limit,
            divs: FxMap::default(),
            lazy_div_width: usize::MAX,
            lazy_mul_width: usize::MAX,
            lazy: Vec::new(),
            slice_shifts: true,
            sliced_shifts: 0,
        }
    }

    pub fn constant(&self, b: bool) -> Lit {
        if b { self.t } else { !self.t }
    }

    fn as_const(&self, l: Lit) -> Option<bool> {
        if l == self.t {
            Some(true)
        } else if l == !self.t {
            Some(false)
        } else {
            None
        }
    }

    pub fn is_blasted(&self, t: Term) -> bool {
        self.slots.get(t.index()).is_some_and(|&s| s != NONE)
    }

    pub fn bits(&self, t: Term) -> &[Lit] {
        let (start, len) = self.words[self.slots[t.index()] as usize];
        &self.arena[start as usize..(start + len) as usize]
    }

    pub fn lit(&self, t: Term) -> Lit {
        self.bits(t)[0]
    }

    fn word(&self, t: Term) -> Vec<Lit> {
        self.bits(t).to_vec()
    }

    fn set_bits(&mut self, t: Term, bits: &[Lit]) {
        if self.slots.len() <= t.index() {
            self.slots.resize(t.index() + 1, NONE);
        }
        let start = self.arena.len() as u32;
        self.arena.extend_from_slice(bits);
        self.slots[t.index()] = self.words.len() as u32;
        self.words.push((start, bits.len() as u32));
    }

    fn fresh(&mut self) -> Lit {
        self.sink.new_var().positive()
    }

    // ------------------------------------------------------------------
    // Gates

    fn gate(&mut self, g: Gate) -> Lit {
        if let Some(&l) = self.gates.get(&g) {
            return l;
        }
        let z = self.fresh();
        self.gate_count += 1;
        match g {
            Gate::And(a, b) => {
                self.sink.add_clause(&[!z, a]);
                self.sink.add_clause(&[!z, b]);
                self.sink.add_clause(&[z, !a, !b]);
            }
            Gate::Xor(a, b) => {
                self.sink.add_clause(&[!z, a, b]);
                self.sink.add_clause(&[!z, !a, !b]);
                self.sink.add_clause(&[z, !a, b]);
                self.sink.add_clause(&[z, a, !b]);
            }
            Gate::Ite(c, t, e) => {
                self.sink.add_clause(&[!c, !t, z]);
                self.sink.add_clause(&[!c, t, !z]);
                self.sink.add_clause(&[c, !e, z]);
                self.sink.add_clause(&[c, e, !z]);
            }
        }
        self.gates.insert(g, z);
        z
    }

    pub fn and(&mut self, a: Lit, b: Lit) -> Lit {
        match (self.as_const(a), self.as_const(b)) {
            (Some(false), _) | (_, Some(false)) => return !self.t,
            (Some(true), _) => return b,
            (_, Some(true)) => return a,
            _ => {}
        }
        if a == b {
            return a;
        }
        if a == !b {
            return !self.t;
        }
        let (x, y) = if a < b { (a, b) } else { (b, a) };
        self.gate(Gate::And(x, y))
    }

    pub fn or(&mut self, a: Lit, b: Lit) -> Lit {
        !self.and(!a, !b)
    }

    pub fn xor(&mut self, a: Lit, b: Lit) -> Lit {
        match (self.as_const(a), self.as_const(b)) {
            (Some(x), Some(y)) => return self.constant(x != y),
            (Some(false), _) => return b,
            (_, Some(false)) => return a,
            (Some(true), _) => return !b,
            (_, Some(true)) => return !a,
            _ => {}
        }
        if a == b {
            return !self.t;
        }
        if a == !b {
            return self.t;
        }
        let flip = a.is_negative() != b.is_negative();
        let (x, y) = (a.var().positive(), b.var().positive());
        let (x, y) = if x < y { (x, y) } else { (y, x) };
        let z = self.gate(Gate::Xor(x, y));
        if flip { !z } else { z }
    }

    pub fn xnor(&mut self, a: Lit, b: Lit) -> Lit {
        !self.xor(a, b)
    }

    pub fn ite(&mut self, c: Lit, t: Lit, e: Lit) -> Lit {
        if let Some(v) = self.as_const(c) {
            return if v { t } else { e };
        }
        if t == e {
            return t;
        }
        if c.is_negative() {
            return self.ite(!c, e, t);
        }
        match (self.as_const(t), self.as_const(e)) {
            (Some(true), _) => return self.or(c, e),
            (Some(false), _) => return self.and(!c, e),
            (_, Some(true)) => return self.or(!c, t),
            (_, Some(false)) => return self.and(c, t),
            _ => {}
        }
        if t == !e {
            return self.xnor(c, t);
        }
        if t == c {
            return self.or(c, e);
        }
        if e == c {
            return self.and(c, t);
        }
        if t == !c {
            return self.and(!c, e);
        }
        if e == !c {
            return self.or(!c, t);
        }
        if t.is_negative() {
            return !self.gate(Gate::Ite(c, !t, !e));
        }
        self.gate(Gate::Ite(c, t, e))
    }

    fn and_all(&mut self, lits: &[Lit]) -> Lit {
        // Balanced to keep the depth logarithmic.
        match lits {
            [] => self.t,
            [x] => *x,
            _ => {
                let (l, r) = lits.split_at(lits.len() / 2);
                let a = self.and_all(l);
                let b = self.and_all(r);
                self.and(a, b)
            }
        }
    }

    fn or_all(&mut self, lits: &[Lit]) -> Lit {
        let negated: Vec<Lit> = lits.iter().map(|&l| !l).collect();
        !self.and_all(&negated)
    }

    // ------------------------------------------------------------------
    // Words (bit 0 first)

    pub fn const_bits(&self, v: &BvVal) -> Vec<Lit> {
        (0..v.width()).map(|i| self.constant(v.bit(i))).collect()
    }

    pub fn equal(&mut self, a: &[Lit], b: &[Lit]) -> Lit {
        let bits: Vec<Lit> = a.iter().zip(b).map(|(&x, &y)| self.xnor(x, y)).collect();
        self.and_all(&bits)
    }

    pub fn equal_const(&mut self, a: &[Lit], value: u64) -> Lit {
        let bits: Vec<Lit> =
            a.iter().enumerate().map(|(i, &x)| if i < 64 && value >> i & 1 == 1 { x } else { !x }).collect();
        self.and_all(&bits)
    }

    /// `a <u b` (or `<=` when `inclusive`), signed when `signed`.
    fn less(&mut self, a: &[Lit], b: &[Lit], signed: bool, inclusive: bool) -> Lit {
        let mut less = self.constant(inclusive);
        let n = a.len();
        for i in 0..n {
            let (x, y) = if signed && i + 1 == n { (!a[i], !b[i]) } else { (a[i], b[i]) };
            let differ = self.xor(x, y);
            less = self.ite(differ, y, less);
        }
        less
    }

    fn add_into(&mut self, a: &[Lit], b: &[Lit], mut carry: Lit, out: &mut Vec<Lit>) -> Lit {
        for (&x, &y) in a.iter().zip(b) {
            let d = self.xor(x, y);
            out.push(self.xor(d, carry));
            carry = self.ite(d, carry, x);
        }
        carry
    }

    fn add(&mut self, a: &[Lit], b: &[Lit]) -> Vec<Lit> {
        let mut out = Vec::with_capacity(a.len());
        let f = !self.t;
        self.add_into(a, b, f, &mut out);
        out
    }

    /// `a - b` into `out`, returning the borrow out (`a <u b`). The borrow chain is
    /// `less`'s, so a divider row's comparison and subtraction share their gates.
    fn sub_into(&mut self, a: &[Lit], b: &[Lit], out: &mut Vec<Lit>) -> Lit {
        let mut borrow = !self.t;
        for (&x, &y) in a.iter().zip(b) {
            let differ = self.xor(x, y);
            out.push(self.xor(differ, borrow));
            borrow = self.ite(differ, y, borrow);
        }
        borrow
    }

    /// `a + ~b + 1`. Encoding word subtractions on `sub_into`'s borrow chain instead
    /// slowed counterexample searches through lifted code several-fold.
    fn sub(&mut self, a: &[Lit], b: &[Lit]) -> Vec<Lit> {
        let nb: Vec<Lit> = b.iter().map(|&l| !l).collect();
        let mut out = Vec::with_capacity(a.len());
        let t = self.t;
        self.add_into(a, &nb, t, &mut out);
        out
    }

    /// `a <u b` as the complemented carry out of `a + ~b + 1`: the chain [`Blaster::sub`]
    /// builds, so a comparison and a subtraction of the same operands share their gates.
    fn borrow(&mut self, a: &[Lit], b: &[Lit]) -> Lit {
        let mut carry = self.t;
        for (&x, &y) in a.iter().zip(b) {
            let d = self.xor(x, !y);
            carry = self.ite(d, carry, x);
        }
        !carry
    }

    fn neg(&mut self, a: &[Lit]) -> Vec<Lit> {
        let zero = vec![!self.t; a.len()];
        self.sub(&zero, a)
    }

    /// Two's-complement negation when `cond` holds.
    fn negate_if(&mut self, value: &[Lit], cond: Lit) -> Vec<Lit> {
        if self.as_const(cond) == Some(false) {
            return value.to_vec();
        }
        // Flip every bit above the lowest set bit.
        let mut out = Vec::with_capacity(value.len());
        let mut lower_nonzero = !self.t;
        for &bit in value {
            let flip = self.and(cond, lower_nonzero);
            out.push(self.xor(bit, flip));
            lower_nonzero = self.or(lower_nonzero, bit);
        }
        out
    }

    fn mul(&mut self, a: &[Lit], b: &[Lit]) -> Vec<Lit> {
        let n = a.len();
        let mut acc = vec![!self.t; n];
        for (j, &bj) in b.iter().enumerate() {
            if self.as_const(bj) == Some(false) {
                continue;
            }
            let row: Vec<Lit> = a[..n - j].iter().map(|&x| self.and(x, bj)).collect();
            let mut sum = Vec::with_capacity(n - j);
            let f = !self.t;
            let high = acc[j..].to_vec();
            self.add_into(&high, &row, f, &mut sum);
            acc[j..].copy_from_slice(&sum);
        }
        acc
    }

    /// Leading bits of `v` that are the constant `false`.
    fn leading_zeros(&self, v: &[Lit]) -> usize {
        v.iter().rev().take_while(|&&l| self.as_const(l) == Some(false)).count()
    }

    fn is_zero(&mut self, v: &[Lit]) -> Lit {
        let negated: Vec<Lit> = v.iter().map(|&l| !l).collect();
        self.and_all(&negated)
    }

    /// Quotient and remainder, with `(~0, a)` for a zero divisor.
    fn udivrem(&mut self, a: &[Lit], d: &[Lit]) -> (Vec<Lit>, Vec<Lit>) {
        let key = (a.to_vec(), d.to_vec());
        if let Some(done) = self.divs.get(&key) {
            return done.clone();
        }
        let done = self.udivrem_significant(a, d);
        self.divs.insert(key, done.clone());
        done
    }

    /// Divides on the dividend's significant bits: with `a < 2^m`, the quotient's bits
    /// from `m` up are set exactly for a zero divisor and the remainder's are zero. A
    /// non-constant divisor runs the restoring rows on `a`'s low `m` bits against the
    /// whole divisor, so row `i` depends only on the bits consumed so far: the divider of
    /// `2a + b` reuses every row of `a`'s (one loop step of a shift-and-subtract
    /// division). A constant divisor with a set bit at or above `m` exceeds `a`
    /// (quotient 0, remainder `a`); otherwise both fit in `m` bits.
    fn udivrem_significant(&mut self, a: &[Lit], d: &[Lit]) -> (Vec<Lit>, Vec<Lit>) {
        let n = a.len();
        let m = n - self.leading_zeros(a);
        if m == n {
            return self.udivrem_low(a, d);
        }
        if d.iter().any(|&l| self.as_const(l).is_none()) {
            let zero = self.is_zero(d);
            let (mut q, mut r) = self.udivrem_rows(&a[..m], d);
            q.resize(n, zero);
            r.resize(n, !self.t);
            return (q, r);
        }
        let above = self.or_all(&d[m..]);
        if self.as_const(above) == Some(true) {
            return (vec![!self.t; n], a.to_vec());
        }
        let zero = self.is_zero(d);
        let (q_low, r_low) = self.udivrem_low(&a[..m], &d[..m]);
        let mut q: Vec<Lit> = q_low.iter().map(|&l| self.and(!above, l)).collect();
        q.resize(n, zero);
        let mut r: Vec<Lit> = (0..m).map(|j| self.ite(above, a[j], r_low[j])).collect();
        r.resize(n, !self.t);
        (q, r)
    }

    /// A constant divisor with at least two set bits gets the relational encoding, any
    /// other divisor the restoring rows.
    fn udivrem_low(&mut self, a: &[Lit], d: &[Lit]) -> (Vec<Lit>, Vec<Lit>) {
        let constant = d.iter().all(|&l| self.as_const(l).is_some());
        if constant && d.iter().filter(|&&l| self.as_const(l) == Some(true)).count() >= 2 {
            self.udivrem_by_constant(a, d)
        } else {
            self.udivrem_rows(a, d)
        }
    }

    /// Fresh `q` and `r` constrained by `q * d + r = a` and `r < d`, which have exactly
    /// one solution for a constant `d > 1`. With `d < 2^s`, `r` has `s` bits and `q`
    /// `n - s + 1`; the sum is formed in `n + 2` bits, where it cannot wrap around.
    fn udivrem_by_constant(&mut self, a: &[Lit], d: &[Lit]) -> (Vec<Lit>, Vec<Lit>) {
        let n = a.len();
        let s = n - self.leading_zeros(d);
        let mut q: Vec<Lit> = (0..n - s + 1).map(|_| self.fresh()).collect();
        q.resize(n, !self.t);
        let mut r: Vec<Lit> = (0..s).map(|_| self.fresh()).collect();
        r.resize(n, !self.t);
        let zero = !self.t;
        let wide = |v: &[Lit]| -> Vec<Lit> { v.iter().copied().chain(std::iter::repeat(zero)).take(n + 2).collect() };
        let product = self.mul(&wide(&q), &wide(d));
        let sum = self.add(&product, &wide(&r));
        let exact = self.equal(&sum, &wide(a));
        let below = self.less(&r[..s], &d[..s], false, false);
        self.sink.add_clause(&[exact]);
        self.sink.add_clause(&[below]);
        (q, r)
    }

    /// Restoring division whose rows are at most `s + 1` bits wide, where `d < 2^s`:
    /// after a row the partial remainder is below a nonzero divisor, so its bits from `s`
    /// up are zero. A zero divisor takes every row (quotient `~0`) and leaves the
    /// dividend in place, except the bits from `s` up, which are restored at the end.
    /// The divisor may be wider than the dividend (a row compares only the bits it has
    /// consumed; a set divisor bit above them blocks the subtraction).
    fn udivrem_rows(&mut self, a: &[Lit], d: &[Lit]) -> (Vec<Lit>, Vec<Lit>) {
        let n = a.len();
        let s = d.len() - self.leading_zeros(d);
        if s == 0 {
            return (vec![self.t; n], a.to_vec());
        }
        let mut quotient = vec![!self.t; n];
        let mut rem = a.to_vec();
        // upper[k]: some divisor bit at index k or above is set.
        let mut upper = vec![!self.t; s + 1];
        for k in (0..s).rev() {
            upper[k] = self.or(upper[k + 1], d[k]);
        }
        for i in (0..n).rev() {
            // The partial remainder is rem[i..i + width]; the bits above are zero. The
            // divisor fits only if its bits from `width` up are zero.
            let width = (n - i).min(s + 1);
            let high = upper[width.min(s)];
            if self.as_const(high) == Some(true) {
                continue;
            }
            let mut diff = Vec::with_capacity(width);
            let window = rem[i..i + width].to_vec();
            let borrow = self.sub_into(&window, &d[..width], &mut diff);
            let take = !self.or(borrow, high);
            quotient[i] = take;
            for j in 0..width {
                rem[i + j] = self.ite(take, diff[j], rem[i + j]);
            }
            if width > s {
                rem[i + s] = !self.t;
            }
        }
        if s < n && !d.iter().any(|&l| self.as_const(l) == Some(true)) {
            let zero = self.is_zero(&d[..s]);
            for (bit, &x) in rem[s..].iter_mut().zip(&a[s..]) {
                *bit = self.and(zero, x);
            }
        }
        (quotient, rem)
    }

    /// `|v|` of a two's-complement word. When the top `k` bits all repeat the sign bit,
    /// `|v| <= 2^(n - k)`: the negation runs on the low `n - k + 1` bits and the rest is 0.
    fn abs_word(&mut self, v: &[Lit]) -> Vec<Lit> {
        let n = v.len();
        let sign = v[n - 1];
        let run = v.iter().rev().take_while(|&&l| l == sign).count();
        let mut out = self.negate_if(&v[..n - run + 1], sign);
        out.resize(n, !self.t);
        out
    }

    fn signed_divrem(&mut self, a: &[Lit], b: &[Lit]) -> (Vec<Lit>, Vec<Lit>, Lit, Lit) {
        let n = a.len();
        let (sa, sb) = (a[n - 1], b[n - 1]);
        let abs_a = self.abs_word(a);
        let abs_b = self.abs_word(b);
        let (q, r) = self.udivrem(&abs_a, &abs_b);
        (q, r, sa, sb)
    }

    /// The divider of a `bvudiv`, `bvurem`, `bvsdiv`, `bvsrem` or `bvsmod` (any other
    /// kind is taken as `bvsmod`).
    fn divide(&mut self, kind: Kind, x: &[Lit], y: &[Lit]) -> Vec<Lit> {
        match kind {
            Kind::BvUdiv => self.udivrem(x, y).0,
            Kind::BvUrem => self.udivrem(x, y).1,
            Kind::BvSdiv => {
                let (q, _, sa, sb) = self.signed_divrem(x, y);
                let sign = self.xor(sa, sb);
                self.negate_if(&q, sign)
            }
            Kind::BvSrem => {
                let (_, r, sa, _) = self.signed_divrem(x, y);
                self.negate_if(&r, sa)
            }
            _ => {
                let (_, u, sa, sb) = self.signed_divrem(x, y);
                let signed_u = self.negate_if(&u, sa);
                let differ = self.xor(sa, sb);
                let addend: Vec<Lit> = y.iter().map(|&b| self.and(differ, b)).collect();
                let adjusted = self.add(&signed_u, &addend);
                let is_zero = self.is_zero(&u);
                adjusted.iter().map(|&b| self.and(!is_zero, b)).collect()
            }
        }
    }

    /// Constrains the fresh bits of `batch`, a subsequence of `lazy` in registry order,
    /// to their circuits. A gate-limit error gives the number of circuits encoded,
    /// including the one that crossed the limit.
    pub fn refine_lazy(&mut self, terms: &Terms, batch: &[Term]) -> Result<(), (GateLimit, usize)> {
        let mut count = 0;
        for &t in batch {
            let args = terms.args(t);
            let (x, y) = (self.word(args[0]), self.word(args[1]));
            let exact = match terms.kind(t) {
                Kind::BvMul => self.mul(&x, &y),
                kind => self.divide(kind, &x, &y),
            };
            for (f, e) in self.word(t).into_iter().zip(exact) {
                self.sink.add_clause(&[!f, e]);
                self.sink.add_clause(&[f, !e]);
            }
            count += 1;
            if self.gate_count > self.gate_limit {
                break;
            }
        }
        let mut refined = &batch[..count];
        self.lazy.retain(|t| {
            if let Some((head, tail)) = refined.split_first()
                && head == t
            {
                refined = tail;
                false
            } else {
                true
            }
        });
        debug_assert!(refined.is_empty());
        if self.gate_count > self.gate_limit { Err((GateLimit, count)) } else { Ok(()) }
    }

    fn shift(&mut self, a: &[Lit], amount: &[Lit], left: bool, fill: Lit) -> Vec<Lit> {
        let n = a.len();
        let stages = bits_for(n);
        let (low, high) = amount.split_at(stages.min(amount.len()));
        let overflow = self.or_all(high);
        let mut value = a.to_vec();
        for (i, &sel) in low.iter().enumerate() {
            if self.as_const(sel) == Some(false) {
                continue;
            }
            let step = 1usize << i;
            let mut next = Vec::with_capacity(n);
            for j in 0..n {
                let src = if left { j.checked_sub(step) } else { j.checked_add(step).filter(|&k| k < n) };
                let shifted = src.map_or(fill, |k| value[k]);
                next.push(self.ite(sel, shifted, value[j]));
            }
            value = next;
        }
        value.into_iter().map(|bit| self.ite(overflow, fill, bit)).collect()
    }

    /// Returns `(src, amount, lo, hi, left, is_ashr)` when `t` is a strictly narrower
    /// extract of an unblasted variable shift that should be encoded as a demand-driven
    /// mux cone without populating the full shift term's blast slot.
    fn slice_shift_target(&self, terms: &Terms, t: Term) -> Option<(Term, Term, usize, usize, bool, bool)> {
        if !self.slice_shifts {
            return None;
        }
        let Kind::Extract { hi, lo } = terms.kind(t) else {
            return None;
        };
        let inner = terms.arg(t, 0);
        if self.is_blasted(inner) {
            return None;
        }
        let width = terms.width(inner) as usize;
        let (lo, hi) = (lo as usize, hi as usize);
        if hi - lo + 1 >= width {
            return None;
        }
        let (left, is_ashr) = match terms.kind(inner) {
            Kind::BvLshr => (false, false),
            Kind::BvShl => (true, false),
            Kind::BvAshr => (false, true),
            _ => return None,
        };
        Some((terms.arg(inner, 0), terms.arg(inner, 1), lo, hi, left, is_ashr))
    }

    /// Demand-driven mux cone for bits `lo..=hi` of `shift(src, amount)`.
    ///
    /// Plans demanded index sets LSB-to-MSB (`0..stages`), then materializes mux stages
    /// MSB-to-LSB (`stages - 1` down to `0`) so demanded indices expand from the output
    /// slice instead of sweeping the full word across every stage. Overflow checking
    /// (`or_all(high)`) is deferred until planning confirms at least one non-fill bit
    /// survives. Out-of-range positions and `amount >= src.len()` preserve `fill`.
    fn shift_slice(
        &mut self,
        src: &[Lit],
        amount: &[Lit],
        lo: usize,
        hi: usize,
        left: bool,
        fill: Lit,
    ) -> Result<Vec<Lit>, GateLimit> {
        let n = src.len();
        let out_len = hi - lo + 1;
        let stages = bits_for(n);
        let split = stages.min(amount.len());
        let (low, high) = amount.split_at(split);
        let mut demanded: Vec<usize> = (lo..=hi).collect();
        let mut plan: Vec<(usize, Lit, bool, Vec<usize>)> = Vec::with_capacity(low.len());
        for (stage, &sel) in low.iter().enumerate() {
            match self.as_const(sel) {
                Some(false) => continue,
                Some(true) => {
                    let step = 1usize << stage;
                    let mut next = Vec::with_capacity(demanded.len());
                    for &j in &demanded {
                        if let Some(k) = shift_source(j, step, n, left) {
                            next.push(k);
                        }
                    }
                    plan.push((stage, sel, true, demanded));
                    demanded = next;
                }
                None => {
                    let step = 1usize << stage;
                    let next = merge_shifted_indices(&demanded, step, n, left);
                    plan.push((stage, sel, false, demanded));
                    demanded = next;
                }
            }
            if demanded.is_empty() {
                return Ok(vec![fill; out_len]);
            }
        }
        // Every output bit (including overflow) selects among {src[j] | j in demanded} U {fill};
        // if every surviving source bit already equals `fill`, skip `or_all(high)` completely.
        if demanded.iter().all(|&j| src[j] == fill) {
            return Ok(vec![fill; out_len]);
        }
        let overflow = self.or_all(high);
        if self.gate_count > self.gate_limit {
            return Err(GateLimit);
        }
        if self.as_const(overflow) == Some(true) {
            return Ok(vec![fill; out_len]);
        }
        let mut cur_indices = demanded;
        let mut cur_values: Vec<Lit> = cur_indices.iter().map(|&j| src[j]).collect();
        for (stage, sel, always_shift, out_indices) in plan.into_iter().rev() {
            let step = 1usize << stage;
            let mut next_values = Vec::with_capacity(out_indices.len());
            let mut keep_cursor = 0usize;
            let mut shift_cursor = 0usize;
            for &j in &out_indices {
                let shifted = match shift_source(j, step, n, left) {
                    None => fill,
                    Some(k) => {
                        while cur_indices[shift_cursor] < k {
                            shift_cursor += 1;
                        }
                        debug_assert_eq!(cur_indices[shift_cursor], k);
                        cur_values[shift_cursor]
                    }
                };
                let bit = if always_shift {
                    shifted
                } else {
                    while cur_indices[keep_cursor] < j {
                        keep_cursor += 1;
                    }
                    debug_assert_eq!(cur_indices[keep_cursor], j);
                    self.ite(sel, shifted, cur_values[keep_cursor])
                };
                next_values.push(bit);
            }
            cur_indices = out_indices;
            cur_values = next_values;
            if self.gate_count > self.gate_limit {
                return Err(GateLimit);
            }
        }
        debug_assert_eq!(cur_values.len(), out_len);
        Ok(cur_values.into_iter().map(|bit| self.ite(overflow, fill, bit)).collect())
    }

    /// `amount mod n` in `bits_for(n)` bits.
    fn amount_mod(&mut self, amount: &[Lit], n: usize) -> Vec<Lit> {
        let stages = bits_for(n);
        if n.is_power_of_two() {
            let mut out = amount[..stages.min(amount.len())].to_vec();
            out.resize(stages, !self.t);
            return out;
        }
        let wide = amount.len().max(stages + 1);
        let mut x = amount.to_vec();
        x.resize(wide, !self.t);
        let modulus = self.const_bits(&BvVal::from_u64(n as u64, wide as u32));
        let (_, r) = self.udivrem(&x, &modulus);
        r[..stages].to_vec()
    }

    fn rotate(&mut self, a: &[Lit], amount: &[Lit], left: bool) -> Vec<Lit> {
        let n = a.len();
        if n == 1 {
            return a.to_vec();
        }
        let k = self.amount_mod(amount, n);
        let mut value = a.to_vec();
        for (i, &sel) in k.iter().enumerate() {
            if self.as_const(sel) == Some(false) {
                continue;
            }
            let step = (1usize << i) % n;
            let mut next = Vec::with_capacity(n);
            for j in 0..n {
                let src = if left { (j + n - step) % n } else { (j + step) % n };
                next.push(self.ite(sel, value[src], value[j]));
            }
            value = next;
        }
        value
    }

    // ------------------------------------------------------------------
    // Terms

    /// Blasts `root` and everything below it. Array-sorted subterms get no bits; their
    /// Boolean and bit-vector operands (store indices and values, `ite` conditions,
    /// constant-array values) are blasted so the theories can read their values.
    pub fn blast(&mut self, terms: &Terms, root: Term) -> Result<(), GateLimit> {
        let mut stack = vec![(root, false)];
        while let Some((t, ready)) = stack.pop() {
            if self.is_blasted(t) {
                continue;
            }
            if !ready {
                stack.push((t, true));
                if let Some((src, sh, ..)) = self.slice_shift_target(terms, t) {
                    if !self.is_blasted(sh) {
                        stack.push((sh, false));
                    }
                    if !self.is_blasted(src) {
                        stack.push((src, false));
                    }
                    continue;
                }
                for &a in terms.eval_args(t).iter().rev() {
                    if !self.is_blasted(a) {
                        stack.push((a, false));
                    }
                }
                continue;
            }
            // An empty slot marks an array complete only *after* every scalar
            // operand is readable. A stopped traversal can safely resume at
            // any parent; no half-discovered store is visible to the theory.
            if terms.sort(t).is_array() {
                if terms.kind(t) == Kind::Store {
                    self.store_indices.push(terms.arg(t, 1));
                }
                self.set_bits(t, &[]);
                continue;
            }
            if let Some((src, sh, lo, hi, left, is_ashr)) = self.slice_shift_target(terms, t) {
                let src_bits = self.word(src);
                let sh_bits = self.word(sh);
                let fill = if is_ashr { src_bits[src_bits.len() - 1] } else { !self.t };
                let bits = self.shift_slice(&src_bits, &sh_bits, lo, hi, left, fill)?;
                self.sliced_shifts += 1;
                self.set_bits(t, &bits);
                if self.gate_count > self.gate_limit {
                    return Err(GateLimit);
                }
                continue;
            }
            let bits = self.encode(terms, t);
            self.set_bits(t, &bits);
            if self.gate_count > self.gate_limit {
                return Err(GateLimit);
            }
        }
        Ok(())
    }

    fn encode(&mut self, terms: &Terms, t: Term) -> Vec<Lit> {
        let args = terms.args(t);
        let w = terms.width(t) as usize;
        match terms.kind(t) {
            Kind::Bool(b) => vec![self.constant(b)],
            Kind::Const(_) => terms.bv_value(t).map_or_else(Vec::new, |v| self.const_bits(v)),
            Kind::Var(_) => match terms.sort(t) {
                Sort::Bool | Sort::BitVec(_) | Sort::Fp(_) => (0..w).map(|_| self.fresh()).collect(),
                Sort::RoundingMode => self.rounding_mode_word(),
                Sort::Array { .. } => Vec::new(),
            },
            Kind::Not => vec![!self.word(args[0])[0]],
            Kind::And => {
                let lits: Vec<Lit> = args.iter().map(|&a| self.lit(a)).collect();
                vec![self.and_all(&lits)]
            }
            Kind::Or => {
                let lits: Vec<Lit> = args.iter().map(|&a| self.lit(a)).collect();
                vec![self.or_all(&lits)]
            }
            Kind::Xor => {
                let (a, b) = (self.word(args[0])[0], self.word(args[1])[0]);
                vec![self.xor(a, b)]
            }
            Kind::Ite => {
                // `ite(x <s 0, -x, x)` is `|x|`: the gates of a signed divider's magnitude,
                // so a division of `|x|` and a signed division of `x` share their rows.
                if terms.kind(args[0]) == Kind::BvSlt
                    && terms.arg(args[0], 0) == args[2]
                    && terms.bv_value(terms.arg(args[0], 1)).is_some_and(|v| v.is_zero())
                    && terms.kind(args[1]) == Kind::BvNeg
                    && terms.arg(args[1], 0) == args[2]
                {
                    let x = self.word(args[2]);
                    return self.abs_word(&x);
                }
                let c = self.word(args[0])[0];
                let (x, y) = (self.word(args[1]), self.word(args[2]));
                x.iter().zip(&y).map(|(&a, &b)| self.ite(c, a, b)).collect()
            }
            Kind::Eq => match terms.sort(args[0]) {
                Sort::Array { .. } => {
                    self.array_eqs.push(t);
                    vec![self.fresh()]
                }
                // Every NaN encoding is the one NaN.
                Sort::Fp(f) => {
                    let (x, y) = (self.word(args[0]), self.word(args[1]));
                    let (x, y) = (self.fp_canonical(f, &x), self.fp_canonical(f, &y));
                    vec![self.equal(&x, &y)]
                }
                Sort::Bool | Sort::BitVec(_) | Sort::RoundingMode => {
                    let (x, y) = (self.word(args[0]), self.word(args[1]));
                    vec![self.equal(&x, &y)]
                }
            },
            Kind::BvNot => self.word(args[0]).iter().map(|&l| !l).collect(),
            Kind::BvNeg => {
                let x = self.word(args[0]);
                self.neg(&x)
            }
            Kind::BvAnd | Kind::BvOr | Kind::BvXor => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                let kind = terms.kind(t);
                x.iter()
                    .zip(&y)
                    .map(|(&a, &b)| match kind {
                        Kind::BvAnd => self.and(a, b),
                        Kind::BvOr => self.or(a, b),
                        _ => self.xor(a, b),
                    })
                    .collect()
            }
            Kind::BvAdd => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                self.add(&x, &y)
            }
            Kind::BvSub => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                self.sub(&x, &y)
            }
            Kind::BvMul => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                // The product's significant width (at most the operands' together, above
                // their constant-zero high bits) decides laziness, so sparse products of
                // zero-extended operands stay small eager circuits; a lazy product's bits
                // above it are constant zero.
                let symbolic = |v: &[Lit]| v.iter().any(|&l| self.as_const(l).is_none());
                let significant = (x.len() - self.leading_zeros(&x)) + (y.len() - self.leading_zeros(&y));
                let width = w.min(significant);
                if width >= self.lazy_mul_width && symbolic(&x) && symbolic(&y) {
                    self.lazy.push(t);
                    let zero = !self.t;
                    (0..w).map(|i| if i < width { self.fresh() } else { zero }).collect()
                } else {
                    self.mul(&x, &y)
                }
            }
            Kind::BvUdiv | Kind::BvUrem | Kind::BvSdiv | Kind::BvSrem | Kind::BvSmod => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                if w >= self.lazy_div_width && y.iter().any(|&l| self.as_const(l).is_none()) {
                    self.lazy.push(t);
                    (0..w).map(|_| self.fresh()).collect()
                } else {
                    self.divide(terms.kind(t), &x, &y)
                }
            }
            Kind::BvShl | Kind::BvLshr | Kind::BvAshr => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                let kind = terms.kind(t);
                let fill = if kind == Kind::BvAshr { x[w - 1] } else { !self.t };
                self.shift(&x, &y, kind == Kind::BvShl, fill)
            }
            Kind::BvRol | Kind::BvRor => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                self.rotate(&x, &y, terms.kind(t) == Kind::BvRol)
            }
            Kind::BvUlt => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                // A comparison of operands that are also subtracted is that subtraction's
                // borrow, as the top bit of a widened difference (which the rewriter turns
                // into this comparison) was: sharing its carry chain keeps the link CDCL
                // needs between a guard and the difference it guards.
                let lit = if terms.find(Kind::BvSub, &[args[0], args[1]]).is_some() {
                    self.borrow(&x, &y)
                } else {
                    self.less(&x, &y, false, false)
                };
                vec![lit]
            }
            Kind::BvSlt => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                vec![self.less(&x, &y, true, false)]
            }
            Kind::Extract { hi, lo } => self.word(args[0])[lo as usize..=hi as usize].to_vec(),
            Kind::Concat => {
                let (h, l) = (self.word(args[0]), self.word(args[1]));
                l.into_iter().chain(h).collect()
            }
            Kind::SignExt(_) => {
                let mut x = self.word(args[0]);
                let sign = x[x.len() - 1];
                x.resize(w, sign);
                x
            }
            Kind::Select => {
                self.selects.push(t);
                (0..w).map(|_| self.fresh()).collect()
            }
            Kind::Apply(_) => {
                self.applies.push(t);
                if terms.sort(t) == Sort::RoundingMode {
                    self.rounding_mode_word()
                } else {
                    (0..w).map(|_| self.fresh()).collect()
                }
            }
            Kind::RomRead { rom, bytes, endian } => self.rom_read(terms, t, rom, bytes, endian),
            Kind::Store | Kind::ConstArray | Kind::RomArray { .. } => Vec::new(),
            Kind::Fp(op) => self.encode_fp(terms, t, op),
        }
    }

    /// Fresh bits of a rounding mode: a code at most 4.
    fn rounding_mode_word(&mut self) -> Vec<Lit> {
        let bits: Vec<Lit> = (0..3).map(|_| self.fresh()).collect();
        self.sink.add_clause(&[!bits[2], !bits[1]]);
        self.sink.add_clause(&[!bits[2], !bits[0]]);
        bits
    }

    fn rom_read(&mut self, terms: &Terms, t: Term, rom: crate::rom::RomId, bytes: u32, endian: Endian) -> Vec<Lit> {
        let addr = terms.arg(t, 0);
        let aw = terms.width(addr);
        let w = 8 * bytes as usize;
        let candidates = terms.raw_domain(addr).values(aw, self.rom_inline_limit);
        let Some(candidates) = candidates.filter(|c| !c.is_empty()) else {
            self.lazy_roms.push(t);
            return (0..w).map(|_| self.fresh()).collect();
        };
        // The domain covers every possible address, so the last candidate needs no test.
        let table = terms.rom(rom);
        let address = self.bits(addr).to_vec();
        let values: Vec<u64> = candidates.iter().map(|&a| table.read_u64(a, bytes, endian, aw)).collect();
        let (last, rest) = values.split_last().unwrap_or((&0, &[]));
        let mut out: Vec<Lit> = (0..w).map(|i| self.constant(last >> i & 1 == 1)).collect();
        for (&a, &v) in candidates.iter().zip(rest) {
            let hit = self.equal_const(&address, a);
            for (i, bit) in out.iter_mut().enumerate() {
                let value = self.constant(v >> i & 1 == 1);
                *bit = self.ite(hit, value, *bit);
            }
        }
        out
    }
}

/// Bits needed to count `0..n` shift stages: the least `k` with `2^k >= n`.
fn bits_for(n: usize) -> usize {
    if n <= 1 { 0 } else { (usize::BITS - (n - 1).leading_zeros()) as usize }
}

fn shift_source(dest: usize, step: usize, width: usize, left: bool) -> Option<usize> {
    if left { dest.checked_sub(step) } else { dest.checked_add(step).filter(|&k| k < width) }
}

/// Linear sorted-union of `demanded` and `{shift_source(j, step, width, left) | j in demanded}`.
fn merge_shifted_indices(demanded: &[usize], step: usize, width: usize, left: bool) -> Vec<usize> {
    let mut out = Vec::with_capacity(demanded.len() * 2);
    let mut i = 0usize;
    let mut s = 0usize;
    let push_unique = |out: &mut Vec<usize>, v: usize| {
        if out.last() != Some(&v) {
            out.push(v);
        }
    };
    while i < demanded.len() || s < demanded.len() {
        while s < demanded.len() && shift_source(demanded[s], step, width, left).is_none() {
            s += 1;
        }
        match (demanded.get(i).copied(), demanded.get(s).and_then(|&j| shift_source(j, step, width, left))) {
            (Some(a), Some(b)) => {
                if a <= b {
                    push_unique(&mut out, a);
                    i += 1;
                    if a == b {
                        s += 1;
                    }
                } else {
                    push_unique(&mut out, b);
                    s += 1;
                }
            }
            (Some(a), None) => {
                push_unique(&mut out, a);
                i += 1;
            }
            (None, Some(b)) => {
                push_unique(&mut out, b);
                s += 1;
            }
            (None, None) => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_counts() {
        assert_eq!(bits_for(1), 0);
        assert_eq!(bits_for(2), 1);
        assert_eq!(bits_for(7), 3);
        assert_eq!(bits_for(8), 3);
        assert_eq!(bits_for(9), 4);
    }

    /// Round 6 regression: the rewriter turns a widened difference's top bit into
    /// `bvult`; with its own comparison chain, a lifted division's mutant counterexample
    /// took 15x the conflicts. A comparison of subtracted operands adds no gates to the
    /// subtraction's; an unpaired one keeps the comparison chain.
    #[test]
    fn paired_comparison_shares_the_subtraction_carry_chain() {
        let mut terms = Terms::new();
        let (x, y, z) = (terms.declare_bv("x", 32), terms.declare_bv("y", 32), terms.declare_bv("z", 32));
        let difference = terms.bvsub(x, y);
        let paired = terms.bvult(x, y);
        let unpaired = terms.bvult(x, z);
        let mut blaster = Blaster::new(CnfSink::default(), u64::MAX, 0);
        blaster.blast(&terms, difference).expect("no gate limit");
        let subtraction = blaster.gate_count;
        blaster.blast(&terms, paired).expect("no gate limit");
        assert_eq!(blaster.gate_count, subtraction, "the borrow reuses the subtraction's carry chain");
        blaster.blast(&terms, unpaired).expect("no gate limit");
        assert!(blaster.gate_count > subtraction, "an unpaired comparison needs its own chain");
    }

    #[test]
    fn sliced_shift_does_not_populate_full_shift_slot_until_demanded() {
        let mut terms = Terms::new();
        let src = terms.declare_bv("src", 256);
        let idx = terms.declare_bv("idx", 8);
        let idx_wide = terms.zext(idx, 248);
        let three = terms.bv_u64(3, 256);
        let sh = terms.bvshl(idx_wide, three);
        let shifted = terms.bvlshr(src, sh);
        let byte = terms.extract(shifted, 7, 0);

        let mut sliced = Blaster::new(CnfSink::default(), u64::MAX, 0);
        sliced.blast(&terms, byte).expect("no gate limit");
        assert_eq!(sliced.sliced_shifts, 1);
        assert!(!sliced.is_blasted(shifted), "partial slice must not cache under full shift term");
        let sliced_gates = sliced.gate_count;

        sliced.blast(&terms, shifted).expect("no gate limit");
        assert!(sliced.is_blasted(shifted), "later full-word demand must blast full shift term");

        let mut full = Blaster::new(CnfSink::default(), u64::MAX, 0);
        full.slice_shifts = false;
        full.blast(&terms, byte).expect("no gate limit");
        assert_eq!(full.sliced_shifts, 0);
        assert!(full.is_blasted(shifted));
        assert!(sliced_gates < full.gate_count, "{sliced_gates} should be < {}", full.gate_count);
    }
}
