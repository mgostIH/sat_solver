//! Budgeted semantic SAT sweeping using an isolated CDCL solver.  See
//! Kissat 4.0.4 `sweep.c` and `kitten.c` for environment-based sweeping.

use super::{Lit, Solver};
use crate::stats::SweepRound;
use crate::{Config, ModePolicy, RestartPolicy};
use sat_types::Status;
use std::sync::atomic::Ordering;
use std::time::Instant;

struct Environment {
    /// Local variable -> positive global literal.
    vars: Vec<Lit>,
    /// Clauses in dense local literal numbering.
    clauses: Vec<Vec<Lit>>,
}

struct SweepScratch {
    ids: Vec<usize>,
    seen: Vec<u64>,
    epoch: u64,
    limit: u64,
}

impl SweepScratch {
    fn new(variables: usize, clauses: usize, limit: u64) -> Self {
        Self { ids: vec![usize::MAX; variables], seen: vec![0; clauses], epoch: 0, limit }
    }
}

struct Answer {
    status: Status,
    model: Vec<bool>,
    lemma_count: usize,
}

impl Environment {
    fn new_mini(&self, parent: &mut Solver) -> Solver {
        let config = Config {
            subsume: false,
            probe: false,
            substitute: false,
            sweep: false,
            vivify_int: 0,
            walk_enabled: false,
            rephase_int: 0,
            mode: ModePolicy::Focused,
            restart: RestartPolicy::Never,
            ..Config::default()
        };
        let mut mini = Solver::new(config);
        mini.ensure_vars(self.vars.len() as u32);
        mini.terminate = parent.terminate.clone();
        mini.deadline = parent.deadline;
        mini.conflict_limit = Some(parent.config.sweep_query_conflicts);
        if parent.proof.is_some() {
            mini.sweep_lemmas = Some(Vec::new());
        }
        let mut setup = self.vars.len() as u64;
        for clause in &self.clauses {
            setup = setup.saturating_add(clause.len() as u64 + 1);
            if !mini.add_clause(clause) {
                break;
            }
        }
        let work = setup.saturating_add(mini.stats.ticks);
        parent.stats.sweep_setup_ticks = parent.stats.sweep_setup_ticks.saturating_add(work);
        parent.stats.sweep_ticks = parent.stats.sweep_ticks.saturating_add(work);
        mini
    }

