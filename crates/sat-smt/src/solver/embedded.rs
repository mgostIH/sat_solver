//! Solve-only residual substitution. In A ∧ R, keep the signed premises A
//! verbatim and use their truth values only below other roots in R. A family
//! prefix may justify a probe rewrite, never the reverse. SAT activations are
//! created later, from the committed roots, not from this temporary memo.

use super::{SolveResult, Solver, UnsatCert};
use crate::linear_bridge::Meter;
use crate::term::{FxMap, Kind, Term, Terms};

const MAX_VISITS: usize = 8192;
const MAX_WORK: u64 = 65_536;
const MAX_NEW_TERMS: usize = 512;

/// Shared by base and suffix within one check. Like store forwarding, this
/// optional rewrite has its own local caps, not a second linear-work ledger.
#[derive(Default)]
pub(super) struct Budget {
    visits: usize,
    work: u64,
    introduced: usize,
    // Only committed operand slots. A retained base and its first probe may
    // rebuild the very same DAG edge in separate transactions.
    counted: FxMap<(Term, usize), ()>,
}

struct Anchor {
    positive: bool,
    embedded: bool,
}

enum Outcome {
    Unchanged,
    Conflict,
    Rewritten(Vec<Term>, u64),
}

fn definition(terms: &Terms, root: Term) -> bool {
    terms.kind(root) == Kind::Eq && terms.args(root).iter().any(|&a| matches!(terms.kind(a), Kind::Var(_)))
}

impl Solver {
    pub(super) fn embedded(&mut self, base: &[Term], targets: &[Term]) -> Result<Option<Vec<Term>>, SolveResult> {
        let count = base.len().saturating_add(targets.len());
        if self.work.proof_mode || targets.is_empty() || count < 2 || self.work.remaining_ticks() == 0 {
            return Ok(None);
        }
        let limit = self.work.remaining_ticks().min(MAX_WORK - self.work.embedded.work);
        let stop = self.terminate.clone();
        let meter = Meter { limit: Some(limit), stop: stop.as_deref(), ..Meter::default() };
        let result = self.substitute_anchors(base, targets, &meter);
        self.work.embedded.work += meter.spent.get();
        if meter.cancelled.get() || self.cancelled() {
            return Err(Self::interrupted());
        }
        match result {
            Some(Outcome::Conflict) => {
                self.stats.rewriter_unsat += 1;
                Err(SolveResult::Unsat(UnsatCert::SmtUnsat))
            }
            Some(Outcome::Rewritten(roots, substitutions)) => {
                self.last_telemetry.embedded_substitutions += substitutions;
                Ok(Some(roots))
            }
            Some(Outcome::Unchanged) => Ok(None),
            None => {
                self.last_telemetry.embedded_cap_exits += 1;
                Ok(None)
            }
        }
    }

