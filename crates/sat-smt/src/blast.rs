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
    fn add_clause_bounded(&mut self, lits: &[Lit], ticks: u64) -> Blast<()>;
    fn work_ticks(&self) -> u64;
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

    fn add_clause_bounded(&mut self, lits: &[Lit], ticks: u64) -> Blast<()> {
        self.solver.add_clause_bounded(lits, ticks).map(|_| ()).map_err(|_| GateLimit::Ticks)
    }

    fn work_ticks(&self) -> u64 {
        self.solver.stats().work_ticks()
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

    fn add_clause_bounded(&mut self, lits: &[Lit], _: u64) -> Blast<()> {
        self.add_clause(lits);
        Ok(())
    }

    fn work_ticks(&self) -> u64 {
        0 // No CDCL work in the offline encoding.
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Hash)]
enum Gate {
    And(Lit, Lit),
    Xor(Lit, Lit),
    Ite(Lit, Lit, Lit),
}

/// Which allowance rejected the next operation, before allocating a gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GateLimit {
    Lifetime,
    Ticks,
    Interrupted,
}

type Blast<T> = Result<T, GateLimit>;

/// Offsets belong to the live engine, never to the solver's retired counters.
struct TickBudget {
    start_ticks: u64,
    start_gates: u64,
    limit: u64,
}

const NONE: u32 = u32::MAX;

/// Two words: a divider's operands or its quotient and remainder.
type WordPair = (Vec<Lit>, Vec<Lit>);

pub(crate) struct Blaster<S> {
    pub sink: S,
    t: Lit,
    gates: FxMap<Gate, Lit>,
    pub gate_count: u64,
    pub gate_limit: u64,
    ticks: Option<TickBudget>,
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
    /// Low product bits already linked to exact gates. A partial product
    /// never replaces the full-width lazy word in `slots`.
    pub mul_prefix: FxMap<Term, usize>,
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
            ticks: None,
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
            mul_prefix: FxMap::default(),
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

    /// Attach an already allocated, private root-expansion word. No other
    /// term may bypass its encoding or replace an existing Boolean range.
    pub(crate) fn bind_auxiliary(&mut self, terms: &Terms, t: Term, bits: &[Lit]) {
        debug_assert!(terms.is_var(t) && terms.sort(t).is_bv() && !self.is_blasted(t));
        debug_assert_eq!(terms.width(t) as usize, bits.len());
        self.set_bits(t, bits);
    }

    fn fresh(&mut self) -> Lit {
        self.sink.new_var().positive()
    }

    // ------------------------------------------------------------------
    // Gates

    pub fn begin_check(&mut self, start_ticks: u64, budget: Option<u64>) {
        self.ticks = budget.map(|limit| TickBudget { start_ticks, start_gates: self.gate_count, limit });
    }

    pub fn remaining_ticks(&self) -> Blast<Option<u64>> {
        let Some(budget) = &self.ticks else { return Ok(None) };
        let cdcl = self.sink.work_ticks().saturating_sub(budget.start_ticks);
        let gates = self.gate_count - budget.start_gates;
        let remaining = budget.limit.checked_sub(cdcl).ok_or(GateLimit::Ticks)?;
        if gates > remaining / 4 {
            return Err(GateLimit::Ticks);
        }
        Ok(Some(remaining - 4 * gates))
    }

    /// Check CDCL work before allocating a word/row or publishing a result.
    /// Exactly at the gate cap, constants and already encoded gates remain free.
    fn poll(&self) -> Blast<()> {
        self.remaining_ticks().map(|_| ())
    }

    /// Reserve a batch's known insertion cost up front. CDCL also meters
    /// each insertion, including restored clauses and root propagation.
    pub fn add_batch_clause<const N: usize>(&mut self, clause: [Lit; N], pending: usize) -> Blast<()> {
        // sat-cdcl::insertion_ticks: five ticks per binary, three per unit.
        if let Some(ticks) = self.remaining_ticks()? {
            if pending > 1 && ticks / (2 * N as u64 + 1) < pending as u64 {
                return Err(GateLimit::Ticks);
            }
            self.sink.add_clause_bounded(&clause, ticks)?;
        } else {
            self.sink.add_clause(&clause);
        }
        Ok(())
    }

    fn gate(&mut self, g: Gate) -> Blast<Lit> {
        if let Some(&l) = self.gates.get(&g) {
            return Ok(l);
        }
        let remaining = self.remaining_ticks()?;
        if self.gate_count >= self.gate_limit {
            return Err(GateLimit::Lifetime);
        }
        if remaining.is_some_and(|ticks| ticks < 4) {
            return Err(GateLimit::Ticks);
        }
        let z = self.fresh();
        self.gate_count += 1;
        match g {
            Gate::And(a, b) => {
                self.add_batch_clause([!z, a], 1)?;
                self.add_batch_clause([!z, b], 1)?;
                self.add_batch_clause([z, !a, !b], 1)?;
            }
            Gate::Xor(a, b) => {
                self.add_batch_clause([!z, a, b], 1)?;
                self.add_batch_clause([!z, !a, !b], 1)?;
                self.add_batch_clause([z, !a, b], 1)?;
                self.add_batch_clause([z, a, !b], 1)?;
            }
            Gate::Ite(c, t, e) => {
                self.add_batch_clause([!c, !t, z], 1)?;
                self.add_batch_clause([!c, t, !z], 1)?;
                self.add_batch_clause([c, !e, z], 1)?;
                self.add_batch_clause([c, e, !z], 1)?;
            }
        }
        self.gates.insert(g, z);
        Ok(z)
    }

    fn and(&mut self, a: Lit, b: Lit) -> Blast<Lit> {
        match (self.as_const(a), self.as_const(b)) {
            (Some(false), _) | (_, Some(false)) => return Ok(!self.t),
            (Some(true), _) => return Ok(b),
            (_, Some(true)) => return Ok(a),
            _ => {}
        }
        if a == b {
            return Ok(a);
        }
        if a == !b {
            return Ok(!self.t);
        }
        let (x, y) = if a < b { (a, b) } else { (b, a) };
        self.gate(Gate::And(x, y))
    }

