//! Root-level congruence of irredundant AND, XOR, and ITE gates.
//!
//! Output equivalences are justified by gate clauses; XOR and ITE matches
//! emit explicit RUP case-split lemmas before the binary implications.

use super::{Lit, Solver};
use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::Ordering;
use std::time::Instant;

fn pair(a: Lit, b: Lit) -> (Lit, Lit) {
    if a < b { (a, b) } else { (b, a) }
}

fn triple(a: Lit, b: Lit, c: Lit) -> [Lit; 3] {
    let mut result = [a, b, c];
    result.sort_unstable();
    result
}

struct CongruenceBudget {
    ticks: u64,
    limit: u64,
    next_poll: u64,
    terminate: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    deadline: Option<Instant>,
}

impl CongruenceBudget {
    fn charge(&mut self, amount: u64) -> bool {
        self.ticks = self.ticks.saturating_add(amount).min(self.limit);
        if self.ticks >= self.limit {
            return false;
        }
        if self.ticks >= self.next_poll {
            self.next_poll = self.ticks.saturating_add(1024);
            if self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
                || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
            {
                return false;
            }
        }
        true
    }
}

impl Solver {
    pub(super) fn congruence(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        self.stats.congruence_rounds += 1;
        loop {
            let remaining = self.work_limit.map_or(u64::MAX, |limit| limit.saturating_sub(self.stats.work_ticks()));
            let mut budget = CongruenceBudget {
                ticks: 0,
                limit: 20_000_000.min(remaining),
                next_poll: 0,
                terminate: self.terminate.clone(),
                deadline: self.deadline,
            };
            let mut binaries = HashSet::new();
            // Each mask denotes the literal signs in one full-width XOR clause.
            let mut xor_clauses = BTreeMap::<Vec<usize>, u32>::new();
            let mut ternaries = HashSet::<[Lit; 3]>::new();
            let mut ternary_occurrences = vec![Vec::<[Lit; 3]>::new(); self.vals.len()];
            for cref in self.db.refs() {
                if !budget.charge(1) {
                    self.stats.work_extra = self.stats.work_extra.saturating_add(budget.ticks);
                    return;
                }
                if self.db.is_deleted(cref) || self.db.is_learnt(cref) {
                    continue;
                }
                let clause = self.db.lits(cref);
                if clause.len() == 2 {
                    let a = clause[0];
                    let b = clause[1];
                    if self.value(a) == 0 && self.value(b) == 0 {
                        binaries.insert(pair(a, b));
                    }
                } else if (3..=5).contains(&clause.len()) && clause.iter().all(|&lit| self.value(lit) == 0) {
                    if !budget.charge(clause.len() as u64) {
                        self.stats.work_extra = self.stats.work_extra.saturating_add(budget.ticks);
                        return;
                    }
                    if clause.len() == 3 {
                        let key = triple(clause[0], clause[1], clause[2]);
                        if ternaries.insert(key) {
                            for &lit in &key {
                                ternary_occurrences[lit.code()].push(key);
                            }
                        }
                    }
                    let mut lits = clause.to_vec();
                    lits.sort_unstable_by_key(|lit| lit.var().index());
                    if lits.windows(2).any(|w| w[0].var() == w[1].var()) {
                        continue;
                    }
                    let mut mask = 0u32;
                    let mut vars = Vec::with_capacity(lits.len());
                    for (i, lit) in lits.iter().enumerate() {
                        vars.push(lit.var().index());
                        mask |= u32::from(lit.is_negative()) << i;
                    }
                    *xor_clauses.entry(vars).or_default() |= 1u32 << mask;
                }
            }
            let mut gates = BTreeMap::<Vec<Lit>, Lit>::new();
            let mut merges = Vec::new();
            'scan: for cref in self.db.refs() {
                if !budget.charge(1) {
                    break;
                }
                let clause = self.db.lits(cref);
                if self.db.is_deleted(cref)
                    || self.db.is_learnt(cref)
                    || !(3..=65).contains(&clause.len())
                    || clause.iter().any(|&lit| self.value(lit) != 0)
                {
                    continue;
                }
                for &output in clause {
                    let mut found = true;
                    for &lit in clause {
                        if !budget.charge(1) {
                            break 'scan;
                        }
                        if lit != output && !binaries.contains(&pair(!output, !lit)) {
                            found = false;
                            break;
                        }
                    }
                    if found {
                        let mut inputs: Vec<_> =
                            clause.iter().copied().filter(|&lit| lit != output).map(|lit| !lit).collect();
                        inputs.sort_unstable();
                        self.stats.congruence_and_gates += 1;
                        if let Some(&other) = gates.get(&inputs) {
                            if other != output {
                                merges.push((other, output));
                            }
                        } else {
                            gates.insert(inputs, output);
                        }
                    }
                }
            }
            let mut xor_gates = BTreeMap::<Vec<usize>, Lit>::new();
            let mut xor_merges = Vec::<(Lit, Lit, Vec<usize>)>::new();
            'xor: for (vars, present) in xor_clauses {
                let mut required = [0u32; 2];
                for mask in 0..(1u32 << vars.len()) {
                    if !budget.charge(1) {
                        break 'xor;
                    }
                    required[(mask.count_ones() & 1) as usize] |= 1u32 << mask;
                }
                for (parity, &mask) in required.iter().enumerate() {
                    if present & mask != mask {
                        continue;
                    }
                    for (index, &output) in vars.iter().enumerate() {
                        if !budget.charge(vars.len() as u64) {
                            break 'xor;
                        }
                        let inputs: Vec<_> =
                            vars.iter().copied().enumerate().filter_map(|(i, v)| (i != index).then_some(v)).collect();
                        // Clauses with sign parity p exclude assignments of parity p.
                        let output = Lit::from_code((2 * output + usize::from(parity == 0)) as u32);
                        self.stats.congruence_xor_gates += 1;
                        if let Some(&other) = xor_gates.get(&inputs) {
                            if other != output {
                                xor_merges.push((other, output, inputs));
                            }
                        } else {
                            xor_gates.insert(inputs, output);
                        }
                    }
                }
            }
            let mut ite_gates = BTreeMap::<[Lit; 3], Lit>::new();
            let mut ite_seen = HashSet::<([Lit; 3], Lit)>::new();
            let mut ite_merges = Vec::<(Lit, Lit, Lit)>::new();
            let mut ternary_order: Vec<_> = ternaries.iter().copied().collect();
            ternary_order.sort_unstable();
            'ite: for first in &ternary_order {
                for output_index in 0..3 {
                    let output = first[output_index];
                    for condition_index in 0..3 {
                        if condition_index == output_index {
                            continue;
                        }
                        let not_condition = first[condition_index];
                        let not_then = first[3 - output_index - condition_index];
                        if !budget.charge(1) {
                            break 'ite;
                        }
                        if !ternaries.contains(&triple(!output, not_condition, !not_then)) {
                            continue;
                        }
                        for second in &ternary_occurrences[output.code()] {
                            if !budget.charge(1) {
                                break 'ite;
                            }
                            let condition = !not_condition;
                            if !second.contains(&condition) {
                                continue;
                            }
                            let Some(&not_else) = second.iter().find(|&&lit| lit != output && lit != condition) else {
                                continue;
                            };
                            let vars = [output.var(), condition.var(), not_then.var(), not_else.var()];
                            if vars.iter().enumerate().any(|(i, var)| vars[..i].contains(var)) {
                                continue;
                            }
                            if !ternaries.contains(&triple(!output, condition, !not_else)) {
                                continue;
                            }
                            let mut rhs = [condition, !not_then, !not_else];
                            if rhs[0].is_negative() {
                                rhs[0] = !rhs[0];
                                rhs.swap(1, 2);
                            }
                            let mut lhs = output;
                            if rhs[1].is_negative() {
                                rhs[1] = !rhs[1];
                                rhs[2] = !rhs[2];
                                lhs = !lhs;
                            }
                            if !ite_seen.insert((rhs, lhs)) {
                                continue;
                            }
                            self.stats.congruence_ite_gates += 1;
                            if let Some(&other) = ite_gates.get(&rhs) {
                                if other != lhs {
                                    ite_merges.push((other, lhs, rhs[0]));
                                }
                            } else {
                                ite_gates.insert(rhs, lhs);
                            }
                        }
                    }
                }
            }
            self.stats.work_extra = self.stats.work_extra.saturating_add(budget.ticks);
            if self.work_limit_reached()
                || self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
                || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
            {
                break;
            }
            for (a, b) in merges {
                if self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
                    || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
                    || self.work_limit_reached()
                {
                    return;
                }
                self.stats.work_extra = self.stats.work_extra.saturating_add(1);
                for binary in [[!a, b], [a, !b]] {
                    if let Some(proof) = &mut self.proof {
                        proof.add(&binary);
                    }
                    self.add_internal_clause(&binary);
                    if !self.ok {
                        return;
                    }
                }
                self.stats.congruence_merges += 1;
            }
            for (a, b, inputs) in xor_merges {
                if self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
                    || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
                    || self.work_limit_reached()
                {
                    return;
                }
                self.stats.work_extra = self.stats.work_extra.saturating_add((1usize << inputs.len()) as u64);
                for binary in [[!a, b], [a, !b]] {
                    // Resolve over all but one XOR input, from the leaves up.
                    let mut intermediates = Vec::new();
                    if let Some(proof) = &mut self.proof {
                        for width in (1..inputs.len()).rev() {
                            for signs in 0..(1usize << width) {
                                let mut lemma = Vec::with_capacity(width + 2);
                                lemma.extend(binary);
                                for (i, &var) in inputs[..width].iter().enumerate() {
                                    lemma.push(Lit::from_code((2 * var + ((signs >> i) & 1)) as u32));
                                }
                                proof.add(&lemma);
                                intermediates.push(lemma);
                            }
                        }
                        proof.add(&binary);
                    }
                    self.add_internal_clause(&binary);
                    if let Some(proof) = &mut self.proof {
                        for lemma in intermediates {
                            proof.delete(&lemma);
                        }
                    }
                    if !self.ok {
                        return;
                    }
                }
                self.stats.congruence_xor_merges += 1;
            }
            for (a, b, condition) in ite_merges {
                if self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
                    || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
                    || self.work_limit_reached()
                {
                    return;
                }
                self.stats.work_extra = self.stats.work_extra.saturating_add(4);
                for binary in [[!a, b], [a, !b]] {
                    let left = [binary[0], binary[1], condition];
                    let right = [binary[0], binary[1], !condition];
                    if let Some(proof) = &mut self.proof {
                        proof.add(&left);
                        proof.add(&right);
                        proof.add(&binary);
                    }
                    self.add_internal_clause(&binary);
                    if let Some(proof) = &mut self.proof {
                        proof.delete(&left);
                        proof.delete(&right);
                    }
                    if !self.ok {
                        return;
                    }
                }
                self.stats.congruence_ite_merges += 1;
            }
            let previous = self.stats.substituted_vars;
            self.substitute();
            if !self.ok || self.stats.substituted_vars == previous {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;
    use sat_types::Var;

    #[test]
    fn index_respects_remaining_work() {
        let mut solver = Solver::new(Config { congruence: true, subsume: false, ..Config::default() });
        for i in 1..200 {
            solver.add_clause(&[Var::from_index(0).positive(), Var::from_index(i).positive()]);
        }
        let limit = solver.stats.work_ticks() + 40;
        solver.set_tick_limit(Some(limit));
        solver.congruence();
        assert_eq!(solver.stats.work_ticks(), limit);
        assert_eq!(solver.stats.congruence_merges, 0);
    }
}
