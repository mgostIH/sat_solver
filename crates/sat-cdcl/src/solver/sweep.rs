//! Budgeted semantic SAT sweeping using an isolated CDCL solver.  See
//! Kissat 4.0.4 `sweep.c` and `kitten.c` for environment-based sweeping.

use super::{ClauseRef, Lit, Solver, kitten::Kitten};
#[cfg(test)]
use crate::Config;
use crate::stats::SweepRound;
use sat_types::Status;
use std::sync::atomic::Ordering;
use std::time::Instant;

struct Environment {
    /// Local variable -> positive global literal.
    vars: Vec<Lit>,
    /// Clauses in dense local literal numbering.
    clauses: Vec<Vec<Lit>>,
}

/// Intrusive pending queue. Moving a representative to the next position is O(1).
#[derive(Default)]
pub(super) struct SweepQueue {
    next: Vec<Option<usize>>,
    prev: Vec<Option<usize>>,
    queued: Vec<bool>,
    first: Option<usize>,
    last: Option<usize>,
    len: usize,
}

impl SweepQueue {
    fn is_empty(&self) -> bool {
        self.len == 0
    }
    fn len(&self) -> usize {
        self.len
    }

    fn schedule(&mut self, v: usize) {
        if self.queued.len() <= v {
            self.queued.resize(v + 1, false);
            self.next.resize(v + 1, None);
            self.prev.resize(v + 1, None);
        }
        if self.queued[v] {
            let prev = self.prev[v];
            let next = self.next[v];
            if let Some(p) = prev {
                self.next[p] = next;
            } else {
                self.first = next;
            }
            if let Some(n) = next {
                self.prev[n] = prev;
            } else {
                self.last = prev;
            }
        } else {
            self.queued[v] = true;
            self.len += 1;
        }
        self.prev[v] = self.last;
        self.next[v] = None;
        if let Some(last) = self.last {
            self.next[last] = Some(v);
        } else {
            self.first = Some(v);
        }
        self.last = Some(v);
    }

    fn pop(&mut self) -> Option<usize> {
        let v = self.last?;
        self.last = self.prev[v];
        if let Some(last) = self.last {
            self.next[last] = None;
        } else {
            self.first = None;
        }
        self.prev[v] = None;
        self.queued[v] = false;
        self.len -= 1;
        Some(v)
    }
}

/// Append-only occurrence lists; deleted clause references are ignored on visit.
/// Arena compaction is deferred until the round releases this index.
struct SweepIndex {
    clauses: Vec<Vec<Lit>>,
    occurs: Vec<Vec<usize>>,
    connected: Vec<Vec<ClauseRef>>,
    ids: Vec<usize>,
    members: Vec<Vec<usize>>,
    initial_occurrences: usize,
    dead_occurrences: usize,
}

impl SweepIndex {
    fn new(solver: &Solver) -> Self {
        let vars = solver.internal_num_vars() as usize;
        let mut members = vec![Vec::new(); vars];
        for v in 0..vars {
            members[solver.representatives[2 * v].var().index()].push(v);
        }
        Self {
            clauses: Vec::new(),
            occurs: vec![Vec::new(); 2 * vars],
            connected: vec![Vec::new(); vars],
            ids: Vec::new(),
            members,
            initial_occurrences: 0,
            dead_occurrences: 0,
        }
    }

    fn add(&mut self, solver: &Solver, cref: ClauseRef) {
        if solver.db.is_deleted(cref) {
            return;
        }
        let raw = cref.raw() as usize;
        if self.ids.len() <= raw {
            self.ids.resize(raw + 1, usize::MAX);
        }
        let eligible = !solver.db.is_learnt(cref) || solver.db.len(cref) == 2;
        let id = self.clauses.len();
        if eligible {
            self.ids[raw] = id;
            self.clauses.push(solver.db.lits(cref).to_vec());
        }
        for lit in solver.db.lits(cref) {
            let v = lit.var().index();
            self.connected[v].push(cref);
            if eligible {
                self.occurs[lit.code()].push(id);
            }
        }
    }

    fn candidate_occurrences(&self, v: usize, limit: usize) -> usize {
        let pos = self.occurs[2 * v].len();
        let neg = self.occurs[2 * v + 1].len();
        if pos == 0 || neg == 0 || pos > limit || neg > limit { 0 } else { pos + neg }
    }

    fn remove(&mut self, cref: ClauseRef, size: usize) {
        self.dead_occurrences = self.dead_occurrences.saturating_add(size);
        let raw = cref.raw() as usize;
        if raw < self.ids.len() && self.ids[raw] != usize::MAX {
            drop(std::mem::take(&mut self.clauses[self.ids[raw]]));
            self.ids[raw] = usize::MAX;
        }
    }

    fn needs_rebuild(&self) -> bool {
        self.dead_occurrences >= self.initial_occurrences.saturating_mul(8).max(1)
    }
}

struct SweepScratch {
    ids: Vec<usize>,
    seen: Vec<u64>,
    epoch: u64,
}

impl SweepScratch {
    fn new(variables: usize, clauses: usize) -> Self {
        Self { ids: vec![usize::MAX; variables], seen: vec![0; clauses], epoch: 0 }
    }
}

struct Answer {
    status: Status,
    model: Vec<bool>,
    lemma_count: usize,
}

impl Environment {
    fn new_mini(&self, parent: &mut Solver) -> Kitten {
        let mini = Kitten::new(self.vars.len(), &self.clauses);
        parent.stats.sweep_setup_ticks = parent.stats.sweep_setup_ticks.saturating_add(mini.ticks);
        parent.stats.sweep_ticks = parent.stats.sweep_ticks.saturating_add(mini.ticks);
        mini
    }

    fn query(&self, parent: &mut Solver, mini: &mut Kitten, assumptions: &[Lit], remaining: u64) -> Answer {
        let mut charged = mini.ticks;
        let before = mini.ticks;
        if parent.config.sweep_random_phases {
            mini.randomize_phases(parent.next_random());
        }
        // The redraw is charged to this query: it shortens the search allowance.
        let allowance = remaining.saturating_sub(mini.ticks.saturating_sub(before));
        let conflict_limit = parent.config.sweep_query_conflicts;
        let status = mini.solve(assumptions, allowance, conflict_limit, |ticks| {
            let work = ticks.saturating_sub(charged);
            charged = ticks;
            parent.stats.sweep_mini_ticks = parent.stats.sweep_mini_ticks.saturating_add(work);
            parent.stats.sweep_ticks = parent.stats.sweep_ticks.saturating_add(work);
            parent.sweep_stopped()
        });
        let work = mini.ticks.saturating_sub(charged).saturating_add(assumptions.len() as u64 + 1);
        parent.stats.sweep_mini_ticks = parent.stats.sweep_mini_ticks.saturating_add(work);
        parent.stats.sweep_ticks = parent.stats.sweep_ticks.saturating_add(work);
        match status {
            Status::Sat => parent.stats.sweep_sat += 1,
            Status::Unsat => parent.stats.sweep_unsat += 1,
            Status::Unknown => {
                parent.stats.sweep_unknown += 1;
                if mini.ticks.saturating_sub(before) >= remaining {
                    parent.stats.sweep_unknown_ticks += 1;
                }
            }
        }
        Answer {
            status,
            model: if status == Status::Sat { mini.model() } else { Vec::new() },
            lemma_count: mini.lemmas.len(),
        }
    }