    fn or(&mut self, a: Lit, b: Lit) -> Blast<Lit> {
        Ok(!self.and(!a, !b)?)
    }

    fn xor(&mut self, a: Lit, b: Lit) -> Blast<Lit> {
        match (self.as_const(a), self.as_const(b)) {
            (Some(x), Some(y)) => return Ok(self.constant(x != y)),
            (Some(false), _) => return Ok(b),
            (_, Some(false)) => return Ok(a),
            (Some(true), _) => return Ok(!b),
            (_, Some(true)) => return Ok(!a),
            _ => {}
        }
        if a == b {
            return Ok(!self.t);
        }
        if a == !b {
            return Ok(self.t);
        }
        let flip = a.is_negative() != b.is_negative();
        let (x, y) = (a.var().positive(), b.var().positive());
        let (x, y) = if x < y { (x, y) } else { (y, x) };
        let z = self.gate(Gate::Xor(x, y))?;
        Ok(if flip { !z } else { z })
    }

    fn xnor(&mut self, a: Lit, b: Lit) -> Blast<Lit> {
        Ok(!self.xor(a, b)?)
    }

    fn ite(&mut self, c: Lit, t: Lit, e: Lit) -> Blast<Lit> {
        if let Some(v) = self.as_const(c) {
            return Ok(if v { t } else { e });
        }
        if t == e {
            return Ok(t);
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
            return Ok(!self.gate(Gate::Ite(c, !t, !e))?);
        }
        self.gate(Gate::Ite(c, t, e))
    }

    fn and_all(&mut self, lits: &[Lit]) -> Blast<Lit> {
        // Balanced to keep the depth logarithmic.
        match lits {
            [] => Ok(self.t),
            [x] => Ok(*x),
            _ => {
                let (l, r) = lits.split_at(lits.len() / 2);
                let a = self.and_all(l)?;
                let b = self.and_all(r)?;
                self.and(a, b)
            }
        }
    }

    fn or_all(&mut self, lits: &[Lit]) -> Blast<Lit> {
        let negated: Vec<Lit> = lits.iter().map(|&l| !l).collect();
        Ok(!self.and_all(&negated)?)
    }

    // ------------------------------------------------------------------
    // Words (bit 0 first)

    pub fn const_bits(&self, v: &BvVal) -> Vec<Lit> {
        (0..v.width()).map(|i| self.constant(v.bit(i))).collect()
    }

    fn equal(&mut self, a: &[Lit], b: &[Lit]) -> Blast<Lit> {
        let bits = a.iter().zip(b).map(|(&x, &y)| self.xnor(x, y)).collect::<Blast<Vec<_>>>()?;
        self.and_all(&bits)
    }

    fn equal_const(&mut self, a: &[Lit], value: u64) -> Blast<Lit> {
        let bits: Vec<Lit> =
            a.iter().enumerate().map(|(i, &x)| if i < 64 && value >> i & 1 == 1 { x } else { !x }).collect();
        self.and_all(&bits)
    }

    /// `a <u b` (or `<=` when `inclusive`), signed when `signed`.
    fn less(&mut self, a: &[Lit], b: &[Lit], signed: bool, inclusive: bool) -> Blast<Lit> {
        let mut less = self.constant(inclusive);
        let n = a.len();
        for i in 0..n {
            let (x, y) = if signed && i + 1 == n { (!a[i], !b[i]) } else { (a[i], b[i]) };
            let differ = self.xor(x, y)?;
            less = self.ite(differ, y, less)?;
        }
        Ok(less)
    }

    fn add_into(&mut self, a: &[Lit], b: &[Lit], mut carry: Lit, out: &mut Vec<Lit>) -> Blast<()> {
        for (&x, &y) in a.iter().zip(b) {
            let d = self.xor(x, y)?;
            out.push(self.xor(d, carry)?);
            carry = self.ite(d, carry, x)?;
        }
        Ok(())
    }

    fn add(&mut self, a: &[Lit], b: &[Lit]) -> Blast<Vec<Lit>> {
        self.poll()?;
        let mut out = Vec::with_capacity(a.len());
        self.add_into(a, b, !self.t, &mut out)?;
        Ok(out)
    }

    /// `a - b` into `out`, returning the borrow out (`a <u b`). The borrow chain is
    /// `less`'s, so a divider row's comparison and subtraction share their gates.
    fn sub_into(&mut self, a: &[Lit], b: &[Lit], out: &mut Vec<Lit>) -> Blast<Lit> {
        let mut borrow = !self.t;
        for (&x, &y) in a.iter().zip(b) {
            let differ = self.xor(x, y)?;
            out.push(self.xor(differ, borrow)?);
            borrow = self.ite(differ, y, borrow)?;
        }
        Ok(borrow)
    }

    /// `a + ~b + 1`. Encoding word subtractions on `sub_into`'s borrow chain instead
    /// slowed counterexample searches through lifted code several-fold.
    fn sub(&mut self, a: &[Lit], b: &[Lit]) -> Blast<Vec<Lit>> {
        self.poll()?;
        let nb: Vec<Lit> = b.iter().map(|&l| !l).collect();
        let mut out = Vec::with_capacity(a.len());
        self.add_into(a, &nb, self.t, &mut out)?;
        Ok(out)
    }

    /// `a <u b` as the complemented carry out of `a + ~b + 1`: the chain [`Blaster::sub`]
    /// builds, so a comparison and a subtraction of the same operands share their gates.
    fn borrow(&mut self, a: &[Lit], b: &[Lit]) -> Blast<Lit> {
        let mut carry = self.t;
        for (&x, &y) in a.iter().zip(b) {
            let d = self.xor(x, !y)?;
            carry = self.ite(d, carry, x)?;
        }
        Ok(!carry)
    }

