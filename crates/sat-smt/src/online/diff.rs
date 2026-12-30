//! Incremental shortest paths in disjoint (width, signedness) graphs. An
//! edge u -> v of weight c means int(v) - int(u) <= c. Modular subterms
//! are opaque vertices unless a separate no-wrap literal is *also* true.

use super::euf::{Euf, Reason};
use super::{Charge, Explanation, Node, Plan, Rule, Stop, value};
use crate::term::FxMap;
use crate::{Kind, Term, Terms};
use sat_types::Lit;

const MAX_VERTICES: usize = 96;
const MAX_EDGES: usize = 4096;
const MAX_CHANGES: usize = 1 << 18;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Vertex {
    node: Node,
    width: u32,
    signed: bool,
}

struct Edge {
    from: usize,
    to: usize,
    weight: i128,
    premise: Lit,
    guards: [Option<Lit>; 2],
}

#[derive(Clone, Copy)]
struct Path {
    weight: i128,
    last: Option<usize>,
}

#[derive(Default)]
pub(super) struct Graph {
    vertices: Vec<Vertex>,
    edges: Vec<Edge>,
    // Edge templates are immutable. Only the last arriving prerequisite
    // activates one. Removing an earlier prerequisite always undoes it.
    watches: FxMap<Lit, Vec<usize>>,
    comparisons: Vec<(usize, usize, Lit)>,
    dist: Vec<Option<Path>>,
    active: Vec<(usize, usize)>,
    changes: Vec<(usize, Option<Path>)>,
    pub relaxations: u64,
    pub guarded: u64,
    pub exchanges: u64,
}

struct Lift {
    term: Term,
    offset: i128,
    guard: Option<Lit>,
}

fn integer(ts: &Terms, t: Term, signed: bool) -> Option<i128> {
    let c = ts.bv_value(t)?;
    let n = i128::from(c.to_u64()?);
    if signed && c.msb() { n.checked_sub(1i128.checked_shl(c.width())?) } else { Some(n) }
}

// A single constant step, never a recursively flattened modular sum. With
// delta positive (negative), a wrap strictly decreases (increases) the
// interpreted value. A range bound at the exact threshold suffices too.
fn lift(ts: &Terms, t: Term, cmp: Kind, guards: &Guards) -> Lift {
    let opaque = Lift { term: t, offset: 0, guard: None };
    let signed = cmp == Kind::BvSlt;
    if !matches!(ts.kind(t), Kind::BvAdd | Kind::BvSub) {
        return opaque;
    }
    let base = ts.arg(t, 0);
    let Some(mut offset) = integer(ts, ts.arg(t, 1), signed) else { return opaque };
    if ts.kind(t) == Kind::BvSub {
        let Some(neg) = offset.checked_neg() else { return opaque };
        offset = neg;
    }
    let (a, b) = if offset >= 0 { (t, base) } else { (base, t) };
    let guard = guards.direct.get(&(cmp, a, b)).copied().map(|l| !l).or_else(|| {
        let width = ts.width(t);
        let span = 1i128.checked_shl(width - u32::from(signed))?;
        let limit = if offset >= 0 {
            span.checked_sub(1)?
        } else if signed {
            span.checked_neg()?
        } else {
            0
        };
        let threshold = limit.checked_sub(offset)?;
        guards.bound.get(&(cmp, base, offset >= 0, threshold)).copied()
    });
    if guard.is_some() { Lift { term: base, offset, guard } } else { opaque }
}

#[derive(Default)]
struct Guards {
    direct: FxMap<(Kind, Term, Term), Lit>,
    // (operator, base, upper?, inclusive bound) -> establishing literal
    bound: FxMap<(Kind, Term, bool, i128), Lit>,
}