    fn substitute_anchors(&mut self, base: &[Term], targets: &[Term], meter: &Meter) -> Option<Outcome> {
        let terms = &mut self.terms;
        let budget = &mut self.work.embedded;
        let count = base.len().saturating_add(targets.len());
        if count > MAX_VISITS - budget.visits || !meter.charge(count + targets.len()) {
            return None;
        }
        budget.visits += count;
        let mut anchors = FxMap::default();
        let mut first = usize::MAX;
        for &root in base.iter().chain(targets) {
            let (atom, positive) = terms.polarity(root);
            if !matches!(
                terms.kind(atom),
                Kind::Var(_) | Kind::Eq | Kind::BvUlt | Kind::BvSlt | Kind::Apply(_) | Kind::Fp(_)
            ) {
                continue;
            }
            let anchor = anchors.entry(atom).or_insert(Anchor { positive, embedded: false });
            if positive != anchor.positive {
                return Some(Outcome::Conflict);
            }
            first = first.min(atom.index());
        }
        if anchors.is_empty() {
            return Some(Outcome::Unchanged);
        }

        // Find proper occurrences first. A signed root's own Not -> atom edge
        // is not one. Even a predicate can be a residual (e.g. ult(ite(p,x,y),z))
        // unless it also supplies a premise. Term IDs increase along use edges.
        let mut stack = Vec::new();
        for &root in targets {
            if !definition(terms, root) {
                stack.push(terms.polarity(root).0);
            }
        }
        let mut seen = FxMap::default();
        let mut parents = Vec::new();
        while let Some(t) = stack.pop() {
            if t.index() <= first || seen.insert(t, ()).is_some() {
                continue;
            }
            let args = terms.args(t);
            let limbs = (terms.width(t) as usize).div_ceil(64);
            if budget.visits == MAX_VISITS || !meter.charge(1 + args.len() + limbs) {
                return None;
            }
            budget.visits += 1;
            for (slot, &a) in args.iter().enumerate() {
                if let Some(anchor) = anchors.get_mut(&a) {
                    anchor.embedded = true;
                    parents.push((t, slot));
                }
                stack.push(a);
            }
        }
        if parents.is_empty() {
            return Some(Outcome::Unchanged);
        }
        let protected =
            |ts: &Terms, root| definition(ts, root) || anchors.get(&ts.polarity(root).0).is_some_and(|a| a.embedded);
        let start = terms.len();
        let ceiling = start.saturating_add(MAX_NEW_TERMS - budget.introduced);
        let mut unchanged = false;
        let rewritten = terms.try_rewrite_bounded(ceiling, self.terminate.as_ref(), |ts| {
            let mut memo = FxMap::default();
            // Intern constants in root order, never in hash-table order.
            for &root in base.iter().chain(targets) {
                let (atom, positive) = ts.polarity(root);
                if anchors.get(&atom).is_some_and(|a| a.embedded) {
                    memo.entry(atom).or_insert_with(|| ts.bool_val(positive));
                }
            }
            let mut out = Vec::with_capacity(targets.len());
            for &root in targets {
                let new = if protected(ts, root) {
                    root
                } else {
                    ts.substitute_one_metered::<true>(root, &mut memo, |ts, n| meter.charge(n) && !ts.over_limit())?
                };
                out.push(new);
            }
            if out == targets {
                unchanged = true;
                return None;
            }
            // Count a DAG edge only if its parent was actually rebuilt, not
            // when discovered under a protected or already substituted atom.
            parents.retain(|(t, _)| {
                !anchors.get(t).is_some_and(|a| a.embedded) && memo.get(t).is_some_and(|new| new != t)
            });
            Some(out)
        });
        budget.introduced += terms.len() - start;
        if unchanged {
            return Some(Outcome::Unchanged);
        }
        let roots = rewritten?;
        let substitutions = parents.into_iter().filter(|&edge| budget.counted.insert(edge, ()).is_none()).count();
        Some(Outcome::Rewritten(roots, substitutions as u64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    fn solver() -> Solver {
        Solver::with_config(Config {
            linear: None,
            eliminate_unconstrained: false,
            exhaustive_limit: 0,
            prop_steps: 0,
            ..Config::default()
        })
    }

    fn predicate(s: &mut Solver) -> Term {
        let x = s.declare_bv("x", 5);
        let y = s.declare_bv("y", 5);
        s.bvslt(x, y)
    }

    #[test]
    fn signs_are_retained_and_opposite_anchors_refute_in_either_order() {
        let mut s = solver();
        let p = predicate(&mut s);
        let q = s.declare_bool("q");
        let np = s.not(p);
        let nq = s.not(q);
        let implication = s.implies(p, q);
        let disjunction = s.or2(p, q);
        let neither = s.not(disjunction);
        for (root, target, expected) in [(p, implication, q), (np, disjunction, q), (np, neither, nq)] {
            assert_eq!(s.embedded(&[], &[root, target, root]).unwrap().unwrap(), [root, expected, root]);
        }
        for conflict in [[p, np], [np, p]] {
            let start = s.len();
            assert!(matches!(s.embedded(&[], &conflict), Err(SolveResult::Unsat(UnsatCert::SmtUnsat))));
            assert_eq!(s.len(), start);
            assert!(matches!(s.check_sat_assuming(&conflict), SolveResult::Unsat(UnsatCert::SmtUnsat)));
            assert_eq!(s.last_check_telemetry().embedded_substitutions, 0);
        }
    }

    #[test]
    fn disjuncts_and_negated_compounds_do_not_supply_unconditional_facts() {
        let mut s = solver();
        let p = predicate(&mut s);
        let q = s.declare_bool("q");
        let r = s.declare_bool("r");
        let np = s.not(p);
        let disjunction = s.or2(p, q);
        let implication = s.implies(p, r);
        let both = s.and2(p, q);
        let not_both = s.not(both);
        assert!(s.embedded(&[], &[disjunction, implication, not_both]).unwrap().is_none());
        for assumption in [p, np] {
            let roots = [disjunction, implication, not_both, assumption];
            let answer = s.check_sat_assuming(&roots);
            let model = answer.model().unwrap();
            for root in roots {
                assert_eq!(model.eval_bool(&s, root), Some(true));
            }
        }
    }

    #[test]
    fn shared_edges_count_once_and_asserted_definitions_are_preserved() {
        let mut s = solver();
        let p = predicate(&mut s);
        let [a, b, x] = ["a", "b", "result"].map(|n| s.declare_bv(n, 5));
        let mux = s.ite(p, a, b);
        let definition = s.eq(x, mux);
        let [left, right] = [s.bvslt(mux, b), s.bvult(mux, b)];
        let expected = [p, definition, s.bvslt(a, b), s.bvult(a, b)];
        let out = s.embedded(&[], &[p, definition, left, right]).unwrap().unwrap();
        assert_eq!(out, expected);
        assert_eq!(s.last_telemetry.embedded_substitutions, 1, "one shared ITE condition");
    }

    #[test]
    fn first_family_probe_does_not_recount_a_shared_base_condition() {
        let mut s = solver();
        let p = predicate(&mut s);
        let [a, b, x, y] = ["a", "b", "x", "y"].map(|n| s.declare_bv(n, 5));
        let mux = s.ite(p, a, b);
        let base = s.bvslt(mux, x);
        let probe = s.bvslt(mux, y);
        s.assert(p);
        s.assert(base);
        s.begin_family();
        for total in 1..=2 {
            let result = s.check_sat_assuming(&[probe]);
            let model = result.model().unwrap();
            assert!([p, base, probe].iter().all(|&root| model.eval_bool(&s, root) == Some(true)));
            assert_eq!(s.last_check_telemetry().embedded_substitutions, 1);
            assert_eq!(s.stats().embedded_substitutions, total);
        }
    }

    #[test]
    fn term_cap_rolls_back_the_whole_transaction_and_preserves_charge() {
        let mut s = solver();
        let p = predicate(&mut s);
        let np = s.not(p);
        let [q, r, u] = ["q", "r", "u"].map(|n| s.declare_bool(n));
        let first = s.or(&[p, q, r]);
        let second = s.or(&[p, q, u]);
        s.ff();
        let start = s.len();
        let roots = [np, first, second];
        s.set_term_limit(Some(start as u64 + 1));
        assert!(s.embedded(&[], &roots).unwrap().is_none());
        assert_eq!(s.len(), start);
        assert_eq!(s.find(Kind::Or, &[q, r]), None);
        assert!(!s.over_limit());
        assert_eq!(s.last_telemetry.embedded_cap_exits, 1);
        assert_eq!(s.last_telemetry.embedded_substitutions, 0);
        assert!(s.work.embedded.work > 0);
        let result = s.check_sat_assuming(&roots);
        let model = result.model().expect("a failed optional rewrite leaves the original program usable");
        assert!(roots.iter().all(|&t| model.eval_bool(&s, t) == Some(true)));
        assert_eq!(s.stats().embedded_cap_exits, 1);
        assert_eq!(s.telemetry().embedded_cap_exits, 1);
        assert_eq!(s.stats().embedded_substitutions, 0);
        s.set_term_limit(None);
        assert!(s.check_sat_assuming(&roots).model().is_some());
        assert_eq!(s.stats().embedded_substitutions, 2);
        assert_eq!(s.stats().embedded_cap_exits, 1);
        assert_eq!(s.last_check_telemetry().embedded_cap_exits, 0);
    }

    #[test]
    fn local_visit_and_work_caps_leave_no_fact_or_partial_result() {
        let mut s = solver();
        let p = predicate(&mut s);
        let q = s.declare_bool("q");
        let implication = s.implies(p, q);
        let start = s.len();
        s.work.embedded.visits = MAX_VISITS - 1;
        assert!(s.embedded(&[], &[p, implication]).unwrap().is_none());
        s.work.embedded = Budget { work: MAX_WORK - 5, ..Budget::default() };
        assert!(s.embedded(&[], &[p, implication]).unwrap().is_none());
        assert_eq!(s.len(), start);
        assert_eq!(s.last_telemetry.embedded_cap_exits, 2);
        assert_eq!(s.last_telemetry.embedded_substitutions, 0);
    }

    #[test]
    fn proof_mode_bypasses_the_pass_and_probe_facts_never_enter_a_sibling() {
        let mut s = solver();
        let p = predicate(&mut s);
        let q = s.declare_bool("q");
        let np = s.not(p);
        let nq = s.not(q);
        let implication = s.implies(p, q);
        s.begin_family();
        let mut total = 0;
        for proof in [false, true, false] {
            let answer = s.check_sat_assuming_mode(&[p, implication], proof);
            let model = answer.model().expect("p and (p implies q)");
            assert_eq!(model.eval_bool(&s, p), Some(true));
            assert_eq!(model.eval_bool(&s, q), Some(true));
            assert_eq!(s.last_check_telemetry().embedded_substitutions, u64::from(!proof));
            total += u64::from(!proof);
            assert_eq!(s.telemetry().embedded_substitutions, total);
            assert_eq!(s.stats().embedded_substitutions, total);
            let sibling = s.check_sat_assuming_mode(&[np, nq, implication], proof);
            let model = sibling.model().expect("the preceding p must not be a permanent fact");
            assert_eq!(model.eval_bool(&s, p), Some(false));
            assert_eq!(model.eval_bool(&s, q), Some(false));
            // Both p and q now have signed anchors in the probe.
            assert_eq!(s.last_check_telemetry().embedded_substitutions, 2 * u64::from(!proof));
            total += 2 * u64::from(!proof);
            assert_eq!(s.stats().embedded_substitutions, total);
        }
        s.end_family();
        s.assert(p);
        s.begin_family();
        assert!(s.check_sat_assuming(&[implication]).model().is_some());
        assert_eq!(s.last_check_telemetry().embedded_substitutions, 1);
        assert!(matches!(s.check_sat_assuming(&[np]), SolveResult::Unsat(_)));
        s.reset_assertions();
        assert!(s.check_sat_assuming(&[np]).model().is_some());
    }

    #[test]
    fn boolean_domain_substitution_is_not_charged_as_an_embedded_rewrite() {
        let mut s = solver();
        let p = s.declare_bool("p");
        let q = s.declare_bool("q");
        let implication = s.implies(p, q);
        let answer = s.check_sat_assuming(&[p, implication]);
        assert_eq!(answer.model().unwrap().eval_bool(&s, q), Some(true));
        assert_eq!(s.stats().embedded_substitutions, 0);
    }
}
