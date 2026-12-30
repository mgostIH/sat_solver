//! Small-to-large rollback closure. The union tree is *not* the proof tree:
//! a proof edge joins the actual two terms, not their current representatives.

use super::{Charge, Explanation, Node, Plan, Rule, Stop};
use crate::term::FxMap;
use crate::{Kind, Sort, Terms};
use sat_types::Lit;
use std::collections::hash_map::Entry;

#[derive(Hash, PartialEq, Eq, Clone)]
struct Signature {
    // Kind includes symbol/constant identity, immediates (extract, sign
    // extension, ROM parameters), and the precise opcode. Sort includes width.
    op: Kind,
    sort: Sort,
    args: Box<[Node]>,
}

#[derive(Clone, Copy)]
struct Apart {
    a: Node,
    b: Node,
    premise: Lit,
}

struct Class {
    parent: Node,
    size: usize,
    constant: Option<Node>,
    uses: Vec<Node>,
    apart: Vec<Apart>,
}

pub(super) enum Reason {
    Literal(Lit),
    Integer(Box<[Lit]>),
    Congruence,
}

struct Link {
    a: Node,
    b: Node,
    reason: Reason,
}

enum Undo {
    Union { child: Node, constant: Option<Node> },
    Apart(Node, Node),
    Signature(Signature),
}

pub(super) struct Euf {
    exprs: Vec<Signature>,
    classes: Vec<Class>,
    table: FxMap<Signature, Node>,
    forest: Vec<Vec<usize>>,
    links: Vec<Link>,
    undo: Vec<Undo>,
    pub merges: u64,
}

impl Euf {
    pub fn new(terms: &Terms, plan: &Plan, meter: &mut impl Charge) -> Result<Self, Stop> {
        let n = plan.nodes.len();
        meter.spend(4 * n)?;
        let mut classes: Vec<_> = (0..n)
            .map(|parent| Class { parent, size: 1, constant: None, uses: Vec::new(), apart: Vec::new() })
            .collect();
        let mut table = FxMap::default();
        let mut exprs = Vec::with_capacity(n);
        for (i, &t) in plan.nodes.iter().enumerate() {
            let op = terms.kind(t);
            let sort = terms.sort(t);
            let args = terms.eval_args(t);
            meter.spend(1 + 3 * args.len())?;
            let expr = Signature { op, sort, args: args.iter().map(|a| plan.ids[a]).collect() };
            if matches!(op, Kind::Bool(_) | Kind::Const(_)) && (sort.is_bv() || sort.is_bool()) {
                classes[i].constant = Some(i);
            }
            // Hash-consing already identifies syntactically identical terms.
            // Keep FP operators opaque (in particular, private NaN choices).
            if !args.is_empty() && !matches!(op, Kind::Fp(_)) {
                for &a in &expr.args {
                    if classes[a].uses.last() != Some(&i) {
                        classes[a].uses.push(i);
                    }
                }
                table.insert(expr.clone(), i);
            }
            exprs.push(expr);
        }
        Ok(Self { exprs, classes, table, forest: vec![Vec::new(); n], links: Vec::new(), undo: Vec::new(), merges: 0 })
    }

    pub fn mark(&self) -> usize {
        self.undo.len()
    }

    pub fn rollback(&mut self, mark: usize) {
        while self.undo.len() > mark {
            match self.undo.pop().unwrap() {
                Undo::Apart(a, b) => {
                    self.classes[a].apart.pop();
                    self.classes[b].apart.pop();
                }
                Undo::Signature(key) => {
                    self.table.remove(&key);
                }
                Undo::Union { child, constant } => {
                    let parent = self.classes[child].parent;
                    self.classes[child].parent = child;
                    let (p, c) = two_mut(&mut self.classes, parent, child);
                    p.size -= c.size;
                    p.constant = constant;
                    p.uses.truncate(p.uses.len() - c.uses.len());
                    p.apart.truncate(p.apart.len() - c.apart.len());
                    let link = self.links.pop().unwrap();
                    self.forest[link.a].pop();
                    self.forest[link.b].pop();
                }
            }
        }
    }

    fn root(&self, mut a: Node, meter: &mut impl Charge) -> Result<Node, Stop> {
        loop {
            meter.spend(1)?;
            let p = self.classes[a].parent;
            if a == p {
                return Ok(a);
            }
            a = p;
        }
    }

