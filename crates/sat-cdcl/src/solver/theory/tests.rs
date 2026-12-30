use super::*;
use crate::{ModePolicy, RestartPolicy};
use sat_testkit::Rng;
use std::sync::atomic::Ordering;

fn l(i: i32) -> Lit {
    Lit::from_dimacs(i).unwrap()
}

fn lits(xs: &[i32]) -> Vec<Lit> {
    xs.iter().copied().map(l).collect()
}

fn registry(n: i32) -> AtomRegistry {
    AtomRegistry::new((1..=n).map(l)).unwrap()
}

fn restart_config() -> Config {
    Config { mode: ModePolicy::Focused, restart: RestartPolicy::Luby { unit: 1 }, reduce_base: 1, ..Config::baseline() }
}

/// The hidden theory is a set of small clauses, independent of CDCL's
/// watches. The trail is the only mutable assignment state in this mock.
#[derive(Default)]
struct Hidden {
    rules: Vec<Vec<Lit>>,
    trail: Vec<Lit>,
    levels: Vec<usize>,
    prefixes: Vec<(Vec<Lit>, Vec<usize>)>,
    rollbacks: Vec<(usize, usize)>,
    final_calls: usize,
    delay: usize,
    final_only: bool,
    scripted: Option<Propagation>,
    proposal: Option<RootExpansion>,
    expanded_at: Option<(u32, usize, usize)>,
    registry_sizes: Vec<usize>,
    final_reply: Option<FinalCheck>,
    stop_on_final: Option<Arc<AtomicBool>>,
    stop_on_backtrack: Option<Arc<AtomicBool>>,
    spend_all: bool,
    force_opposite: bool,
}

impl ExternalTheory for Hidden {
    fn observe(&mut self, registry: &AtomRegistry, trail: &[Lit], levels: &[usize], budget: &mut TheoryBudget) {
        self.registry_sizes.push(registry.atoms().len());
        if !budget.charge((trail.len() + levels.len()) as u64) {
            return;
        }
        for &lit in trail {
            assert!(!self.trail.contains(&lit) && !self.trail.contains(&!lit), "stale assignment after rollback");
            self.trail.push(lit);
        }
        self.levels.extend_from_slice(levels);
        assert!(self.levels.is_sorted() && self.levels.last().is_none_or(|&b| b <= self.trail.len()));
        self.prefixes.push((self.trail.clone(), self.levels.clone()));
    }

    fn backtrack(&mut self, retained: usize, levels: usize) {
        assert!(retained <= self.trail.len() && levels <= self.levels.len());
        if levels < self.levels.len() && (retained, levels) != (0, 0) {
            assert_eq!(self.levels[levels], retained);
        }
        self.trail.truncate(retained);
        self.levels.truncate(levels);
        self.rollbacks.push((retained, levels));
        if let Some(flag) = self.stop_on_backtrack.take() {
            flag.store(true, Ordering::Relaxed);
        }
    }

    fn propagate(&mut self, budget: &mut TheoryBudget) -> Propagation {
        if self.levels.len() < self.delay || self.final_only {
            return Propagation::None;
        }
        if let Some(script) = self.scripted.take() {
            return script;
        }
        for (i, rule) in self.rules.iter().enumerate() {
            if !budget.charge(1 + rule.len() as u64) {
                return Propagation::Exhausted;
            }
            if rule.iter().any(|a| self.trail.contains(a)) {
                continue;
            }
            let mut missing = rule.iter().copied().filter(|&a| !self.trail.contains(&!a));
            let mut q = missing.next();
            if missing.next().is_some() {
                continue;
            }
            if q.is_none() && self.force_opposite {
                q = rule.last().copied();
            }
            let antecedents = rule.iter().copied().filter(|&a| Some(a) != q).map(|a| !a).collect();
            let lemma_id = i as u64;
            return if let Some(conclusion) = q {
                Propagation::Implication { antecedents, conclusion, lemma_id }
            } else {
                Propagation::Conflict { antecedents, lemma_id }
            };
        }
        Propagation::None
    }