    fn query(&self, parent: &mut Solver, mini: &mut Solver, assumptions: &[Lit], remaining: u64) -> Answer {
        let before = mini.stats.ticks;
        mini.tick_limit = Some(before.saturating_add(remaining));
        let status = mini.solve_with_assumptions(assumptions);
        let work = mini.stats.ticks.saturating_sub(before).saturating_add(assumptions.len() as u64 + 1);
        parent.stats.sweep_mini_ticks = parent.stats.sweep_mini_ticks.saturating_add(work);
        parent.stats.sweep_ticks = parent.stats.sweep_ticks.saturating_add(work);
        match status {
            Status::Sat => parent.stats.sweep_sat += 1,
            Status::Unsat => parent.stats.sweep_unsat += 1,
            Status::Unknown => parent.stats.sweep_unknown += 1,
        }
        Answer {
            status,
            model: mini.model.take().unwrap_or_default(),
            lemma_count: mini.sweep_lemmas.as_ref().map_or(0, Vec::len),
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
        mini: &Solver,
        answer: &Answer,
        emitted: &mut usize,
        temporary: &mut Vec<Vec<Lit>>,
    ) {
        if let Some(proof) = &mut parent.proof {
            let lemmas = mini.sweep_lemmas.as_deref().unwrap_or_default();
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

    /// A flip supplies a new valid model only when every affected clause remains true.
    fn flip(&self, variable: usize, model: &mut [bool], ticks: &mut u64) -> bool {
        model[variable] = !model[variable];
        for clause in &self.clauses {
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

fn refine(backbone: &mut Vec<Lit>, classes: &mut Vec<Vec<Lit>>, model: &[bool]) {
    backbone.retain(|&lit| local_true(lit, model));
    let mut split = Vec::new();
    for class in classes.drain(..) {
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

impl Solver {
    fn sweep_stopped(&self) -> bool {
        self.terminate.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
            || self.deadline.is_some_and(|deadline| Instant::now() >= deadline)
    }

    fn sweep_remaining(&self, start: u64, budget: u64) -> u64 {
        budget.saturating_sub(self.stats.sweep_ticks.saturating_sub(start))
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
        self.add_clause(clause);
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

    fn sweep_environment(
        &mut self,
        seed: usize,
        clauses: &[Vec<Lit>],
        occurs: &[Vec<usize>],
        scratch: &mut SweepScratch,
    ) -> Environment {
        let growth = self.sweep_completed.min(5);
        let var_limit = self.config.sweep_vars.saturating_mul(1usize << growth).min(8192);
        let clause_limit = self.config.sweep_clauses.saturating_mul(1usize << growth).min(32768);
        let depth_limit = self.config.sweep_depth.saturating_add(self.sweep_completed as usize).min(3);
        scratch.epoch += 1;
        let mut vars = vec![Lit::from_code((seed * 2) as u32)];
        let mut depth = vec![0usize];
        scratch.ids[seed] = 0;
        let mut local_clauses = Vec::new();
        let mut head = 0;
        'expand: while head < vars.len() && local_clauses.len() < clause_limit {
            let global = vars[head].var().index();
            let level = depth[head];
            head += 1;
            if level >= depth_limit {
                continue;
            }
            for &id in &occurs[global] {
                if local_clauses.len() >= clause_limit || self.stats.sweep_ticks >= scratch.limit {
                    break 'expand;
                }
                self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(1);
                if self.stats.sweep_ticks.is_multiple_of(4096) && self.sweep_stopped() {
                    break 'expand;
                }
                if scratch.seen[id] == scratch.epoch {
                    continue;
                }
                scratch.seen[id] = scratch.epoch;
                let clause = &clauses[id];
                let mut satisfied = false;
                for &lit in clause {
                    self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(1);
                    if self.stats.sweep_ticks.is_multiple_of(4096)
                        && (self.stats.sweep_ticks >= scratch.limit || self.sweep_stopped())
                    {
                        break 'expand;
                    }
                    if self.value(lit) > 0 {
                        satisfied = true;
                        break;
                    }
                }
                if satisfied {
                    continue;
                }
                let active = clause.iter().copied().filter(|&lit| self.value(lit) == 0);
                let active_len = active.clone().count();
                let new = active.clone().filter(|lit| scratch.ids[lit.var().index()] == usize::MAX).count();
                if vars.len().saturating_add(new) > var_limit || local_clauses.len() >= clause_limit {
                    continue;
                }
                let mut local = Vec::with_capacity(active_len);
                for lit in active {
                    let v = lit.var().index();
                    if scratch.ids[v] == usize::MAX {
                        scratch.ids[v] = vars.len();
                        vars.push(Lit::from_code((2 * v) as u32));
                        depth.push(level + 1);
                    }
                    local.push(Lit::from_code((2 * scratch.ids[v] + usize::from(lit.is_negative())) as u32));
                }
                local_clauses.push(local);
            }
        }
        for lit in &vars {
            scratch.ids[lit.var().index()] = usize::MAX;
        }
        Environment { vars, clauses: local_clauses }
    }

    fn sweep_process(&mut self, env: &Environment, start: u64, budget: u64) {
        let mut temporary = Vec::new();
        self.sweep_process_inner(env, start, budget, &mut temporary);
        Environment::delete_temporary(self, &temporary);
    }

    fn sweep_process_inner(&mut self, env: &Environment, start: u64, budget: u64, temporary: &mut Vec<Vec<Lit>>) {
        let mut emitted = 0;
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
        for v in 0..model.len() {
            if self.sweep_remaining(start, budget) == 0 || self.sweep_stopped() {
                break;
            }
            if env.flip(v, &mut model, &mut self.stats.sweep_ticks) {
                self.stats.sweep_flips += 1;
                refine(&mut backbone, &mut classes, &model);
            }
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
                Status::Sat => refine(&mut backbone, &mut classes, &answer.model),
                Status::Unknown => {}
            }
        }
        while let Some(mut class) = classes.pop() {
            while class.len() > 1 {
                let lit = class.pop().unwrap();
                let repr = class[0];
                let remaining = self.sweep_remaining(start, budget);
                if remaining == 0 || self.sweep_stopped() || !self.ok {
                    return;
                }
                let first = env.query(self, &mut mini, &[!lit, repr], remaining);
                if first.status == Status::Sat {
                    class.push(lit);
                    classes.push(class);
                    refine(&mut backbone, &mut classes, &first.model);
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
                    refine(&mut backbone, &mut classes, &second.model);
                    break;
                }
                if second.status != Status::Unsat {
                    continue;
                }
                let a = env.global(lit);
                let b = env.global(repr);
                if !self.sweep_binary_known(a, !b) {
                    env.export(self, &mini, &first, &mut emitted, temporary);
                    self.sweep_consequence(&[a, !b]);
                }
                if !self.sweep_binary_known(!a, b) {
                    env.export(self, &mini, &second, &mut emitted, temporary);
                    self.sweep_consequence(&[!a, b]);
                }
                self.stats.sweep_equivalences += 1;
            }
        }
    }

    pub(super) fn sweep(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        debug_assert_eq!(self.qhead, self.trail.len());
        self.next_sweep = self.stats.conflicts.saturating_add(self.sweep_interval);
        if self.sweep_stopped() {
            return;
        }
        let now = Instant::now();
        let main_ticks = self.stats.ticks;
        let start = self.stats.sweep_ticks;
        let previous_equivalences = self.stats.sweep_equivalences;
        let previous_sat = self.stats.sweep_sat;
        let previous_unsat = self.stats.sweep_unsat;
        let previous_unknown = self.stats.sweep_unknown;
        let previous_environments = self.stats.sweep_environments;
        let mut visited = 0usize;
        let mut skipped_assigned = 0usize;
        let search = self.search_ticks();
        let setup = (self.db.arena_words() as u64).saturating_add(self.num_vars() as u64);
        let mut budget = self.config.sweep_min_effort.max(
            search.saturating_sub(self.last_sweep_search_ticks).saturating_mul(self.config.sweep_effort_permille)
                / 1000,
        );
        if self.stats.sweep_rounds == 0 {
            let literals = self.db.irredundant_literals() as u64;
            budget = budget.max(literals.saturating_mul(100));
        }
        if budget < setup.saturating_mul(2) {
            return;
        }
        if self.stats.sweep_rounds == 0 {
            self.stats.sweep_first_conflict = self.stats.conflicts;
        }
        self.last_sweep_search_ticks = search;
        self.stats.sweep_rounds += 1;
        self.sweep_log_root_units();
        let mut clauses = Vec::new();
        let mut occurs = vec![Vec::new(); self.num_vars() as usize];
        'index: for cref in self.db.refs() {
            self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(1);
            if self.stats.sweep_ticks.is_multiple_of(4096)
                && (self.sweep_remaining(start, budget) == 0 || self.sweep_stopped())
            {
                break 'index;
            }
            if self.db.is_deleted(cref) || (self.db.is_learnt(cref) && self.db.len(cref) != 2) {
                continue;
            }
            let mut copy = Vec::new();
            for &lit in self.db.lits(cref) {
                self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(1);
                if self.stats.sweep_ticks.is_multiple_of(4096)
                    && (self.sweep_remaining(start, budget) == 0 || self.sweep_stopped())
                {
                    break 'index;
                }
                if self.vals[lit.code()] > 0 {
                    continue 'index;
                }
                if self.vals[lit.code()] == 0 {
                    copy.push(lit);
                }
            }
            let id = clauses.len();
            for lit in &copy {
                occurs[lit.var().index()].push(id);
            }
            clauses.push(copy);
        }
        if self.stats.sweep_rounds > 1 {
            // Kissat 4.0.4 kimits.c: N log10(N+9), scaled by the current
            // irredundant-plus-binary clause count.
            let count = self.stats.sweep_rounds as f64;
            let nlogn = count * (count + 9.0).log10();
            let factor = ((clauses.len() as f64 + 2.0).log10() - 5.0).powi(2) * 4.5 + 25.0;
            self.sweep_interval = (self.config.sweep_int as f64 * nlogn * factor) as u64;
            self.next_sweep = self.stats.conflicts.saturating_add(self.sweep_interval);
        }
        self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(self.num_vars() as u64);
        let mut candidates: Vec<_> = (0..occurs.len())
            .filter(|&v| {
                !occurs[v].is_empty() && self.vals[2 * v] == 0 && self.representatives[2 * v].var().index() == v
            })
            .collect();
        candidates.sort_unstable_by_key(|&v| (occurs[v].len(), v));
        if !candidates.is_empty() {
            let mut scratch = SweepScratch::new(occurs.len(), clauses.len(), start.saturating_add(budget));
            let begin = self.sweep_cursor % candidates.len();
            visited = 0;
            while visited < candidates.len()
                && self.sweep_remaining(start, budget) > 0
                && !self.sweep_stopped()
                && self.ok
            {
                let v = candidates[(begin + visited) % candidates.len()];
                visited += 1;
                if self.vals[2 * v] != 0 {
                    skipped_assigned += 1;
                    continue;
                }
                self.sweep_log_root_units();
                let env = self.sweep_environment(v, &clauses, &occurs, &mut scratch);
                self.stats.sweep_environments += 1;
                self.stats.sweep_environment_vars += env.vars.len() as u64;
                self.stats.sweep_environment_clauses += env.clauses.len() as u64;
                self.sweep_process(&env, start, budget);
            }
            self.sweep_cursor = (begin + visited) % candidates.len();
            if visited == candidates.len() {
                self.sweep_completed = self.sweep_completed.saturating_add(1);
            }
        }
        self.stats.sweep_ticks = self.stats.sweep_ticks.saturating_add(self.stats.ticks.saturating_sub(main_ticks));
        // Sweep work is tracked separately, like subsumption, so it does not
        // fund later search or inprocessing budgets.
        self.stats.ticks = main_ticks;
        self.stats.sweep_seconds += now.elapsed().as_secs_f64();
        if self.ok && self.stats.sweep_equivalences > previous_equivalences {
            let previous = self.stats.substituted_vars;
            self.substitute();
            self.stats.sweep_substituted_vars += self.stats.substituted_vars - previous;
        }
        if self.config.sweep_trace {
            self.stats.sweep_timeline.push(SweepRound {
                conflicts: self.stats.conflicts,
                substituted_vars: self.stats.sweep_substituted_vars,
                units: self.stats.sweep_units,
                budget,
                ticks: self.stats.sweep_ticks.saturating_sub(start),
                candidates: candidates.len(),
                visited,
                environments: self.stats.sweep_environments - previous_environments,
                skipped_assigned,
                sat: self.stats.sweep_sat - previous_sat,
                unsat: self.stats.sweep_unsat - previous_unsat,
                unknown: self.stats.sweep_unknown - previous_unknown,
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
    use std::sync::{Arc, Mutex};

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
        Solver::new(Config { sweep: true, sweep_min_effort: 1_000_000, subsume: false, ..Config::default() })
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
        assert!(env.flip(0, &mut model, &mut ticks));
        refine(&mut backbone, &mut classes, &model);
        assert_eq!(backbone, vec![y]);
        assert!(classes.is_empty());
        assert!(!env.flip(1, &mut model, &mut ticks));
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
    fn environment_respects_variable_and_clause_caps() {
        let mut solver = solver();
        solver.config.sweep_vars = 2;
        solver.config.sweep_clauses = 1;
        solver.ensure_vars(4);
        let x = Lit::from_code(0);
        let y = Lit::from_code(2);
        let z = Lit::from_code(4);
        let w = Lit::from_code(6);
        let clauses = vec![vec![x, y, z], vec![x, w], vec![x, y]];
        let occurs = vec![vec![0, 1, 2], vec![0, 2], vec![0], vec![1]];
        let mut scratch = SweepScratch::new(4, clauses.len(), u64::MAX);
        let env = solver.sweep_environment(0, &clauses, &occurs, &mut scratch);
        assert_eq!(env.vars.len(), 2);
        assert_eq!(env.clauses.len(), 1);
        assert_eq!(env.clauses[0].len(), 2);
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
        let before = solver.representatives.clone();
        solver.sweep_process(&env, 0, 1_000_000);
        assert!(solver.stats.sweep_unsat > 0);
        assert!(solver.stats.sweep_unknown > 0);
        assert_eq!(solver.representatives, before);
        assert_eq!(solver.stats.sweep_equivalences, 0);
    }
}