    fn global(&self, local: Lit) -> Lit {
        let lit = self.vars[local.var().index()];
        if local.is_negative() { !lit } else { lit }
    }

    /// Mini assumptions are decisions, so its learned clauses are unconditional.
    /// Replay them in order before the negated-assumption consequence.
    fn export(
        &self,
        parent: &mut Solver,
        mini: &Kitten,
        answer: &Answer,
        emitted: &mut usize,
        temporary: &mut Vec<Vec<Lit>>,
    ) {
        if let Some(proof) = &mut parent.proof {
            let lemmas = &mini.lemmas;
            for lemma in &lemmas[*emitted..answer.lemma_count] {
                if lemma.is_empty() {
                    continue;
                }
                let mut lifted: Vec<_> = lemma.iter().map(|&lit| self.global(lit)).collect();
                lifted.sort_unstable();
                lifted.dedup();
                if !lifted.windows(2).any(|pair| pair[0].var() == pair[1].var()) {
                    parent.stats.sweep_ticks = parent.stats.sweep_ticks.saturating_add(lifted.len() as u64 + 1);
                    proof.add(&lifted);
                    temporary.push(lifted);
                }
            }
        }
        *emitted = answer.lemma_count;
    }

    fn delete_temporary(parent: &mut Solver, clauses: &[Vec<Lit>]) {
        if let Some(proof) = &mut parent.proof {
            for clause in clauses {
                proof.delete(clause);
                parent.stats.sweep_ticks = parent.stats.sweep_ticks.saturating_add(clause.len() as u64 + 1);
            }
        }
    }

    fn satisfied(&self, clause: &[Lit], model: &[bool]) -> bool {
        clause.iter().any(|lit| model[lit.var().index()] != lit.is_negative())
    }

    /// Only clauses containing the literal made false can become unsatisfied.
    fn flip(&self, variable: usize, model: &mut [bool], occurs: &[Vec<usize>], ticks: &mut u64) -> bool {
        let formerly_true = 2 * variable + usize::from(!model[variable]);
        model[variable] = !model[variable];
        for &id in &occurs[formerly_true] {
            let clause = &self.clauses[id];
            *ticks = ticks.saturating_add(clause.len() as u64 + 1);
            if !self.satisfied(clause, model) {
                model[variable] = !model[variable];
                return false;
            }
        }
        true
    }
}

fn local_true(lit: Lit, model: &[bool]) -> bool {
    model[lit.var().index()] != lit.is_negative()
}

fn refine(backbone: &mut Vec<Lit>, classes: &mut Vec<Vec<Lit>>, model: &[bool], ticks: &mut u64) {
    *ticks = ticks.saturating_add(backbone.len() as u64);
    backbone.retain(|&lit| local_true(lit, model));
    let mut split = Vec::new();
    for class in classes.drain(..) {
        *ticks = ticks.saturating_add(class.len() as u64);
        let (yes, no): (Vec<_>, Vec<_>) = class.into_iter().partition(|&lit| local_true(lit, model));
        if yes.len() > 1 {
            split.push(yes);
        }
        if no.len() > 1 {
            split.push(no);
        }
    }
    *classes = split;
}

/// After the flip pass over the first model (each successful flip changed one variable
/// while keeping all clauses satisfied), keeps the literals the final model satisfies.
/// Refining after every flip, as `refine` would, splits each flipped variable off as a
/// singleton class, and singletons are dropped; this single pass gives the same backbone
/// and classes in the same order (docs/experiments/2026-11-24-SweepParity.md).
fn drop_flipped(backbone: &mut Vec<Lit>, classes: &mut Vec<Vec<Lit>>, model: &[bool]) {
    debug_assert!(classes.len() <= 1);
    backbone.retain(|&lit| local_true(lit, model));
    for class in classes.iter_mut() {
        class.retain(|&lit| local_true(lit, model));
    }
    classes.retain(|class| class.len() > 1);
}

/// An environment cap doubles with every completed sweeping cycle up to `max`
/// (Kissat sweep.c:107-135). Scheduling and extraction share it, so a seed that
/// waits for a larger cap becomes eligible once the cap has grown.
fn sweep_cap(base: usize, completed: u32, max: usize) -> usize {
    let mut cap = base.min(max);
    for _ in 0..completed {
        if cap == 0 || cap >= max {
            break;
        }
        cap = cap.saturating_mul(2).min(max);
    }
    cap
}

impl Solver {
    fn sweep_stopped(&self) -> bool {
        self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
            || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
            || self.work_limit_reached()
            || self.callback_terminated()
    }

    /// Mini-solver, setup and flip work: the part of a round its budget
    /// limits. Extraction has an allowance of its own (see `sweep`).
    fn sweep_charged(&self) -> u64 {
        self.stats
            .sweep_mini_ticks
            .saturating_add(self.stats.sweep_setup_ticks)
            .saturating_add(self.stats.sweep_flip_ticks)
    }

    fn sweep_remaining(&self, start: u64, budget: u64) -> u64 {
        budget.saturating_sub(self.sweep_charged().saturating_sub(start))
    }

    /// Root facts used to shorten an environment must be present in the proof.
    fn sweep_log_root_units(&mut self) {
        if let Some(proof) = &mut self.proof {
            for &lit in &self.trail[self.proof_units..] {
                if !self.reason[lit.var().index()].is_none() {
                    proof.add(&[lit]);
                }
            }
        }
        self.proof_units = self.trail.len();
    }

    fn sweep_consequence(&mut self, clause: &[Lit]) {
        if let Some(proof) = &mut self.proof {
            proof.add(clause);
        }
        // Environment literals already use the solver's internal variable IDs.
        self.add_internal_clause(clause);
    }

    fn sweep_binary_known(&mut self, a: Lit, b: Lit) -> bool {
        if self.value(a) > 0 || self.value(b) > 0 {
            return true;
        }
        for watch in &self.watches[a.code()] {
            self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(1);
            if watch.is_binary() && watch.blocker == b && !self.db.is_deleted(watch.cref()) {
                return true;
            }
        }
        false
    }

    /// Stops an extraction when the solver must stop or the extraction has
    /// used up the round's remaining `allowance`.
    fn sweep_gather_stopped(&self, start: u64, allowance: u64) -> bool {
        self.sweep_stopped() || self.stats.sweep_ticks.saturating_sub(start) > allowance
    }