impl Graph {
    pub fn new(ts: &Terms, plan: &Plan, meter: &mut impl Charge) -> Result<Self, Stop> {
        let mut g = Self::default();
        let mut guards = Guards::default();
        meter.spend(12 * plan.atoms.len())?;
        for &t in &plan.atoms {
            let op = ts.kind(t);
            if !matches!(op, Kind::BvUlt | Kind::BvSlt) {
                continue;
            }
            let (a, b) = (ts.arg(t, 0), ts.arg(t, 1));
            if ts.width(a) > 64 {
                continue;
            }
            let lit = plan.slots[&t];
            guards.direct.insert((op, a, b), lit);
            if let Some(c) = integer(ts, a, op == Kind::BvSlt) {
                guards.bound.insert((op, b, true, c), !lit);
                if let Some(lo) = c.checked_add(1) {
                    guards.bound.insert((op, b, false, lo), lit);
                }
            }
            if let Some(c) = integer(ts, b, op == Kind::BvSlt) {
                guards.bound.insert((op, a, false, c), !lit);
                if let Some(hi) = c.checked_sub(1) {
                    guards.bound.insert((op, a, true, hi), lit);
                }
            }
        }
        let mut ids = FxMap::default();
        for &t in &plan.atoms {
            let op = ts.kind(t);
            if !matches!(op, Kind::BvUlt | Kind::BvSlt) || g.edges.len() + 4 > MAX_EDGES {
                continue;
            }
            let (a, b) = (ts.arg(t, 0), ts.arg(t, 1));
            let width = ts.width(a);
            if width > 64 {
                continue;
            }
            let mut vertex = |term: Term| {
                let key = Vertex { node: plan.ids[&term], width, signed: op == Kind::BvSlt };
                if let Some(&v) = ids.get(&key) {
                    return Some(v);
                }
                if g.vertices.len() >= MAX_VERTICES {
                    return None;
                }
                let v = g.vertices.len();
                g.vertices.push(key);
                ids.insert(key, v);
                Some(v)
            };
            let (Some(x), Some(y)) = (vertex(a), vertex(b)) else { continue };
            let lit = plan.slots[&t];
            g.comparisons.push((x, y, lit));
            // x < y and its Boolean complement y <= x. Opaque operations
            // have their own exact bounded integer values in either view.
            let lhs = lift(ts, a, op, &guards);
            let rhs = lift(ts, b, op, &guards);
            let lifted = (vertex(lhs.term), vertex(rhs.term));
            g.register(y, x, -1, lit, [None; 2]);
            g.register(x, y, 0, !lit, [None; 2]);
            let (Some(x), Some(y)) = lifted else { continue };
            let required = [lhs.guard, rhs.guard];
            if required == [None; 2] {
                continue;
            }
            if let Some(c) = rhs.offset.checked_sub(lhs.offset).and_then(|v| v.checked_sub(1)) {
                g.register(y, x, c, lit, required);
            }
            if let Some(c) = lhs.offset.checked_sub(rhs.offset) {
                g.register(x, y, c, !lit, required);
            }
        }
        // EUF can feed the graph only via same-width registered equality.
        // Never cancel modular operands, or connect signed to unsigned nodes.
        for &(a, b, lit) in &plan.equalities {
            let width = ts.width(plan.nodes[a]);
            for signed in [false, true] {
                let id = |node| ids.get(&Vertex { node, width, signed }).copied();
                if let (Some(x), Some(y)) = (id(a), id(b))
                    && g.edges.len() + 2 <= MAX_EDGES
                {
                    g.register(x, y, 0, lit, [None; 2]);
                    g.register(y, x, 0, lit, [None; 2]);
                }
            }
        }
        let n = g.vertices.len();
        meter.spend(n * n + 4 * g.edges.len())?;
        g.dist.resize(n * n, None);
        for i in 0..n {
            g.dist[i * n + i] = Some(Path { weight: 0, last: None });
        }
        Ok(g)
    }

    fn register(&mut self, from: usize, to: usize, weight: i128, premise: Lit, guards: [Option<Lit>; 2]) {
        let id = self.edges.len();
        for lit in [Some(premise), guards[0], guards[1]].into_iter().flatten() {
            let watch = self.watches.entry(lit).or_default();
            if watch.last() != Some(&id) {
                watch.push(id);
            }
        }
        self.edges.push(Edge { from, to, weight, premise, guards });
    }

    pub fn mark(&self) -> usize {
        self.active.len()
    }

    pub fn rollback(&mut self, mark: usize) {
        while self.active.len() > mark {
            let (_, before) = self.active.pop().unwrap();
            while self.changes.len() > before {
                let (i, old) = self.changes.pop().unwrap();
                self.dist[i] = old;
            }
        }
    }

    fn path(&self, from: usize, to: usize) -> Option<Path> {
        self.dist[from * self.vertices.len() + to]
    }

    fn explain(&self, from: usize, mut to: usize, out: &mut Vec<Lit>, meter: &mut impl Charge) -> Result<(), Stop> {
        while from != to {
            meter.spend(5)?;
            let edge = &self.edges[self.path(from, to).and_then(|p| p.last).expect("reachable nonempty path")];
            out.push(edge.premise);
            out.extend(edge.guards.into_iter().flatten());
            to = edge.from;
        }
        Ok(())
    }

    pub fn observe(
        &mut self,
        lit: Lit,
        values: &[i8],
        euf: &mut Euf,
        meter: &mut impl Charge,
    ) -> Result<Option<Explanation>, Stop> {
        let n = self.watches.get(&lit).map_or(0, Vec::len);
        meter.spend(4 * n)?;
        for i in 0..n {
            let id = self.watches[&lit][i];
            let edge = &self.edges[id];
            if value(values, edge.premise) == 1
                && edge.guards.iter().flatten().all(|&l| value(values, l) == 1)
                && let Some(conflict) = self.insert(id, euf, meter)?
            {
                return Ok(Some(conflict));
            }
        }
        Ok(None)
    }