    fn final_check(&mut self, candidate: &[bool], budget: &mut TheoryBudget) -> FinalCheck {
        self.final_calls += 1;
        if let Some(flag) = self.stop_on_final.take() {
            flag.store(true, Ordering::Relaxed);
        }
        assert_eq!(candidate.len(), self.trail.len());
        assert!(self.trail.iter().all(|l| candidate[l.var().index()] != l.is_negative()));
        if self.spend_all {
            assert!(!budget.charge(budget.remaining() + 1));
            assert!(!budget.charge(0));
            return FinalCheck::Consistent;
        }
        if let Some(reply) = self.final_reply.take() {
            return reply;
        }
        for (i, clause) in self.rules.iter().enumerate() {
            if !budget.charge(1 + clause.len() as u64) {
                return FinalCheck::Incomplete;
            }
            if clause.iter().all(|l| candidate[l.var().index()] == l.is_negative()) {
                return FinalCheck::Lemmas(vec![TheoryLemma { lemma_id: i as u64, clause: clause.clone() }]);
            }
        }
        FinalCheck::Consistent
    }

    fn expand_root(&mut self, next_var: u32, _: &mut TheoryBudget) -> Option<RootExpansion> {
        self.expanded_at = Some((next_var, self.trail.len(), self.levels.len()));
        self.proposal.take()
    }
}

#[test]
fn signed_registry_is_frozen_even_with_aggressive_preprocessing() {
    assert_eq!(AtomRegistry::new(lits(&[1, 1])).unwrap_err(), l(1));
    assert!(AtomRegistry::new(lits(&[1, -1])).is_err());
    let r = AtomRegistry::new(lits(&[-4, 1, -2])).unwrap();
    assert_eq!(r.atoms(), lits(&[1, -2, -4]));
    assert_eq!(r.lookup(l(-2)), Some((1, true)));
    assert_eq!(r.lookup(l(2)), Some((1, false)));
    assert_eq!(r.lookup(l(3)), None);
    let config = Config { sweep: true, ..Config::default() };
    let mut session = TheorySession::new(config, r, Hidden::default());
    for c in [&[1, -2][..], &[-1, 2], &[3, -4], &[5, 6]] {
        session.add_clause(&lits(c));
    }
    for x in [1, -1] {
        assert_eq!(session.solve_with_assumptions(&[l(x)], 10000), Status::Sat);
        let s = session.solver();
        assert_eq!(s.model_value(l(2)), Some(x > 0));
        assert!(s.external_to_internal.is_none());
        assert!(s.eliminated.iter().all(|&b| !b));
        assert!(s.representatives.iter().enumerate().all(|(i, lit)| lit.code() == i));
        assert_eq!(
            (s.stats.eliminate_rounds, s.stats.substitute_rounds, s.stats.congruence_rounds, s.stats.sweep_rounds),
            (0, 0, 0, 0)
        );
    }
    assert_eq!(session.theory().final_calls, 2);
    assert!(session.theory().trail.is_empty());
}

#[test]
fn observes_roots_nonatoms_assumptions_and_empty_levels_then_releases() {
    let mut session = TheorySession::new(Config::default(), registry(2), Hidden::default());
    session.add_clause(&[l(3)]);
    session.add_clause(&lits(&[-1, 2]));
    assert_eq!(session.solve_with_assumptions(&lits(&[3, 1, 2, 1, 1]), 10000), Status::Sat);
    let t = session.theory();
    assert_eq!(t.prefixes.first().unwrap(), &(lits(&[3]), vec![]));
    assert_eq!(t.prefixes.last().unwrap(), &(lits(&[3, 1, 2]), vec![1, 1, 3, 3, 3]));
    assert_eq!(t.rollbacks, [(0, 0)]);
    assert_eq!(session.solve_with_assumptions(&lits(&[-1, -2]), 10000), Status::Sat);
    assert_eq!(session.theory().prefixes.last().unwrap(), &(lits(&[3, -1, -2]), vec![1, 2]));
}

#[test]
fn root_boolean_conflict_precedes_observation_even_without_budget() {
    // One propagation and two watches prove the conflict at exactly three ticks.
    for ticks in [3, 1000] {
        let mut session = TheorySession::new(Config::default(), registry(2), Hidden::default());
        session.add_clause(&lits(&[-1, 2]));
        session.add_clause(&lits(&[-1, -2]));
        // Queue the root unit just as a root expansion would, leaving BCP to search.
        assert!(session.solver.insert_clause(&[l(1)]));
        assert_eq!(session.solve(1), Status::Unknown); // Not yet proved; the unit must survive.
        assert_eq!(session.solve(ticks), Status::Unsat);
        assert!(session.theory().prefixes.is_empty());
        assert_eq!(session.theory().final_calls, 0);
    }
}