    fn sweep_environment(
        &mut self,
        seed: usize,
        clauses: &[Vec<Lit>],
        occurs: &[Vec<usize>],
        scratch: &mut SweepScratch,
        allowance: u64,
    ) -> Environment {
        let gather_start = self.stats.sweep_ticks;
        let var_limit = sweep_cap(self.config.sweep_vars, self.sweep_completed, 8192);
        let clause_limit = sweep_cap(self.config.sweep_clauses, self.sweep_completed, 32768);
        // Kissat lets one variable's occurrences overshoot the clause cap. A
        // dense secondary expansion could then copy most of the formula, so
        // clauses and literals have hard bounds as well.
        let hard_clause_limit = clause_limit.saturating_mul(4);
        let literal_limit = clause_limit.saturating_mul(64);
        let depth_limit = self.config.sweep_depth.saturating_add(self.sweep_completed as usize).min(3);
        scratch.epoch += 1;
        let mut vars = vec![Lit::from_code((seed * 2) as u32)];
        let mut depth = vec![0usize];
        scratch.ids[seed] = 0;
        let mut local_clauses = Vec::new();
        let mut literals = 0usize;
        let mut head = 0;
        'expand: while head < vars.len() && local_clauses.len() < clause_limit {
            let global = vars[head].var().index();
            let level = depth[head];
            head += 1;
            if level >= depth_limit {
                continue;
            }
            // Like Kissat, allow a whole variable's visits to run past the
            // clause limit. Put both signs in the environment, in sign order.
            for &id in occurs[2 * global].iter().chain(&occurs[2 * global + 1]) {
                self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(1);
                if self.stats.sweep_ticks.is_multiple_of(4096) && self.sweep_gather_stopped(gather_start, allowance) {
                    break 'expand;
                }
                if clauses[id].is_empty() {
                    continue;
                }
                if scratch.seen[id] == scratch.epoch {
                    continue;
                }
                scratch.seen[id] = scratch.epoch;
                let clause = &clauses[id];
                let mut active_len = 0usize;
                let mut skip = false;
                for &lit in clause {
                    self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(1);
                    if self.stats.sweep_ticks.is_multiple_of(4096) && self.sweep_gather_stopped(gather_start, allowance)
                    {
                        break 'expand;
                    }
                    let value = self.value(lit);
                    if value > 0 {
                        skip = true;
                        break;
                    }
                    if value == 0 {
                        active_len += 1;
                        // A clause too wide for the literal bound is passed
                        // over without scanning the rest of it.
                        if literals.saturating_add(active_len) > literal_limit {
                            skip = true;
                            break;
                        }
                    }
                }
                if skip {
                    continue;
                }
                if local_clauses.len() >= hard_clause_limit {
                    break 'expand;
                }
                literals += active_len;
                let mut local = Vec::with_capacity(active_len);
                for &lit in clause {
                    self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(1);
                    if self.stats.sweep_ticks.is_multiple_of(4096) && self.sweep_gather_stopped(gather_start, allowance)
                    {
                        break 'expand;
                    }
                    if self.value(lit) != 0 {
                        continue;
                    }
                    let v = lit.var().index();
                    if scratch.ids[v] == usize::MAX {
                        scratch.ids[v] = vars.len();
                        vars.push(Lit::from_code((2 * v) as u32));
                        depth.push(level + 1);
                    }
                    local.push(Lit::from_code((2 * scratch.ids[v] + usize::from(lit.is_negative())) as u32));
                }
                local_clauses.push(local);
                // A clause is copied whole even if its last new variables
                // push the environment over the variable threshold.
                if vars.len() >= var_limit {
                    break 'expand;
                }
            }
        }
        for lit in &vars {
            scratch.ids[lit.var().index()] = usize::MAX;
        }
        Environment { vars, clauses: local_clauses }
    }

    fn sweep_process(&mut self, env: &Environment, index: &mut SweepIndex, start: u64, budget: u64) {
        let mut temporary = Vec::new();
        self.sweep_process_inner(env, index, start, budget, &mut temporary);
        Environment::delete_temporary(self, &temporary);
    }

    fn sweep_process_inner(
        &mut self,
        env: &Environment,
        index: &mut SweepIndex,
        start: u64,
        budget: u64,
        temporary: &mut Vec<Vec<Lit>>,
    ) {
        let mut emitted = 0;
        let mut preserved = false;
        let remaining = self.sweep_remaining(start, budget);
        if remaining == 0 || self.sweep_stopped() {
            return;
        }
        let mut mini = env.new_mini(self);
        let remaining = self.sweep_remaining(start, budget);
        if remaining == 0 || self.sweep_stopped() {
            return;
        }
        let first = env.query(self, &mut mini, &[], remaining);
        if first.status == Status::Unsat {
            env.export(self, &mini, &first, &mut emitted, temporary);
            self.mark_unsat();
            return;
        }
        if first.status != Status::Sat {
            return;
        }
        let mut model = first.model;
        let mut backbone: Vec<_> =
            (0..env.vars.len()).map(|v| Lit::from_code((2 * v + usize::from(!model[v])) as u32)).collect();
        let mut classes = vec![backbone.clone()];
        let mut occurs = vec![Vec::new(); 2 * env.vars.len()];
        for (id, clause) in env.clauses.iter().enumerate() {
            for lit in clause {
                occurs[lit.code()].push(id);
                self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(1);
            }
        }
        let mut flipped = false;
        for v in 0..model.len() {
            if self.sweep_remaining(start, budget) == 0 || self.sweep_stopped() {
                break;
            }
            let before = self.stats.sweep_ticks;
            let kept = env.flip(v, &mut model, &occurs, &mut self.stats.sweep_ticks);
            // Flips scan whole clauses, so they count against the round budget.
            self.stats.sweep_flip_ticks =
                self.stats.sweep_flip_ticks.saturating_add(self.stats.sweep_ticks.saturating_sub(before));
            if kept {
                self.stats.sweep_flips += 1;
                if !flipped {
                    // Charge the one compaction pass now, so later flips see it in the work limit.
                    let pass = 2 * backbone.len() as u64;
                    self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(pass);
                    flipped = true;
                }
            }
        }
        if flipped {
            drop_flipped(&mut backbone, &mut classes, &model);
        }
        while let Some(lit) = backbone.pop() {
            let remaining = self.sweep_remaining(start, budget);
            if remaining == 0 || self.sweep_stopped() || !self.ok {
                return;
            }
            let answer = env.query(self, &mut mini, &[!lit], remaining);
            match answer.status {
                Status::Unsat => {
                    let global = env.global(lit);
                    if self.value(global) <= 0 {
                        env.export(self, &mini, &answer, &mut emitted, temporary);
                        self.sweep_consequence(&[global]);
                        self.stats.sweep_units += 1;
                    }
                }
                Status::Sat => refine(&mut backbone, &mut classes, &answer.model, &mut self.stats.sweep_ticks),
                Status::Unknown => {}
            }
        }
        while let Some(mut class) = classes.pop() {
            while class.len() > 1 {
                let lit = class.pop().unwrap();
                let repr = class[0];
                let a = env.global(lit);
                let b = env.global(repr);
                if self.representatives[a.code()] == self.representatives[b.code()]
                    || self.value(self.representatives[a.code()]) != 0
                    || self.value(self.representatives[b.code()]) != 0
                {
                    continue;
                }
                let remaining = self.sweep_remaining(start, budget);
                if remaining == 0 || self.sweep_stopped() || !self.ok {
                    return;
                }
                let first = env.query(self, &mut mini, &[!lit, repr], remaining);
                if first.status == Status::Sat {
                    class.push(lit);
                    classes.push(class);
                    refine(&mut backbone, &mut classes, &first.model, &mut self.stats.sweep_ticks);
                    break;
                }
                if first.status != Status::Unsat {
                    continue;
                }
                let remaining = self.sweep_remaining(start, budget);
                if remaining == 0 || self.sweep_stopped() {
                    return;
                }
                let second = env.query(self, &mut mini, &[lit, !repr], remaining);
                if second.status == Status::Sat {
                    class.push(lit);
                    classes.push(class);
                    refine(&mut backbone, &mut classes, &second.model, &mut self.stats.sweep_ticks);
                    break;
                }
                if second.status != Status::Unsat {
                    continue;
                }
                if !self.sweep_binary_known(a, !b) {
                    env.export(self, &mini, &first, &mut emitted, temporary);
                    self.sweep_consequence(&[a, !b]);
                }
                if !self.sweep_binary_known(!a, b) {
                    env.export(self, &mini, &second, &mut emitted, temporary);
                    self.sweep_consequence(&[!a, b]);
                }
                self.stats.sweep_equivalences += 1;
                if !preserved && let Some(proof) = &mut self.proof {
                    // Preserve the original mini environment while main clauses are rewritten.
                    for clause in &env.clauses {
                        let global: Vec<_> = clause.iter().map(|&l| env.global(l)).collect();
                        proof.add(&global);
                        self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(global.len() as u64 + 1);
                        temporary.push(global);
                    }
                    preserved = true;
                }
                self.sweep_merge(index, a, b);
                if index.needs_rebuild() {
                    return;
                }
            }
        }
    }

    /// Apply one proved pair to its connected clauses, retaining the ordinary
    /// substitution representation used for incremental clauses and models.
    fn sweep_merge(&mut self, index: &mut SweepIndex, a: Lit, b: Lit) {
        let a = self.representatives[a.code()];
        let b = self.representatives[b.code()];
        if a == b || a.var() == b.var() {
            return;
        }
        let sweep_start = self.stats.sweep_ticks;
        let propagation_start = self.stats.ticks;
        let (old, new) = if a.var().index() > b.var().index() { (a, b) } else { (b, a) };
        let source = Lit::from_code((2 * old.var().index()) as u32);
        let target = if old.is_negative() { !new } else { new };
        if let Some(proof) = &mut self.proof {
            proof.add(&[!source, target]);
            proof.add(&[source, !target]);
        }
        let v = source.var().index();
        let mut connected = std::mem::take(&mut index.connected[v]);
        // The two new implication binaries were added after the index was built.
        for code in [source.code(), (!source).code()] {
            for watch in &self.watches[code] {
                if watch.is_binary() {
                    connected.push(watch.cref());
                }
            }
        }
        for cref in connected {
            if self.db.is_deleted(cref) {
                continue;
            }
            self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(self.db.len(cref) as u64 + 1);
            index.remove(cref, self.db.len(cref));
            let replacement = self.rewrite_substitution_clause(cref, |lit| {
                if lit == source {
                    target
                } else if lit == !source {
                    !target
                } else {
                    lit
                }
            });
            if let Some(replacement) = replacement {
                index.add(self, replacement);
            }
            if !self.ok {
                break;
            }
        }
        let moved = std::mem::take(&mut index.members[v]);
        for &member in &moved {
            let rep = self.representatives[2 * member];
            let mapped = if rep == source { target } else { !target };
            self.representatives[2 * member] = mapped;
            self.representatives[2 * member + 1] = !mapped;
        }
        index.members[target.var().index()].extend(moved);
        for lit in &mut self.assumptions {
            if *lit == source {
                *lit = target;
            } else if *lit == !source {
                *lit = !target;
            }
        }
        self.stats.substituted_vars += 1;
        self.stats.sweep_substituted_vars += 1;
        let representative = target.var().index();
        self.sweep_pending.schedule(representative);
        self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(1);
        // Propagation assumes all watches name live clauses.
        self.remove_deleted_watches();
        if self.ok && self.propagate().is_some() {
            self.mark_unsat();
        }
        self.stats.sweep_rewrite_ticks = self
            .stats
            .sweep_rewrite_ticks
            .saturating_add(self.stats.sweep_ticks.saturating_sub(sweep_start))
            .saturating_add(self.stats.ticks.saturating_sub(propagation_start));
    }

    fn sweep_index(&mut self, mut stopped: impl FnMut(&Self) -> bool) -> Option<SweepIndex> {
        let index_start = self.stats.sweep_ticks;
        let mut index = SweepIndex::new(self);
        let mut interrupted = false;
        for cref in self.db.refs() {
            self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(self.db.len(cref) as u64 + 1);
            if stopped(self) {
                interrupted = true;
                break;
            }
            if !self.db.is_deleted(cref) {
                index.initial_occurrences = index.initial_occurrences.saturating_add(self.db.len(cref));
            }
            index.add(self, cref);
        }
        self.stats.sweep_extraction_ticks =
            self.stats.sweep_extraction_ticks.saturating_add(self.stats.sweep_ticks.saturating_sub(index_start));
        if interrupted { None } else { Some(index) }
    }

    pub(super) fn sweep(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        debug_assert_eq!(self.qhead, self.trail.len());
        self.next_sweep = self.stats.conflicts.saturating_add(self.sweep_interval);
        // Kissat's sweep.c:1655 and kimits.c:179-183 skip delayed calls.
        if self.sweep_delay_remaining != 0 {
            self.sweep_delay_remaining -= 1;
            return;
        }
        if self.sweep_stopped() {
            return;
        }
        let now = Instant::now();
        let main_ticks = self.stats.ticks;
        let work_start = self.stats.sweep_ticks;
        let start = self.sweep_charged();
        let gather_start = self.stats.sweep_gather_ticks;
        let previous_equivalences = self.stats.sweep_equivalences;
        let previous_units = self.stats.sweep_units;
        let previous_extraction = self.stats.sweep_extraction_ticks;
        let previous_rewrite = self.stats.sweep_rewrite_ticks;
        let depth = self.config.sweep_depth.saturating_add(self.sweep_completed as usize).min(3);
        let previous_sat = self.stats.sweep_sat;
        let previous_unsat = self.stats.sweep_unsat;
        let previous_unknown = self.stats.sweep_unknown;
        let previous_environments = self.stats.sweep_environments;
        let previous_unknown_ticks = self.stats.sweep_unknown_ticks;
        let previous_environment_vars = self.stats.sweep_environment_vars;
        let previous_environment_clauses = self.stats.sweep_environment_clauses;
        let mut visited = 0usize;
        let mut skipped_assigned = 0usize;
        let search = self.search_ticks();
        // Kissat uses the same effort floor for preprocessing and later rounds
        // (sweep.c:139-146, kimits.h:135-162, probe.c:48-60).
        let budget = self.config.sweep_min_effort.max(
            search.saturating_sub(self.last_sweep_search_ticks).saturating_mul(self.config.sweep_effort_permille)
                / 1000,
        );
        if self.stats.sweep_rounds == 0 {
            self.stats.sweep_first_conflict = self.stats.conflicts;
        }
        self.last_sweep_search_ticks = search;
        self.stats.sweep_rounds += 1;
        self.sweep_log_root_units();
        let Some(mut index) = self.sweep_index(Self::sweep_stopped) else {
            self.stats.sweep_seconds += now.elapsed().as_secs_f64();
            return;
        };
        if self.stats.sweep_rounds > 1 {
            // Kissat 4.0.4 kimits.c: N log10(N+9), scaled by the current
            // irredundant-plus-binary clause count.
            let count = self.stats.sweep_rounds as f64;
            let nlogn = count * (count + 9.0).log10();
            let factor = ((index.clauses.len() as f64 + 2.0).log10() - 5.0).powi(2) * 4.5 + 25.0;
            self.sweep_interval = (self.config.sweep_int as f64 * nlogn * factor) as u64;
            self.next_sweep = self.stats.conflicts.saturating_add(self.sweep_interval);
        }
        self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(self.internal_num_vars() as u64);
        let vars = self.internal_num_vars() as usize;
        let occurrence_limit = sweep_cap(self.config.sweep_clauses, self.sweep_completed, 32768);
        if self.sweep_pending.is_empty() {
            let mut candidates: Vec<_> = (0..vars)
                .filter(|&v| {
                    index.candidate_occurrences(v, occurrence_limit) != 0
                        && self.vals[2 * v] == 0
                        && self.representatives[2 * v].var().index() == v
                })
                .collect();
            candidates
                .sort_unstable_by_key(|&v| std::cmp::Reverse((index.candidate_occurrences(v, occurrence_limit), v)));
            for candidate in candidates {
                self.sweep_pending.schedule(candidate);
            }
        }
        let candidates = self.sweep_pending.len();
        if candidates != 0 {
            let mut scratch = SweepScratch::new(vars, index.clauses.len());
            // Kissat charges only mini-solver work to its sweeping limit
            // (sweep.c:53-67). Extraction gets a separate allowance of the same
            // size, so seeds whose clauses are all rejected cannot drain the
            // queue for free, while productive rounds keep their mini budget
            // (charging extraction to it cost most of the yield, screen S9).
            let gather_left = |solver: &Self| budget.saturating_sub(solver.stats.sweep_gather_ticks - gather_start);
            while !self.sweep_pending.is_empty()
                && self.sweep_remaining(start, budget) > 0
                && gather_left(self) > 0
                && !self.sweep_stopped()
                && self.ok
            {
                let v = self.sweep_pending.pop().unwrap();
                visited += 1;
                if self.vals[2 * v] != 0
                    || self.representatives[2 * v].var().index() != v
                    || index.candidate_occurrences(v, occurrence_limit) == 0
                {
                    skipped_assigned += 1;
                    continue;
                }
                self.sweep_log_root_units();
                let extraction_start = self.stats.sweep_ticks;
                scratch.seen.resize(index.clauses.len(), 0);
                let allowance = gather_left(self);
                let env = self.sweep_environment(v, &index.clauses, &index.occurs, &mut scratch, allowance);
                let extraction = self.stats.sweep_ticks.saturating_sub(extraction_start);
                self.stats.sweep_extraction_ticks = self.stats.sweep_extraction_ticks.saturating_add(extraction);
                self.stats.sweep_gather_ticks = self.stats.sweep_gather_ticks.saturating_add(extraction);
                if env.clauses.is_empty() {
                    continue;
                }
                self.stats.sweep_environments += 1;
                self.stats.sweep_environment_vars += env.vars.len() as u64;
                self.stats.sweep_environment_clauses += env.clauses.len() as u64;
                self.sweep_process(&env, &mut index, start, budget);
                if index.needs_rebuild() {
                    break;
                }
            }
        }
        if self.sweep_pending.is_empty() {
            // An empty eligible queue still completes a growth cycle.
            self.sweep_completed = self.sweep_completed.saturating_add(1);
        }
        drop(index);
        self.learnts.retain(|&cref| !self.db.is_deleted(cref));
        self.remove_deleted_watches();
        self.maybe_collect_garbage();
        // Kissat sweep.c:1718-1721, kimits.c:155-173: low yield bumps
        // the delay and a productive round halves it. A round with no
        // environment has yield zero, as in Kissat's kissat_average.
        let found = self.stats.sweep_equivalences - previous_equivalences + self.stats.sweep_units - previous_units;
        let swept = self.stats.sweep_environments - previous_environments;
        if swept == 0 || found.saturating_mul(1000) < swept {
            self.sweep_delay = self.sweep_delay.saturating_add(1);
        } else {
            self.sweep_delay /= 2;
        }
        self.sweep_delay_remaining = self.sweep_delay;
        self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(self.stats.ticks.saturating_sub(main_ticks));
        // Sweep work is tracked separately, like subsumption, so it does not
        // fund later search or inprocessing budgets.
        self.stats.ticks = main_ticks;
        self.stats.sweep_seconds += now.elapsed().as_secs_f64();
        if self.config.sweep_trace {
            self.stats.sweep_timeline.push(SweepRound {
                conflicts: self.stats.conflicts,
                substituted_vars: self.stats.sweep_substituted_vars,
                units: self.stats.sweep_units,
                budget,
                ticks: self.stats.sweep_ticks.saturating_sub(work_start),
                candidates,
                visited,
                environments: self.stats.sweep_environments - previous_environments,
                skipped_assigned,
                sat: self.stats.sweep_sat - previous_sat,
                unsat: self.stats.sweep_unsat - previous_unsat,
                unknown: self.stats.sweep_unknown - previous_unknown,
                unknown_ticks: self.stats.sweep_unknown_ticks - previous_unknown_ticks,
                environment_vars: self.stats.sweep_environment_vars - previous_environment_vars,
                environment_clauses: self.stats.sweep_environment_clauses - previous_environment_clauses,
                equivalences: self.stats.sweep_equivalences - previous_equivalences,
                depth,
                mini_ticks: self.sweep_charged().saturating_sub(start),
                extraction_ticks: self.stats.sweep_extraction_ticks - previous_extraction,
                rewrite_ticks: self.stats.sweep_rewrite_ticks - previous_rewrite,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProofFormat;
    use sat_testkit::rup::check_drup;
    use sat_types::Cnf;
    use sat_types::Var;
    use std::io::{self, Write};
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    #[test]
    fn dropping_flipped_variables_matches_refining_after_every_flip() {
        let mut rng = sat_testkit::Rng::new(24);
        for _ in 0..500 {
            let n = 1 + rng.below(12) as usize;
            let mut model: Vec<bool> = (0..n).map(|_| rng.below(2) == 1).collect();
            let first: Vec<Lit> = (0..n).map(|v| Lit::from_code((2 * v + usize::from(!model[v])) as u32)).collect();
            let (mut seq_backbone, mut seq_classes) = (first.clone(), vec![first.clone()]);
            let (mut batch_backbone, mut batch_classes) = (first.clone(), vec![first]);
            let mut ticks = 0;
            let mut flipped = false;
            for v in 0..n {
                if rng.below(3) == 0 {
                    model[v] = !model[v];
                    flipped = true;
                    refine(&mut seq_backbone, &mut seq_classes, &model, &mut ticks);
                }
            }
            // As in the sweep: the batch pass runs only after at least one flip.
            if flipped {
                drop_flipped(&mut batch_backbone, &mut batch_classes, &model);
            }
            assert_eq!(batch_backbone, seq_backbone);
            assert_eq!(batch_classes, seq_classes);
        }
    }

    #[test]
    fn factored_extension_consequence_stays_in_internal_namespace() {
        let mut solver = solver();
        solver.config.factor = true;
        for a in 0..3 {
            for b in 3..6 {
                solver.add_clause(&[Var::from_index(a).positive(), Var::from_index(b).positive()]);
            }
        }
        solver.factor();
        assert!(solver.stats.factor_variables > 0);
        let fresh = Var::from_index(6).positive();
        let factor = solver
            .db
            .refs()
            .filter(|&cref| !solver.db.is_deleted(cref))
            .map(|cref| solver.db.lits(cref))
            .find(|clause| clause.len() == 2 && clause.contains(&fresh))
            .unwrap()
            .iter()
            .copied()
            .find(|&lit| lit != fresh)
            .unwrap();
        let other = Var::from_index(if factor.var().index() == 0 { 1 } else { 0 }).positive();
        solver.add_internal_clause(&[!factor, other]);
        solver.add_internal_clause(&[factor, !other]);
        let mut index = solver.sweep_index(Solver::sweep_stopped).unwrap();
        let count = solver.internal_num_vars();
        let source = if factor.var().index() > other.var().index() { factor } else { other };
        solver.sweep_consequence(&[fresh, source]);
        solver.sweep_merge(&mut index, factor, other);
        assert_eq!(solver.internal_num_vars(), count);
        assert_eq!(solver.num_vars(), 6);
    }

    #[test]
    fn interrupted_index_is_never_used_after_flag_clears() {
        let mut solver = solver();
        let x = Lit::from_code(0);
        let y = Lit::from_code(2);
        let z = Lit::from_code(4);
        let u = Lit::from_code(6);
        let v = Lit::from_code(8);
        for clause in [[!x, y, z], [!x, y, !z], [x, !y, z], [x, !y, !z], [y, u, v]] {
            solver.add_clause(&clause);
        }
        let flag = Arc::new(AtomicBool::new(false));
        solver.terminate = Some(flag.clone());
        let mut polls = 0;
        let index = solver.sweep_index(|s| {
            polls += 1;
            if polls == 5 {
                flag.store(true, Ordering::Relaxed);
                let stopped = s.sweep_stopped();
                flag.store(false, Ordering::Relaxed);
                stopped
            } else {
                false
            }
        });
        assert!(index.is_none());
        assert_eq!(solver.solve_with_assumptions(&[!x, !u, !v]), Status::Unsat);
    }

    #[test]
    fn rewritten_occurrences_trigger_bounded_index_rebuild() {
        let mut solver = solver();
        let mut long = Vec::new();
        for i in 0..128 {
            let x = Lit::from_code(4 * i);
            let y = Lit::from_code(4 * i + 2);
            solver.add_clause(&[!x, y]);
            solver.add_clause(&[x, !y]);
            long.push(y);
        }
        solver.add_clause(&long);
        let mut index = solver.sweep_index(Solver::sweep_stopped).unwrap();
        let mut merges = 0;
        for i in 0..128 {
            solver.sweep_merge(&mut index, Lit::from_code(4 * i), Lit::from_code(4 * i + 2));
            merges += 1;
            if index.needs_rebuild() {
                break;
            }
        }
        assert!(index.needs_rebuild());
        assert!(merges < 128);
        assert!(index.clauses.iter().filter(|c| c.is_empty()).all(|c| c.capacity() == 0));
    }

    #[test]
    fn pending_queue_reprioritizes_without_duplicate_entries() {
        let mut queue = SweepQueue::default();
        for v in 0..40_000 {
            queue.schedule(v);
        }
        for _ in 0..40_000 {
            queue.schedule(0);
        }
        assert_eq!(queue.len(), 40_000);
        assert_eq!(queue.pop(), Some(0));
        assert_eq!(queue.pop(), Some(39_999));
        assert_eq!(queue.len(), 39_998);
    }

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn solver() -> Solver {
        Solver::new(Config { sweep: true, sweep_min_effort: 1_000_000, subsume: false, ..Config::baseline() })
    }

    fn equivalence(solver: &mut Solver) -> (Lit, Lit, Lit) {
        let x = Var::from_index(0).positive();
        let y = Var::from_index(1).positive();
        let z = Var::from_index(2).positive();
        for clause in [[!x, y, z], [!x, y, !z], [x, !y, z], [x, !y, !z]] {
            solver.add_clause(&clause);
        }
        (x, y, z)
    }

    #[test]
    fn pending_candidates_complete_before_environment_growth() {
        let mut solver = solver();
        solver.config.sweep_trace = true;
        solver.config.sweep_min_effort = 1;
        solver.stats.sweep_rounds = 1;
        let lits: Vec<_> = (0..4).map(|v| Lit::from_code(2 * v)).collect();
        // Every variable needs both signs to be a candidate.
        solver.add_clause(&[lits[0], lits[1], lits[2]]);
        solver.add_clause(&[!lits[0], !lits[1], lits[3]]);
        solver.add_clause(&[!lits[2], !lits[3], lits[0]]);
        solver.add_clause(&[lits[1], !lits[3], !lits[2]]);
        for remaining in (0..4).rev() {
            solver.sweep_delay_remaining = 0;
            solver.sweep();
            assert_eq!(solver.sweep_pending.len(), remaining);
            assert_eq!(solver.stats.sweep_timeline.last().unwrap().depth, 2);
        }
        assert_eq!(solver.sweep_completed, 1);
        solver.sweep_delay_remaining = 0;
        solver.sweep();
        assert_eq!(solver.stats.sweep_timeline.last().unwrap().depth, 3);
    }

    #[test]
    fn semantic_equivalence_survives_incremental_queries() {
        let mut solver = solver();
        let (x, y, z) = equivalence(&mut solver);
        solver.substitute();
        assert_eq!(solver.stats.substituted_vars, 0);
        solver.sweep();
        assert!(solver.stats.sweep_equivalences > 0);
        assert_eq!(solver.representatives[x.code()], solver.representatives[y.code()]);
        assert!(solver.stats.sweep_substituted_vars > 0);
        solver.add_clause(&[y, z]);
        assert_eq!(solver.solve_with_assumptions(&[!x]), Status::Sat);
        assert_eq!(solver.model_value(y), Some(false));
        assert_eq!(solver.model_value(z), Some(true));
        assert_eq!(solver.solve_with_assumptions(&[!y, !z]), Status::Unsat);
        assert!(solver.failed_assumptions().contains(&!y));
        assert!(solver.failed_assumptions().contains(&!z));
        assert_eq!(solver.solve_with_assumptions(&[x]), Status::Sat);
        assert_eq!(solver.model_value(y), Some(true));
    }

    #[test]
    fn semantic_backbone_is_proved() {
        let mut solver = solver();
        let x = Var::from_index(0).positive();
        let z = Var::from_index(1).positive();
        solver.add_clause(&[x, z]);
        solver.add_clause(&[x, !z]);
        solver.sweep();
        assert_eq!(solver.value(x), 1);
        assert!(solver.stats.sweep_units > 0);
    }

    #[test]
    fn models_and_flips_refute_candidates() {
        let x = Lit::from_code(0);
        let y = Lit::from_code(2);
        let env = Environment { vars: vec![x, y], clauses: vec![vec![x, y]] };
        let mut model = vec![true, true];
        let mut backbone = vec![x, y];
        let mut classes = vec![vec![x, y]];
        let mut ticks = 0;
        let occurs = vec![vec![0], vec![], vec![0], vec![]];
        assert!(env.flip(0, &mut model, &occurs, &mut ticks));
        refine(&mut backbone, &mut classes, &model, &mut ticks);
        assert_eq!(backbone, vec![y]);
        assert!(classes.is_empty());
        assert!(!env.flip(1, &mut model, &occurs, &mut ticks));
    }

    #[test]
    fn incremental_search_proof_checks() {
        let x = Lit::from_code(0);
        let a = Lit::from_code(2);
        let b = Lit::from_code(4);
        let clauses = vec![vec![x, a, b], vec![x, a, !b], vec![x, !a, b], vec![x, !a, !b]];
        let env = Environment { vars: vec![x, a, b], clauses: clauses.clone() };
        let mut solver = solver();
        let output = Buffer::default();
        solver.set_proof(Box::new(output.clone()), ProofFormat::Text);
        let mut cnf = Cnf::with_vars(3);
        for clause in &clauses {
            cnf.add_clause(clause);
            solver.add_clause(clause);
        }
        let mut mini = env.new_mini(&mut solver);
        let answer = env.query(&mut solver, &mut mini, &[!x], 100_000);
        assert_eq!(answer.status, Status::Unsat);
        assert!(answer.lemma_count > 0, "query must require conflict learning");
        let mut temporary = Vec::new();
        let mut emitted = 0;
        env.export(&mut solver, &mini, &answer, &mut emitted, &mut temporary);
        let count = temporary.len();
        env.export(&mut solver, &mini, &answer, &mut emitted, &mut temporary);
        assert_eq!(temporary.len(), count, "the same lemma prefix must not be replayed");
        solver.sweep_consequence(&[x]);
        Environment::delete_temporary(&mut solver, &temporary);
        cnf.add_clause(&[!x]);
        solver.add_clause(&[!x]);
        solver.finish_proof().unwrap();
        let text = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();
        check_drup(&cnf, &text).unwrap();
    }
    #[test]
    fn environment_copies_a_whole_clause_past_the_variable_cap() {
        let mut solver = solver();
        solver.config.sweep_vars = 2;
        solver.config.sweep_clauses = 8;
        solver.ensure_vars(4);
        let x = Lit::from_code(0);
        let y = Lit::from_code(2);
        let z = Lit::from_code(4);
        let w = Lit::from_code(6);
        let clauses = vec![vec![x, y, z], vec![x, w], vec![!x, y]];
        let occurs = vec![vec![0, 1], vec![2], vec![0, 2], vec![], vec![0], vec![], vec![1], vec![]];
        let mut scratch = SweepScratch::new(4, clauses.len());
        let env = solver.sweep_environment(0, &clauses, &occurs, &mut scratch, u64::MAX);
        // Like Kissat, the first clause is admitted whole and then the
        // variable cap stops the expansion.
        assert_eq!(env.vars.len(), 3);
        assert_eq!(env.clauses, vec![vec![x, y, z]]);
    }

    #[test]
    fn environment_checks_the_clause_cap_between_expansions() {
        let mut solver = solver();
        solver.config.sweep_vars = 8;
        solver.config.sweep_clauses = 1;
        solver.ensure_vars(4);
        let x = Lit::from_code(0);
        let y = Lit::from_code(2);
        let z = Lit::from_code(4);
        let w = Lit::from_code(6);
        let clauses = vec![vec![x, y], vec![!x, w], vec![y, z]];
        let occurs = vec![vec![0], vec![1], vec![0, 2], vec![], vec![2], vec![], vec![1], vec![]];
        let mut scratch = SweepScratch::new(4, clauses.len());
        let env = solver.sweep_environment(0, &clauses, &occurs, &mut scratch, u64::MAX);
        // Both signs of the seed are copied, positive first, although the
        // first clause already reaches the cap; y is not expanded.
        assert_eq!(env.clauses.len(), 2);
        assert_eq!(env.vars.len(), 3);
        assert_eq!(env.clauses[0], vec![x, y]);
    }

    #[test]
    fn root_false_literals_are_left_out_of_the_environment() {
        let mut solver = solver();
        solver.config.sweep_vars = 2;
        let x = Lit::from_code(0);
        let y = Lit::from_code(2);
        let z = Lit::from_code(4);
        solver.add_clause(&[!z]);
        let clauses = vec![vec![x, z, y]];
        let occurs = vec![vec![0], vec![], vec![0], vec![], vec![0], vec![]];
        let mut scratch = SweepScratch::new(3, 1);
        let env = solver.sweep_environment(0, &clauses, &occurs, &mut scratch, u64::MAX);
        assert_eq!(env.vars.len(), 2);
        assert_eq!(env.clauses, vec![vec![Lit::from_code(0), Lit::from_code(2)]]);
    }

    #[test]
    fn wide_satisfied_clause_does_not_end_the_extraction() {
        let mut solver = solver();
        solver.config.sweep_clauses = 2;
        solver.ensure_vars(131);
        let x = Lit::from_code(0);
        let h = Lit::from_code(2);
        let r = Lit::from_code(4);
        solver.add_clause(&[r]);
        // 129 unassigned literals exceed the literal bound of 2 * 64 before
        // the scan reaches the true literal r.
        let mut wide = vec![x];
        wide.extend((3..131).map(|v| Lit::from_code(2 * v)));
        wide.push(r);
        let clauses = vec![wide, vec![x, h], vec![!x, h]];
        let occurs = signed_occurrences(&clauses, 131);
        let mut scratch = SweepScratch::new(131, clauses.len());
        let env = solver.sweep_environment(0, &clauses, &occurs, &mut scratch, u64::MAX);
        assert_eq!(env.clauses, vec![vec![x, h], vec![!x, h]]);
    }

    #[test]
    fn extraction_stops_at_the_round_allowance() {
        let mut solver = solver();
        solver.ensure_vars(3);
        let x = Lit::from_code(0);
        let h = Lit::from_code(2);
        let r = Lit::from_code(4);
        solver.add_clause(&[r]);
        let mut clauses = vec![vec![x, h], vec![!x, h]];
        clauses.extend(std::iter::repeat_n(vec![h, r], 100_000));
        let occurs = signed_occurrences(&clauses, 3);
        let mut scratch = SweepScratch::new(3, clauses.len());
        let before = solver.stats.sweep_ticks;
        let env = solver.sweep_environment(0, &clauses, &occurs, &mut scratch, 10_000);
        // Expanding h visits root-satisfied clauses only; the allowance is
        // polled every 4096 ticks.
        assert_eq!(env.clauses.len(), 2);
        let used = solver.stats.sweep_ticks - before;
        assert!(used <= 10_000 + 4096 + 2, "extraction ticks: {used}");
    }

    #[test]
    fn oversized_clause_has_bounded_extraction() {
        let mut solver = solver();
        let n = 20_000;
        let clause: Vec<_> = (0..n).map(|v| Lit::from_code(2 * v)).collect();
        let negated: Vec<_> = clause.iter().map(|&lit| !lit).collect();
        solver.add_clause(&clause);
        solver.add_clause(&negated);
        solver.sweep();
        // A seed copies the whole wide clause and stops at the variable cap;
        // the sweep budget bounds how many seeds do so.
        assert!(solver.stats.sweep_extraction_ticks < 6_000_000, "ticks: {}", solver.stats.sweep_extraction_ticks);
        assert!(solver.stats.sweep_environments > 0);
    }

    #[test]
    fn initial_sweep_uses_configured_effort_floor() {
        let mut solver = solver();
        solver.config.sweep_trace = true;
        solver.config.sweep_min_effort = 1;
        solver.add_clause(&[Lit::from_code(0), Lit::from_code(2)]);
        solver.sweep();
        assert_eq!(solver.stats.sweep_timeline[0].budget, 1);
    }

    fn signed_occurrences(clauses: &[Vec<Lit>], vars: usize) -> Vec<Vec<usize>> {
        let mut occurs = vec![Vec::new(); 2 * vars];
        for (id, clause) in clauses.iter().enumerate() {
            for lit in clause {
                occurs[lit.code()].push(id);
            }
        }
        occurs
    }

    #[test]
    fn caps_keep_doubling_up_to_their_maximum() {
        assert_eq!(sweep_cap(1, 6, 32768), 64);
        assert_eq!(sweep_cap(1, 40, 32768), 32768);
        assert_eq!(sweep_cap(256, 5, 8192), 8192);
        assert_eq!(sweep_cap(1024, 0, 32768), 1024);
        assert_eq!(sweep_cap(100_000, 0, 32768), 32768);
    }

    #[test]
    fn empty_cycle_grows_the_cap_until_a_seed_fits() {
        let mut solver = solver();
        solver.config.sweep_trace = true;
        solver.config.sweep_clauses = 1;
        let lits: Vec<_> = (0..5).map(|v| Lit::from_code(2 * v)).collect();
        let x = lits[0];
        for clause in [[x, lits[1]], [x, lits[2]], [!x, lits[3]], [!x, lits[4]]] {
            solver.add_clause(&clause);
        }
        solver.sweep();
        // Cap 1: x has two clauses of each sign and the leaves are pure.
        assert_eq!(solver.stats.sweep_timeline[0].candidates, 0);
        assert_eq!(solver.sweep_completed, 1);
        // An empty round has yield zero and bumps the delay.
        assert_eq!(solver.sweep_delay_remaining, 1);
        solver.sweep();
        assert_eq!(solver.stats.sweep_timeline.len(), 1);
        solver.sweep();
        // Cap 2: only x qualifies.
        assert_eq!(solver.stats.sweep_timeline[1].candidates, 1);
        assert_eq!(solver.stats.sweep_timeline[1].environments, 1);
    }

    #[test]
    fn seed_becomes_eligible_after_the_sixth_doubling() {
        let mut solver = solver();
        solver.config.sweep_trace = true;
        solver.config.sweep_clauses = 1;
        let x = Lit::from_code(0);
        for leaf in 1..=66 {
            let lit = Lit::from_code(2 * leaf);
            let seed = if leaf <= 33 { x } else { !x };
            solver.add_clause(&[seed, lit]);
        }
        for _ in 0..7 {
            solver.sweep_delay_remaining = 0;
            solver.sweep();
        }
        // 33 clauses of each sign fit only the cap of 64 = 2^6.
        let candidates: Vec<_> = solver.stats.sweep_timeline.iter().map(|round| round.candidates).collect();
        assert_eq!(candidates, vec![0, 0, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn rejected_wide_clauses_use_up_the_extraction_allowance() {
        let mut solver = solver();
        // Wider than the literal bound of 64 times the clause cap of 1024.
        let n = 70_000;
        let clause: Vec<_> = (0..n).map(|v| Lit::from_code(2 * v)).collect();
        let negated: Vec<_> = clause.iter().map(|&lit| !lit).collect();
        solver.add_clause(&clause);
        solver.add_clause(&negated);
        solver.sweep();
        assert_eq!(solver.stats.sweep_environments, 0);
        assert!(!solver.sweep_pending.is_empty(), "the extraction allowance must stop the round");
        // Unbounded, every seed would scan a whole clause: about n * n ticks.
        assert!(
            solver.stats.sweep_extraction_ticks < 3_000_000,
            "extraction ticks: {}",
            solver.stats.sweep_extraction_ticks
        );
    }

    #[test]
    fn extraction_does_not_spend_the_mini_budget() {
        let mut solver = solver();
        solver.config.sweep_random_phases = false;
        solver.config.sweep_min_effort = 20;
        let x = Lit::from_code(0);
        let h = Lit::from_code(2);
        solver.add_clause(&[x, h]);
        solver.add_clause(&[!x, h]);
        solver.sweep();
        // Extraction and setup together use up a budget of 20, so a shared
        // budget would stop before the first query.
        let spent = solver.stats.sweep_gather_ticks + solver.stats.sweep_setup_ticks;
        assert!(spent >= 20, "gather and setup ticks: {spent}");
        assert!(solver.stats.sweep_sat + solver.stats.sweep_unsat > 0);
    }

    #[test]
    fn dense_secondary_expansion_stops_at_the_hard_clause_bound() {
        let mut solver = solver();
        solver.config.sweep_vars = 64;
        solver.config.sweep_clauses = 4;
        let vars = 32usize;
        solver.ensure_vars(vars as u32);
        let x = Lit::from_code(0);
        let h = Lit::from_code(2);
        let mut clauses = vec![vec![x, h], vec![!x, h]];
        for v in 2..vars {
            clauses.push(vec![h, Lit::from_code((2 * v) as u32)]);
        }
        let occurs = signed_occurrences(&clauses, vars);
        let mut scratch = SweepScratch::new(vars, clauses.len());
        let env = solver.sweep_environment(0, &clauses, &occurs, &mut scratch, u64::MAX);
        // The seed's two clauses fit the cap of 4, so h is expanded; its 30
        // further clauses stop at four times the cap.
        assert_eq!(env.clauses.len(), 16);
    }

    #[test]
    fn wide_clause_flips_are_charged_to_the_round_budget() {
        let mut solver = solver();
        solver.config.sweep_min_effort = 20_000;
        // All-true first models make the flip pass quadratic when unbudgeted.
        solver.config.sweep_random_phases = false;
        let n = 2_000;
        let clause: Vec<_> = (0..n).map(|v| Lit::from_code(2 * v)).collect();
        let negated: Vec<_> = clause.iter().map(|&lit| !lit).collect();
        solver.add_clause(&clause);
        solver.add_clause(&negated);
        solver.sweep();
        assert!(solver.stats.sweep_flip_ticks > 0);
        // Unbounded, each environment's flip pass rescans the wide clause
        // after every flip, about n * n / 2 ticks.
        assert!(solver.stats.sweep_flip_ticks < 100_000, "flip ticks: {}", solver.stats.sweep_flip_ticks);
    }

    #[test]
    fn limited_query_is_unknown() {
        let mut solver = solver();
        solver.config.sweep_query_conflicts = 0;
        let x = Lit::from_code(0);
        let env = Environment { vars: vec![x], clauses: vec![vec![x]] };
        let mut mini = env.new_mini(&mut solver);
        let answer = env.query(&mut solver, &mut mini, &[], 100);
        assert_eq!(answer.status, Status::Unknown);
        assert_eq!(solver.stats.sweep_unknown, 1);
    }

    #[test]
    fn unknown_second_implication_does_not_establish_equivalence() {
        let mut solver = solver();
        solver.config.sweep_query_conflicts = 1;
        let x = Lit::from_code(0);
        let y = Lit::from_code(2);
        let a = Lit::from_code(4);
        let b = Lit::from_code(6);
        let clauses = vec![vec![x, !y], vec![!x, y, a, b], vec![!x, y, a, !b], vec![!x, y, !a, b], vec![!x, y, !a, !b]];
        solver.ensure_vars(4);
        for clause in &clauses {
            solver.add_clause(clause);
        }
        let env = Environment { vars: vec![x, y, a, b], clauses };
        let mut mini = env.new_mini(&mut solver);
        assert_eq!(env.query(&mut solver, &mut mini, &[!x, y], 1_000_000).status, Status::Unsat);
        assert_eq!(env.query(&mut solver, &mut mini, &[x, !y], 1_000_000).status, Status::Unknown);
        // With no query budget, the pass must not turn an inconclusive pair into a merge.
        solver.config.sweep_query_conflicts = 0;
        let mut index = solver.sweep_index(Solver::sweep_stopped).unwrap();
        solver.sweep_process(&env, &mut index, 0, 1_000_000);
        assert_eq!(solver.stats.sweep_equivalences, 0);
    }
}
