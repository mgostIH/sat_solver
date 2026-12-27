//! The algebraic pass owns no SAT literals. Only a fixed single-check scope
//! may project; a family always keeps its full base, even after a closed SAT.

use super::{Prepared, Reason, Recover, SolveResult, Solver, Stats, UnsatCert};
use crate::gf2_linear::{Gf2Substitution, assignable};
use crate::linear_bridge::{self, BridgeLimit, BridgeOutcome, BridgeRecovery, BridgeStats, Meter, Scope};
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

impl Solver {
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
        let scope = match scope {
            Scope::Probe(Some(base)) if base.options != options => Scope::Probe(None),
            other => other,
        };
        let building = matches!(scope, Scope::Base(_));
        let project = matches!(scope, Scope::Single) && self.config.eliminate_unconstrained;
        if matches!(scope, Scope::Probe(Some(_))) {
            self.stats.linear_basis_reuses += 1;
        }
        let remaining = self.config.tick_limit.unwrap_or(u64::MAX).saturating_sub(self.last_telemetry.linear_work);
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
        let spent = meter.spent.get();
        self.stats.linear_work = self.stats.linear_work.saturating_add(spent);
        self.last_telemetry.linear_work += spent;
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
