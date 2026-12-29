//! The algebraic pass owns no SAT literals. Only a fixed single-check scope
//! may project; a family always keeps its full base, even after a closed SAT.

use super::{Prepared, Reason, Recover, SolveResult, Solver, Stats, UnsatCert};
use crate::gf2_linear::{Gf2Substitution, assignable};
use crate::linear_bridge::{self, BridgeLimit, BridgeOutcome, BridgeRecovery, BridgeStats, Meter, Scope};
use crate::obligation::Demands;
use crate::term::FxMap;
use crate::{Term, Terms};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinearFallback {
    /// A consistent relaxation is not a satisfying assignment.
    Open,
    Limit(BridgeLimit),
    TickLimit,
    Cancelled,
    Validation,
}

impl Stats {
    fn record_linear(&mut self, pass: &BridgeStats) {
        self.linear_rounds += pass.rounds as u64;
        self.linear_exchanges += (pass.mod_to_gf2 + pass.gf2_to_mod) as u64;
        for gf in &pass.gf2 {
            self.linear_row_ops += gf.row_ops as u64;
            self.linear_fill_in += gf.fill_in as u64;
        }
        for ring in &pass.modular {
            self.linear_row_ops += ring.row_ops as u64;
            self.linear_col_ops += ring.col_ops as u64;
            self.linear_limb_work = self.linear_limb_work.saturating_add(ring.limb_work as u64);
        }
    }

    pub(super) fn linear_declined(&mut self, reason: LinearFallback) {
        self.linear_fallbacks += 1;
        self.linear_last_fallback = Some(reason);
    }
}

#[derive(Default)]
pub(super) struct DemandCheck {
    pub rewritten: Option<Vec<Term>>,
    /// None when the scan was capped or its roots have since changed.
    pub has_rows: Option<bool>,
    /// True once collection, solving, and any rewrite completed without declining.
    pub completed: bool,
}

enum ObligationOutcome {
    Refuted,
    Unchanged,
    Rewritten(Vec<Term>),
    Declined,
}