#[test]
fn delayed_conflict_backjumps_from_its_highest_level_and_restarts() {
    for force_opposite in [false, true] {
        let t = Hidden { rules: vec![lits(&[-1, -2])], delay: 4, force_opposite, ..Hidden::default() };
        let mut session = TheorySession::new(restart_config(), registry(4), t);
        assert_eq!(session.solve_with_assumptions(&lits(&[1, 2, 3, 4]), 10000), Status::Unsat);
        let mut failed = session.solver().failed_assumptions().to_vec();
        failed.sort_unstable();
        assert_eq!(failed, lits(&[1, 2]));
        assert!(session.theory().rollbacks.contains(&(1, 1)));
        if !force_opposite {
            assert!(session.theory().rollbacks.contains(&(2, 2)));
            assert_eq!(session.solver().stats().conflicts, 1);
            assert_eq!(session.solver().stats().restarts, 1);
        }
        assert_eq!(session.installed().len(), 1);
        assert_eq!(session.solve_with_assumptions(&lits(&[1, -2, 3, 4]), 10000), Status::Sat);
    }
}

#[test]
fn implication_watches_highest_antecedent_and_survives_reduction_and_compaction() {
    let mut session = TheorySession::new(restart_config(), registry(5), Hidden::default());
    let s = &mut session.solver;
    s.set_tick_limit(Some(10000));
    let garbage = s.db.alloc(&lits(&[1, 2, 3]), false, 0);
    s.attach(garbage);
    let mut driver = Driver {
        registry: &mut session.registry,
        theory: &mut session.theory,
        installed: &mut session.installed,
        observed: 0,
        levels: 0,
        refresh: true,
        started: false,
    };
    for i in [3, 1, 5] {
        s.new_decision_level();
        s.assign(l(i), ClauseRef::NONE);
        assert!(s.propagate().is_none());
        assert!(matches!(driver.step(s, None), Ok(Step::Ready)));
    }
    assert!(matches!(driver.explain(s, lits(&[1, 3, 3]), Some(l(4)), 92), Ok(Step::Changed)));
    assert_eq!(s.trail, lits(&[3, 1, 4]));
    assert_eq!(s.level[3], 2);
    assert_eq!(s.db.lits(s.reason[3]), lits(&[4, -1, -3]));
    assert!(s.propagate().is_none());
    assert!(matches!(driver.step(s, None), Ok(Step::Ready)));
    let original = s.reason[3];
    s.delete_clause(garbage);
    s.reduce_db();
    assert_eq!(s.stats.garbage_collections, 1);
    assert_ne!(original, s.reason[3]);
    assert_eq!(s.db.lits(s.reason[3]), lits(&[4, -1, -3]));
    assert_eq!(driver.installed[0].lemma_id, 92);
    driver.relevel(s, 1);
    assert!(s.reason[3].is_none());
    assert!(driver.explain(s, lits(&[1, 3]), Some(l(5)), 93).is_err(), "expired antecedent");
    assert_eq!(driver.installed.len(), 1);
    s.new_decision_level();
    s.assign(l(1), ClauseRef::NONE);
    assert!(s.propagate().is_none());
    assert_eq!(s.value(l(4)), 1, "relocated clause propagates after backtracking");
}

#[test]
fn unit_conflict_and_final_lemmas_are_permanent_not_assumption_units() {
    for final_only in [true, false] {
        let t = Hidden { rules: vec![lits(&[-2])], delay: 2, final_only, ..Hidden::default() };
        let mut session = TheorySession::new(restart_config(), registry(2), t);
        assert_eq!(session.solve_with_assumptions(&lits(&[2, 1]), 10000), Status::Unsat);
        assert_eq!(session.solver().failed_assumptions(), [l(2)]);
        assert_eq!(session.installed()[0].clause, [l(-2)]);
        assert_eq!(session.solve_with_assumptions(&[l(-1)], 10000), Status::Sat);
        assert_eq!(session.solver().model_value(l(-2)), Some(true));
    }
    let mut unsat =
        TheorySession::new(Config::default(), registry(0), Hidden { rules: vec![vec![]], ..Hidden::default() });
    assert_eq!(unsat.solve(100), Status::Unsat);
    assert!(unsat.solver().failed_assumptions().is_empty());
    assert_eq!(unsat.solve(100), Status::Unsat);
}