    /// Explain only edges on the unique path. Congruence subpaths existed
    /// *before* their link was added; adding tree edges cannot change them.
    fn explain(&self, a: Node, b: Node, out: &mut Explanation, meter: &mut impl Charge) -> Result<(), Stop> {
        let mut pairs = vec![(a, b)];
        let mut expanded = FxMap::default();
        let mut prev = FxMap::default();
        let mut todo = Vec::new();
        while let Some((a, mut b)) = pairs.pop() {
            if a == b {
                continue;
            }
            prev.clear();
            prev.insert(a, (a, usize::MAX));
            todo.clear();
            todo.push(a);
            'search: while let Some(v) = todo.pop() {
                meter.spend(1 + self.forest[v].len())?;
                for &id in &self.forest[v] {
                    let link = &self.links[id];
                    let w = if v == link.a { link.b } else { link.a };
                    if let Entry::Vacant(slot) = prev.entry(w) {
                        slot.insert((v, id));
                        if w == b {
                            break 'search;
                        }
                        todo.push(w);
                    }
                }
            }
            while b != a {
                meter.spend(2)?;
                let (v, id) = prev[&b];
                b = v;
                if expanded.insert(id, ()).is_some() {
                    continue;
                }
                let link = &self.links[id];
                match &link.reason {
                    Reason::Literal(lit) => out.premises.push(*lit),
                    Reason::Integer(path) => {
                        meter.spend(path.len())?;
                        out.premises.extend_from_slice(path);
                        if out.rule == Rule::Equality {
                            out.rule = Rule::IntegerEquality;
                        }
                    }
                    Reason::Congruence => {
                        let lhs = &self.exprs[link.a];
                        let rhs = &self.exprs[link.b];
                        meter.spend(lhs.args.len())?;
                        pairs.extend(lhs.args.iter().copied().zip(rhs.args.iter().copied()));
                        if out.rule == Rule::Equality {
                            out.rule = if lhs.op == Kind::Select { Rule::ReadCongruence } else { Rule::Congruence };
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn clash(&self, d: Apart, meter: &mut impl Charge) -> Result<Explanation, Stop> {
        let mut why = Explanation::new(Rule::Equality);
        why.premises.push(d.premise);
        self.explain(d.a, d.b, &mut why, meter)?;
        Ok(why)
    }

    pub fn disequal(
        &mut self,
        a: Node,
        b: Node,
        premise: Lit,
        meter: &mut impl Charge,
    ) -> Result<Option<Explanation>, Stop> {
        let (x, y) = (self.root(a, meter)?, self.root(b, meter)?);
        let d = Apart { a, b, premise };
        if x == y {
            return self.clash(d, meter).map(Some);
        }
        meter.spend(6)?;
        self.classes[x].apart.push(d);
        self.classes[y].apart.push(d);
        self.undo.push(Undo::Apart(x, y));
        Ok(None)
    }

    pub fn merge(
        &mut self,
        a: Node,
        b: Node,
        reason: Reason,
        meter: &mut impl Charge,
    ) -> Result<Option<Explanation>, Stop> {
        let mut pending = vec![Link { a, b, reason }];
        while let Some(link) = pending.pop() {
            let (mut x, mut y) = (self.root(link.a, meter)?, self.root(link.b, meter)?);
            if x == y {
                continue;
            }
            debug_assert_eq!(self.exprs[x].sort, self.exprs[y].sort);
            if self.classes[x].size < self.classes[y].size {
                std::mem::swap(&mut x, &mut y);
            }
            let (p, c) = two_mut(&mut self.classes, x, y);
            meter.spend(12 + 3 * (c.uses.len() + c.apart.len()))?;
            self.undo.push(Undo::Union { child: y, constant: p.constant });
            self.forest[link.a].push(self.links.len());
            self.forest[link.b].push(self.links.len());
            self.links.push(link);
            self.merges += 1;
            c.parent = x;
            p.size += c.size;
            p.uses.extend_from_slice(&c.uses);
            p.apart.extend_from_slice(&c.apart);
            if let (Some(a), Some(b)) = (p.constant, c.constant) {
                let mut why = Explanation::new(Rule::DistinctConstants);
                self.explain(a, b, &mut why, meter)?;
                return Ok(Some(why));
            }
            p.constant = p.constant.or(c.constant);
            for &d in &self.classes[y].apart {
                if self.root(d.a, meter)? == self.root(d.b, meter)? {
                    return self.clash(d, meter).map(Some);
                }
            }
            // Every obsolete key contains the retired representative y.
            // It is unreachable until rollback, which removes all new keys
            // before making y a representative again.
            for &app in &self.classes[y].uses {
                let expr = &self.exprs[app];
                meter.spend(4 + 5 * expr.args.len())?;
                let mut key = expr.clone();
                for child in &mut key.args {
                    *child = self.root(*child, meter)?;
                }
                if let Some(&other) = self.table.get(&key) {
                    if other != app {
                        pending.push(Link { a: app, b: other, reason: Reason::Congruence });
                    }
                } else {
                    self.undo.push(Undo::Signature(key.clone()));
                    self.table.insert(key, app);
                }
            }
        }
        Ok(None)
    }

    /// Equality or disequality, with the two endpoint transports in the
    /// latter case. A watch at just one endpoint is sufficient for lookup.
    pub fn relation(&self, a: Node, b: Node, meter: &mut impl Charge) -> Result<Option<(bool, Explanation)>, Stop> {
        let (x, y) = (self.root(a, meter)?, self.root(b, meter)?);
        let mut why = Explanation::new(Rule::Equality);
        if x == y {
            self.explain(a, b, &mut why, meter)?;
            return Ok(Some((true, why)));
        }
        if let (Some(l), Some(r)) = (self.classes[x].constant, self.classes[y].constant) {
            why.rule = Rule::DistinctConstants;
            self.explain(a, l, &mut why, meter)?;
            self.explain(b, r, &mut why, meter)?;
            return Ok(Some((false, why)));
        }
        for d in &self.classes[x].apart {
            meter.spend(1)?;
            let (l, r) = if self.root(d.a, meter)? == x { (d.a, d.b) } else { (d.b, d.a) };
            if self.root(r, meter)? == y {
                why.premises.push(d.premise);
                self.explain(a, l, &mut why, meter)?;
                self.explain(b, r, &mut why, meter)?;
                return Ok(Some((false, why)));
            }
        }
        Ok(None)
    }
}

fn two_mut<T>(slice: &mut [T], a: usize, b: usize) -> (&mut T, &mut T) {
    if a < b {
        let (lo, hi) = slice.split_at_mut(b);
        (&mut lo[a], &mut hi[0])
    } else {
        let (lo, hi) = slice.split_at_mut(a);
        (&mut hi[0], &mut lo[b])
    }
}