impl Solver {
    /// A demand proof is valid only while all its anchors are retained. The
    /// prefix is inspected in a rollback-only scope so discarded prefix nodes
    /// never survive even when the suffix rewrites. Unresolved equalities are
    /// never assigned a model's truth value.
    pub(super) fn gf2_obligations(
        &mut self,
        base: &[Term],
        roots: &[Term],
        inspect_base: bool,
    ) -> Result<DemandCheck, SolveResult> {
        let mut check = DemandCheck::default();
        let Some(options) = self.config.linear else {
            check.completed = true;
            return Ok(check);
        };
        if self.work.proof_mode || self.config.tick_limit == Some(0) || options.max_rounds == 0 {
            return Ok(check);
        }
        let remaining = self.work.remaining_ticks();
        let limit = remaining.min(options.max_work as u64).min(1 << 23);
        let meter = Meter { limit: Some(limit), stop: self.terminate.as_deref(), ..Meter::default() };
        let mut stats = crate::gf2_linear::Gf2WorkStats::default();
        let outcome = (|| {
            let Some(Demands { premises, goals, mut memo, inspect_base, has_rows }) =
                Demands::collect(&self.terms, base, roots, inspect_base, &meter)
            else {
                return ObligationOutcome::Declined;
            };
            check.has_rows = Some(has_rows);
            if goals.is_empty() || premises.is_empty() {
                return ObligationOutcome::Unchanged;
            }
            let Ok(forced) =
                linear_bridge::implications(&self.terms, premises, &goals, options, &meter, &mut stats)
            else {
                return ObligationOutcome::Declined;
            };
            if forced.is_empty() {
                return ObligationOutcome::Unchanged;
            }
            let ceiling = self.terms.len().saturating_add(512);
            // Rollback-only prefix inspection: even if the suffix later rewrites,
            // no prefix-interned node may be published into the shared arena.
            if inspect_base {
                let mut prefix_refuted = false;
                let mut prefix_ok = false;
                self.terms.try_rewrite_bounded(ceiling, self.terminate.as_ref(), |terms| {
                    let mut prefix_memo = memo.clone();
                    for &(eq, value) in &forced {
                        meter.charge(1).then_some(())?;
                        prefix_memo.insert(eq, terms.bool_val(value));
                    }
                    for &t in base {
                        let new =
                            terms.substitute_one_metered::<true>(t, &mut prefix_memo, |_, n| meter.charge(n))?;
                        if terms.bool_value(new) == Some(false) {
                            prefix_refuted = true;
                            return None;
                        }
                    }
                    prefix_ok = true;
                    None::<()>
                });
                if prefix_refuted {
                    return ObligationOutcome::Refuted;
                }
                if !prefix_ok {
                    return ObligationOutcome::Declined;
                }
            }
            if roots.is_empty() {
                return ObligationOutcome::Unchanged;
            }
            let mut suffix_refuted = false;
            let mut suffix_ok = false;
            let rewritten = self.terms.try_rewrite_bounded(ceiling, self.terminate.as_ref(), |terms| {
                for (eq, value) in forced {
                    meter.charge(1).then_some(())?;
                    memo.insert(eq, terms.bool_val(value));
                }
                let mut out = Vec::with_capacity(roots.len());
                for &t in roots {
                    let new = terms.substitute_one_metered::<true>(t, &mut memo, |_, n| meter.charge(n))?;
                    if terms.bool_value(new) == Some(false) {
                        suffix_refuted = true;
                        return None;
                    }
                    out.push(new);
                }
                suffix_ok = true;
                (out != roots).then_some(out)
            });
            if suffix_refuted {
                ObligationOutcome::Refuted
            } else if let Some(new) = rewritten {
                ObligationOutcome::Rewritten(new)
            } else if suffix_ok {
                ObligationOutcome::Unchanged
            } else {
                ObligationOutcome::Declined
            }
        })();
        self.stats.linear_row_ops += stats.row_ops as u64;
        self.stats.linear_fill_in += stats.fill_in as u64;
        self.work.other_linear_work += meter.spent.get();
        if meter.cancelled.get() || self.cancelled() {
            self.stats.linear_declined(LinearFallback::Cancelled);
            return Err(Self::interrupted());
        }
        if meter.exhausted.get() && limit == remaining {
            self.stats.linear_declined(LinearFallback::TickLimit);
            return Err(SolveResult::Unknown(Reason::TickLimit));
        }
        match outcome {
            ObligationOutcome::Refuted => {
                self.stats.linear_unsat += 1;
                return Err(SolveResult::Unsat(UnsatCert::SmtUnsat));
            }
            ObligationOutcome::Rewritten(new) => {
                check.completed = true;
                check.has_rows = None;
                let changes = roots.iter().zip(&new).filter(|(old, new)| old != new).count();
                self.last_telemetry.obligation_rewrites += changes as u64;
                check.rewritten = Some(new);
            }
            ObligationOutcome::Unchanged => {
                check.completed = true;
            }
            ObligationOutcome::Declined => {}
        }
        Ok(check)
    }

    pub(super) fn uncached_delta(
        &mut self,
        prefix: usize,
        roots: &[Term],
        scanned: Option<bool>,
    ) -> Result<bool, SolveResult> {
        if let Some(has_rows) = scanned {
            return Ok(has_rows);
        }
        let Some(options) = self.config.linear else { return Ok(false) };
        if self.config.tick_limit == Some(0) || options.max_rounds == 0 {
            return Ok(false);
        }
        // The uncached modular extractor first visits *all* joint roots.
        // Reserve the prefix, but only debit the suffix actually inspected.
        let visits = options.modular.max_visits.saturating_sub(prefix);
        let meter =
            Meter { limit: Some(self.work.remaining_ticks()), stop: self.terminate.as_deref(), ..Meter::default() };
        let found = linear_bridge::has_row(&self.terms, roots, visits, &meter);
        self.work.other_linear_work += meter.spent.get();
        if meter.cancelled.get() || self.cancelled() {
            self.stats.linear_declined(LinearFallback::Cancelled);
            return Err(Self::interrupted());
        }
        if meter.exhausted.get() {
            self.stats.linear_declined(LinearFallback::TickLimit);
            return Err(SolveResult::Unknown(Reason::TickLimit));
        }
        Ok(found)
    }