fn expanding(proposal: RootExpansion) -> TheorySession<Hidden> {
    let mut session = TheorySession::new(
        Config::default(),
        registry(3),
        Hidden {
            delay: 2,
            proposal: Some(proposal),
            scripted: Some(Propagation::NeedRootExpansion),
            ..Hidden::default()
        },
    );
    session.add_clause(&[l(3)]);
    session
}

#[test]
fn fresh_atoms_only_appear_after_a_root_restart_and_definitions_are_live() {
    let mut session = expanding(RootExpansion {
        new_vars: 2,
        atoms: lits(&[-5]),
        definitions: vec![
            TheoryLemma { lemma_id: 21, clause: lits(&[4]) },
            TheoryLemma { lemma_id: 22, clause: lits(&[-4, -1, -5]) },
        ],
    });
    assert_eq!(session.solve_with_assumptions(&lits(&[1, 2]), 10000), Status::Sat);
    assert_eq!(session.theory().expanded_at, Some((3, 1, 0)));
    assert_eq!(session.theory().registry_sizes.last(), Some(&4));
    assert_eq!(session.registry().atoms(), lits(&[1, 2, 3, -5]));
    assert_eq!(session.registry().lookup(l(4)), None);
    assert_eq!(session.solver().model_value(l(-5)), Some(true));
    assert_eq!(session.solve_with_assumptions(&lits(&[5, 1]), 10000), Status::Unsat);
    assert_eq!(session.solve_with_assumptions(&lits(&[5, -1]), 10000), Status::Sat);
}

#[test]
fn bad_or_unaffordable_expansions_cannot_partially_commit() {
    for (count, atoms, end) in
        [(1, vec![1], 4), (1, vec![4, -4], 4), (1, vec![4], 5), (u32::MAX, vec![4], 4), (10001, vec![4], 4)]
    {
        let mut session = expanding(RootExpansion {
            new_vars: count,
            atoms: lits(&atoms),
            definitions: vec![
                TheoryLemma { lemma_id: 1, clause: lits(&[-3]) },
                TheoryLemma { lemma_id: 2, clause: vec![l(end)] },
            ],
        });
        assert_eq!(session.solve_with_assumptions(&lits(&[1, 2]), 10000), Status::Unknown);
        assert_eq!(session.registry().atoms(), lits(&[1, 2, 3]));
        assert_eq!(session.solver().num_vars(), 3);
        assert!(session.installed().is_empty());
        assert_eq!(session.solve(10000), Status::Sat);
    }
}

#[test]
fn invalid_explanations_exhaustion_and_incomplete_final_check_fail_closed() {
    for p in [
        Propagation::Exhausted,
        Propagation::NeedRootExpansion,
        Propagation::Conflict { antecedents: lits(&[2]), lemma_id: 0 },
        Propagation::Conflict { antecedents: lits(&[3]), lemma_id: 0 },
        Propagation::Implication { antecedents: lits(&[1]), conclusion: l(3), lemma_id: 0 },
        Propagation::Implication { antecedents: lits(&[-1]), conclusion: l(2), lemma_id: 0 },
        Propagation::Implication { antecedents: lits(&[1]), conclusion: l(1), lemma_id: 0 },
        Propagation::Implication { antecedents: vec![l(1); 1000], conclusion: l(2), lemma_id: 0 },
    ] {
        let t = Hidden { scripted: Some(p), ..Hidden::default() };
        let mut session = TheorySession::new(Config::default(), registry(2), t);
        session.add_clause(&[l(1)]);
        session.add_clause(&[l(3)]);
        assert_eq!(session.solve(1000), Status::Unknown);
        assert!(session.solver().model().is_none() && session.installed().is_empty());
        assert!(session.theory().trail.is_empty());
        assert_eq!(session.solve(1000), Status::Sat);
    }
    for reply in [
        FinalCheck::Incomplete,
        FinalCheck::Lemmas(vec![]),
        FinalCheck::Lemmas(vec![TheoryLemma { lemma_id: 1, clause: lits(&[1]) }]),
        FinalCheck::Lemmas(vec![TheoryLemma { lemma_id: 1, clause: lits(&[2]) }]),
    ] {
        let t = Hidden { final_reply: Some(reply), ..Hidden::default() };
        let mut session = TheorySession::new(Config::default(), registry(1), t);
        session.add_clause(&[l(1)]);
        assert_eq!(session.solve(1000), Status::Unknown);
        assert!(session.solver().model().is_none() && session.installed().is_empty());
        assert_eq!(session.solve(1000), Status::Sat);
    }
}