    fn neg(&mut self, a: &[Lit]) -> Blast<Vec<Lit>> {
        let zero = vec![!self.t; a.len()];
        self.sub(&zero, a)
    }

    /// Two's-complement negation when `cond` holds.
    fn negate_if(&mut self, value: &[Lit], cond: Lit) -> Blast<Vec<Lit>> {
        self.poll()?;
        if self.as_const(cond) == Some(false) {
            return Ok(value.to_vec());
        }
        // Flip every bit above the lowest set bit.
        let mut out = Vec::with_capacity(value.len());
        let mut lower_nonzero = !self.t;
        for &bit in value {
            let flip = self.and(cond, lower_nonzero)?;
            out.push(self.xor(bit, flip)?);
            lower_nonzero = self.or(lower_nonzero, bit)?;
        }
        Ok(out)
    }

    fn mul(&mut self, a: &[Lit], b: &[Lit]) -> Blast<Vec<Lit>> {
        self.poll()?;
        let n = a.len();
        let mut acc = vec![!self.t; n];
        let mut row = Vec::new();
        let mut sum = Vec::new();
        for (j, &bj) in b.iter().enumerate() {
            if self.as_const(bj) == Some(false) {
                continue;
            }
            self.poll()?;
            row.clear();
            row.reserve(n - j);
            for &x in &a[..n - j] {
                row.push(self.and(x, bj)?);
            }
            self.poll()?;
            sum.clear();
            sum.reserve(n - j);
            self.add_into(&acc[j..], &row, !self.t, &mut sum)?;
            acc[j..].copy_from_slice(&sum);
        }
        Ok(acc)
    }

    /// Leading bits of `v` that are the constant `false`.
    fn leading_zeros(&self, v: &[Lit]) -> usize {
        v.iter().rev().take_while(|&&l| self.as_const(l) == Some(false)).count()
    }

    fn is_zero(&mut self, v: &[Lit]) -> Blast<Lit> {
        let negated: Vec<Lit> = v.iter().map(|&l| !l).collect();
        self.and_all(&negated)
    }

    /// Quotient and remainder, with `(~0, a)` for a zero divisor.
    fn udivrem(&mut self, a: &[Lit], d: &[Lit]) -> Blast<WordPair> {
        self.poll()?;
        let key = (a.to_vec(), d.to_vec());
        if let Some(done) = self.divs.get(&key) {
            return Ok(done.clone());
        }
        let done = self.udivrem_significant(a, d)?;
        self.poll()?;
        self.divs.insert(key, done.clone());
        Ok(done)
    }

    /// Divides on the dividend's significant bits: with `a < 2^m`, the quotient's bits
    /// from `m` up are set exactly for a zero divisor and the remainder's are zero. A
    /// non-constant divisor runs the restoring rows on `a`'s low `m` bits against the
    /// whole divisor, so row `i` depends only on the bits consumed so far: the divider of
    /// `2a + b` reuses every row of `a`'s (one loop step of a shift-and-subtract
    /// division). A constant divisor with a set bit at or above `m` exceeds `a`
    /// (quotient 0, remainder `a`); otherwise both fit in `m` bits.
    fn udivrem_significant(&mut self, a: &[Lit], d: &[Lit]) -> Blast<WordPair> {
        let n = a.len();
        let m = n - self.leading_zeros(a);
        if m == n {
            return self.udivrem_low(a, d);
        }
        if d.iter().any(|&l| self.as_const(l).is_none()) {
            let zero = self.is_zero(d)?;
            let (mut q, mut r) = self.udivrem_rows(&a[..m], d)?;
            q.resize(n, zero);
            r.resize(n, !self.t);
            return Ok((q, r));
        }
        if d[m..].contains(&self.t) {
            return Ok((vec![!self.t; n], a.to_vec()));
        }
        // The divisor is constant and has no set bit above the dividend.
        let zero = self.is_zero(d)?;
        let (mut q, mut r) = self.udivrem_low(&a[..m], &d[..m])?;
        q.resize(n, zero);
        r.resize(n, !self.t);
        Ok((q, r))
    }