    pub(super) fn linear(
        &mut self,
        prepared: &mut Prepared,
        original: &[Term],
        scope: Scope<'_>,
    ) -> Result<(), SolveResult> {
        let Some(options) = self.config.linear else { return Ok(()) };
        // Zero ticks still permits the separately budgeted word evaluator and
        // propagation probe; do not start an algebraic pass without an allowance.
        if prepared.roots.is_empty() || self.config.tick_limit == Some(0) {
            return Ok(());
        }
        let building = matches!(scope, Scope::Base(_));
        let project = matches!(scope, Scope::Single) && self.config.eliminate_unconstrained;
        // A sink requests the ordinary, unfiltered joint pass. The independent
        // evidence replay also starts from scratch, on the captured input.
        let scope = if self.work.proof_mode { Scope::Single } else { scope };
        if matches!(scope, Scope::Probe(Some(_))) {
            self.stats.linear_basis_reuses += 1;
        }
        let remaining = self.work.remaining_ticks();
        let meter = Meter { limit: Some(remaining), stop: self.terminate.as_deref(), ..Meter::default() };
        // Partial-domain narrowing replaces a word by a concat of constants
        // and slices, hiding ring equations such as 2*x=2 with x's MSB set.
        // In that case use the equivalent pre-narrowing scope. Family domains
        // belong to the immutable base, so the prefix choice never varies.
        let roots = if prepared.domains.values().any(|d| d.value().is_none()) { original } else { &prepared.roots };
        let pass = linear_bridge::solve_metered(&self.terms, roots, options, scope, &meter);
        self.stats.record_linear(&pass.stats);
        if project
            && matches!(pass.outcome, BridgeOutcome::Simplified)
            && let Some(plan) = pass.recovery
            && let Some(projection) = self.terms.try_rewrite(|terms| project_scope(terms, prepared, &plan, &meter))
        {
            prepared.evaluate = projection.rewritten;
            prepared.recover.push(vec![Recover::LinearBridge(projection.replacements)]);
            self.stats.linear_eliminated_words += projection.word_count as u64;
            self.stats.linear_eliminated_bits += projection.bit_count as u64;
        }
        self.work.other_linear_work += meter.spent.get();
        if meter.cancelled.get() || self.cancelled() {
            self.stats.linear_declined(LinearFallback::Cancelled);
            return Err(Self::interrupted());
        }
        if meter.exhausted.get() {
            self.stats.linear_declined(LinearFallback::TickLimit);
            return Err(SolveResult::Unknown(Reason::TickLimit));
        }
        if self.terms.over_limit() {
            return Err(SolveResult::Unknown(Reason::TermLimit));
        }
        match pass.outcome {
            // The bridge calls witness.verify() on the original matrix before
            // publishing either kind of contradiction, including imported rows.
            BridgeOutcome::Unsat(_) => {
                self.stats.linear_unsat += 1;
                return Err(SolveResult::Unsat(UnsatCert::SmtUnsat));
            }
            BridgeOutcome::ClosedSat(model) => {
                // Includes discard_auxiliaries and all pre-rewrite assumptions.
                if let sat @ SolveResult::Sat(_) = self.finish_model(model, original, &[]) {
                    self.stats.linear_sat += 1;
                    return Err(sat);
                }
                self.stats.linear_declined(LinearFallback::Validation);
            }
            BridgeOutcome::Simplified if building => self.stats.linear_basis_builds += 1,
            BridgeOutcome::Simplified => self.stats.linear_declined(LinearFallback::Open),
            BridgeOutcome::Fallback(reason) => self.stats.linear_declined(LinearFallback::Limit(reason)),
        }
        Ok(())
    }
}

struct Projection {
    rewritten: Vec<Term>,
    replacements: Vec<(Term, Term)>,
    word_count: usize,
    bit_count: usize,
}

/// Simultaneously substitute in *every* residual conjunct, including the
/// equations used to obtain the pivots. A domain variable stays protected: its
/// defining constraints are kept separately for the exhaustive evaluator.
/// Keep opaque RHSs in the residual, rather than duplicating their cones.
fn project_scope(terms: &mut Terms, prepared: &Prepared, plan: &BridgeRecovery, meter: &Meter) -> Option<Projection> {
    let mut words = FxMap::default();
    for word in plan.words() {
        if prepared.domains.contains_key(&word.target) {
            continue;
        }
        debug_assert!(assignable(terms, word.target));
        let limbs = (word.constant.width() as usize).div_ceil(64);
        if !meter.charge(limbs) || terms.at_limit() {
            return None;
        }
        let mut rhs = terms.bv(word.constant.clone());
        for (input, coefficient) in &word.inputs {
            if !meter.charge(limbs) || terms.at_limit() {
                return None;
            }
            let coefficient = terms.bv(coefficient.clone());
            let product = terms.bvmul(*input, coefficient);
            rhs = terms.bvadd(rhs, product);
        }
        words.insert(word.target, rhs);
    }
    let mut by_term: BTreeMap<Term, Vec<&Gf2Substitution>> = BTreeMap::new();
    for bit in plan.bits().substitutions() {
        let target = bit.target.term;
        debug_assert!(assignable(terms, target));
        if !prepared.domains.contains_key(&target) && bit.inputs.iter().all(|atom| assignable(terms, atom.term)) {
            by_term.entry(target).or_default().push(bit);
        }
    }
    let mut replacements: Vec<_> = words.iter().map(|(&x, &rhs)| (x, rhs)).collect();
    let mut bit_count = 0;
    for (target, mut bits) in by_term {
        // RREF right-hand sides read only free bits. Whole-word pivots are
        // disjoint from bit targets and must be applied on those RHSs first.
        bits.sort_unstable_by_key(|s| s.target.bit);
        let rhs = replace_bits(terms, target, &bits, &words, meter)?;
        replacements.push((target, rhs));
        bit_count += bits.len();
    }
    if replacements.is_empty() || terms.at_limit() {
        return None;
    }
    let word_count = words.len();
    let mut memo = words;
    memo.extend(replacements[word_count..].iter().copied());
    let mut rewritten = Vec::with_capacity(prepared.evaluate.len());
    for &root in &prepared.evaluate {
        let new = terms.substitute_one_metered::<true>(root, &mut memo, |t, n| meter.charge(n) && !t.at_limit())?;
        if terms.bool_value(new) != Some(true) {
            rewritten.push(new);
        }
    }
    Some(Projection { rewritten, replacements, word_count, bit_count })
}