    fn insert(&mut self, id: usize, euf: &mut Euf, meter: &mut impl Charge) -> Result<Option<Explanation>, Stop> {
        let edge = &self.edges[id];
        let (u, v, c) = (edge.from, edge.to, edge.weight);
        if self.path(u, v).is_some_and(|p| p.weight <= c) {
            return Ok(None);
        }
        if let Some(back) = self.path(v, u) {
            let Some(cycle) = back.weight.checked_add(c) else { return Ok(None) };
            if cycle < 0 {
                let mut why = Explanation::new(Rule::NegativeCycle);
                why.premises.push(edge.premise);
                why.premises.extend(edge.guards.into_iter().flatten());
                self.explain(v, u, &mut why.premises, meter)?;
                return Ok(Some(why));
            }
        }
        // Without a negative cycle a shortest path uses the new edge at
        // most once. Stage the delta: overflow declines the *entire* edge.
        let n = self.vertices.len();
        meter.spend(n + 2)?;
        let mut updates = Vec::new();
        for i in 0..n {
            let Some(prefix) = self.path(i, u) else { continue };
            let Some(left) = prefix.weight.checked_add(c) else { return Ok(None) };
            meter.spend(n)?;
            for j in 0..n {
                let Some(suffix) = self.path(v, j) else { continue };
                let Some(weight) = left.checked_add(suffix.weight) else { return Ok(None) };
                self.relaxations += 1;
                if self.path(i, j).is_none_or(|old| weight < old.weight) {
                    meter.spend(6)?;
                    updates.push((i * n + j, Path { weight, last: suffix.last.or(Some(id)) }));
                }
            }
        }
        if self.changes.len() + updates.len() > MAX_CHANGES {
            return Ok(None);
        }
        self.guarded += u64::from(edge.guards != [None; 2]);
        self.active.push((id, self.changes.len()));
        for &(pos, path) in &updates {
            self.changes.push((pos, self.dist[pos].replace(path)));
        }
        for (pos, p) in updates {
            let (i, j) = (pos / n, pos % n);
            if p.weight == 0 && self.path(j, i).is_some_and(|q| q.weight == 0) {
                let (x, y) = (self.vertices[i], self.vertices[j]);
                debug_assert_eq!((x.width, x.signed), (y.width, y.signed));
                let mut why = Vec::new();
                self.explain(i, j, &mut why, meter)?;
                self.explain(j, i, &mut why, meter)?;
                self.exchanges += 1;
                if let Some(conflict) = euf.merge(x.node, y.node, Reason::Integer(why.into()), meter)? {
                    return Ok(Some(conflict));
                }
            }
        }
        Ok(None)
    }

    #[cfg(test)]
    fn with_weights(ts: &Terms, plan: &Plan, a: i128, b: i128) -> Self {
        let mut g = Self::new(ts, plan, &mut 10_000).unwrap();
        g.edges[0].weight = a;
        g.edges[2].weight = b;
        g
    }

    pub fn implication(&self, values: &[i8], meter: &mut impl Charge) -> Result<Option<Explanation>, Stop> {
        for &(x, y, q) in &self.comparisons {
            meter.spend(3)?;
            if value(values, q) != 0 {
                continue;
            }
            for (u, v, bound, lit) in [(y, x, -1, q), (x, y, 0, !q)] {
                if self.path(u, v).is_some_and(|p| p.weight <= bound) {
                    let mut why = Explanation::new(Rule::DifferencePath);
                    self.explain(u, v, &mut why.premises, meter)?;
                    why.conclusion = Some(lit);
                    return Ok(Some(why));
                }
            }
        }
        Ok(None)
    }
}

#[test]
fn overflowing_path_declines_the_whole_new_edge_instead_of_saturating() {
    let mut t = Terms::new();
    let [x, y, z] = ["x", "y", "z"].map(|s| t.declare_bv(s, 8));
    let mut plan = Plan::default();
    for root in [t.bvult(y, x), t.bvult(z, y)] {
        plan.add(&t, root, &mut 10_000).unwrap();
    }
    let mut euf = Euf::new(&t, &plan, &mut 10_000).unwrap();
    for (a, b) in [(i128::MAX, 1), (i128::MIN, -1)] {
        let mut g = Graph::with_weights(&t, &plan, a, b);
        g.insert(0, &mut euf, &mut 10_000).unwrap();
        g.insert(2, &mut euf, &mut 10_000).unwrap();
        assert_eq!(g.mark(), 1);
        assert!(g.path(g.edges[0].from, g.edges[2].to).is_none());
        assert!(g.path(g.edges[2].from, g.edges[2].to).is_none());
    }
}
