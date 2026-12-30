//! Root-level congruence of irredundant AND, XOR, and ITE gates.
//!
//! Output equivalences are justified by gate clauses; XOR and ITE matches
//! emit explicit RUP case-split lemmas before the binary implications.

use super::{Lit, Solver};
use crate::CutSweep;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::time::Instant;

mod cuts;

// Dense candidate lists make XOR and ITE recognition disproportionately costly.
const MAX_GATE_OCCURRENCES: usize = 4096;

fn pair(a: Lit, b: Lit) -> (Lit, Lit) {
    if a < b { (a, b) } else { (b, a) }
}

fn triple(a: Lit, b: Lit, c: Lit) -> [Lit; 3] {
    let mut result = [a, b, c];
    result.sort_unstable();
    result
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum GateKey {
    And(Vec<Lit>),
    Xor(Vec<Lit>),
    Ite([Lit; 3]),
}

impl GateKey {
    fn inputs(&self) -> &[Lit] {
        match self {
            Self::And(inputs) | Self::Xor(inputs) => inputs,
            Self::Ite(inputs) => inputs,
        }
    }
}

struct Gate {
    original: GateKey,
    original_output: Lit,
    key: GateKey,
    output: Lit,
    indexed: bool,
    active: bool,
}

impl Gate {
    fn new(key: GateKey, output: Lit) -> Self {
        Self { original: key.clone(), original_output: output, key, output, indexed: false, active: true }
    }
}

enum ReducedGate {
    Gate(GateKey, Lit),
    Equivalent(Lit, Lit),
    Unit(Lit),
}

fn representative(parent: &mut [usize], lit: Lit) -> Lit {
    let mut root = lit.code();
    while parent[root] != root {
        root = parent[root];
    }
    let mut node = lit.code();
    while parent[node] != node {
        let next = parent[node];
        parent[node] = root;
        node = next;
    }
    Lit::from_code(root as u32)
}

fn reduce_gate(gate: &Gate, parent: &mut [usize]) -> ReducedGate {
    let mut output = gate.original_output;
    match &gate.original {
        GateKey::And(original) => {
            let mut inputs: Vec<_> = original.iter().map(|&lit| representative(parent, lit)).collect();
            inputs.sort_unstable();
            inputs.dedup();
            if inputs.windows(2).any(|w| w[0] == !w[1]) {
                ReducedGate::Unit(!output)
            } else if inputs.len() == 1 {
                ReducedGate::Equivalent(output, inputs[0])
            } else {
                ReducedGate::Gate(GateKey::And(inputs), output)
            }
        }
        GateKey::Xor(original) => {
            let mut inputs: Vec<_> = original.iter().map(|&lit| representative(parent, lit)).collect();
            for lit in &mut inputs {
                if lit.is_negative() {
                    *lit = !*lit;
                    output = !output;
                }
            }
            inputs.sort_unstable();
            let mut reduced = Vec::new();
            for lit in inputs {
                if reduced.last() == Some(&lit) {
                    reduced.pop();
                } else {
                    reduced.push(lit);
                }
            }
            match reduced.len() {
                0 => ReducedGate::Unit(!output),
                1 => ReducedGate::Equivalent(output, reduced[0]),
                _ => ReducedGate::Gate(GateKey::Xor(reduced), output),
            }
        }
        GateKey::Ite(original) => {
            let mut inputs = original.map(|lit| representative(parent, lit));
            if inputs[0].is_negative() {
                inputs[0] = !inputs[0];
                inputs.swap(1, 2);
            }
            let [c, t, e] = inputs;
            if t == e {
                return ReducedGate::Equivalent(output, t);
            }
            if t == !e {
                if c == t {
                    return ReducedGate::Unit(output);
                }
                if c == !t {
                    return ReducedGate::Unit(!output);
                }
                let mut xor = vec![c, t];
                output = !output;
                for lit in &mut xor {
                    if lit.is_negative() {
                        *lit = !*lit;
                        output = !output;
                    }
                }
                xor.sort_unstable();
                return ReducedGate::Gate(GateKey::Xor(xor), output);
            }
            let and = if t == c {
                output = !output;
                Some(vec![!c, !e])
            } else if t == !c {
                Some(vec![!c, e])
            } else if e == c {
                Some(vec![c, t])
            } else if e == !c {
                output = !output;
                Some(vec![c, !t])
            } else {
                None
            };
            if let Some(mut and) = and {
                and.sort_unstable();
                return ReducedGate::Gate(GateKey::And(and), output);
            }
            if inputs[1].is_negative() {
                inputs[1] = !inputs[1];
                inputs[2] = !inputs[2];
                output = !output;
            }
            ReducedGate::Gate(GateKey::Ite(inputs), output)
        }
    }
}

fn gate_clauses(key: &GateKey, output: Lit) -> Vec<Vec<Lit>> {
    match key {
        GateKey::And(inputs) => {
            let mut clauses: Vec<_> = inputs.iter().map(|&lit| vec![!output, lit]).collect();
            let mut large = Vec::with_capacity(inputs.len() + 1);
            large.push(output);
            large.extend(inputs.iter().map(|&lit| !lit));
            clauses.push(large);
            clauses
        }
        GateKey::Xor(inputs) => {
            let mut lits = Vec::with_capacity(inputs.len() + 1);
            lits.push(output);
            lits.extend(inputs);
            (0usize..(1 << lits.len()))
                .filter(|mask| mask.count_ones() % 2 == 1)
                .map(|mask| {
                    lits.iter().enumerate().map(|(i, &lit)| if mask & (1 << i) == 0 { lit } else { !lit }).collect()
                })
                .collect()
        }
        GateKey::Ite([c, t, e]) => {
            vec![vec![!*c, !*t, output], vec![!*c, *t, !output], vec![*c, !*e, output], vec![*c, *e, !output]]
        }
    }
}

/// Prove a clause of a reduced XOR by resolving out cancelled input pairs.
/// The full-width mapped XOR clauses are already present. At most two
/// distinct variables can disappear from a four-input XOR, so at most two
/// intermediate additions (and their deletions) are needed per target.
fn add_gate_lemma(proof: &mut crate::proof::ProofWriter, mapped: &GateKey, mut clause: Vec<Lit>) {
    clause.sort_unstable();
    clause.dedup();
    if clause.windows(2).any(|w| w[0] == !w[1]) {
        return;
    }
    let mut eliminated = Vec::new();
    if let GateKey::Xor(inputs) = mapped {
        for &input in inputs {
            let positive = input.var().positive();
            if !clause.iter().any(|lit| lit.var() == input.var()) && !eliminated.contains(&positive) {
                eliminated.push(positive);
            }
        }
    }
    debug_assert!(eliminated.len() <= 2, "four-input XOR can cancel at most two distinct inputs");
    let mut intermediates = Vec::new();
    for width in (1..eliminated.len()).rev() {
        for signs in 0..(1usize << width) {
            let mut lemma = clause.clone();
            for (i, &lit) in eliminated[..width].iter().enumerate() {
                lemma.push(if signs & (1 << i) == 0 { lit } else { !lit });
            }
            proof.add(&lemma);
            intermediates.push(lemma);
        }
    }
    proof.add(&clause);
    for lemma in intermediates {
        proof.delete(&lemma);
    }
}

struct CongruenceBudget {
    ticks: u64,
    limit: u64,
    next_poll: u64,
    stopped: bool,
    terminate: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    terminate_callback: Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>,
    deadline: Option<Instant>,
}

impl CongruenceBudget {
    fn charge(&mut self, amount: u64) -> bool {
        if self.stopped {
            return false;
        }
        self.ticks = self.ticks.saturating_add(amount).min(self.limit);
        if self.ticks >= self.limit {
            return false;
        }
        if self.ticks >= self.next_poll {
            self.next_poll = self.ticks.saturating_add(1024);
            self.stopped = self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
                || self.terminate_callback.as_ref().is_some_and(|callback| callback())
                || self.deadline.is_some_and(|deadline| Instant::now() >= deadline);
            if self.stopped {
                return false;
            }
        }
        true
    }
}

impl Solver {
    fn proof_gate(
        &mut self,
        gate: &Gate,
        parent: &mut [usize],
        normalized: Option<(&GateKey, Lit)>,
        reduced: &[&[Lit]],
    ) {
        // The database still contains the original definitions. First make
        // their input-rewritten clauses visible using the previously emitted
        // binary equivalences, then expose the canonical reduced definition.
        // Keep these lemmas: deleting a duplicate could remove an original
        // defining clause needed by a later match.
        let Some(proof) = self.proof.as_mut() else {
            return;
        };
        let mapped = match &gate.original {
            GateKey::And(inputs) => GateKey::And(inputs.iter().map(|&lit| representative(parent, lit)).collect()),
            GateKey::Xor(inputs) => GateKey::Xor(inputs.iter().map(|&lit| representative(parent, lit)).collect()),
            GateKey::Ite(inputs) => GateKey::Ite(inputs.map(|lit| representative(parent, lit))),
        };
        for mut clause in gate_clauses(&mapped, gate.original_output) {
            clause.sort_unstable();
            clause.dedup();
            if !clause.windows(2).any(|w| w[0] == !w[1]) {
                proof.add(&clause);
            }
        }
        if let Some((key, output)) = normalized {
            for clause in gate_clauses(key, output) {
                add_gate_lemma(proof, &mapped, clause);
            }
        }
        for clause in reduced {
            add_gate_lemma(proof, &mapped, clause.to_vec());
        }
    }

    fn congruence_pair(&mut self, a: Lit, b: Lit, key: Option<&GateKey>) {
        for binary in [[!a, b], [a, !b]] {
            let mut intermediates = Vec::new();
            if let Some(proof) = &mut self.proof {
                match key {
                    Some(GateKey::Xor(inputs)) => {
                        for width in (1..inputs.len()).rev() {
                            for signs in 0..(1usize << width) {
                                let mut lemma = Vec::with_capacity(width + 2);
                                lemma.extend(binary);
                                for (i, &input) in inputs[..width].iter().enumerate() {
                                    lemma.push(if signs & (1 << i) == 0 { input } else { !input });
                                }
                                proof.add(&lemma);
                                intermediates.push(lemma);
                            }
                        }
                    }
                    Some(GateKey::Ite(inputs)) => {
                        intermediates.push(vec![binary[0], binary[1], inputs[0]]);
                        intermediates.push(vec![binary[0], binary[1], !inputs[0]]);
                        for lemma in &intermediates {
                            proof.add(lemma);
                        }
                    }
                    _ => {}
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
                break;
            }
        }
    }

    /// Merge SCC equivalences into the local representatives. Each emitted
    /// shortcut is RUP through the binary implication graph before it is
    /// used to rewrite any gate input.
    fn congruence_binary_components(
        &mut self,
        parent: &mut [usize],
        budget: &mut CongruenceBudget,
    ) -> Option<Vec<Lit>> {
        if let Some(limit) = self.work_limit {
            budget.limit = budget.limit.min(limit.saturating_sub(self.stats.work_ticks()));
        }
        if !budget.charge(0) {
            return None;
        }
        let n = self.vals.len();
        let mut graph = vec![Vec::new(); n];
        for cref in self.db.refs() {
            if !budget.charge(1) {
                return None;
            }
            if self.db.is_deleted(cref) || self.db.len(cref) != 2 {
                continue;
            }
            let a = self.db.lit(cref, 0);
            let b = self.db.lit(cref, 1);
            if self.value(a) == 0 && self.value(b) == 0 {
                if !budget.charge(2) {
                    return None;
                }
                graph[(!a).code()].push(b.code());
                graph[(!b).code()].push(a.code());
            }
        }
        let component = super::substitute::components(&graph, &mut || !budget.charge(1))?;
        let mut minimum = vec![usize::MAX; n];
        for code in 0..n {
            if !budget.charge(1) {
                return None;
            }
            minimum[component[code]] = minimum[component[code]].min(code);
        }
        let mut changed = Vec::new();
        for v in 0..n / 2 {
            if !budget.charge(1) {
                break;
            }
            let a = Lit::from_code((2 * v) as u32);
            if component[a.code()] == component[(!a).code()] {
                if self
                    .work_limit
                    .is_some_and(|limit| limit.saturating_sub(self.stats.work_ticks()).saturating_sub(budget.ticks) < 3)
                {
                    break;
                }
                if let Some(proof) = &mut self.proof {
                    proof.add(&[a]);
                }
                self.add_internal_clause(&[a]);
                break;
            }
            let b = Lit::from_code(minimum[component[a.code()]] as u32);
            let ra = representative(parent, a);
            let rb = representative(parent, b);
            if ra == rb {
                continue;
            }
            if ra == !rb {
                if self
                    .work_limit
                    .is_some_and(|limit| limit.saturating_sub(self.stats.work_ticks()).saturating_sub(budget.ticks) < 3)
                {
                    break;
                }
                if let Some(proof) = &mut self.proof {
                    proof.add(&[a]);
                }
                self.add_internal_clause(&[a]);
                break;
            }
            if self
                .work_limit
                .is_some_and(|limit| limit.saturating_sub(self.stats.work_ticks()).saturating_sub(budget.ticks) < 10)
            {
                break;
            }
            self.congruence_pair(a, b, None);
            if !self.ok {
                break;
            }
            let (old, new) = if ra.var().index() > rb.var().index() { (ra, rb) } else { (rb, ra) };
            parent[old.code()] = new.code();
            parent[(!old).code()] = (!new).code();
            changed.push(old);
            if let Some(limit) = self.work_limit {
                budget.limit = budget.limit.min(limit.saturating_sub(self.stats.work_ticks()));
            }
        }
        Some(changed)
    }

    fn close_congruence(
        &mut self,
        gates: &mut [Gate],
        budget: &mut CongruenceBudget,
        parent: &mut [usize],
        initial_merged: bool,
    ) -> bool {
        let mut occurrences = vec![Vec::new(); self.vals.len()];
        for (id, gate) in gates.iter().enumerate() {
            if !budget.charge(1 + gate.key.inputs().len() as u64) {
                return initial_merged;
            }
            for &input in gate.key.inputs() {
                occurrences[input.code()].push(id);
            }
        }
        let mut table = HashMap::<GateKey, usize>::new();
        // An occurrence can become stale after a rewrite. Reprocessing it
        // is harmless; pending coalesces affected literals into one visit,
        // and only the table owner may remove a key.
        let mut pending = vec![true; gates.len()];
        let mut queue: Vec<_> = (0..gates.len()).rev().collect();
        let mut merged = initial_merged;
        let mut needs_scc = false;
        loop {
            let Some(id) = queue.pop() else {
                if !needs_scc {
                    break;
                }
                needs_scc = false;
                let Some(changed) = self.congruence_binary_components(parent, budget) else {
                    break;
                };
                if !self.ok || changed.is_empty() {
                    break;
                }
                merged = true;
                for old in changed {
                    for lit in [old, !old] {
                        for affected in std::mem::take(&mut occurrences[lit.code()]) {
                            if !budget.charge(1) {
                                return merged;
                            }
                            if !pending[affected] {
                                pending[affected] = true;
                                queue.push(affected);
                            }
                        }
                    }
                }
                if queue.is_empty() {
                    break;
                }
                continue;
            };
            pending[id] = false;
            if !gates[id].active {
                continue;
            }
            if let Some(limit) = self.work_limit {
                budget.limit = budget.limit.min(limit.saturating_sub(self.stats.work_ticks()));
            }
            if !budget.charge(1 + gates[id].original.inputs().len() as u64) || self.work_limit_reached() {
                break;
            }
            if gates[id].indexed && table.get(&gates[id].key) == Some(&id) {
                table.remove(&gates[id].key);
            }
            gates[id].indexed = false;
            let reduced = reduce_gate(&gates[id], parent);
            let mut equivalent = None;
            match reduced {
                ReducedGate::Unit(lit) => {
                    if self.work_limit.is_some_and(|limit| {
                        limit.saturating_sub(self.stats.work_ticks()).saturating_sub(budget.ticks) < 3
                    }) {
                        break;
                    }
                    self.proof_gate(&gates[id], parent, None, &[&[lit]]);
                    self.stats.congruence_units += 1;
                    self.add_internal_clause(&[lit]);
                    gates[id].active = false;
                }
                ReducedGate::Equivalent(a, b) => {
                    self.proof_gate(&gates[id], parent, None, &[&[!a, b], &[a, !b]]);
                    equivalent = Some((a, b, None));
                    gates[id].active = false;
                }
                ReducedGate::Gate(key, output) => {
                    if key != gates[id].key {
                        for &input in key.inputs() {
                            occurrences[input.code()].push(id);
                        }
                    }
                    gates[id].key = key;
                    gates[id].output = output;
                    if let Some(&other) = table.get(&gates[id].key) {
                        let a = gates[other].output;
                        let b = output;
                        if representative(parent, a) != representative(parent, b) {
                            let key = gates[id].key.clone();
                            self.proof_gate(&gates[other], parent, Some((&key, a)), &[]);
                            self.proof_gate(&gates[id], parent, Some((&key, b)), &[]);
                            equivalent = Some((a, b, Some(key)));
                        }
                    } else {
                        table.insert(gates[id].key.clone(), id);
                        gates[id].indexed = true;
                    }
                }
            }
            if let Some((a, b, key)) = equivalent {
                let ra = representative(parent, a);
                let rb = representative(parent, b);
                if ra != rb {
                    // Installing both binary clauses costs at least ten work
                    // ticks; finish neither if that would exceed the limit.
                    if self.work_limit.is_some_and(|limit| {
                        limit.saturating_sub(self.stats.work_ticks()).saturating_sub(budget.ticks) < 10
                    }) {
                        break;
                    }
                    self.congruence_pair(a, b, key.as_ref());
                    merged = true;
                    needs_scc = true;
                    match &key {
                        Some(GateKey::And(_)) => self.stats.congruence_merges += 1,
                        Some(GateKey::Xor(_)) => self.stats.congruence_xor_merges += 1,
                        Some(GateKey::Ite(_)) => self.stats.congruence_ite_merges += 1,
                        None => self.stats.congruence_unary += 1,
                    }
                    if !self.ok {
                        break;
                    }
                    if ra == !rb {
                        break;
                    }
                    // Representatives are paired with their complements.
                    // Both occurrence lists must be revisited after a union.
                    let (old, new) = if ra.var().index() > rb.var().index() { (ra, rb) } else { (rb, ra) };
                    parent[old.code()] = new.code();
                    parent[(!old).code()] = (!new).code();
                    if let Some(limit) = self.work_limit {
                        budget.limit = budget.limit.min(limit.saturating_sub(self.stats.work_ticks()));
                    }
                    for lit in [old, !old] {
                        for affected in std::mem::take(&mut occurrences[lit.code()]) {
                            if !budget.charge(1) {
                                return merged;
                            }
                            if !pending[affected] {
                                pending[affected] = true;
                                queue.push(affected);
                            }
                        }
                    }
                }
            }
            if !self.ok {
                break;
            }
        }
        merged
    }

    pub(super) fn congruence(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        self.stats.congruence_rounds += 1;
        {
            let remaining = self.work_limit.map_or(u64::MAX, |limit| limit.saturating_sub(self.stats.work_ticks()));
            let effort = (self.db.irredundant_literals() as u64).saturating_mul(64).clamp(100_000, 32_000_000);
            let mut budget = CongruenceBudget {
                ticks: 0,
                limit: effort.min(remaining),
                next_poll: 0,
                stopped: false,
                terminate: self.terminate.clone(),
                terminate_callback: self.terminate_callback.clone(),
                deadline: self.deadline,
            };
            let mut parent: Vec<_> = (0..self.vals.len()).collect();
            let Some(initial) = self.congruence_binary_components(&mut parent, &mut budget) else {
                self.stats.work_extra = self.stats.work_extra.saturating_add(budget.ticks);
                return;
            };
            if !self.ok {
                self.stats.work_extra = self.stats.work_extra.saturating_add(budget.ticks);
                return;
            }
            let initial_merged = !initial.is_empty();
            let mut binaries = HashSet::new();
            let mut xor_candidates = Vec::new();
            let mut xor_occurrences = vec![0usize; self.vals.len()];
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
                    for &lit in clause {
                        xor_occurrences[lit.code()] = xor_occurrences[lit.code()].saturating_add(1);
                    }
                    xor_candidates.push(cref);
                }
            }
            // A complete parity encoding contains each input in both signs
            // at least 2^(width-2) times. Filter before allocating hash keys.
            let mut xor_clauses = BTreeMap::<Vec<usize>, u32>::new();
            for cref in xor_candidates {
                let clause = self.db.lits(cref);
                if !budget.charge(1 + clause.len() as u64) {
                    self.stats.work_extra = self.stats.work_extra.saturating_add(budget.ticks);
                    return;
                }
                let needed = 1 << (clause.len() - 2);
                if clause.iter().any(|&lit| {
                    let positive = xor_occurrences[lit.code()];
                    let negative = xor_occurrences[(!lit).code()];
                    positive < needed
                        || negative < needed
                        || positive > MAX_GATE_OCCURRENCES
                        || negative > MAX_GATE_OCCURRENCES
                }) {
                    continue;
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
            let mut extracted = Vec::new();
            let vars = self.vals.len() / 2;
            let cuts_enabled = self.config.cut_sweep != CutSweep::Off && vars <= cuts::MAX_VARS;
            let mut binary_outputs = Vec::new();
            let mut binary_ands = 0;
            'scan: for cref in self.db.refs() {
                if binaries.is_empty() {
                    break;
                }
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
                        if cuts_enabled && inputs.len() == 2 {
                            if binary_outputs.is_empty() {
                                binary_outputs.resize(vars, false);
                            }
                            let seen = &mut binary_outputs[output.var().index()];
                            binary_ands += usize::from(!*seen);
                            *seen = true;
                        }
                        self.stats.congruence_and_gates += 1;
                        extracted.push(Gate::new(GateKey::And(inputs), output));
                    }
                }
            }
            let and_end = extracted.len();
            drop(binary_outputs);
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
                        let inputs = inputs.into_iter().map(|var| Lit::from_code((2 * var) as u32)).collect();
                        extracted.push(Gate::new(GateKey::Xor(inputs), output));
                    }
                }
            }
            let mut ite_seen = HashSet::<([Lit; 3], Lit)>::new();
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
                        if ternary_occurrences[output.code()].len() > MAX_GATE_OCCURRENCES {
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
                            extracted.push(Gate::new(GateKey::Ite(rhs), lhs));
                        }
                    }
                }
            }
            let mut merged = self.close_congruence(&mut extracted, &mut budget, &mut parent, initial_merged);
            self.stats.work_extra = self.stats.work_extra.saturating_add(budget.ticks);
            if self.ok && cuts_enabled && !budget.stopped {
                self.stats.cut_and_gates += binary_ands as u64;
                merged |= self.cut_sweep(&extracted[..and_end], binary_ands, &mut parent);
            }
            drop(extracted);
            if self.ok && merged {
                self.substitute();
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
    fn cut_candidates_accumulate_even_when_the_second_scan_is_smaller() {
        let mut solver = Solver::new(Config { congruence: true, cut_sweep: CutSweep::Always, ..Config::baseline() });
        for base in [0, 3] {
            let [a, b, y] = [base, base + 1, base + 2].map(|i| Var::from_index(i).positive());
            solver.add_clause(&[!y, a]);
            solver.add_clause(&[!y, b]);
            solver.add_clause(&[y, !a, !b]);
        }
        solver.congruence();
        let first = solver.stats().counters();
        assert_eq!(first.cut_and_gates, 2);

        solver.add_clause(&[Var::from_index(0).negative()]);
        assert!(solver.propagate().is_none());
        solver.congruence();
        let second = solver.stats().counters();
        assert_eq!(second.delta_since(&first).cut_and_gates, 1);
        assert_eq!(second.cut_and_gates, 3);
    }

    #[test]
    fn index_respects_remaining_work() {
        let mut solver = Solver::new(Config { congruence: true, subsume: false, ..Config::baseline() });
        for i in 1..200 {
            solver.add_clause(&[Var::from_index(0).positive(), Var::from_index(i).positive()]);
        }
        let limit = solver.stats.work_ticks() + 40;
        solver.set_tick_limit(Some(limit));
        solver.congruence();
        assert_eq!(solver.stats.work_ticks(), limit);
        assert_eq!(solver.stats.congruence_merges, 0);
    }

    #[test]
    fn congruence_polls_terminate_callback_during_indexing() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicUsize;

        let mut solver = Solver::new(Config { congruence: true, subsume: false, ..Config::baseline() });
        for i in 1..3000 {
            solver.add_clause(&[Var::from_index(0).positive(), Var::from_index(i).positive()]);
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = calls.clone();
        solver.set_terminate_callback(Some(Arc::new(move || observed.fetch_add(1, Ordering::Relaxed) == 1)));
        let before = solver.stats.work_ticks();
        solver.congruence();
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert!(solver.work_limit_reached());
        assert!(solver.stats.work_ticks() - before < 10_000);
    }

    #[test]
    fn congruence_polls_terminate_callback_during_queue() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicUsize;

        let mut solver = Solver::new(Config { congruence: true, subsume: false, ..Config::baseline() });
        let a = Var::from_index(0).positive();
        let b = Var::from_index(1).positive();
        let mut gates = Vec::new();
        for i in 2..602 {
            let out = Var::from_index(i).positive();
            for clause in [vec![!out, a], vec![!out, b], vec![out, !a, !b]] {
                solver.add_clause(&clause);
            }
            gates.push(Gate::new(GateKey::And(vec![a, b]), out));
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = calls.clone();
        solver.set_terminate_callback(Some(Arc::new(move || observed.fetch_add(1, Ordering::Relaxed) == 3)));
        let mut budget = CongruenceBudget {
            ticks: 0,
            limit: 1_000_000,
            next_poll: 0,
            stopped: false,
            terminate: None,
            terminate_callback: solver.terminate_callback.clone(),
            deadline: None,
        };
        let mut parent: Vec<_> = (0..solver.vals.len()).collect();
        solver.close_congruence(&mut gates, &mut budget, &mut parent, false);
        assert_eq!(calls.load(Ordering::Relaxed), 4);
        assert!(solver.work_limit_reached());
        assert!(solver.stats.congruence_merges > 0);
        assert!(solver.stats.congruence_merges < 599);
    }

    #[test]
    fn empty_closure_skips_substitution_and_later_rounds() {
        let mut solver = Solver::new(Config { congruence: true, subsume: false, ..Config::baseline() });
        let a = Var::from_index(0).positive();
        let b = Var::from_index(1).positive();
        let y = Var::from_index(2).positive();
        for clause in [vec![!y, a], vec![!y, b], vec![y, !a, !b]] {
            solver.add_clause(&clause);
        }
        assert_eq!(solver.solve(), sat_types::Status::Sat);
        assert_eq!(solver.stats.congruence_rounds, 1);
        assert_eq!(solver.stats.substitute_rounds, 0);
        assert_eq!(solver.solve_with_assumptions(&[a]), sat_types::Status::Sat);
        assert_eq!(solver.stats.congruence_rounds, 1);
        assert_eq!(solver.stats.substitute_rounds, 0);
    }

    #[test]
    fn dense_xor_candidates_are_skipped() {
        let mut solver = Solver::new(Config { congruence: true, subsume: false, ..Config::baseline() });
        let [a, b, y] = [0, 1, 2].map(|i| Var::from_index(i).positive());
        for _ in 0..=MAX_GATE_OCCURRENCES / 2 {
            for clause in [[a, b, !y], [a, !b, y], [!a, b, y], [!a, !b, !y]] {
                solver.add_clause(&clause);
            }
        }
        solver.congruence();
        assert_eq!(solver.stats.congruence_xor_gates, 0);
        assert!(solver.ok);
    }

    #[test]
    fn interrupted_queue_keeps_completed_equivalences() {
        let mut solver = Solver::new(Config { congruence: true, subsume: false, ..Config::baseline() });
        let a = Var::from_index(0).positive();
        let b = Var::from_index(1).positive();
        let mut gates = Vec::new();
        for var in 2..6 {
            let output = Var::from_index(var).positive();
            for clause in [vec![!output, a], vec![!output, b], vec![output, !a, !b]] {
                solver.add_clause(&clause);
            }
            gates.push(Gate::new(GateKey::And(vec![a, b]), output));
        }
        let mut budget = CongruenceBudget {
            ticks: 0,
            limit: 19,
            next_poll: 0,
            stopped: false,
            terminate: None,
            terminate_callback: None,
            deadline: None,
        };
        let mut parent: Vec<_> = (0..solver.vals.len()).collect();
        solver.close_congruence(&mut gates, &mut budget, &mut parent, false);
        assert_eq!(budget.ticks, 19);
        assert_eq!(solver.stats.congruence_merges, 1);
        solver.stats.congruence_rounds = 1;
        let x = Var::from_index(2).positive();
        let y = Var::from_index(3).positive();
        assert_eq!(solver.solve_with_assumptions(&[x, !y]), sat_types::Status::Unsat);
        assert_eq!(solver.solve_with_assumptions(&[!x, y]), sat_types::Status::Unsat);
        assert_eq!(solver.solve(), sat_types::Status::Sat);
    }

    #[test]
    fn queue_reserves_work_for_both_implications() {
        for extra in [21, 22] {
            let mut solver = Solver::new(Config { congruence: true, subsume: false, ..Config::baseline() });
            let a = Var::from_index(0).positive();
            let b = Var::from_index(1).positive();
            let mut gates = Vec::new();
            for var in 2..4 {
                let output = Var::from_index(var).positive();
                for clause in [vec![!output, a], vec![!output, b], vec![output, !a, !b]] {
                    solver.add_clause(&clause);
                }
                gates.push(Gate::new(GateKey::And(vec![a, b]), output));
            }
            let limit = solver.stats.work_ticks() + extra;
            solver.set_tick_limit(Some(limit));
            let mut budget = CongruenceBudget {
                ticks: 0,
                limit: extra,
                next_poll: 0,
                stopped: false,
                terminate: None,
                terminate_callback: None,
                deadline: None,
            };
            let mut parent: Vec<_> = (0..solver.vals.len()).collect();
            solver.close_congruence(&mut gates, &mut budget, &mut parent, false);
            assert!(solver.stats.work_ticks() + budget.ticks <= limit);
            assert_eq!(solver.stats.congruence_merges, u64::from(extra == 22));
        }
    }

    #[test]
    fn rewritten_gates_preserve_all_signed_input_identifications() {
        fn value(lit: Lit, assignment: usize) -> bool {
            (assignment & (1 << lit.var().index()) != 0) ^ lit.is_negative()
        }
        fn function(key: &GateKey, assignment: usize) -> bool {
            match key {
                GateKey::And(inputs) => inputs.iter().all(|&lit| value(lit, assignment)),
                GateKey::Xor(inputs) => inputs.iter().fold(false, |acc, &lit| acc ^ value(lit, assignment)),
                GateKey::Ite([c, t, e]) => {
                    if value(*c, assignment) {
                        value(*t, assignment)
                    } else {
                        value(*e, assignment)
                    }
                }
            }
        }
        let inputs: Vec<_> = (3..6).map(|var| Var::from_index(var).positive()).collect();
        let output = Var::from_index(6).positive();
        for original in [
            GateKey::And(inputs.clone()),
            GateKey::Xor(inputs.clone()),
            GateKey::Ite([inputs[0], inputs[1], inputs[2]]),
        ] {
            for pattern in 0..216 {
                let mut parent: Vec<_> = (0..14).collect();
                let mut choices = pattern;
                for &input in &inputs {
                    let choice = choices % 6;
                    choices /= 6;
                    parent[input.code()] = choice;
                    parent[(!input).code()] = choice ^ 1;
                }
                let gate = Gate::new(original.clone(), output);
                let reduced = reduce_gate(&gate, &mut parent);
                for assignment in 0..128 {
                    let mut mapped_assignment = assignment;
                    for &input in &inputs {
                        let target = representative(&mut parent, input);
                        let bit = 1 << input.var().index();
                        if value(target, assignment) {
                            mapped_assignment |= bit;
                        } else {
                            mapped_assignment &= !bit;
                        }
                    }
                    let expected = value(output, assignment) == function(&original, mapped_assignment);
                    let actual = match &reduced {
                        ReducedGate::Gate(key, out) => value(*out, assignment) == function(key, assignment),
                        ReducedGate::Equivalent(a, b) => value(*a, assignment) == value(*b, assignment),
                        ReducedGate::Unit(lit) => value(*lit, assignment),
                    };
                    assert_eq!(actual, expected, "pattern {pattern}, assignment {assignment}");
                }
            }
        }
    }
}
