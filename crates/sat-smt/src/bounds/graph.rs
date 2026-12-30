//! Signed and unsigned integer lifts have distinct vertices. BV operations
//! stay modular until bounds prove a carry/borrow or rule out signed overflow.
//! A read is an opaque word: no edge is inferred from the order of its indices.

use super::affine::Form;
use crate::linear_bridge::Meter;
use crate::term::FxMap;
use crate::{Kind, Term, Terms};
use std::cell::{Cell, OnceCell};
use std::collections::VecDeque;

type Id = usize;
const ZERO: Id = 0;
const VERTICES: usize = 256;
const EDGES: usize = 2048;
const DISEQUALITIES: usize = 128;
const ROUNDS: usize = 3;
const PATH_PASSES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FailKind {
    Meter,
    Vertices,
    Edges,
    Disequalities,
    Overflow,
    Width,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GraphStatus {
    Ok,
    Refuted,
    Failed(FailKind),
}

fn modulus(width: u32) -> Option<i128> {
    (1..=72).contains(&width).then_some(())?;
    1i128.checked_shl(width)
}

#[derive(Clone, Copy)]
enum Relation {
    Lt,
    Le,
    Eq,
    Ne,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lift {
    Unsigned,
    Signed,
}

#[derive(Clone, Copy)]
pub(super) struct Comparison {
    left: Term,
    right: Term,
    relation: Relation,
    lift: Lift,
}

pub(super) fn strip_zext(terms: &Terms, x: Term) -> Term {
    if terms.kind(x) == Kind::Concat && terms.bv_value(terms.arg(x, 0)).is_some_and(|c| c.is_zero()) {
        terms.arg(x, 1)
    } else {
        x
    }
}

pub(super) fn store_read(terms: &Terms, t: Term) -> bool {
    let t = strip_zext(terms, t);
    terms.kind(t) == Kind::Select && terms.kind(terms.arg(t, 0)) == Kind::Store
}

fn arithmetic(terms: &Terms, x: Term) -> bool {
    matches!(
        terms.kind(strip_zext(terms, x)),
        Kind::Var(_) | Kind::Const(_) | Kind::BvAdd | Kind::BvSub | Kind::Concat | Kind::Extract { .. } | Kind::Select
    )
}

impl Comparison {
    pub(super) fn parse(terms: &Terms, root: Term) -> Option<Self> {
        let negated = terms.kind(root) == Kind::Not;
        let atom = if negated { terms.arg(root, 0) } else { root };
        let (relation, swap) = match (terms.kind(atom), negated) {
            (Kind::BvUlt | Kind::BvSlt, false) => (Relation::Lt, false),
            // Both <= operators are represented as !(b < a).
            (Kind::BvUlt | Kind::BvSlt, true) => (Relation::Le, true),
            (Kind::Eq, false) => (Relation::Eq, false),
            (Kind::Eq, true) => (Relation::Ne, false),
            _ => return None,
        };
        let left = terms.arg(atom, usize::from(swap));
        let right = terms.arg(atom, usize::from(!swap));
        if !terms.sort(left).is_bv() {
            return None;
        }
        modulus(terms.width(left))?;
        let lift = if terms.kind(atom) == Kind::BvSlt { Lift::Signed } else { Lift::Unsigned };
        Some(Self { left, right, relation, lift })
    }

    /// Inequalities on reads can support other comparisons. Direct ROW
    /// equalities remain targets, never premises for forwarding themselves.
    pub(super) fn premise(terms: &Terms, root: Term) -> Option<Self> {
        let fact = Self::parse(terms, root)?;
        if matches!(fact.relation, Relation::Eq | Relation::Ne)
            && (store_read(terms, fact.left) || store_read(terms, fact.right))
        {
            return None;
        }
        (arithmetic(terms, fact.left) && arithmetic(terms, fact.right)).then_some(fact)
    }

    pub(super) fn left(self) -> Term {
        self.left
    }

    pub(super) fn right(self) -> Term {
        self.right
    }

    pub(super) fn is_guard(self, terms: &Terms) -> bool {
        matches!(self.relation, Relation::Lt | Relation::Le)
            || matches!(self.relation, Relation::Ne)
                && (terms.has_stores
                    || [self.left, self.right].iter().any(|&x| terms.bv_value(x).is_some_and(|c| c.is_zero())))
    }

    pub(super) fn negated(self) -> Self {
        match self.relation {
            Relation::Lt => Self { left: self.right, right: self.left, relation: Relation::Le, ..self },
            Relation::Le => Self { left: self.right, right: self.left, relation: Relation::Lt, ..self },
            Relation::Eq => Self { relation: Relation::Ne, ..self },
            Relation::Ne => Self { relation: Relation::Eq, ..self },
        }
    }

    pub(super) fn parse_le_from_parts(terms: &Terms, left: Term, right: Term) -> Option<Self> {
        if !terms.sort(left).is_bv() || !terms.sort(right).is_bv() || terms.width(left) != terms.width(right) {
            return None;
        }
        modulus(terms.width(left))?;
        (arithmetic(terms, left) && arithmetic(terms, right)).then_some(Self {
            left,
            right,
            relation: Relation::Le,
            lift: Lift::Unsigned,
        })
    }

    /// A single standalone guard with no domains or other premises is
    /// satisfiable when it compares an unconstrained variable to a distinct
    /// unconstrained variable or a non-boundary constant.
    pub(super) fn is_trivial_single(self, terms: &Terms) -> bool {
        let plain = |x| {
            (matches!(terms.kind(x), Kind::Var(_))
                || (terms.kind(x) == Kind::Select && matches!(terms.kind(terms.arg(x, 0)), Kind::Var(_))))
                && terms.domain(x).is_none_or(|d| *d == crate::domain::Domain::top(terms.width(x)))
        };
        match (plain(self.left), plain(self.right)) {
            (true, true) => self.left != self.right,
            _ if self.lift == Lift::Signed => false,
            (true, false) => terms.bv_value(self.right).is_some_and(|v| match self.relation {
                Relation::Lt => !v.is_zero(),
                Relation::Le | Relation::Ne => true,
                Relation::Eq => false,
            }),
            (false, true) => terms.bv_value(self.left).is_some_and(|v| match self.relation {
                Relation::Lt => !v.is_ones(),
                Relation::Le | Relation::Ne => true,
                Relation::Eq => false,
            }),
            (false, false) => false,
        }
    }
}

#[derive(Clone, Copy)]
struct Edge {
    y: Id,
    upper: i128,
}

#[derive(Clone, Copy)]
struct Modular {
    z: Id,
    x: Id,
    y: Id,
    subtract: bool,
    modulus: i128,
}

/// `signed = unsigned` or `signed = unsigned - modulus`. Neither
/// conversion is available until at least one lift proves the sign.
#[derive(Clone, Copy)]
struct SignLink {
    signed: Id,
    unsigned: Id,
    modulus: i128,
}

/// The exact integer equation `z = x + y + offset`. For a subtraction
/// `d = a - b + borrow*M`, store `a = d + b - borrow*M` here.
#[derive(Clone, Copy)]
pub(super) struct Sum {
    pub(super) z: Id,
    pub(super) x: Id,
    pub(super) y: Id,
    pub(super) offset: i128,
}

#[derive(Clone, Copy)]
struct Prefix {
    word: Id,
    high: Id,
    low: Option<Id>,
    scale: i128,
}

#[derive(Clone, Copy)]
pub(super) enum Definition {
    Atom,
    Constant(i128),
    Arithmetic { x: Id, y: Id, subtract: bool, offset: i128 },
}

pub(super) struct Graph<'m> {
    pub(super) meter: &'m Meter<'m>,
    ids: FxMap<Term, Id>,
    signed_ids: FxMap<Term, Id>,
    signs: Vec<SignLink>,
    signed_operations: Vec<Modular>,
    pub(super) definitions: Vec<Definition>,
    edges: Vec<Edge>,
    adj: Vec<Vec<usize>>,
    rev_adj: Vec<Vec<(Id, usize)>>,
    slots: FxMap<(Id, Id), usize>,
    // Cached distances through ZERO are computed once per round (`from_zero`
    // holds ZERO -> v = -lo(v), `to_zero` holds v -> ZERO = hi(v)). Per-vertex
    // `rows` search only non-ZERO edges, staying within each local component.
    from_zero: OnceCell<Vec<i128>>,
    to_zero: OnceCell<Vec<i128>>,
    rows: Vec<OnceCell<Vec<i128>>>,
    operations: Vec<Modular>,
    resolved: Vec<Sum>,
    extra_le: Vec<(Id, Id, Id)>,
    eq_links: Vec<(Id, Id)>,
    prefixes: Vec<Prefix>,
    different: Vec<(Id, Id)>,
    changed: bool,
    dirty: bool,
    refuted_flag: Cell<bool>,
    last_fail: Cell<Option<FailKind>>,
}

impl<'m> Graph<'m> {
    pub(super) fn new(meter: &'m Meter<'m>) -> Self {
        Self {
            meter,
            ids: FxMap::default(),
            signed_ids: FxMap::default(),
            signs: Vec::new(),
            signed_operations: Vec::new(),
            definitions: vec![Definition::Constant(0)],
            edges: Vec::new(),
            adj: vec![Vec::new()],
            rev_adj: vec![Vec::new()],
            slots: FxMap::default(),
            from_zero: OnceCell::new(),
            to_zero: OnceCell::new(),
            rows: vec![OnceCell::new()],
            operations: Vec::new(),
            resolved: Vec::new(),
            extra_le: Vec::new(),
            eq_links: Vec::new(),
            prefixes: Vec::new(),
            different: Vec::new(),
            changed: false,
            dirty: false,
            refuted_flag: Cell::new(false),
            last_fail: Cell::new(None),
        }
    }

    pub(super) fn last_fail(&self) -> FailKind {
        self.last_fail.get().unwrap_or(FailKind::Meter)
    }

    pub(super) fn is_refuted(&self) -> bool {
        self.refuted_flag.get()
    }

    fn fail<T>(&self, kind: FailKind) -> Option<T> {
        if self.last_fail.get().is_none() {
            self.last_fail.set(Some(kind));
        }
        None
    }

    fn invalidate_caches(&mut self) {
        if self.dirty {
            self.from_zero.take();
            self.to_zero.take();
            for row in &mut self.rows {
                row.take();
            }
            self.dirty = false;
        }
    }

    fn charge(&self, n: usize) -> Option<()> {
        if self.meter.charge(n) { Some(()) } else { self.fail(FailKind::Meter) }
    }

    /// `x - y <= upper`. A duplicate edge only tightens.
    fn edge(&mut self, x: Id, y: Id, upper: i128) -> Option<()> {
        self.charge(1)?;
        if x == y {
            if upper < 0 {
                self.refuted_flag.set(true);
            }
            return Some(());
        }
        if let Some(&slot) = self.slots.get(&(x, y)) {
            if upper < self.edges[slot].upper {
                self.edges[slot].upper = upper;
                self.changed = true;
                self.dirty = true;
            }
        } else {
            if self.edges.len() >= EDGES {
                return self.fail(FailKind::Edges);
            }
            let slot = self.edges.len();
            self.slots.insert((x, y), slot);
            self.edges.push(Edge { y, upper });
            self.adj[x].push(slot);
            self.rev_adj[y].push((x, slot));
            self.changed = true;
            self.dirty = true;
        }
        Some(())
    }

    fn range(&mut self, x: Id, y: Id, lo: i128, hi: i128) -> Option<()> {
        self.edge(x, y, hi)?;
        let neg = lo.checked_neg().or_else(|| self.fail(FailKind::Overflow))?;
        self.edge(y, x, neg)
    }

    fn vertex(&mut self) -> Option<Id> {
        let z = self.definitions.len();
        if z >= VERTICES {
            return self.fail(FailKind::Vertices);
        }
        self.definitions.push(Definition::Atom);
        self.adj.push(Vec::new());
        self.rev_adj.push(Vec::new());
        self.rows.push(OnceCell::new());
        self.from_zero.take();
        self.to_zero.take();
        for row in &mut self.rows {
            row.take();
        }
        self.dirty = false;
        Some(z)
    }

    /// Registration reserves the vertex before descending, bounding even a
    /// path through a deeply shared sum by the vertex cap.
    fn register(&mut self, terms: &Terms, term: Term) -> Option<Id> {
        self.charge(1)?;
        if let Some(&id) = self.ids.get(&term) {
            return Some(id);
        }
        let m = modulus(terms.width(term)).or_else(|| self.fail(FailKind::Width))?;
        let z = self.vertex()?;
        self.ids.insert(term, z);
        if let Some(c) = terms.bv_value(term) {
            let value = c
                .limbs()
                .iter()
                .rev()
                .try_fold(0i128, |v, &limb| v.checked_mul(1i128 << 64)?.checked_add(i128::from(limb)))
                .or_else(|| self.fail(FailKind::Overflow))?;
            self.definitions[z] = Definition::Constant(value);
            self.range(z, ZERO, value, value)?;
            return Some(z);
        }
        let (lo, hi) = match terms.domain(term) {
            Some(domain) => (i128::from(domain.lo), i128::from(domain.hi)),
            None => (0, m.checked_sub(1).or_else(|| self.fail(FailKind::Overflow))?),
        };
        self.range(z, ZERO, lo, hi)?;
        match terms.kind(term) {
            Kind::BvAdd | Kind::BvSub => {
                let x = self.register(terms, terms.arg(term, 0))?;
                let y = self.register(terms, terms.arg(term, 1))?;
                let subtract = terms.kind(term) == Kind::BvSub;
                self.operations.push(Modular { z, x, y, subtract, modulus: m });
            }
            Kind::Concat => {
                let high = terms.arg(term, 0);
                let low = terms.arg(term, 1);
                let x = self.register(terms, low)?;
                if terms.bv_value(high).is_some_and(|v| v.is_zero()) {
                    // The narrow *result* is preserved, including any wrap.
                    self.range(z, x, 0, 0)?;
                    self.definitions[z] = Definition::Arithmetic { x, y: ZERO, subtract: false, offset: 0 };
                } else {
                    let high = self.register(terms, high)?;
                    let scale = modulus(terms.width(low))?;
                    self.prefixes.push(Prefix { word: z, high, low: Some(x), scale });
                }
            }
            Kind::Extract { hi, lo } if lo > 0 && hi < 72 && hi + 1 == terms.width(terms.arg(term, 0)) => {
                let word = self.register(terms, terms.arg(term, 0))?;
                self.prefixes.push(Prefix { word, high: z, low: None, scale: modulus(lo)? });
            }
            _ => {}
        }
        Some(z)
    }

    fn signed(&mut self, terms: &Terms, term: Term) -> Option<Id> {
        self.charge(1)?;
        if let Some(&id) = self.signed_ids.get(&term) {
            return Some(id);
        }
        let unsigned = self.register(terms, term)?;
        let m = modulus(terms.width(term))?;
        let z = self.vertex()?;
        self.signed_ids.insert(term, z);
        self.range(z, ZERO, -(m / 2), m / 2 - 1)?;
        self.signs.push(SignLink { signed: z, unsigned, modulus: m });
        if matches!(terms.kind(term), Kind::BvAdd | Kind::BvSub) {
            let x = self.signed(terms, terms.arg(term, 0))?;
            let y = self.signed(terms, terms.arg(term, 1))?;
            let subtract = terms.kind(term) == Kind::BvSub;
            self.signed_operations.push(Modular { z, x, y, subtract, modulus: m });
        }
        Some(z)
    }

    pub(super) fn clone_fresh(&self) -> Self {
        Self {
            meter: self.meter,
            ids: self.ids.clone(),
            signed_ids: self.signed_ids.clone(),
            signs: self.signs.clone(),
            signed_operations: self.signed_operations.clone(),
            definitions: self.definitions.clone(),
            edges: self.edges.clone(),
            adj: self.adj.clone(),
            rev_adj: self.rev_adj.clone(),
            slots: self.slots.clone(),
            from_zero: OnceCell::new(),
            to_zero: OnceCell::new(),
            rows: vec![OnceCell::new(); self.rows.len()],
            operations: self.operations.clone(),
            resolved: self.resolved.clone(),
            extra_le: self.extra_le.clone(),
            eq_links: self.eq_links.clone(),
            prefixes: self.prefixes.clone(),
            different: self.different.clone(),
            changed: true,
            dirty: true,
            refuted_flag: Cell::new(self.refuted_flag.get()),
            last_fail: Cell::new(None),
        }
    }

    pub(super) fn resolved_sums(&self) -> &[Sum] {
        &self.resolved
    }

    pub(super) fn extra_le(&self) -> &[(Id, Id, Id)] {
        &self.extra_le
    }

    /// Find an equality-equivalent vertex with a resolved `Constant` or
    /// `Arithmetic` definition (excluding vertices already in `seen`).
    pub(super) fn eq_arithmetic_rep(&self, id: Id, seen: &[u64; 4]) -> Option<Id> {
        if self.eq_links.is_empty() || id >= VERTICES {
            return None;
        }
        let mut visited = *seen;
        visited[id / 64] |= 1u64 << (id % 64);
        let mut stack = [0usize; 8];
        let mut sp = 1usize;
        stack[0] = id;
        while sp > 0 {
            sp -= 1;
            let cur = stack[sp];
            for &(a, b) in &self.eq_links {
                self.charge(1)?;
                let next = if a == cur {
                    b
                } else if b == cur {
                    a
                } else {
                    continue;
                };
                if next >= VERTICES || (visited[next / 64] & (1u64 << (next % 64))) != 0 {
                    continue;
                }
                if matches!(self.definitions[next], Definition::Constant(_) | Definition::Arithmetic { .. }) {
                    return Some(next);
                }
                visited[next / 64] |= 1u64 << (next % 64);
                if sp < stack.len() {
                    stack[sp] = next;
                    sp += 1;
                }
            }
        }
        None
    }

    /// Assert the exact integer inequality `a + len <= b` (used only in
    /// ephemeral disjoint-interval guard arms where `len >= 1`).
    pub(super) fn assume_add_le(&mut self, terms: &Terms, a: Term, len: Term, b: Term) -> Option<()> {
        self.invalidate_caches();
        let a_id = self.register(terms, a)?;
        let len_id = self.register(terms, len)?;
        let b_id = self.register(terms, b)?;
        let lo_len = self.lo(len_id)?;
        if lo_len < 1 {
            return None;
        }
        self.extra_le.push((a_id, len_id, b_id));
        let neg = lo_len.checked_neg().or_else(|| self.fail(FailKind::Overflow))?;
        self.edge(a_id, b_id, neg)?;
        Some(())
    }

    pub(super) fn is_positive(&mut self, terms: &Terms, term: Term) -> bool {
        self.invalidate_caches();
        self.register(terms, term).and_then(|id| self.lo(id)).is_some_and(|lo| lo >= 1)
    }

    pub(super) fn contains(&self, term: Term) -> bool {
        self.ids.contains_key(&term)
    }

    pub(super) fn supports_address(&self, terms: &Terms, term: Term) -> bool {
        modulus(terms.width(term)).is_some()
    }

    pub(super) fn demand_address(&mut self, terms: &Terms, term: Term) -> Option<()> {
        if modulus(terms.width(term)).is_some() {
            self.register(terms, term)?;
        }
        Some(())
    }

    fn endpoints(&self, fact: Comparison) -> Option<(Id, Id)> {
        let map = match fact.lift {
            Lift::Unsigned => &self.ids,
            Lift::Signed => &self.signed_ids,
        };
        Some((*map.get(&fact.left)?, *map.get(&fact.right)?))
    }

    pub(super) fn has_comparison(&self, fact: Comparison) -> bool {
        self.endpoints(fact).is_some()
    }

    pub(super) fn demand(&mut self, terms: &Terms, fact: Comparison) -> Option<(Id, Id)> {
        match fact.lift {
            Lift::Unsigned => Some((self.register(terms, fact.left)?, self.register(terms, fact.right)?)),
            Lift::Signed => Some((self.signed(terms, fact.left)?, self.signed(terms, fact.right)?)),
        }
    }

    pub(super) fn assume(&mut self, terms: &Terms, fact: Comparison) -> Option<()> {
        let (x, y) = self.demand(terms, fact)?;
        match fact.relation {
            Relation::Lt => self.edge(x, y, -1),
            Relation::Le => self.edge(x, y, 0),
            Relation::Eq => {
                self.range(x, y, 0, 0)?;
                if x != y && self.eq_links.len() < EDGES {
                    self.eq_links.push((x, y));
                }
                Some(())
            }
            Relation::Ne => {
                if self.different.len() >= DISEQUALITIES {
                    return self.fail(FailKind::Disequalities);
                }
                self.different.push((x, y));
                Some(())
            }
        }
    }

    fn spfa(&self, start: Id, reverse: bool, skip_zero: bool) -> Option<Vec<i128>> {
        let n = self.rows.len();
        self.charge(n)?;
        let mut d = vec![i128::MAX; n];
        let mut in_queue = vec![false; n];
        let mut pops = vec![0usize; n];
        let mut queue = VecDeque::new();
        d[start] = 0;
        in_queue[start] = true;
        queue.push_back(start);
        let max_relax = PATH_PASSES.saturating_mul(self.edges.len()).max(1);
        let mut relaxed = 0usize;
        while let Some(u) = queue.pop_front() {
            in_queue[u] = false;
            if pops[u] >= PATH_PASSES {
                continue;
            }
            pops[u] += 1;
            let du = d[u];
            if reverse {
                for &(from, slot) in &self.rev_adj[u] {
                    if skip_zero && from == ZERO {
                        continue;
                    }
                    if relaxed >= max_relax {
                        break;
                    }
                    self.charge(1)?;
                    relaxed += 1;
                    let next = du.checked_add(self.edges[slot].upper).or_else(|| self.fail(FailKind::Overflow))?;
                    if next < d[from] {
                        if from == start && next < 0 {
                            self.refuted_flag.set(true);
                            return None;
                        }
                        d[from] = next;
                        if !in_queue[from] {
                            in_queue[from] = true;
                            queue.push_back(from);
                        }
                    }
                }
            } else {
                for &slot in &self.adj[u] {
                    let edge = self.edges[slot];
                    if skip_zero && edge.y == ZERO {
                        continue;
                    }
                    if relaxed >= max_relax {
                        break;
                    }
                    self.charge(1)?;
                    relaxed += 1;
                    let next = du.checked_add(edge.upper).or_else(|| self.fail(FailKind::Overflow))?;
                    if next < d[edge.y] {
                        if edge.y == start && next < 0 {
                            self.refuted_flag.set(true);
                            return None;
                        }
                        d[edge.y] = next;
                        if !in_queue[edge.y] {
                            in_queue[edge.y] = true;
                            queue.push_back(edge.y);
                        }
                    }
                }
            }
            if relaxed >= max_relax {
                break;
            }
        }
        Some(d)
    }

    fn zero_forward(&self) -> Option<&[i128]> {
        if self.from_zero.get().is_none() {
            self.from_zero.set(self.spfa(ZERO, false, false)?).ok()?;
        }
        self.from_zero.get().map(Vec::as_slice)
    }

    fn zero_backward(&self) -> Option<&[i128]> {
        if self.to_zero.get().is_none() {
            self.to_zero.set(self.spfa(ZERO, true, false)?).ok()?;
        }
        self.to_zero.get().map(Vec::as_slice)
    }

    /// Every finite distance is already a proof (a sum of retained edges).
    /// Decompose every path into paths avoiding `ZERO` (local component SPFA)
    /// and paths through `ZERO` (`to_zero[x] + from_zero[y]`). Stopping early
    /// loses precision, never soundness.
    pub(super) fn bound(&self, x: Id, y: Id) -> Option<i128> {
        self.charge(1)?;
        if x == y {
            return Some(0);
        }
        if x == ZERO {
            let v = self.zero_forward()?[y];
            return (v != i128::MAX).then_some(v);
        }
        if y == ZERO {
            let v = self.zero_backward()?[x];
            return (v != i128::MAX).then_some(v);
        }
        let via_zero = match (self.zero_backward()?[x], self.zero_forward()?[y]) {
            (a, b) if a != i128::MAX && b != i128::MAX => a.checked_add(b),
            _ => None,
        };
        let local = if self.adj[x].iter().any(|&slot| self.edges[slot].y != ZERO) {
            let row = &self.rows[x];
            if row.get().is_none() {
                row.set(self.spfa(x, false, true)?).ok()?;
            }
            let v = row.get()?[y];
            (v != i128::MAX).then_some(v)
        } else {
            None
        };
        match (local, via_zero) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn lo(&self, x: Id) -> Option<i128> {
        self.bound(ZERO, x)?.checked_neg().or_else(|| self.fail(FailKind::Overflow))
    }

    fn hi(&self, x: Id) -> Option<i128> {
        self.bound(x, ZERO)
    }

    /// An already resolved `u + v = s - offset` also bounds smaller
    /// sums, e.g. `src + j` under `j < n` and a no-wrap `src + n`.
    fn covered_sum(&self, x: Id, y: Id, m: i128) -> Option<bool> {
        for &Sum { z, x: a, y: b, offset } in &self.resolved {
            let upper = self.hi(z)?.checked_sub(offset).or_else(|| self.fail(FailKind::Overflow))?;
            for (p, q) in [(a, b), (b, a)] {
                let delta =
                    self.bound(x, p)?.checked_add(self.bound(y, q)?).or_else(|| self.fail(FailKind::Overflow))?;
                if upper.checked_add(delta).or_else(|| self.fail(FailKind::Overflow))? < m {
                    return Some(true);
                }
            }
        }
        Some(false)
    }

    fn convert_signed(&mut self) -> Option<()> {
        for i in 0..self.signs.len() {
            let SignLink { signed, unsigned, modulus: m } = self.signs[i];
            let half = m / 2;
            if self.hi(unsigned)? < half || self.lo(signed)? >= 0 {
                self.range(signed, unsigned, 0, 0)?;
            } else if self.lo(unsigned)? >= half || self.hi(signed)? < 0 {
                self.range(signed, unsigned, -m, -m)?;
            }
        }
        for i in 0..self.signed_operations.len() {
            let Modular { z, x, y, subtract, modulus: m } = self.signed_operations[i];
            if !matches!(self.definitions[z], Definition::Atom) {
                continue;
            }
            let (lo, hi) = if subtract {
                (self.lo(x)?.checked_sub(self.hi(y)?), self.hi(x)?.checked_sub(self.lo(y)?))
            } else {
                (self.lo(x)?.checked_add(self.lo(y)?), self.hi(x)?.checked_add(self.hi(y)?))
            };
            let (Some(lo), Some(hi)) = (lo, hi) else { return self.fail(FailKind::Overflow) };
            if lo >= -(m / 2) && hi < m / 2 {
                self.lift_exact(x, y, z, subtract, 0)?;
            }
        }
        Some(())
    }

    fn resolve(&mut self, op: Modular) -> Option<()> {
        let Modular { z, x, y, subtract, modulus: m } = op;
        if !matches!(self.definitions[z], Definition::Atom) {
            return Some(());
        }
        let offset = if subtract {
            if self.bound(y, x)? <= 0
                || self.hi(y)?.checked_add(self.hi(z)?).or_else(|| self.fail(FailKind::Overflow))? < m
                || self.covered_sum(y, z, m)?
            {
                0
            } else if self.bound(x, y)? < 0 {
                m
            } else {
                return Some(());
            }
        } else if self.hi(x)?.checked_add(self.hi(y)?).or_else(|| self.fail(FailKind::Overflow))? < m
            || self.bound(x, z)? <= 0
            || self.bound(y, z)? <= 0
        {
            0
        } else if self.lo(x)?.checked_add(self.lo(y)?).or_else(|| self.fail(FailKind::Overflow))? >= m
            || self.bound(z, x)? < 0
            || self.bound(z, y)? < 0
        {
            m.checked_neg().or_else(|| self.fail(FailKind::Overflow))?
        } else if self.covered_sum(x, y, m)? {
            0
        } else {
            return Some(());
        };
        self.lift_exact(x, y, z, subtract, offset)
    }

    /// Only resolved modular relations enter affine expansion: `offset` is
    /// zero with a no-wrap proof, or exactly ±M with a carry/borrow proof.
    fn lift_exact(&mut self, x: Id, y: Id, z: Id, subtract: bool, offset: i128) -> Option<()> {
        self.definitions[z] = Definition::Arithmetic { x, y, subtract, offset };
        let sum = if subtract {
            Sum { z: x, x: z, y, offset: offset.checked_neg().or_else(|| self.fail(FailKind::Overflow))? }
        } else {
            Sum { z, x, y, offset }
        };
        self.resolved.push(sum);
        self.changed = true;
        Some(())
    }

    /// Project all intervals of `z = x + y + offset` back to difference
    /// edges. This includes `i - n <= -64` from a no-borrow `n - i >= 64`.
    fn project(&mut self, sum: Sum) -> Option<()> {
        let Sum { z, x, y, offset } = sum;
        let lo = self
            .lo(x)?
            .checked_add(self.lo(y)?)
            .and_then(|v| v.checked_add(offset))
            .or_else(|| self.fail(FailKind::Overflow))?;
        let hi = self
            .hi(x)?
            .checked_add(self.hi(y)?)
            .and_then(|v| v.checked_add(offset))
            .or_else(|| self.fail(FailKind::Overflow))?;
        self.range(z, ZERO, lo, hi)?;
        for (a, b) in [(x, y), (y, x)] {
            let min = self.lo(b)?.checked_add(offset).or_else(|| self.fail(FailKind::Overflow))?;
            let max = self.hi(b)?.checked_add(offset).or_else(|| self.fail(FailKind::Overflow))?;
            self.range(z, a, min, max)?;
            let a_lo = self.lo(z)?.checked_sub(max).or_else(|| self.fail(FailKind::Overflow))?;
            let a_hi = self.hi(z)?.checked_sub(min).or_else(|| self.fail(FailKind::Overflow))?;
            self.range(a, ZERO, a_lo, a_hi)?;
        }
        Some(())
    }

    fn prefixes(&mut self) -> Option<()> {
        for i in 0..self.prefixes.len() {
            let a = self.prefixes[i];
            let scale = a.scale;
            self.range(a.high, ZERO, self.lo(a.word)? / scale, self.hi(a.word)? / scale)?;
            for j in 0..self.prefixes.len() {
                self.charge(1)?;
                let b = self.prefixes[j];
                if i == j || scale != b.scale {
                    continue;
                }
                // A = scale*Ah + Al. Floor division matters for negative
                // differences: A < concat(Bh,0) implies Ah < Bh.
                let (low_min, low_max) = match (a.low, b.low) {
                    (Some(x), Some(y)) => {
                        let lo = self.bound(y, x)?.checked_neg().or_else(|| self.fail(FailKind::Overflow))?;
                        (lo, self.bound(x, y)?)
                    }
                    (x, y) => {
                        let mask = scale.checked_sub(1).or_else(|| self.fail(FailKind::Overflow))?;
                        let lo = x
                            .map_or(Some(0), |x| self.lo(x))?
                            .checked_sub(y.map_or(Some(mask), |y| self.hi(y))?)
                            .or_else(|| self.fail(FailKind::Overflow))?;
                        let hi = x
                            .map_or(Some(mask), |x| self.hi(x))?
                            .checked_sub(y.map_or(Some(0), |y| self.lo(y))?)
                            .or_else(|| self.fail(FailKind::Overflow))?;
                        (lo, hi)
                    }
                };
                let high = self
                    .bound(a.word, b.word)?
                    .checked_sub(low_min)
                    .or_else(|| self.fail(FailKind::Overflow))?
                    .div_euclid(scale);
                self.edge(a.high, b.high, high)?;
                let full = self
                    .bound(a.high, b.high)?
                    .checked_mul(scale)
                    .and_then(|v| v.checked_add(low_max))
                    .or_else(|| self.fail(FailKind::Overflow))?;
                self.edge(a.word, b.word, full)?;
            }
        }
        Some(())
    }

    pub(super) fn propagate(&mut self) -> GraphStatus {
        self.last_fail.set(None);
        if self.refuted_flag.get() {
            return GraphStatus::Refuted;
        }
        self.invalidate_caches();
        let outcome = self.propagate_inner();
        if self.refuted_flag.get() {
            return GraphStatus::Refuted;
        }
        if outcome.is_none() {
            return GraphStatus::Failed(self.last_fail());
        }
        self.invalidate_caches();
        GraphStatus::Ok
    }

    fn propagate_inner(&mut self) -> Option<()> {
        for _ in 0..ROUNDS {
            self.changed = false;
            for i in 0..self.different.len() {
                let (x, y) = self.different[i];
                // Includes `!(x = 0)` from the builder's `0 < x`.
                if self.bound(x, y)? <= 0 {
                    self.edge(x, y, -1)?;
                } else if self.bound(y, x)? <= 0 {
                    self.edge(y, x, -1)?;
                }
                if self.refuted_flag.get() {
                    return None;
                }
            }
            self.convert_signed()?;
            self.prefixes()?;
            if self.refuted_flag.get() {
                return None;
            }
            for i in 0..self.operations.len() {
                self.resolve(self.operations[i])?;
                if self.refuted_flag.get() {
                    return None;
                }
            }
            for i in 0..self.resolved.len() {
                self.project(self.resolved[i])?;
                if self.refuted_flag.get() {
                    return None;
                }
            }
            if !self.changed {
                break;
            }
            self.invalidate_caches();
        }
        Some(())
    }

    fn at_most(&self, x: Id, y: Id, limit: i128) -> Option<bool> {
        if self.bound(x, y)? <= limit {
            return Some(true);
        }
        let Some(form) = Form::difference(self, x, y) else { return Some(false) };
        form.proves_at_most(self, limit)
    }

    fn distinct(&self, x: Id, y: Id) -> Option<bool> {
        self.meter.charge(self.different.len()).then_some(())?;
        if self.different.iter().any(|&p| p == (x, y) || p == (y, x)) {
            return Some(true);
        }
        Some(self.at_most(x, y, -1)? || self.at_most(y, x, -1)?)
    }

    pub(super) fn prove_equal(&self, a: Term, b: Term) -> bool {
        let (Some(&x), Some(&y)) = (self.ids.get(&a), self.ids.get(&b)) else { return false };
        self.at_most(x, y, 0) == Some(true) && self.at_most(y, x, 0) == Some(true)
    }

    pub(super) fn prove_disequal(&self, a: Term, b: Term) -> bool {
        let (Some(&x), Some(&y)) = (self.ids.get(&a), self.ids.get(&b)) else { return false };
        self.distinct(x, y) == Some(true)
    }

    /// Check the *opposite* of a retained fact, including when both
    /// directions have become provable in a contradictory scope.
    pub(super) fn refuted(&self, fact: Comparison) -> Option<bool> {
        let (x, y) = self.endpoints(fact)?;
        match fact.relation {
            Relation::Lt => self.at_most(y, x, 0),
            Relation::Le => self.at_most(y, x, -1),
            Relation::Eq => self.distinct(x, y),
            Relation::Ne => Some(self.at_most(x, y, 0)? && self.at_most(y, x, 0)?),
        }
    }

    pub(super) fn prove_comparison(&self, terms: &Terms, atom: Term) -> Option<bool> {
        let fact = Comparison::parse(terms, atom)?;
        if self.refuted(fact)? {
            return Some(false);
        }
        let (x, y) = self.endpoints(fact)?;
        let holds = match fact.relation {
            Relation::Lt => self.at_most(x, y, -1)?,
            Relation::Le => self.at_most(x, y, 0)?,
            Relation::Eq => self.at_most(x, y, 0)? && self.at_most(y, x, 0)?,
            Relation::Ne => self.distinct(x, y)?,
        };
        holds.then_some(true)
    }

    /// Cheap graph-only comparison check (no `Form::proves_at_most` expansion).
    /// Used inside guard-arm pairs where running affine rewriting per arm per
    /// child overlay multiplies work sharply with minimal extra gain.
    pub(super) fn prove_comparison_fast(&self, terms: &Terms, atom: Term) -> Option<bool> {
        let fact = Comparison::parse(terms, atom)?;
        let (x, y) = self.endpoints(fact)?;
        let le = |a, b, limit| self.bound(a, b).map(|v| v <= limit);
        let ne = |a, b| {
            self.different.iter().any(|&p| p == (a, b) || p == (b, a))
                || le(a, b, -1) == Some(true)
                || le(b, a, -1) == Some(true)
        };
        match fact.relation {
            Relation::Lt => {
                if le(y, x, 0)? {
                    Some(false)
                } else if le(x, y, -1)? {
                    Some(true)
                } else {
                    None
                }
            }
            Relation::Le => {
                if le(y, x, -1)? {
                    Some(false)
                } else if le(x, y, 0)? {
                    Some(true)
                } else {
                    None
                }
            }
            Relation::Eq => {
                if ne(x, y) {
                    Some(false)
                } else if le(x, y, 0)? && le(y, x, 0)? {
                    Some(true)
                } else {
                    None
                }
            }
            Relation::Ne => {
                if le(x, y, 0)? && le(y, x, 0)? {
                    Some(false)
                } else if ne(x, y) {
                    Some(true)
                } else {
                    None
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn propagated<'a>(meter: &'a Meter<'a>, terms: &Terms, premises: &[Term], words: &[Term]) -> Graph<'a> {
        let mut graph = Graph::new(meter);
        for &fact in premises {
            let comparison = Comparison::parse(terms, fact).expect("comparison");
            graph.assume(terms, comparison).expect("small graph");
        }
        for &t in words {
            graph.register(terms, t).expect("supported word");
        }
        assert_eq!(graph.propagate(), GraphStatus::Ok);
        graph
    }

    #[test]
    fn affine_matching_accepts_eight_occurrences_and_declines_nine() {
        let mut t = Terms::new();
        let narrow = t.declare_bv("narrow", 4);
        let x = t.zext(narrow, 4);
        let eight = (1..8).fold(x, |sum, _| t.bvadd(sum, x));
        let nine = t.bvadd(eight, x);
        let meter = Meter { limit: Some(65536), ..Meter::default() };
        let graph = propagated(&meter, &t, &[], &[nine]);
        let form = Form::difference(&graph, graph.ids[&eight], ZERO).expect("eight terms fit");
        assert_eq!(form.upper(&graph), Some(8 * 15));
        assert!(Form::difference(&graph, graph.ids[&nine], ZERO).is_none());
        assert!(!meter.exhausted.get());
    }

    #[test]
    fn nonzero_heads_order_full_concats_and_extracted_prefixes() {
        let mut t = Terms::new();
        let meter = Meter { limit: Some(65536), ..Meter::default() };
        let [lo, hi] = [0x80, 0x81].map(|n| t.bv_u64(n, 8));
        let [x, y] = ["x", "y"].map(|name| t.declare_bv(name, 64));
        let a = t.concat(lo, x);
        let b = t.concat(hi, y);
        let ordered = t.bvult(a, b);
        let graph = propagated(&meter, &t, &[], &[a, b]);
        assert_eq!(graph.prove_comparison(&t, ordered), Some(true));

        let packed = t.declare_bv("packed", 72);
        let prefix = t.extract(packed, 71, 8);
        let head = t.bv_u64(0x8000_0000_0000_0001, 64);
        let earlier = t.bvult(prefix, head);
        let weak = t.bvule(prefix, head);
        for tail in [0, 1] {
            let low = t.bv_u64(tail, 8);
            let end = t.concat(head, low);
            let before = t.bvult(packed, end);
            let graph = propagated(&meter, &t, &[before], &[prefix, head]);
            assert_eq!(graph.prove_comparison(&t, weak), Some(true));
            // A nonzero end suffix admits the same prefix at offset zero.
            assert_eq!(graph.prove_comparison(&t, earlier), (tail == 0).then_some(true));
        }
    }

    #[test]
    fn modular_constant_decrement_changes_direction_at_k() {
        for w in [4, 8, 64, 72] {
            let mut t = Terms::new();
            let x = t.declare_bv("x", w);
            let k = t.bv_u64(5, w);
            let neg_k = t.bv(crate::BvVal::from_u128((1u128 << w) - 5, w));
            let dec = t.bvadd(x, neg_k);
            let smaller = t.bvult(dec, x);
            let borrow = t.bvult(x, k);
            let enough = t.not(borrow);
            let meter = Meter { limit: Some(65536), ..Meter::default() };
            for (guard, expected) in [(enough, true), (borrow, false)] {
                let graph = propagated(&meter, &t, &[guard], &[dec]);
                assert_eq!(graph.prove_comparison(&t, smaller), Some(expected), "w={w}");
            }
            let graph = propagated(&meter, &t, &[], &[dec]);
            assert_eq!(graph.prove_comparison(&t, smaller), None);
        }
    }

    #[test]
    fn unsigned_72_bit_max_plus_one_wraps_to_zero() {
        let mut t = Terms::new();
        let [x, y] = ["x", "y"].map(|name| t.declare_bv(name, 72));
        let max = t.bv_ones(72);
        let zero = t.bv_zero(72);
        let one = t.bv_u64(1, 72);
        // Keep both operands symbolic so the builder cannot peel a constant
        // offset off the tested equality before it reaches the graph.
        let sum = t.bvadd(x, y);
        let pin_max = t.eq(x, max);
        let rolled = t.eq(sum, zero);
        let unchanged = t.eq(sum, max);
        let carry = t.bvult(sum, x);
        let meter = Meter { limit: Some(65536), ..Meter::default() };
        for (increment, wraps) in [(one, true), (zero, false)] {
            let pin_y = t.eq(y, increment);
            let graph = propagated(&meter, &t, &[pin_max, pin_y], &[sum, zero, max]);
            assert_eq!(graph.hi(graph.ids[&x]), Some((1i128 << 72) - 1));
            assert_eq!(graph.prove_comparison(&t, rolled), Some(wraps));
            assert_eq!(graph.prove_comparison(&t, carry), Some(wraps));
            assert_eq!(graph.prove_comparison(&t, unchanged), Some(!wraps));
        }
    }

    #[test]
    fn unsupported_widths_and_overflowing_paths_do_not_produce_bounds() {
        let mut terms = Terms::new();
        let meter = Meter { limit: Some(4096), ..Meter::default() };
        let mut graph = Graph::new(&meter);
        for w in [73, 127, 128, 256] {
            let word = terms.declare_bv("wide", w);
            assert_eq!(graph.register(&terms, word), None);
        }
        let x = terms.declare_bv("x", 4);
        let y = terms.declare_bv("y", 4);
        let a = graph.register(&terms, x).expect("four bits");
        let b = graph.register(&terms, y).expect("four bits");
        // Force an out-of-range intermediate, unreachable with 72-bit inputs
        // and sane finite paths. A wrapped distance must never become a fact.
        graph.edge(a, b, i128::MIN).expect("room for an edge");
        graph.edge(b, ZERO, -1).expect("room for an edge");
        assert_eq!(graph.bound(a, ZERO), None);
        assert!(!graph.prove_disequal(x, y));
    }
}