#[test]
fn cancellation_during_consistent_final_check_discards_the_candidate() {
    let stop = Arc::new(AtomicBool::new(false));
    let theory = Hidden { stop_on_final: Some(stop.clone()), ..Hidden::default() };
    let mut session = TheorySession::new(Config::default(), registry(1), theory);
    session.set_terminate_flag(stop.clone());
    assert_eq!(session.solve(1000), Status::Unknown);
    assert_eq!(session.theory().final_calls, 1);
    assert!(session.solver().model().is_none() && session.theory().trail.is_empty());
    stop.store(false, Ordering::Relaxed);
    assert_eq!(session.solve(1000), Status::Sat);
}

#[test]
fn cancellation_during_final_lemmas_skips_installation() {
    let stop = Arc::new(AtomicBool::new(false));
    let theory = Hidden {
        stop_on_final: Some(stop.clone()),
        final_reply: Some(FinalCheck::Lemmas(vec![TheoryLemma { lemma_id: 7, clause: vec![] }])),
        ..Hidden::default()
    };
    let mut session = TheorySession::new(Config::default(), registry(1), theory);
    session.set_terminate_flag(stop);
    assert_eq!(session.solve(1000), Status::Unknown);
    assert_eq!(session.theory().final_calls, 1);
    assert!(session.installed().is_empty());
    assert!(session.solver().ok);
}

#[test]
fn cancellation_during_final_lemma_rollback_skips_installation() {
    let stop = Arc::new(AtomicBool::new(false));
    let theory = Hidden {
        stop_on_backtrack: Some(stop.clone()),
        final_reply: Some(FinalCheck::Lemmas(vec![TheoryLemma { lemma_id: 8, clause: vec![] }])),
        ..Hidden::default()
    };
    let mut session = TheorySession::new(Config::default(), registry(1), theory);
    session.set_terminate_flag(stop);
    assert_eq!(session.solve_with_assumptions(&[l(1)], 1000), Status::Unknown);
    assert_eq!(session.theory().final_calls, 1);
    assert!(session.installed().is_empty());
    assert!(session.solver().ok);
}

#[test]
fn tiny_online_budget_stops_inside_binary_fanout_and_releases_the_assumption() {
    let mut session = TheorySession::new(Config::default(), registry(1), Hidden::default());
    for x in 2..=513 {
        session.add_clause(&[l(-1), l(x)]);
    }
    let before = session.solver().stats().work_ticks();
    assert_eq!(session.solve_with_assumptions(&[l(1)], 10), Status::Unknown);
    let s = session.solver();
    assert_eq!(s.stats().work_ticks() - before, 10);
    assert_eq!(s.stats().propagations, 1);
    assert!(s.trail.is_empty() && s.qhead == 0 && session.theory().trail.is_empty());
    assert_eq!(session.solve_with_assumptions(&[l(-1), l(-513)], 100000), Status::Sat);
    assert_eq!(session.solve_with_assumptions(&[l(1)], 100000), Status::Sat);
    assert!((2..=513).all(|x| session.solver().model_value(l(x)) == Some(true)));
}

#[test]
fn interrupted_root_scan_preserves_moved_pending_and_retained_watches() {
    for ticks in 1..=32 {
        let config = Config { retain_satisfied_watch: ticks % 2 == 0, ..Config::default() };
        let mut session = TheorySession::new(config, registry(1), Hidden::default());
        for x in 2..18 {
            if x % 2 == 0 {
                session.add_clause(&[l(-1), l(x), l(18)]);
            } else {
                session.add_clause(&[l(-1), l(x)]);
            }
        }
        assert!(session.solver.insert_clause(&[l(1)]));
        let before = session.solver().stats().work_ticks();
        assert_eq!(session.solve(ticks), Status::Unknown);
        let s = session.solver();
        assert!(s.stats().work_ticks() - before <= ticks);
        assert_eq!(s.qhead, 0);
        assert_eq!(s.watches.iter().map(Vec::len).sum::<usize>(), 32);
        for c in s.db.refs() {
            for lit in &s.db.lits(c)[..2] {
                assert_eq!(s.watches[lit.code()].iter().filter(|w| w.cref() == c).count(), 1);
            }
        }
        assert_eq!(session.solve_with_assumptions(&[l(-18)], 10000), Status::Sat);
        assert!((1..18).all(|x| session.solver().model_value(l(x)) == Some(true)));
    }
}

