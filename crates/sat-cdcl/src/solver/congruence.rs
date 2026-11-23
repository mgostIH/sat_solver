//! Root-level congruence of irredundant AND gates.
//!
//! A gate `y = and(x...)` consists of `(!y | x)` for every input and
//! `(y | !x...)`. Congruent outputs imply each other by unit propagation.

use super::{Lit, Solver};
use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::Ordering;
use std::time::Instant;

fn pair(a: Lit, b: Lit) -> (Lit, Lit) {
    if a < b { (a, b) } else { (b, a) }
}

impl Solver {
    pub(super) fn congruence(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        self.stats.congruence_rounds += 1;
        loop {
            let mut work = 0u64;
            let mut binaries = HashSet::new();
            for cref in self.db.refs() {
                work = work.saturating_add(self.db.len(cref) as u64 + 1);
                if self.db.is_deleted(cref) || self.db.is_learnt(cref) || self.db.len(cref) != 2 {
                    continue;
                }
                let a = self.db.lit(cref, 0);
                let b = self.db.lit(cref, 1);
                if self.value(a) == 0 && self.value(b) == 0 {
                    binaries.insert(pair(a, b));
                }
            }
            let mut gates = BTreeMap::<Vec<Lit>, Lit>::new();
            let mut merges = Vec::new();
            for cref in self.db.refs() {
                let clause = self.db.lits(cref);
                work = work.saturating_add(clause.len() as u64 + 1);
                if work >= 20_000_000
                    || self.work_limit.is_some_and(|limit| self.stats.work_ticks().saturating_add(work) >= limit)
                    || self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
                    || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
                {
                    break;
                }
                if self.db.is_deleted(cref)
                    || self.db.is_learnt(cref)
                    || clause.len() < 3
                    || clause.iter().any(|&lit| self.value(lit) != 0)
                {
                    continue;
                }
                for &output in clause {
                    if clause
                        .iter()
                        .copied()
                        .filter(|&lit| lit != output)
                        .all(|lit| binaries.contains(&pair(!output, !lit)))
                    {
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
            self.stats.work_extra = self.stats.work_extra.saturating_add(work);
            if merges.is_empty() || self.work_limit_reached() {
                break;
            }
            for (a, b) in merges {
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
            let previous = self.stats.substituted_vars;
            self.substitute();
            if !self.ok || self.stats.substituted_vars == previous {
                break;
            }
        }
    }
}
