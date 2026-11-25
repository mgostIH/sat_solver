//! Three-leaf cuts over signed two-input AND definitions. Only units and
//! equalities enter the solver; cut definitions are local RUP witnesses.

use super::{CongruenceBudget, CutSweep, Gate, GateKey, Lit, Solver, representative};
use crate::proof::ProofWriter;
use sat_types::Var;
use std::collections::HashMap;
use std::ops::Range;
use std::time::Instant;

const KEEP: usize = 8;
const NONE: u32 = u32::MAX;
const PIN: [u8; 3] = [0xaa, 0xcc, 0xf0];
pub(super) const MAX_VARS: usize = 500_000;
const MAX_TICKS: u64 = 8_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Support([u32; 3]);

impl Support {
    fn vars(&self) -> &[u32] {
        &self.0[..self.0.iter().position(|&v| v == NONE).unwrap_or(3)]
    }

    fn union(self, other: Self) -> Option<Self> {
        let mut out = [NONE; 3];
        let (mut a, mut b) = (0, 0);
        for slot in &mut out {
            let left = self.0.get(a).copied().unwrap_or(NONE);
            let right = other.0.get(b).copied().unwrap_or(NONE);
            let v = left.min(right);
            if v == NONE {
                return Some(Self(out));
            }
            *slot = v;
            a += usize::from(left == v);
            b += usize::from(right == v);
        }
        (self.0.get(a).copied().unwrap_or(NONE) == NONE && other.0.get(b).copied().unwrap_or(NONE) == NONE)
            .then_some(Self(out))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Function {
    leaves: Support,
    // Repeat smaller truth tables to fill the byte, so complement is just !.
    table: u8,
}

impl Function {
    fn lift(self, leaves: Support) -> u8 {
        if leaves == self.leaves || self.leaves.0[0] == NONE {
            return self.table;
        }
        let mut map = [0; 3];
        for (i, &v) in self.leaves.vars().iter().enumerate() {
            map[i] = 1 << leaves.0.iter().position(|&w| w == v).unwrap();
        }
        let mut result = 0;
        for row in 0..8 {
            let src = usize::from(row & map[0] != 0)
                | (usize::from(row & map[1] != 0) << 1)
                | (usize::from(row & map[2] != 0) << 2);
            result |= (self.table >> src & 1) << row;
        }
        result
    }

    fn reduce(&mut self) {
        let mut width = self.leaves.vars().len();
        for i in (0..width).rev() {
            let stride = 1 << i;
            if (self.table ^ (self.table >> stride)) & !PIN[i] != 0 {
                continue;
            }
            width -= 1;
            self.leaves.0.copy_within(i + 1.., i);
            self.leaves.0[2] = NONE;
            let mut compact = 0;
            for row in 0..8 {
                let low = row & ((1 << width) - 1);
                let src = (low & (stride - 1)) | ((low & !(stride - 1)) << 1);
                compact |= (self.table >> src & 1) << row;
            }
            self.table = compact;
        }
    }
}

#[derive(Clone, Copy)]
struct Cut {
    output: u32,
    function: Function,
    children: [u32; 2],
    proved: bool,
}

struct Node {
    // Signed result and inputs of the chosen definition, if not yet processed.
    gate: Option<[Lit; 3]>,
    remaining: u8,
    head: u32,
    next: [u32; 2],
    fanout: u32,
    alias: Option<Lit>,
    cuts: Range<u32>,
}

impl Default for Node {
    fn default() -> Self {
        Self { gate: None, remaining: 0, head: NONE, next: [NONE; 2], fanout: 0, alias: None, cuts: 0..0 }
    }
}

struct Cuts {
    nodes: Vec<Node>,
    // IDs below nodes.len() are implicit trivial cuts, one per variable.
    arena: Vec<Cut>,
    ready: Vec<u32>,
    table: HashMap<Function, u32>,
    proof_stack: Vec<u32>,
}

impl Cuts {
    fn new(vars: usize, gates: &[Gate], budget: &mut CongruenceBudget) -> Option<Self> {
        if !budget.charge(vars as u64) {
            return None;
        }
        let mut nodes: Vec<Node> = (0..vars).map(|_| Node::default()).collect();
        for gate in gates {
            if !budget.charge(1) {
                return None;
            }
            if let GateKey::And(inputs) = &gate.original
                && let [a, b] = inputs[..]
            {
                let out = gate.original_output;
                nodes[out.var().index()].gate.get_or_insert([out, a, b]);
            }
        }
        let mut ready = Vec::new();
        for v in 0..vars {
            if !budget.charge(1) {
                return None;
            }
            let Some([_, a, b]) = nodes[v].gate else {
                continue;
            };
            for (i, input) in [a, b].into_iter().enumerate() {
                let input = input.var().index();
                nodes[input].fanout += 1;
                if nodes[input].gate.is_some() {
                    nodes[v].next[i] = nodes[input].head;
                    nodes[input].head = (2 * v + i) as u32;
                    nodes[v].remaining += 1;
                }
            }
            if nodes[v].remaining == 0 {
                ready.push(v as u32);
            }
        }
        Some(Self { nodes, arena: Vec::new(), ready, table: HashMap::new(), proof_stack: Vec::new() })
    }

    fn release(&mut self, v: usize, budget: &mut CongruenceBudget) -> bool {
        let mut edge = self.nodes[v].head;
        while edge != NONE {
            if !budget.charge(1) {
                return false;
            }
            let target = (edge / 2) as usize;
            let node = &mut self.nodes[target];
            if node.gate.is_some() {
                node.remaining -= 1;
                if node.remaining == 0 {
                    self.ready.push(target as u32);
                }
            }
            edge = node.next[(edge % 2) as usize];
        }
        true
    }

    // When no gate is ready, each pending gate has a pending dependency.
    // Walk that functional graph to a cycle, rather than discarding a
    // downstream definition that could still produce a useful cut.
    fn feedback(&self, start: usize, budget: &mut CongruenceBudget) -> Option<usize> {
        let parent = |v: usize| {
            let [_, a, b] = self.nodes[v].gate.expect("pending gate");
            let a = a.var().index();
            if self.nodes[a].gate.is_some() { a } else { b.var().index() }
        };
        let (mut slow, mut fast) = (start, start);
        loop {
            if !budget.charge(3) {
                return None;
            }
            slow = parent(slow);
            fast = parent(parent(fast));
            if slow == fast {
                return Some(slow);
            }
        }
    }

    fn push(&mut self, cut: Cut) -> u32 {
        self.arena.push(cut);
        (self.nodes.len() + self.arena.len() - 1) as u32
    }

    fn function(&self, id: u32) -> Function {
        if (id as usize) < self.nodes.len() {
            Function { leaves: Support([id, NONE, NONE]), table: PIN[0] }
        } else {
            self.arena[id as usize - self.nodes.len()].function
        }
    }

    fn options(&self, input: Lit) -> (impl Iterator<Item = u32> + use<>, bool) {
        let alias = self.nodes[input.var().index()].alias.unwrap_or(input.var().positive());
        let v = alias.var().index();
        (std::iter::once(v as u32).chain(self.nodes[v].cuts.clone()), input.is_negative() ^ alias.is_negative())
    }

    fn candidates(&self, gate: [Lit; 3], out: &mut Vec<Cut>, budget: &mut CongruenceBudget) -> bool {
        let [output, a, b] = gate;
        let (left, neg_left) = self.options(a);
        out.clear();
        for x in left {
            let f = self.function(x);
            let (right, neg_right) = self.options(b);
            for y in right {
                if !budget.charge(4) {
                    return false;
                }
                let g = self.function(y);
                let Some(leaves) = f.leaves.union(g.leaves) else {
                    continue;
                };
                let left = f.lift(leaves) ^ if neg_left { 0xff } else { 0 };
                let right = g.lift(leaves) ^ if neg_right { 0xff } else { 0 };
                let table = (left & right) ^ if output.is_negative() { 0xff } else { 0 };
                let mut function = Function { leaves, table };
                function.reduce();
                if out.iter().all(|cut| cut.function != function) {
                    out.push(Cut { output: output.var().index() as u32, function, children: [x, y], proved: false });
                }
            }
        }
        true
    }

    fn prove(&mut self, id: u32, proof: &mut ProofWriter, lines: &mut u64, budget: &mut CongruenceBudget) -> bool {
        self.proof_stack.clear();
        self.proof_stack.push(id);
        let base = self.nodes.len();
        while let Some(&id) = self.proof_stack.last() {
            let index = id as usize - base;
            let cut = self.arena[index];
            if !cut.proved {
                if let Some(child) =
                    cut.children.into_iter().find(|&i| i as usize >= base && !self.arena[i as usize - base].proved)
                {
                    if !budget.charge(1) {
                        return false;
                    }
                    self.proof_stack.push(child);
                    continue;
                }
                if !budget.charge(16) {
                    return false;
                }
                let [a, b] = cut.children.map(|child| self.function(child).leaves);
                let raw = a.union(b).expect("kept cut fits its raw support");
                let leaves = cut.function.leaves.vars();
                let mut dropped = [0; 3];
                let mut n = 0;
                for &v in raw.vars() {
                    if !leaves.contains(&v) {
                        dropped[n] = v;
                        n += 1;
                    }
                }
                let mut clause = [Var::from_index(0).positive(); 5];
                for row in 0..1 << leaves.len() {
                    clause[0] = Var::from_index(cut.output).lit(cut.function.table & (1 << row) != 0);
                    for (i, &v) in leaves.iter().enumerate() {
                        clause[i + 1] = Var::from_index(v).lit(row & (1 << i) == 0);
                    }
                    *lines += split(proof, &mut clause, leaves.len() + 1, &dropped[..n]);
                }
                self.arena[index].proved = true;
            }
            self.proof_stack.pop();
        }
        true
    }
}

// At the leaves of the recursion, the original gate and its proved child
// cuts force the output under the full assignment. Resolve the extra cube
// literals away bottom-up. Never delete these proof-only clauses: one may
// duplicate a live definition or be needed by a later cut.
fn split(proof: &mut ProofWriter, clause: &mut [Lit; 5], len: usize, extra: &[u32]) -> u64 {
    let mut lines = 1;
    if let Some((&v, rest)) = extra.split_first() {
        clause[len] = Var::from_index(v).positive();
        lines += split(proof, clause, len + 1, rest);
        clause[len] = !clause[len];
        lines += split(proof, clause, len + 1, rest);
    }
    proof.add(&clause[..len]);
    lines
}

impl Solver {
    pub(super) fn cut_sweep(&mut self, gates: &[Gate], binary_ands: usize, parent: &mut [usize]) -> bool {
        let vars = self.vals.len() / 2;
        if binary_ands == 0 {
            return false;
        }
        if self.config.cut_sweep == CutSweep::Auto && (binary_ands < 128 || binary_ands < vars.div_ceil(5)) {
            return false;
        }
        let started = Instant::now();
        let remaining = self.work_limit.map_or(u64::MAX, |limit| limit.saturating_sub(self.stats.work_ticks()));
        let mut budget = CongruenceBudget {
            ticks: 0,
            limit: MAX_TICKS.min(remaining),
            next_poll: 0,
            stopped: false,
            terminate: self.terminate.clone(),
            terminate_callback: self.terminate_callback.clone(),
            deadline: self.deadline,
        };
        self.stats.cut_rounds += 1;
        let merged = self.mine_cuts(vars, gates, binary_ands, &mut budget, parent);
        self.stats.cut_ticks += budget.ticks;
        self.stats.work_extra = self.stats.work_extra.saturating_add(budget.ticks);
        self.stats.cut_micros += started.elapsed().as_micros() as u64;
        merged
    }

    fn mine_cuts(
        &mut self,
        vars: usize,
        gates: &[Gate],
        mut pending: usize,
        budget: &mut CongruenceBudget,
        parent: &mut [usize],
    ) -> bool {
        let Some(mut cuts) = Cuts::new(vars, gates, budget) else {
            return false;
        };
        let mut cursor = 0;
        let mut candidates = Vec::with_capacity((KEEP + 1) * (KEEP + 1));
        'mine: while pending != 0 && self.ok {
            if !budget.charge(1) {
                break;
            }
            if let Some(v) = cuts.ready.pop() {
                let index = v as usize;
                let gate = cuts.nodes[index].gate.take().expect("only pending gates enter the queue");
                pending -= 1;
                self.stats.cut_nodes += 1;
                if !cuts.candidates(gate, &mut candidates, budget)
                    || !self.commit_cuts(&mut cuts, v, &mut candidates, budget, parent)
                {
                    break;
                }
                if pending != 0 && !cuts.release(index, budget) {
                    break;
                }
            } else {
                while cuts.nodes[cursor].gate.is_none() {
                    cursor += 1;
                    if !budget.charge(1) {
                        break 'mine;
                    }
                }
                let Some(feedback) = cuts.feedback(cursor, budget) else {
                    break;
                };
                cuts.nodes[feedback].gate = None;
                pending -= 1;
                if pending != 0 && !cuts.release(feedback, budget) {
                    break;
                }
            }
        }
        self.stats.cut_merges != 0
    }

    fn commit_cuts(
        &mut self,
        cuts: &mut Cuts,
        v: u32,
        candidates: &mut [Cut],
        budget: &mut CongruenceBudget,
        parent: &mut [usize],
    ) -> bool {
        let output = Var::from_index(v).positive();
        for &cut in candidates.iter() {
            let f = cut.function;
            let leaves = f.leaves.vars();
            if leaves.is_empty() {
                let unit = Var::from_index(v).lit(f.table != 0);
                if !self.cut_room(budget, 3) {
                    return false;
                }
                let id = cuts.push(cut);
                if let Some(proof) = &mut self.proof
                    && !cuts.prove(id, proof, &mut self.stats.cut_proof_lines, budget)
                {
                    return false;
                }
                if !self.cut_room(budget, 3) {
                    return false;
                }
                cuts.nodes[v as usize].cuts = id..id + 1;
                self.stats.cut_units += 1;
                self.add_internal_clause(&[unit]);
                return self.ok && self.cut_room(budget, 0);
            }
            let inverse = f.table & 1 != 0;
            let key = Function { leaves: f.leaves, table: if inverse { !f.table } else { f.table } };
            let (alias, other) = if let [leaf] = leaves {
                (Var::from_index(*leaf).lit(!inverse), None)
            } else if let Some(&other) = cuts.table.get(&key) {
                let target = cuts.arena[other as usize - cuts.nodes.len()];
                (Var::from_index(target.output).lit((target.function.table ^ f.table) & 1 == 0), Some(other))
            } else {
                continue;
            };
            if representative(parent, output) != representative(parent, alias) {
                if !self.cut_room(budget, 10) {
                    return false;
                }
                if let Some(proof) = &mut self.proof {
                    let id = cuts.push(cut);
                    if !cuts.prove(id, proof, &mut self.stats.cut_proof_lines, budget) {
                        return false;
                    }
                    if let Some(other) = other {
                        if !cuts.prove(other, proof, &mut self.stats.cut_proof_lines, budget) || !budget.charge(32) {
                            return false;
                        }
                        for binary in [[!output, alias], [output, !alias]] {
                            let mut clause = [binary[0], binary[1], output, output, output];
                            self.stats.cut_proof_lines += split(proof, &mut clause, 2, leaves);
                        }
                    }
                }
                if !self.cut_room(budget, 10) {
                    return false;
                }
                self.stats.cut_merges += 1;
                self.add_internal_clause(&[!output, alias]);
                self.add_internal_clause(&[output, !alias]);
                if !self.ok || !self.cut_room(budget, 0) {
                    return false;
                }
            }
            cuts.nodes[v as usize].alias = Some(alias);
            return true;
        }
        if candidates.len() > KEEP {
            candidates.sort_unstable_by_key(|cut| {
                let leaves = cut.function.leaves.vars();
                let cost = leaves.iter().map(|&i| 256 / cuts.nodes[i as usize].fanout.max(1)).sum::<u32>();
                (cost, leaves.len(), cut.function.leaves.0, cut.function.table)
            });
        }
        let start = (cuts.nodes.len() + cuts.arena.len()) as u32;
        for &cut in candidates.iter().take(KEEP) {
            let id = cuts.push(cut);
            let mut key = cut.function;
            if key.table & 1 != 0 {
                key.table = !key.table;
            }
            cuts.table.entry(key).or_insert(id);
        }
        cuts.nodes[v as usize].cuts = start..(cuts.nodes.len() + cuts.arena.len()) as u32;
        true
    }

    fn cut_room(&self, budget: &mut CongruenceBudget, install: u64) -> bool {
        if let Some(limit) = self.work_limit {
            let room = limit.saturating_sub(self.stats.work_ticks());
            budget.limit = budget.limit.min(room);
            if room.saturating_sub(budget.ticks) < install {
                return false;
            }
        }
        !budget.stopped && budget.ticks < budget.limit
    }
}