/// Rebuild one word low-to-high. Unmodified runs refer to the residual word,
/// not zeroes or the particular solution chosen while factoring the system.
fn replace_bits(
    terms: &mut Terms,
    target: Term,
    bits: &[&Gf2Substitution],
    words: &FxMap<Term, Term>,
    meter: &Meter,
) -> Option<Term> {
    let mut lo = 0;
    let mut result = None;
    for bit in bits {
        if !meter.charge(1) || terms.at_limit() {
            return None;
        }
        let i = bit.target.bit;
        if lo < i {
            let gap = terms.extract(target, i - 1, lo);
            result = Some(result.map_or(gap, |suffix| terms.concat(gap, suffix)));
        }
        let mut value = terms.bv_u64(u64::from(bit.constant), 1);
        for atom in &bit.inputs {
            if !meter.charge(1) || terms.at_limit() {
                return None;
            }
            let input = words.get(&atom.term).copied().unwrap_or(atom.term);
            let b = if terms.sort(input).is_bool() {
                let one = terms.bv_u64(1, 1);
                let zero = terms.bv_zero(1);
                terms.ite(input, one, zero)
            } else {
                terms.extract(input, atom.bit, atom.bit)
            };
            value = terms.bvxor(value, b);
        }
        result = Some(result.map_or(value, |suffix| terms.concat(value, suffix)));
        if terms.over_limit() {
            return None;
        }
        lo = i + 1;
    }
    let mut result = result?;
    if lo < terms.width(target) {
        let high = terms.extract(target, terms.width(target) - 1, lo);
        result = terms.concat(high, result);
    }
    if terms.sort(target).is_bool() {
        let one = terms.bv_u64(1, 1);
        result = terms.eq(result, one);
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_inspection_rolls_back_even_when_suffix_rewrites() {
        let run_case = |with_prefix_or: bool| {
            let mut s = Solver::new();
            let [x, y, z] = ["x", "y", "z"].map(|name| s.declare_bv(name, 8));
            let xy = s.bvxor(x, y);
            let yz = s.bvxor(y, z);
            let xz = s.bvxor(x, z);
            let c1 = s.bv_u64(0x53, 8);
            let c2 = s.bv_u64(0x89, 8);
            let c3 = s.bv_u64(0x53 ^ 0x89, 8);
            let p0 = s.eq(xy, c1);
            let p1 = s.eq(yz, c2);
            let eq = s.eq(xz, c3);
            let neq = s.not(eq);
            let [p, q, r, t] = ["p", "q", "r", "t"].map(|name| s.declare_bool(name));
            let prefix = if with_prefix_or { s.or(&[neq, p, q]) } else { s.tt() };
            let suffix_or = s.or(&[neq, r, t]);
            let _ = (s.tt(), s.ff());
            let before = s.len();
            let check = s.gf2_obligations(&[p0, p1, prefix], &[suffix_or], true).expect("completed");
            assert!(check.completed);
            let expected_suffix = s.or2(r, t);
            assert_eq!(check.rewritten, Some(vec![expected_suffix]));
            s.len() - before
        };
        // Inspecting `prefix_or` must leave zero extra interned nodes compared to `tt()`.
        assert_eq!(run_case(true), run_case(false));
    }
}