#[test]
fn budgets_charge_observation_callbacks_installation_and_final_check() {
    let mut session =
        TheorySession::new(Config::default(), registry(2), Hidden { spend_all: true, ..Hidden::default() });
    let stop = Arc::new(AtomicBool::new(true));
    session.set_terminate_flag(stop.clone());
    assert_eq!(session.solve(1000), Status::Unknown);
    stop.store(false, Ordering::Relaxed);
    assert_eq!(session.solve(0), Status::Unknown);
    assert!(session.theory().prefixes.is_empty());
    let spent = session.solver().stats().work_ticks();
    assert_eq!(session.solve(1000), Status::Unknown);
    assert_eq!(session.solver().stats().work_ticks() - spent, 1000);
    assert_eq!(session.theory().final_calls, 1);
    assert!(session.solver().model().is_none());
    for budget in 0..100 {
        let t = Hidden { rules: vec![lits(&[-1, 2])], ..Hidden::default() };
        let mut session = TheorySession::new(Config::default(), registry(2), t);
        let result = session.solve_with_assumptions(&[l(1)], budget);
        if result == Status::Unknown {
            assert!(session.solver().model().is_none());
            assert_eq!(session.solve_with_assumptions(&[l(1)], 1000), Status::Sat);
        } else {
            assert_eq!(result, Status::Sat);
        }
        assert_eq!(session.solver().model_value(l(2)), Some(true));
        assert!(session.theory().trail.is_empty() && session.theory().levels.is_empty());
    }
}

fn oracle(clauses: &[Vec<Lit>], assumptions: &[Lit]) -> bool {
    (0u32..64).any(|mask| {
        let holds = |lit: &Lit| (mask & (1 << lit.var().index()) != 0) != lit.is_negative();
        assumptions.iter().all(holds) && clauses.iter().all(|c| c.iter().any(holds))
    })
}

#[test]
fn deterministic_incremental_hidden_clause_fuzz_against_enumeration() {
    let mut rng = Rng::new(0x104a_2405);
    let mut coverage = [0; 4];
    for case in 0..500 {
        let mut make_clause = |size| {
            let mut vars = [1, 2, 3, 4, 5, 6];
            rng.shuffle(&mut vars);
            vars[..size].iter().map(|&x| if rng.bool() { l(x) } else { l(-x) }).collect::<Vec<_>>()
        };
        let mut clauses: Vec<_> = (0..15).map(|i| make_clause(2 + (case + i) % 3)).collect();
        let hidden = Hidden {
            rules: clauses[..6].to_vec(),
            delay: case % 5,
            final_only: case % 7 == 0,
            force_opposite: case % 3 == 0,
            ..Hidden::default()
        };
        let config = if case % 2 == 0 { restart_config() } else { Config::default() };
        let mut session = TheorySession::new(config, registry(6), hidden);
        for c in &clauses[6..] {
            session.add_clause(c);
        }
        for i in 0..8 {
            let mut assumptions = make_clause(i % 4);
            if i == 3 {
                assumptions.push(assumptions[1]);
            }
            if i == 4 {
                clauses.push(make_clause(2));
                session.add_clause(clauses.last().unwrap());
            }
            let got = session.solve_with_assumptions(&assumptions, 100000);
            let want = if oracle(&clauses, &assumptions) { Status::Sat } else { Status::Unsat };
            assert_eq!(got, want, "case={case}, step={i}, clauses={clauses:?}, assumptions={assumptions:?}");
            let s = session.solver();
            if got == Status::Sat {
                let holds = |&lit: &Lit| s.model_value(lit) == Some(true);
                assert!(assumptions.iter().all(holds) && clauses.iter().all(|c| c.iter().any(holds)));
                coverage[0] += 1;
            } else {
                let core = s.failed_assumptions();
                assert!(core.iter().all(|l| assumptions.contains(l)) && !oracle(&clauses, core));
                assert!(s.model().is_none());
                coverage[1] += 1;
            }
            assert!(session.theory().trail.is_empty() && session.theory().levels.is_empty());
        }
        coverage[2] += session.solver().stats().restarts;
        coverage[3] += session.solver().stats().conflicts;
    }
    assert!(coverage.iter().all(|n| *n > 0));
}