    /// A constant divisor with at least two set bits gets the relational encoding, any
    /// other divisor the restoring rows.
    fn udivrem_low(&mut self, a: &[Lit], d: &[Lit]) -> Blast<WordPair> {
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
    fn udivrem_by_constant(&mut self, a: &[Lit], d: &[Lit]) -> Blast<WordPair> {
        self.poll()?;
        let n = a.len();
        let s = n - self.leading_zeros(d);
        let mut q: Vec<Lit> = (0..n - s + 1).map(|_| self.fresh()).collect();
        q.resize(n, !self.t);
        let mut r: Vec<Lit> = (0..s).map(|_| self.fresh()).collect();
        r.resize(n, !self.t);
        let zero = !self.t;
        let wide = |v: &[Lit]| -> Vec<Lit> { v.iter().copied().chain(std::iter::repeat(zero)).take(n + 2).collect() };
        let product = self.mul(&wide(&q), &wide(d))?;
        let sum = self.add(&product, &wide(&r))?;
        let exact = self.equal(&sum, &wide(a))?;
        let below = self.less(&r[..s], &d[..s], false, false)?;
        self.add_batch_clause([exact], 2)?;
        self.add_batch_clause([below], 1)?;
        Ok((q, r))
    }

    /// Restoring division whose rows are at most `s + 1` bits wide, where `d < 2^s`:
    /// after a row the partial remainder is below a nonzero divisor, so its bits from `s`
    /// up are zero. A zero divisor takes every row (quotient `~0`) and leaves the
    /// dividend in place, except the bits from `s` up, which are restored at the end.
    /// The divisor may be wider than the dividend (a row compares only the bits it has
    /// consumed; a set divisor bit above them blocks the subtraction).
    fn udivrem_rows(&mut self, a: &[Lit], d: &[Lit]) -> Blast<WordPair> {
        self.poll()?;
        let n = a.len();
        let s = d.len() - self.leading_zeros(d);
        if s == 0 {
            return Ok((vec![self.t; n], a.to_vec()));
        }
        let mut quotient = vec![!self.t; n];
        let mut rem = a.to_vec();
        // upper[k]: some divisor bit at index k or above is set.
        let mut upper = vec![!self.t; s + 1];
        for k in (0..s).rev() {
            upper[k] = self.or(upper[k + 1], d[k])?;
        }
        let mut diff = Vec::new();
        for i in (0..n).rev() {
            self.poll()?;
            // The partial remainder is rem[i..i + width]; the bits above are zero. The
            // divisor fits only if its bits from `width` up are zero.
            let width = (n - i).min(s + 1);
            let high = upper[width.min(s)];
            if self.as_const(high) == Some(true) {
                continue;
            }
            diff.clear();
            diff.reserve(width);
            let borrow = self.sub_into(&rem[i..i + width], &d[..width], &mut diff)?;
            let take = !self.or(borrow, high)?;
            quotient[i] = take;
            for j in 0..width {
                rem[i + j] = self.ite(take, diff[j], rem[i + j])?;
            }
            if width > s {
                rem[i + s] = !self.t;
            }
        }
        if s < n && !d.iter().any(|&l| self.as_const(l) == Some(true)) {
            let zero = self.is_zero(&d[..s])?;
            for (bit, &x) in rem[s..].iter_mut().zip(&a[s..]) {
                *bit = self.and(zero, x)?;
            }
        }
        Ok((quotient, rem))
    }

    /// `|v|` of a two's-complement word. When the top `k` bits all repeat the sign bit,
    /// `|v| <= 2^(n - k)`: the negation runs on the low `n - k + 1` bits and the rest is 0.
    fn abs_word(&mut self, v: &[Lit]) -> Blast<Vec<Lit>> {
        let n = v.len();
        let sign = v[n - 1];
        let run = v.iter().rev().take_while(|&&l| l == sign).count();
        let mut out = self.negate_if(&v[..n - run + 1], sign)?;
        out.resize(n, !self.t);
        Ok(out)
    }

    fn signed_divrem(&mut self, a: &[Lit], b: &[Lit]) -> Blast<(WordPair, Lit, Lit)> {
        let n = a.len();
        let (sa, sb) = (a[n - 1], b[n - 1]);
        let abs_a = self.abs_word(a)?;
        let abs_b = self.abs_word(b)?;
        Ok((self.udivrem(&abs_a, &abs_b)?, sa, sb))
    }

    /// The divider of a `bvudiv`, `bvurem`, `bvsdiv`, `bvsrem` or `bvsmod` (any other
    /// kind is taken as `bvsmod`).
    fn divide(&mut self, kind: Kind, x: &[Lit], y: &[Lit]) -> Blast<Vec<Lit>> {
        match kind {
            Kind::BvUdiv => Ok(self.udivrem(x, y)?.0),
            Kind::BvUrem => Ok(self.udivrem(x, y)?.1),
            Kind::BvSdiv => {
                let ((q, _), sa, sb) = self.signed_divrem(x, y)?;
                let sign = self.xor(sa, sb)?;
                self.negate_if(&q, sign)
            }
            Kind::BvSrem => {
                let ((_, r), sa, _) = self.signed_divrem(x, y)?;
                self.negate_if(&r, sa)
            }
            _ => {
                let ((_, u), sa, sb) = self.signed_divrem(x, y)?;
                let signed_u = self.negate_if(&u, sa)?;
                let differ = self.xor(sa, sb)?;
                let addend = y.iter().map(|&b| self.and(differ, b)).collect::<Blast<Vec<_>>>()?;
                let adjusted = self.add(&signed_u, &addend)?;
                let is_zero = self.is_zero(&u)?;
                adjusted.iter().map(|&b| self.and(!is_zero, b)).collect()
            }
        }
    }

    /// `xy mod 2^k = (x mod 2^k)(y mod 2^k) mod 2^k`. Link the original
    /// output literals directly: a term-level extract would itself simplify
    /// to a narrow product and fail to constrain the candidate's fresh bits.
    pub fn refine_prefix(&mut self, terms: &Terms, t: Term, k: usize) -> Blast<()> {
        let start = self.mul_prefix.get(&t).copied().unwrap_or(0);
        debug_assert!(terms.kind(t) == Kind::BvMul && start < k && k < self.bits(t).len());
        let x = self.bits(terms.arg(t, 0))[..k].to_vec();
        let y = self.bits(terms.arg(t, 1))[..k].to_vec();
        let exact = self.mul(&x, &y)?;
        for (i, &e) in exact.iter().enumerate().skip(start) {
            let f = self.bits(t)[i];
            self.add_batch_clause([!f, e], 2 * (k - i))?;
            self.add_batch_clause([f, !e], 2 * (k - i) - 1)?;
        }
        self.mul_prefix.insert(t, k);
        Ok(())
    }

    /// Stage the entire batch before linking any lazy result or removing its
    /// registry entry. A failed circuit leaves only completed definitions.
    pub fn refine_lazy(&mut self, terms: &Terms, batch: &[Term]) -> Blast<()> {
        self.poll()?;
        let mut staged = Vec::with_capacity(batch.len());
        let mut links = 0;
        for &t in batch {
            self.poll()?;
            let args = terms.args(t);
            let (x, y) = (self.word(args[0]), self.word(args[1]));
            let exact = match terms.kind(t) {
                Kind::BvMul => self.mul(&x, &y)?,
                kind => self.divide(kind, &x, &y)?,
            };
            let start = self.mul_prefix.get(&t).copied().unwrap_or(0);
            links += 2 * (exact.len() - start);
            staged.push((start, exact));
        }
        for (&t, (start, exact)) in batch.iter().zip(staged) {
            debug_assert_eq!(self.bits(t).len(), exact.len());
            for (i, e) in exact.into_iter().enumerate().skip(start) {
                let f = self.bits(t)[i];
                self.add_batch_clause([!f, e], links)?;
                self.add_batch_clause([f, !e], links - 1)?;
                links -= 2;
            }
        }
        let mut refined = batch;
        self.lazy.retain(|t| {
            if let Some((head, tail)) = refined.split_first()
                && head == t
            {
                refined = tail;
                self.mul_prefix.remove(t);
                false
            } else {
                true
            }
        });
        debug_assert!(refined.is_empty());
        Ok(())
    }

    fn shift(&mut self, a: &[Lit], amount: &[Lit], left: bool, fill: Lit) -> Blast<Vec<Lit>> {
        let n = a.len();
        let stages = bits_for(n);
        let (low, high) = amount.split_at(stages.min(amount.len()));
        let overflow = self.or_all(high)?;
        self.poll()?;
        let mut value = a.to_vec();
        for (i, &sel) in low.iter().enumerate() {
            self.poll()?;
            if self.as_const(sel) == Some(false) {
                continue;
            }
            let step = 1usize << i;
            let mut next = Vec::with_capacity(n);
            for j in 0..n {
                let src = if left { j.checked_sub(step) } else { j.checked_add(step).filter(|&k| k < n) };
                let shifted = src.map_or(fill, |k| value[k]);
                next.push(self.ite(sel, shifted, value[j])?);
            }
            value = next;
        }
        value.into_iter().map(|bit| self.ite(overflow, fill, bit)).collect()
    }

    /// Find the frontier of a projected shift cone before scheduling any
    /// work. Carry the possible source window through lane boundaries so an
    /// unused half of a concat need not be blasted at all. Bound occurrences
    /// (not just distinct nodes) and depth of the subsequent projection.
    fn slice_frontier(&self, terms: &Terms, t: Term) -> Option<Vec<Term>> {
        let Kind::Extract { hi, lo } = terms.kind(t) else { return None };
        let inner = terms.arg(t, 0);
        if !self.slice_shifts || self.is_blasted(inner) || hi - lo + 1 >= terms.width(inner) {
            return None;
        }
        let mut leaves = Vec::new();
        let mut pending = vec![(inner, lo, hi, 0)];
        let mut shifts = false;
        let mut visits = 0;
        while let Some((word, lo, hi, depth)) = pending.pop() {
            visits += 1;
            if visits > 128 || depth > 16 {
                return None;
            }
            if self.is_blasted(word) {
                continue;
            }
            let args = terms.args(word);
            let d = depth + 1;
            match terms.kind(word) {
                Kind::Extract { lo: offset, .. } => pending.push((args[0], lo + offset, hi + offset, d)),
                Kind::Concat => {
                    let split = terms.width(args[1]);
                    if hi >= split {
                        pending.push((args[0], lo.saturating_sub(split), hi - split, d));
                    }
                    if lo < split {
                        pending.push((args[1], lo, hi.min(split - 1), d));
                    }
                }
                Kind::SignExt(_) => {
                    let sign = terms.width(args[0]) - 1;
                    pending.push((args[0], lo.min(sign), hi.min(sign), d));
                }
                Kind::Ite => {
                    leaves.push(args[0]);
                    pending.push((args[1], lo, hi, d));
                    pending.push((args[2], lo, hi, d));
                }
                Kind::BvNot | Kind::BvAnd | Kind::BvOr | Kind::BvXor => {
                    pending.extend(args.iter().map(|&a| (a, lo, hi, d)));
                }
                Kind::BvShl | Kind::BvLshr | Kind::BvAshr => {
                    shifts = true;
                    // Every bit of the selector participates, including the
                    // portion beyond ceil(log2(width)).
                    leaves.push(args[1]);
                    let (lo, hi) = if terms.kind(word) == Kind::BvShl { (0, hi) } else { (lo, terms.width(word) - 1) };
                    pending.push((args[0], lo, hi, d));
                }
                _ => leaves.push(word),
            }
        }
        shifts.then_some(leaves)
    }

    /// Sorted, distinct positions in little-endian order. Only complete
    /// words at the frontier and the final extract receive cache slots.
    fn project(&mut self, terms: &Terms, t: Term, mut demand: Vec<usize>) -> Blast<Vec<Lit>> {
        self.poll()?;
        if demand.is_empty() {
            return Ok(Vec::new());
        }
        if self.is_blasted(t) {
            let bits = self.bits(t);
            return Ok(demand.into_iter().map(|i| bits[i]).collect());
        }
        let a = terms.args(t);
        match terms.kind(t) {
            Kind::Extract { lo, .. } => {
                for j in &mut demand {
                    *j += lo as usize;
                }
                self.project(terms, a[0], demand)
            }
            Kind::Concat => {
                let split = terms.width(a[1]) as usize;
                let mut high = demand.split_off(demand.partition_point(|&j| j < split));
                for j in &mut high {
                    *j -= split;
                }
                let mut result = self.project(terms, a[1], demand)?;
                result.extend(self.project(terms, a[0], high)?);
                Ok(result)
            }
            Kind::SignExt(_) => {
                let len = demand.len();
                let sign = terms.width(a[0]) as usize - 1;
                if demand[len - 1] > sign {
                    demand.truncate(demand.partition_point(|&j| j < sign));
                    demand.push(sign);
                }
                let mut result = self.project(terms, a[0], demand)?;
                result.resize(len, *result.last().expect("nonempty projection"));
                Ok(result)
            }
            Kind::BvNot => {
                let mut result = self.project(terms, a[0], demand)?;
                for bit in &mut result {
                    *bit = !*bit;
                }
                Ok(result)
            }
            kind @ (Kind::Ite | Kind::BvAnd | Kind::BvOr | Kind::BvXor) => {
                let offset = usize::from(kind == Kind::Ite);
                let mut x = self.project(terms, a[offset], demand.clone())?;
                let y = self.project(terms, a[offset + 1], demand)?;
                for (u, v) in x.iter_mut().zip(y) {
                    *u = match kind {
                        Kind::Ite => self.ite(self.lit(a[0]), *u, v)?,
                        Kind::BvAnd => self.and(*u, v)?,
                        Kind::BvOr => self.or(*u, v)?,
                        _ => self.xor(*u, v)?,
                    };
                }
                Ok(x)
            }
            Kind::BvShl | Kind::BvLshr | Kind::BvAshr => self.shift_slice(terms, t, demand),
            _ => unreachable!("projection frontier must be fully encoded"),
        }
    }

    /// Propagate output demand through each mux stage *before* asking the
    /// source for bits. A nested shift therefore gets only surviving lanes.
    fn shift_slice(&mut self, terms: &Terms, t: Term, mut demanded: Vec<usize>) -> Blast<Vec<Lit>> {
        let src = terms.arg(t, 0);
        let amount = self.word(terms.arg(t, 1));
        let n = terms.width(src) as usize;
        let left = terms.kind(t) == Kind::BvShl;
        let signed = terms.kind(t) == Kind::BvAshr;
        let out_len = demanded.len();
        let (low, high) = amount.split_at(bits_for(n).min(amount.len()));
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
                break;
            }
        }
        if high.iter().any(|&s| self.as_const(s) == Some(true)) {
            demanded.clear();
        }
        // Arithmetic fill always comes from the original source sign, even
        // if all surviving source positions were shifted out.
        if signed && demanded.last() != Some(&(n - 1)) {
            demanded.push(n - 1);
        }
        let mut cur_values = self.project(terms, src, demanded.clone())?;
        let fill = if signed { *cur_values.last().expect("sign source") } else { !self.t };
        self.sliced_shifts += 1;
        if cur_values.iter().all(|&bit| bit == fill) {
            return Ok(vec![fill; out_len]);
        }
        let overflow = self.or_all(high)?;
        self.poll()?;
        let mut cur_indices = demanded;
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
                    self.ite(sel, shifted, cur_values[keep_cursor])?
                };
                next_values.push(bit);
            }
            cur_indices = out_indices;
            cur_values = next_values;
            self.poll()?;
        }
        // With no active low stage the extra sign source was not consumed.
        cur_values.truncate(out_len);
        debug_assert_eq!(cur_values.len(), out_len);
        cur_values.into_iter().map(|bit| self.ite(overflow, fill, bit)).collect()
    }

    /// `amount mod n` in `bits_for(n)` bits.
    fn amount_mod(&mut self, amount: &[Lit], n: usize) -> Blast<Vec<Lit>> {
        self.poll()?;
        let stages = bits_for(n);
        if n.is_power_of_two() {
            let mut out = amount[..stages.min(amount.len())].to_vec();
            out.resize(stages, !self.t);
            return Ok(out);
        }
        let wide = amount.len().max(stages + 1);
        let mut x = amount.to_vec();
        x.resize(wide, !self.t);
        let modulus = self.const_bits(&BvVal::from_u64(n as u64, wide as u32));
        let (_, mut r) = self.udivrem(&x, &modulus)?;
        r.truncate(stages);
        Ok(r)
    }

    fn rotate(&mut self, a: &[Lit], amount: &[Lit], left: bool) -> Blast<Vec<Lit>> {
        let n = a.len();
        if n == 1 {
            return Ok(a.to_vec());
        }
        let k = self.amount_mod(amount, n)?;
        let mut value = a.to_vec();
        for (i, &sel) in k.iter().enumerate() {
            self.poll()?;
            if self.as_const(sel) == Some(false) {
                continue;
            }
            let step = (1usize << i) % n;
            let mut next = Vec::with_capacity(n);
            for j in 0..n {
                let src = if left { (j + n - step) % n } else { (j + step) % n };
                next.push(self.ite(sel, value[src], value[j])?);
            }
            value = next;
        }
        Ok(value)
    }

    // ------------------------------------------------------------------
    // Terms

    /// Blasts `root` and everything below it. Array-sorted subterms get no bits; their
    /// Boolean and bit-vector operands (store indices and values, `ite` conditions,
    /// constant-array values) are blasted so the theories can read their values.
    pub fn blast(&mut self, terms: &Terms, root: Term) -> Blast<()> {
        self.poll()?;
        let mut stack = vec![(root, false)];
        let mut slices = Vec::new();
        while let Some((t, ready)) = stack.pop() {
            if self.is_blasted(t) {
                continue;
            }
            if !ready {
                stack.push((t, true));
                if let Some(frontier) = self.slice_frontier(terms, t) {
                    slices.push(t);
                    stack.extend(frontier.into_iter().map(|a| (a, false)));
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
            self.poll()?;
            if slices.last() == Some(&t) {
                slices.pop();
                let Kind::Extract { hi, lo } = terms.kind(t) else { unreachable!() };
                let bits = self.project(terms, terms.arg(t, 0), (lo as usize..=hi as usize).collect())?;
                self.poll()?;
                self.set_bits(t, &bits);
                continue;
            }
            let bits = self.encode(terms, t)?;
            self.set_bits(t, &bits);
        }
        Ok(())
    }

    fn encode(&mut self, terms: &Terms, t: Term) -> Blast<Vec<Lit>> {
        let args = terms.args(t);
        let w = terms.width(t) as usize;
        let mut lazy = false;
        let bits = match terms.kind(t) {
            Kind::Bool(b) => vec![self.constant(b)],
            Kind::Const(_) => terms.bv_value(t).map_or_else(Vec::new, |v| self.const_bits(v)),
            Kind::Var(_) => match terms.sort(t) {
                Sort::Bool | Sort::BitVec(_) | Sort::Fp(_) => (0..w).map(|_| self.fresh()).collect(),
                Sort::RoundingMode => self.rounding_mode_word()?,
                Sort::Array { .. } => Vec::new(),
            },
            Kind::Not => vec![!self.word(args[0])[0]],
            Kind::And => {
                let lits: Vec<Lit> = args.iter().map(|&a| self.lit(a)).collect();
                vec![self.and_all(&lits)?]
            }
            Kind::Or => {
                let lits: Vec<Lit> = args.iter().map(|&a| self.lit(a)).collect();
                vec![self.or_all(&lits)?]
            }
            Kind::Xor => {
                let (a, b) = (self.word(args[0])[0], self.word(args[1])[0]);
                vec![self.xor(a, b)?]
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
                    let magnitude = self.abs_word(&x)?;
                    self.poll()?;
                    return Ok(magnitude);
                }
                let c = self.word(args[0])[0];
                let (x, y) = (self.word(args[1]), self.word(args[2]));
                x.iter().zip(&y).map(|(&a, &b)| self.ite(c, a, b)).collect::<Blast<_>>()?
            }
            Kind::Eq => match terms.sort(args[0]) {
                Sort::Array { .. } => vec![self.fresh()],
                // Every NaN encoding is the one NaN.
                Sort::Fp(f) => {
                    let (x, y) = (self.word(args[0]), self.word(args[1]));
                    let (x, y) = (self.fp_canonical(f, &x)?, self.fp_canonical(f, &y)?);
                    vec![self.equal(&x, &y)?]
                }
                Sort::Bool | Sort::BitVec(_) | Sort::RoundingMode => {
                    let (x, y) = (self.word(args[0]), self.word(args[1]));
                    vec![self.equal(&x, &y)?]
                }
            },
            Kind::BvNot => self.word(args[0]).iter().map(|&l| !l).collect(),
            Kind::BvNeg => {
                let x = self.word(args[0]);
                self.neg(&x)?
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
                    .collect::<Blast<_>>()?
            }
            Kind::BvAdd => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                self.add(&x, &y)?
            }
            Kind::BvSub => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                self.sub(&x, &y)?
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
                    lazy = true;
                    let zero = !self.t;
                    (0..w).map(|i| if i < width { self.fresh() } else { zero }).collect()
                } else {
                    self.mul(&x, &y)?
                }
            }
            Kind::BvUdiv | Kind::BvUrem | Kind::BvSdiv | Kind::BvSrem | Kind::BvSmod => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                if w >= self.lazy_div_width && y.iter().any(|&l| self.as_const(l).is_none()) {
                    lazy = true;
                    (0..w).map(|_| self.fresh()).collect()
                } else {
                    self.divide(terms.kind(t), &x, &y)?
                }
            }
            Kind::BvShl | Kind::BvLshr | Kind::BvAshr => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                let kind = terms.kind(t);
                let fill = if kind == Kind::BvAshr { x[w - 1] } else { !self.t };
                self.shift(&x, &y, kind == Kind::BvShl, fill)?
            }
            Kind::BvRol | Kind::BvRor => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                self.rotate(&x, &y, terms.kind(t) == Kind::BvRol)?
            }
            Kind::BvUlt => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                // A comparison of operands that are also subtracted is that subtraction's
                // borrow, as the top bit of a widened difference (which the rewriter turns
                // into this comparison) was: sharing its carry chain keeps the link CDCL
                // needs between a guard and the difference it guards.
                let lit = if terms.find(Kind::BvSub, &[args[0], args[1]]).is_some() {
                    self.borrow(&x, &y)?
                } else {
                    self.less(&x, &y, false, false)?
                };
                vec![lit]
            }
            Kind::BvSlt => {
                let (x, y) = (self.word(args[0]), self.word(args[1]));
                vec![self.less(&x, &y, true, false)?]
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
            Kind::Select => (0..w).map(|_| self.fresh()).collect(),
            Kind::Apply(_) => {
                if terms.sort(t) == Sort::RoundingMode {
                    self.rounding_mode_word()?
                } else {
                    (0..w).map(|_| self.fresh()).collect()
                }
            }
            Kind::RomRead { rom, bytes, endian } => match self.inline_rom(terms, t, rom, bytes, endian)? {
                Some(bits) => bits,
                None => {
                    lazy = true;
                    (0..w).map(|_| self.fresh()).collect()
                }
            },
            Kind::Store | Kind::ConstArray | Kind::RomArray { .. } => Vec::new(),
            Kind::Fp(op) => self.encode_fp(terms, t, op)?,
        };
        self.poll()?;
        // Register theory symbols only when the caller can install their bits.
        match terms.kind(t) {
            Kind::Select => self.selects.push(t),
            Kind::Apply(_) => self.applies.push(t),
            Kind::Eq if terms.sort(args[0]).is_array() => self.array_eqs.push(t),
            Kind::RomRead { .. } if lazy => self.lazy_roms.push(t),
            _ if lazy => self.lazy.push(t),
            _ => {}
        }
        Ok(bits)
    }

    /// Fresh bits of a rounding mode: a code at most 4.
    fn rounding_mode_word(&mut self) -> Blast<Vec<Lit>> {
        let bits: Vec<Lit> = (0..3).map(|_| self.fresh()).collect();
        self.add_batch_clause([!bits[2], !bits[1]], 2)?;
        self.add_batch_clause([!bits[2], !bits[0]], 1)?;
        Ok(bits)
    }

    fn inline_rom(
        &mut self,
        terms: &Terms,
        t: Term,
        rom: crate::rom::RomId,
        bytes: u32,
        endian: Endian,
    ) -> Blast<Option<Vec<Lit>>> {
        let addr = terms.arg(t, 0);
        let aw = terms.width(addr);
        let w = 8 * bytes as usize;
        let candidates = terms.raw_domain(addr).values(aw, self.rom_inline_limit);
        let Some(candidates) = candidates.filter(|c| !c.is_empty()) else { return Ok(None) };
        // The domain covers every possible address, so the last candidate needs no test.
        let table = terms.rom(rom);
        let address = self.bits(addr).to_vec();
        let values: Vec<u64> = candidates.iter().map(|&a| table.read_u64(a, bytes, endian, aw)).collect();
        let (last, rest) = values.split_last().unwrap_or((&0, &[]));
        let mut out: Vec<Lit> = (0..w).map(|i| self.constant(last >> i & 1 == 1)).collect();
        for (&a, &v) in candidates.iter().zip(rest) {
            let hit = self.equal_const(&address, a)?;
            for (i, bit) in out.iter_mut().enumerate() {
                let value = self.constant(v >> i & 1 == 1);
                *bit = self.ite(hit, value, *bit)?;
            }
        }
        Ok(Some(out))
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
    fn metered_words_stop_without_publishing_a_partial_result() {
        let mut terms = Terms::new();
        let x = terms.declare_bv("x", 129);
        let y = terms.declare_bv("y", 129);
        let d = terms.bv_u64(13, 129);
        let low = terms.extract(x, 63, 0);
        let narrow = terms.zext(low, 65);
        let words = [
            terms.bvmul(x, y),
            terms.bvudiv(x, y),
            terms.bvurem(x, d),
            terms.bvudiv(narrow, y),
            terms.bvsdiv(x, y),
            terms.bvsrem(x, y),
            terms.bvsmod(x, y),
            terms.bvrol(x, y),
            terms.bvror(x, y),
            terms.bvshl(x, y),
        ];
        for word in words {
            for stop in [GateLimit::Lifetime, GateLimit::Ticks] {
                let mut b = Blaster::new(CnfSink::default(), if stop == GateLimit::Lifetime { 7 } else { 8 }, 0);
                b.begin_check(0, (stop == GateLimit::Ticks).then_some(31));
                assert_eq!(b.blast(&terms, word), Err(stop), "{:?}", terms.kind(word));
                assert_eq!(b.gate_count, 7);
                assert!(!b.is_blasted(word));
                assert!(b.divs.is_empty());
                assert!(b.lazy.is_empty());
            }
        }
    }

    #[test]
    fn lazy_batch_links_nothing_until_every_circuit_is_ready() {
        let mut terms = Terms::new();
        let x = terms.declare_bv("x", 8);
        let y = terms.declare_bv("y", 8);
        let product = terms.bvmul(x, y);
        let quotient = terms.bvudiv(x, y);
        let remainder = terms.bvurem(x, y);
        let batch = [product, quotient, remainder];
        let mut b = Blaster::new(CnfSink::default(), u64::MAX, 0);
        b.lazy_mul_width = 1;
        b.lazy_div_width = 1;
        for &t in &batch {
            b.blast(&terms, t).unwrap();
        }
        let (a, d) = (b.word(x), b.word(y));
        let exact = b.mul(&a, &d).unwrap();
        b.gate_limit = b.gate_count;
        let before = b.sink.cnf.num_clauses();
        assert_eq!(b.refine_lazy(&terms, &batch), Err(GateLimit::Lifetime));
        assert_eq!(b.lazy, batch);
        assert_eq!(b.sink.cnf.num_clauses(), before);
        assert!(b.divs.is_empty());
        b.gate_limit = u64::MAX;
        b.refine_lazy(&terms, &batch).unwrap();
        assert!(b.lazy.is_empty());
        assert_eq!(b.divs.len(), 1);
        let (q, r) = &b.divs[&(a, d)];
        let mut links = b.sink.cnf.clauses().skip(b.sink.cnf.num_clauses() - 48);
        for (t, word) in batch.into_iter().zip([&exact, q, r]) {
            for (&f, &e) in b.bits(t).iter().zip(word) {
                assert_eq!(links.next().unwrap(), [!f, e]);
                assert_eq!(links.next().unwrap(), [f, !e]);
            }
        }
    }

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
    fn nested_lane_projections_match_full_barrels_for_every_selector() {
        use sat_types::Status;
        for signed in [false, true] {
            let mut t = Terms::new();
            let x = t.declare_bv("x", 7);
            let amount = t.declare_bv("amount", 7);
            let lane = if signed { t.bvashr(x, amount) } else { t.bvlshr(x, amount) };
            let unused = t.declare_bv("unused", 7);
            let other = t.bvudiv(unused, x);
            let packed = t.concat(other, lane);
            let index = t.declare_bv("index", 14);
            let moved = t.bvshl(packed, index);
            let result = t.extract(moved, 5, 2);
            let mut b = Blaster::new(CnfSink::default(), u64::MAX, 0);
            b.blast(&t, result).unwrap();
            assert_eq!(b.sliced_shifts, 2);
            for skipped in [other, unused, lane, packed, moved] {
                assert!(!b.is_blasted(skipped));
            }
            b.slice_shifts = false;
            b.blast(&t, moved).unwrap();
            let projected: [Lit; 4] = b.bits(result).try_into().unwrap();
            let full: [Lit; 4] = b.bits(moved)[2..=5].try_into().unwrap();
            let different = !b.equal(&projected, &full).unwrap();
            let mut cdcl = sat_cdcl::Solver::default();
            cdcl.add_cnf(&b.sink.cnf);
            assert_eq!(cdcl.solve_with_assumptions(&[different]), Status::Unsat);
        }
    }

    #[test]
    fn arithmetic_fill_does_not_add_a_lane_when_low_selector_is_zero() {
        let mut t = Terms::new();
        let x = t.declare_bv("x", 9);
        let high = t.declare_bv("high", 5);
        let zero = t.bv_zero(4);
        let amount = t.concat(high, zero);
        let shift = t.bvashr(x, amount);
        let lane = t.extract(shift, 3, 1);
        let mut b = Blaster::new(CnfSink::default(), u64::MAX, 0);
        b.blast(&t, lane).unwrap();
        assert_eq!(b.bits(lane).len(), 3);
        let mut cdcl = sat_cdcl::Solver::default();
        cdcl.add_cnf(&b.sink.cnf);
        for sign in [false, true] {
            let mut pins = vec![b.bits(high)[4], if sign { b.bits(x)[8] } else { !b.bits(x)[8] }];
            pins.extend(b.bits(lane).iter().map(|&bit| if sign { bit } else { !bit }));
            assert_eq!(cdcl.solve_with_assumptions(&pins), sat_types::Status::Sat);
            pins[2] = !pins[2];
            assert_eq!(cdcl.solve_with_assumptions(&pins), sat_types::Status::Unsat);
        }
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
