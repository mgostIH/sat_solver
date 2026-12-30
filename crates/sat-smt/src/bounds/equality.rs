//! A check-local, finite equality relation. Only positive conjuncts are inputs;
//! branch-local graph facts never migrate into this domain. Term identity here is
//! *typed hash-consed syntax in this transaction*, not a SAT variable or a gate.

use super::{MAX_VISITS, Meter};
use crate::array::IndexRelation;
use crate::term::FxMap;
use crate::{Kind, Term, Terms};

const APPLICATIONS: usize = 96;
const PROOFS: usize = 256;
const SUPPORT: usize = 8;
const ROUNDS: usize = 4;
const LEMMAS: usize = 64;

type Pair = (Term, Term);

fn pair(a: Term, b: Term) -> Pair {
    (a.min(b), a.max(b))
}

/// Proof identity includes the retained inputs and activation conditions. Two
/// explanations of the same equality need not hold in the same branch.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct Support {
    premises: Vec<Term>,
    guards: Vec<Term>,
}

impl Support {
    fn merge(&mut self, other: &Self) -> bool {
        for (dst, src) in [(&mut self.premises, &other.premises), (&mut self.guards, &other.guards)] {
            for &t in src {
                if let Err(i) = dst.binary_search(&t) {
                    if dst.len() == SUPPORT {
                        return false;
                    }
                    dst.insert(i, t);
                }
            }
        }
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Rule {
    Input,
    Transitive(Term),
    Congruence { crossed: bool },
    Bilinear,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Proof {
    endpoints: Pair,
    equal: bool,
    support: Support,
    rule: Rule,
}

#[derive(Default)]
pub(super) struct Equalities {
    proofs: Vec<Proof>,
    // The pair is an equality class edge. Prefer unguarded paths, then
    // shorter activations; retain alternative explanations in `proofs`.
    best: FxMap<(Pair, bool), usize>,
    protected: FxMap<Term, ()>,
}

impl Equalities {
    fn record(&mut self, proof: Proof) {
        let key = (proof.endpoints, proof.equal);
        if proof.endpoints.0 == proof.endpoints.1 || self.proofs.len() == PROOFS {
            return;
        }
        if let Some(&old) = self.best.get(&key) {
            let first = &self.proofs[old];
            // Do not chase longer paths around a cycle. Equal-size paths
            // with distinct activation sets are different explanations.
            if first == &proof
                || (matches!(proof.rule, Rule::Transitive(_))
                    && (first.support.guards.len() < proof.support.guards.len()
                        || first.support.guards == proof.support.guards))
                || self.proofs.contains(&proof)
            {
                return;
            }
        }
        let id = self.proofs.len();
        if self.best.get(&key).is_none_or(|&old| self.proofs[old].support.guards.len() > proof.support.guards.len()) {
            self.best.insert(key, id);
        }
        self.proofs.push(proof);
    }

    fn input(&mut self, terms: &mut Terms, root: Term, bindings: bool, meter: &Meter<'_>) {
        let mut add = |terms: &mut Terms, lit: Term, other: Option<Term>| {
            let equal = terms.kind(lit) != Kind::Not;
            let eq = if equal { lit } else { terms.arg(lit, 0) };
            if terms.kind(eq) != Kind::Eq || (!equal && other.is_none()) {
                return;
            }
            let (a, b) = (terms.arg(eq, 0), terms.arg(eq, 1));
            // A read over a store is a forwarding target. It must not be its
            // own justification. Floating-point encoding equality is excluded.
            if terms.sort(a).is_fp()
                || (!bindings && [a, b].iter().any(|&arg| matches!(terms.kind(arg), Kind::Const(_))))
            {
                return;
            }
            if terms.has_stores {
                let mut pending = vec![a, b];
                // The other disjunct becomes a guard in the forwarded read.
                pending.extend(other);
                for _ in 0..64 {
                    let Some(t) = pending.pop() else { break };
                    let args = terms.args(t);
                    if !meter.charge(1 + args.len()) || args.len() > SUPPORT || super::graph::store_read(terms, t) {
                        return;
                    }
                    pending.extend_from_slice(args);
                }
                if !pending.is_empty() {
                    return;
                }
            }
            let guards = other.into_iter().map(|g| terms.not(g)).collect();
            let support = Support { premises: vec![root], guards };
            self.record(Proof { endpoints: pair(a, b), equal, support, rule: Rule::Input });
            self.protected.insert(root, ());
        };
        if terms.kind(root) == Kind::Or && terms.args(root).len() == 2 {
            let (a, b) = (terms.arg(root, 0), terms.arg(root, 1));
            add(terms, a, Some(b));
            add(terms, b, Some(a));
        } else {
            add(terms, root, None);
        }
    }

    fn proof(&self, a: Term, b: Term, equal: bool) -> Option<&Proof> {
        self.best.get(&(pair(a, b), equal)).map(|&id| &self.proofs[id])
    }

    fn congruence(&self, terms: &Terms, a: Term, b: Term, crossed: bool) -> Option<Proof> {
        let mut support = Support::default();
        for (i, &x) in terms.args(a).iter().enumerate() {
            let y = terms.arg(b, if crossed { 1 - i } else { i });
            if x != y && !support.merge(&self.proof(x, y, true)?.support) {
                return None;
            }
        }
        Some(Proof { endpoints: pair(a, b), equal: true, support, rule: Rule::Congruence { crossed } })
    }

    fn close(&mut self, terms: &Terms, apps: &[Term], meter: &Meter<'_>) -> Option<()> {
        for _ in 0..ROUNDS {
            let before = self.proofs.len();
            if before == 0 || before == PROOFS {
                break;
            }
            for i in 0..before {
                for j in 0..i {
                    meter.charge(1).then_some(())?;
                    let (p, q) = (&self.proofs[i], &self.proofs[j]);
                    if !p.equal || !q.equal {
                        continue;
                    }
                    let ((a, b), (c, d)) = (p.endpoints, q.endpoints);
                    let (middle, endpoints) = if a == c {
                        (a, pair(b, d))
                    } else if a == d {
                        (a, pair(b, c))
                    } else if b == c {
                        (b, pair(a, d))
                    } else if b == d {
                        (b, pair(a, c))
                    } else {
                        continue;
                    };
                    if self.proof(endpoints.0, endpoints.1, true).is_some_and(|p| p.support.guards.is_empty()) {
                        continue;
                    }
                    let mut support = p.support.clone();
                    if support.merge(&q.support) {
                        self.record(Proof { endpoints, equal: true, support, rule: Rule::Transitive(middle) });
                    }
                }
            }
            for (i, &a) in apps.iter().enumerate() {
                for &b in &apps[..i] {
                    meter.charge(1).then_some(())?;
                    if terms.kind(a) != terms.kind(b)
                        || terms.sort(a) != terms.sort(b)
                        || terms.args(a).len() != terms.args(b).len()
                    {
                        continue;
                    }
                    meter.charge(terms.args(a).len()).then_some(())?;
                    if let Some(proof) = self.congruence(terms, a, b, false) {
                        self.record(proof);
                    }
                    if terms.kind(a) == Kind::BvMul
                        && let Some(proof) = self.congruence(terms, a, b, true)
                    {
                        self.record(proof);
                    }
                }
            }
            if before == self.proofs.len() {
                break;
            }
        }
        Some(())
    }

    pub(super) fn build(terms: &mut Terms, base: &[Term], targets: &[Term], meter: &Meter<'_>) -> Option<Self> {
        let mut out = Self::default();
        let mut apps = Vec::new();
        let mut seen = FxMap::default();
        let mut pending: Vec<_> = base.iter().chain(targets).copied().collect();
        while let Some(t) = pending.pop() {
            meter.charge(1).then_some(())?;
            if seen.insert(t, ()).is_some() {
                continue;
            }
            let args = terms.args(t);
            if seen.len() + pending.len() + args.len() > MAX_VISITS {
                break;
            }
            meter.charge(args.len()).then_some(())?;
            if terms.kind(t) == Kind::Eq && terms.sort(args[0]).is_bv() && bilinear(terms, args[0], args[1], meter) {
                out.record(Proof {
                    endpoints: pair(args[0], args[1]),
                    equal: true,
                    support: Support::default(),
                    rule: Rule::Bilinear,
                });
            }
            if !args.is_empty()
                && args.len() <= SUPPORT
                && apps.len() < APPLICATIONS
                && (terms.sort(t).is_bv() || matches!(terms.kind(t), Kind::Apply(_)))
                && !matches!(terms.kind(t), Kind::Fp(_))
            {
                apps.push(t);
            }
            pending.extend_from_slice(args);
        }
        // Without read/function consumers, leave arithmetic constant
        // bindings to the existing modular and parity passes. In particular
        // a shared constant is not a request for all pairs of pinned words.
        let bindings = terms.has_stores || apps.iter().any(|&a| matches!(terms.kind(a), Kind::Select | Kind::Apply(_)));
        for &root in base.iter().chain(targets) {
            meter.charge(1).then_some(())?;
            out.input(terms, root, bindings, meter);
        }
        out.close(terms, &apps, meter)?;
        Some(out)
    }

    pub(super) fn protects(&self, t: Term) -> bool {
        self.protected.contains_key(&t)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.proofs.is_empty()
    }

    pub(super) fn index(&self, a: Term, b: Term) -> IndexRelation<'_> {
        for equal in [true, false] {
            if let Some(proof) = self.proof(a, b, equal) {
                let Support { guards, premises } = &proof.support;
                if guards.is_empty() {
                    return if equal { IndexRelation::ProvedEqual } else { IndexRelation::ProvedDifferent };
                }
                return IndexRelation::ConditionalEquality { guards, premises, equal };
            }
        }
        IndexRelation::Unknown
    }

    /// Add consequences only to this conjunction, never to the permanent
    /// theory database. Every proof input remains an unmodified conjunct.
    pub(super) fn lemmas(&self, terms: &mut Terms, meter: &Meter<'_>) -> Option<Vec<Term>> {
        let mut out = Vec::new();
        for p in &self.proofs {
            if p.rule == Rule::Input || !p.equal || out.len() == LEMMAS {
                continue;
            }
            meter.charge(1 + p.support.guards.len() + p.support.premises.len()).then_some(())?;
            debug_assert!(p.support.premises.iter().all(|t| self.protects(*t)));
            let (a, b) = p.endpoints;
            let conclusion = terms.eq_plain(a, b);
            let lemma = if p.support.guards.is_empty() {
                conclusion
            } else {
                let guard = terms.and(&p.support.guards);
                terms.implies(guard, conclusion)
            };
            if terms.over_limit() {
                return None;
            }
            if terms.bool_value(lemma) != Some(true) && !out.contains(&lemma) {
                out.push(lemma);
            }
        }
        Some(out)
    }
}

/// Cancellation in Z/2^wZ, with full extended operand terms as atom keys.
/// Never strip a sign extension or assume the high halves agree.
fn bilinear(terms: &Terms, a: Term, b: Term, meter: &Meter<'_>) -> bool {
    if !matches!(terms.kind(a), Kind::BvAdd | Kind::BvSub) || !matches!(terms.kind(b), Kind::BvAdd | Kind::BvSub) {
        return false;
    }
    let mut stack = vec![(a, false), (b, true)];
    let mut sides = [Vec::new(), Vec::new()];
    let mut products = false;
    let mut visits = 0;
    while let Some((t, negative)) = stack.pop() {
        visits += 1;
        if visits > 128 || !meter.charge(1) {
            return false;
        }
        match terms.kind(t) {
            Kind::BvAdd | Kind::BvSub => {
                stack.push((terms.arg(t, 0), negative));
                stack.push((terms.arg(t, 1), negative ^ (terms.kind(t) == Kind::BvSub)));
            }
            Kind::BvNeg => stack.push((terms.arg(t, 0), !negative)),
            Kind::BvMul => {
                products = true;
                sides[usize::from(negative)].push((true, pair(terms.arg(t, 0), terms.arg(t, 1))));
            }
            _ => sides[usize::from(negative)].push((false, (t, t))),
        }
    }
    for side in &mut sides {
        side.sort_unstable();
    }
    products && sides[0] == sides[1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Solver, Sort};

    #[test]
    fn guarded_congruence_keeps_both_sources_and_exact_typed_symbols() {
        let mut t = Solver::new();
        let [a, b, c, d] = ["a", "b", "c", "d"].map(|n| t.declare_bv(n, 8));
        let [g, h] = ["g", "h"].map(|n| t.declare_bool(n));
        let f = t.declare_fun("f", &[Sort::BitVec(8); 2], Sort::BitVec(8));
        let other = t.declare_fun("f", &[Sort::BitVec(8); 2], Sort::BitVec(8));
        let left = t.apply(f, &[a, c]);
        let right = t.apply(f, &[b, d]);
        let wrong = t.apply(other, &[b, d]);
        let ab = t.eq(a, b);
        let cd = t.eq(c, d);
        let src1 = t.implies(g, ab);
        let src2 = t.implies(h, cd);
        let goal = t.eq(left, right);
        let neq = t.not(goal);
        let distinct = t.eq(left, wrong);
        let distinct = t.not(distinct);
        let roots = [src1, src1, src2, neq, distinct];
        let meter = Meter::default();
        let eq = Equalities::build(&mut t, &[], &roots, &meter).unwrap();
        let proof = eq.proof(left, right, true).unwrap();
        assert_eq!(proof.support.guards, [g, h]);
        assert_eq!(proof.support.premises, [src1, src2]);
        assert!(eq.proof(left, wrong, true).is_none());
        let guards = t.and2(g, h);
        let lemma = t.implies(guards, goal);
        assert_eq!(eq.lemmas(&mut t, &meter).unwrap(), [lemma]);
        t.assert(src1);
        t.assert(src2);
        t.begin_family();
        assert!(matches!(t.check_sat_assuming(&[g, h, neq]), crate::SolveResult::Unsat(_)));
        for guard in [g, h] {
            let result = t.check_sat_assuming(&[guard, neq]);
            assert_eq!(result.model().unwrap().eval_bool(&t, neq), Some(true));
        }
        let result = t.check_sat_assuming_mode(&[g, h, distinct], true);
        assert_eq!(result.model().unwrap().eval_bool(&t, distinct), Some(true));
        assert_eq!(t.last_check_telemetry().bounds_work, 0);
    }

    #[test]
    fn transitive_array_and_index_equalities_are_required_for_read_congruence() {
        let mut t = Terms::new();
        let [a, b] = ["a", "b"].map(|n| t.declare_array(n, 4, 8));
        let [x, y, z] = ["x", "y", "z"].map(|n| t.declare_bv(n, 4));
        let (ax, bz) = (t.select(a, x), t.select(b, z));
        let (xy, yz, ab) = (t.eq(x, y), t.eq(y, z), t.eq(a, b));
        let goal = t.eq(ax, bz);
        let neq = t.not(goal);
        for base in [&[xy, yz, ab][..], &[xy, yz][..], &[ab, yz][..]] {
            let eq = Equalities::build(&mut t, base, &[neq], &Meter::default()).unwrap();
            assert_eq!(eq.proof(ax, bz, true).is_some(), base.len() == 3);
            if let Some(proof) = eq.proof(ax, bz, true) {
                assert!(proof.support.guards.is_empty());
                assert_eq!(proof.support.premises, [xy, yz, ab]);
            }
        }
    }

    #[test]
    fn normalized_product_sums_keep_extension_and_multiplicity() {
        let mut t = Terms::new();
        let [x, y, z] = ["x", "y", "z"].map(|n| t.declare_bv(n, 4));
        let (sx, ux, uy, uz) = (t.sext(x, 4), t.zext(x, 4), t.zext(y, 4), t.zext(z, 4));
        let p = t.bvmul(sx, uy);
        let q = t.bvmul(uy, uz);
        let r = t.bvmul(uz, sx);
        let other = t.bvmul(ux, uy);
        let pq = t.bvadd(p, q);
        let qr = t.bvadd(q, r);
        let sum = t.bvadd(pq, r);
        let same = t.bvadd(qr, p);
        let different = t.bvadd(qr, other);
        let duplicate = t.bvadd(pq, q);
        assert!(bilinear(&t, sum, same, &Meter::default()));
        assert!(!bilinear(&t, sum, different, &Meter::default()));
        assert!(!bilinear(&t, sum, duplicate, &Meter::default()));
    }
}
