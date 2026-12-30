use super::*;
use crate::proof::{
    BooleanProofMode, ElaborationLimits, OnlineProofError, ProofProfile, ProofQuery, RawDeclaration, RawNode, RawOp,
};
use crate::{Reason, SolveResult, Solver, Sort};
use sat_testkit::Rng;

fn adapter(ts: &mut Terms, roots: &[Term]) -> Adapter {
    Adapter::prepare(ts, roots, &[], None, &mut 1_000_000).unwrap()
}

fn atom(a: &Adapter, t: Term) -> Lit {
    a.ledger.atoms().iter().find(|b| b.term == t).expect("watched atom").boolean
}

fn observe(a: &mut Adapter, lits: &[Lit]) {
    for &l in lits {
        a.observed += 1;
        a.push(l, &mut 1_000_000).unwrap();
    }
}

fn implication(a: &mut Adapter, mut expected: Vec<Lit>, q: Lit) {
    let next = a.next(&mut 1_000_000).unwrap();
    let Propagation::Implication { antecedents, conclusion, .. } = next else {
        panic!("expected implication, got {next:?}")
    };
    expected.sort_unstable();
    assert_eq!(antecedents, expected);
    assert_eq!(conclusion, q);
}

#[test]
fn congruence_uses_only_proof_paths_and_forgets_retired_signatures() {
    let mut t = Terms::new();
    let [x, y, z, p, q] = ["x", "y", "z", "p", "q"].map(|s| t.declare_bv(s, 4));
    let f = t.declare_fun("f", &[Sort::BitVec(4)], Sort::BitVec(4));
    let app = |t: &mut Terms, x| {
        let once = t.apply(f, &[x]);
        t.apply(f, &[once])
    };
    let (fx, fz) = (app(&mut t, x), app(&mut t, z));
    let (xy, yz, pq, ff) = (t.eq(x, y), t.eq(y, z), t.eq(p, q), t.eq(fx, fz));
    let mut a = adapter(&mut t, &[pq, xy, yz, ff]);
    let [pq, xy, yz, ff] = [pq, xy, yz, ff].map(|t| atom(&a, t));
    observe(&mut a, &[pq, xy, yz]);
    implication(&mut a, vec![xy, yz], ff);
    a.backtrack(1, 1);
    observe(&mut a, &[!ff, yz]);
    assert_eq!(a.next(&mut 1_000_000).unwrap(), Propagation::None);
    a.backtrack(0, 0);
    observe(&mut a, &[!ff, xy, yz]);
    let Propagation::Conflict { mut antecedents, .. } = a.next(&mut 1_000_000).unwrap() else { panic!() };
    antecedents.sort_unstable();
    let mut expected = vec![xy, yz, !ff];
    expected.sort_unstable();
    assert_eq!(antecedents, expected);
    a.backtrack(0, 0);
    observe(&mut a, &[!ff, xy, !yz]);
    assert_eq!(a.next(&mut 1_000_000).unwrap(), Propagation::None);
}

#[test]
fn no_alias_between_extensions_functions_or_constant_payloads() {
    let mut s = Solver::new();
    s.set_online(true);
    let (x, y) = (s.declare_bv("x", 4), s.declare_bv("y", 4));
    let (sx, zy) = (s.sext(x, 4), s.zext(y, 4));
    let sort = Sort::BitVec(4);
    let f = s.declare_fun("same", &[sort], sort);
    let g = s.declare_fun("same", &[sort], sort);
    let (fx, gy) = (s.apply(f, &[x]), s.apply(g, &[y]));
    let (one, two) = (s.bv_u64(1, 4), s.bv_u64(2, 4));
    let (left, right) = (s.bvadd(x, one), s.bvadd(y, two));
    let xy = s.eq(x, y);
    let ext = s.eq_plain(sx, zy);
    let fun = s.eq(fx, gy);
    let sum = s.eq_plain(left, right);
    let assumptions = [xy, s.not(ext), s.not(fun), s.not(sum)];
    let result = s.check_sat_assuming(&assumptions);
    let model = result.model().expect("negative 4-bit values distinguish the extensions");
    for t in assumptions {
        assert_eq!(model.eval(&s, t).as_bool(), Some(true));
    }
}

#[test]
fn distinct_constants_and_watched_disequality_transport_undo_both_endpoints() {
    let mut t = Terms::new();
    let [x, y, u, v] = ["x", "y", "u", "v"].map(|s| t.declare_bv(s, 4));
    let (one, two) = (t.bv_u64(1, 4), t.bv_u64(2, 4));
    let roots = [t.eq(x, y), t.eq(x, u), t.eq(y, v), t.eq(u, v), t.eq(x, one), t.eq(y, two)];
    let mut a = adapter(&mut t, &roots);
    let [xy, xu, yv, uv, x1, y2] = roots.map(|t| atom(&a, t));
    observe(&mut a, &[!xy, xu, yv]);
    implication(&mut a, vec![!xy, xu, yv], !uv);
    a.backtrack(0, 0);
    observe(&mut a, &[x1, y2]);
    implication(&mut a, vec![x1, y2], !xy);
    a.backtrack(1, 1);
    observe(&mut a, &[xy, xu, yv]);
    implication(&mut a, vec![xy, xu, yv], uv);
}

#[test]
fn comparison_paths_and_cycles_retract_without_leaking_other_guards() {
    let mut t = Terms::new();
    let [x, y, z, p] = ["x", "y", "z", "p"].map(|s| t.declare_bv(s, 8));
    let roots = [t.bvult(x, y), t.bvult(y, z), t.bvult(x, z), t.bvslt(p, y)];
    let mut a = adapter(&mut t, &roots);
    let [xy, yz, xz, noise] = roots.map(|t| atom(&a, t));
    observe(&mut a, &[noise, xy, yz]);
    implication(&mut a, vec![xy, yz], xz);
    a.backtrack(2, 2);
    observe(&mut a, &[!xz]);
    implication(&mut a, vec![xy, !xz], !yz);
    observe(&mut a, &[yz]);
    let Propagation::Conflict { antecedents, .. } = a.next(&mut 1_000_000).unwrap() else { panic!() };
    assert_eq!(antecedents, [xy, yz, !xz]);
    assert_eq!(a.ledger.lemmas().last().unwrap().rule, Rule::NegativeCycle);
    a.backtrack(0, 0);
    observe(&mut a, &[!xy, !yz]);
    implication(&mut a, vec![!xy, !yz], !xz);
}

#[test]
fn wrapped_offsets_need_the_correct_live_range_guard_in_both_orders() {
    for signed in [false, true] {
        let mut t = Terms::new();
        let (x, y) = (t.declare_bv("x", 4), t.declare_bv("y", 4));
        let one = t.bv_u64(1, 4);
        let max = t.bv_u64(if signed { 7 } else { 15 }, 4);
        let sum = t.bvadd(x, one);
        let lt = |t: &mut Terms, x, y| if signed { t.bvslt(x, y) } else { t.bvult(x, y) };
        let roots = [lt(&mut t, sum, y), lt(&mut t, x, y), lt(&mut t, x, max)];
        let mut a = adapter(&mut t, &roots);
        let [sum_y, xy, bound] = roots.map(|t| atom(&a, t));
        for order in [[sum_y, !xy, bound], [bound, !xy, sum_y]] {
            observe(&mut a, &order);
            let Propagation::Conflict { antecedents, .. } = a.next(&mut 1_000_000).unwrap() else { panic!() };
            assert_eq!(antecedents, [sum_y, !xy, bound]);
            a.backtrack(0, 0);
        }
        observe(&mut a, &[sum_y, !xy, !bound]);
        assert_eq!(a.next(&mut 1_000_000).unwrap(), Propagation::None);
        a.backtrack(0, 0);
        observe(&mut a, &[bound, sum_y]);
        implication(&mut a, vec![sum_y, bound], xy);
        assert!(a.graph.guarded > 0);
    }
}

#[test]
fn signed_and_unsigned_equalities_require_both_matching_directions() {
    let mut t = Terms::new();
    let (x, y) = (t.declare_bv("x", 4), t.declare_bv("y", 4));
    let f = t.declare_fun("f", &[Sort::BitVec(4)], Sort::BitVec(4));
    let (fx, fy) = (t.apply(f, &[x]), t.apply(f, &[y]));
    let roots = [t.bvult(x, y), t.bvult(y, x), t.bvslt(y, x), t.eq(fx, fy)];
    let mut a = adapter(&mut t, &roots);
    let [xy, yx, signed, ff] = roots.map(|t| atom(&a, t));
    observe(&mut a, &[!xy, !signed]);
    assert_eq!(a.next(&mut 1_000_000).unwrap(), Propagation::None);
    observe(&mut a, &[!yx]);
    implication(&mut a, vec![!xy, !yx], ff);
    assert_eq!(a.ledger.lemmas()[0].rule, Rule::Congruence);
    assert!(a.graph.exchanges > 0);
    a.backtrack(2, 2);
    observe(&mut a, &[!ff]);
    assert_eq!(a.next(&mut 1_000_000).unwrap(), Propagation::None);
}

#[test]
fn read_hit_miss_ite_and_congruence_are_live_not_store_products() {
    let mut t = Terms::new();
    let [i, j, v] = ["i", "j", "v"].map(|s| t.declare_bv(s, 4));
    let (a, b) = (t.declare_array("a", 4, 4), t.declare_array("b", 4, 4));
    let store = t.store(a, i, v);
    let read = t.select_unexpanded(store, j);
    let prior = t.select(a, j);
    let roots = [t.eq(i, j), t.eq_plain(read, v), t.eq_plain(read, prior)];
    let mut theory = adapter(&mut t, &roots);
    let [ij, hit, miss] = roots.map(|t| atom(&theory, t));
    observe(&mut theory, &[ij]);
    implication(&mut theory, vec![ij], hit);
    assert_eq!(theory.ledger.entries[0].rule, Rule::ReadHit);
    theory.backtrack(0, 0);
    observe(&mut theory, &[!ij]);
    implication(&mut theory, vec![!ij], miss);
    assert_eq!(theory.ledger.entries[1].rule, Rule::ReadMiss);
    let c = t.declare_bool("c");
    let choice = t.ite(c, a, b);
    let conditional = t.select_unexpanded(choice, j);
    let eq = t.eq_plain(conditional, prior);
    let mut theory = adapter(&mut t, &[eq]);
    let (cond, q) = (atom(&theory, c), atom(&theory, eq));
    observe(&mut theory, &[cond]);
    implication(&mut theory, vec![cond], q);
    assert_eq!(theory.ledger.entries[0].rule, Rule::ArrayIte);
    let other = t.select(b, i);
    let roots = [t.eq(a, b), t.eq(i, j), t.eq_plain(prior, other)];
    let mut theory = adapter(&mut t, &roots);
    let [ab, ij, equal] = roots.map(|t| atom(&theory, t));
    observe(&mut theory, &[ab, ij]);
    implication(&mut theory, vec![ab, ij], equal);
    assert_eq!(theory.ledger.entries[0].rule, Rule::ReadCongruence);
}

#[test]
fn expanded_witness_is_linked_and_model_checked_across_family_probes() {
    let mut s = Solver::new();
    s.set_online(true);
    let (a, b) = (s.declare_array("a", 3, 4), s.declare_array("b", 3, 4));
    let eq = s.eq(a, b);
    let ne = s.not(eq);
    s.begin_family();
    let sat = s.check_sat_assuming(&[ne]);
    assert_eq!(sat.model().unwrap().eval(&s, ne).as_bool(), Some(true));
    assert_eq!(s.last_online_stats().root_expansions, 1);
    assert!(s.last_online_stats().candidates >= 2);
    assert!(s.last_check_telemetry().cdcl.restarts > 0);
    let ledger = s.theory_lemma_ledger().unwrap();
    let expansion = ledger.lemmas().iter().find(|e| e.rule == Rule::Extensionality).unwrap();
    assert_eq!(expansion.fresh.unwrap().width, 3);
    assert_eq!(expansion.activation_dependencies.as_ref(), &[expansion.premises[0].boolean]);
    assert_eq!(s.check_sat_assuming(&[eq]).status(), Status::Sat);
    assert_eq!(s.last_online_stats().root_expansions, 0);
    s.end_family();
    for i in 0..8 {
        let idx = s.bv_u64(i, 3);
        let (u, v) = (s.select(a, idx), s.select(b, idx));
        let same = s.eq(u, v);
        s.assert(same);
    }
    assert_eq!(s.check_sat_assuming(&[ne]).status(), Status::Unsat);
    assert_eq!(s.last_online_stats().root_expansions, 1);
    assert_eq!(s.check_sat().status(), Status::Sat);
}

#[test]
fn delayed_real_congruence_conflict_relevels_before_analysis_and_restarts() {
    // Defer this genuine EUF conflict two levels to exercise the O1
    // releveling contract rather than depending on a particular phase order.
    struct Late(Adapter);
    impl ExternalTheory for Late {
        fn observe(&mut self, r: &AtomRegistry, trail: &[Lit], levels: &[usize], b: &mut TheoryBudget) {
            self.0.observe(r, trail, levels, b);
        }
        fn propagate(&mut self, b: &mut TheoryBudget) -> Propagation {
            if self.0.observed < 4 { Propagation::None } else { self.0.propagate(b) }
        }
        fn backtrack(&mut self, keep: usize, levels: usize) {
            self.0.backtrack(keep, levels);
        }
        fn final_check(&mut self, model: &[bool], b: &mut TheoryBudget) -> FinalCheck {
            assert_eq!(self.0.final_check(&model[..model.len() - 1], b), FinalCheck::Incomplete);
            self.0.final_check(model, b)
        }
    }
    let mut t = Terms::new();
    let [x, y, z, p] = ["x", "y", "z", "p"].map(|s| t.declare_bv(s, 4));
    let f = t.declare_fun("f", &[Sort::BitVec(4)], Sort::BitVec(4));
    let (fx, fy) = (t.apply(f, &[x]), t.apply(f, &[y]));
    let roots = [t.eq(x, y), t.eq(fx, fy), t.eq(x, z), t.eq(y, p)];
    let a = adapter(&mut t, &roots);
    let [xy, ff, xz, yp] = roots.map(|t| atom(&a, t));
    let registry = AtomRegistry::new([xy, ff, xz, yp]).unwrap();
    let config = sat_cdcl::Config {
        mode: sat_cdcl::ModePolicy::Focused,
        restart: sat_cdcl::RestartPolicy::Luby { unit: 1 },
        ..sat_cdcl::Config::baseline()
    };
    let mut session = TheorySession::new(config, registry, Late(a));
    assert_eq!(session.solve_with_assumptions(&[xy, !ff, xz, yp], 100_000), Status::Unsat);
    let mut core = session.solver().failed_assumptions().to_vec();
    core.sort_unstable();
    assert_eq!(core, [xy, !ff]);
    assert!(session.solver().stats().restarts > 0);
    assert_eq!(session.solve_with_assumptions(&[!xy, !ff, xz, yp], 100_000), Status::Sat);
    assert!(session.theory().0.trail.is_empty());
}

#[test]
fn reversed_registry_or_expired_scope_cannot_authorize_an_answer() {
    let mut t = Terms::new();
    let (x, y) = (t.declare_bv("x", 4), t.declare_bv("y", 4));
    let root = t.eq(x, y);
    let a = adapter(&mut t, &[root]);
    let q = atom(&a, root);
    let mut session = TheorySession::new(sat_cdcl::Config::default(), AtomRegistry::new([!q]).unwrap(), a);
    assert_eq!(session.solve_with_assumptions(&[q], 10_000), Status::Unknown);
    assert!(session.installed().is_empty());
    let mut s = Solver::new();
    s.set_online(true);
    let (x, y) = (s.declare_bv("x", 4), s.declare_bv("y", 4));
    let f = s.declare_fun("f", &[Sort::BitVec(4)], Sort::BitVec(4));
    let (fx, fy) = (s.apply(f, &[x]), s.apply(f, &[y]));
    let (xy, same) = (s.eq(x, y), s.eq(fx, fy));
    let ne = s.not(same);
    s.push();
    s.assert(ne);
    assert_eq!(s.check_sat_assuming(&[xy]).status(), Status::Unsat);
    assert!(s.last_online_stats().lemmas > 0);
    assert_eq!(s.check_sat().status(), Status::Sat);
    s.pop(1);
    assert_eq!(s.check_sat_assuming(&[xy]).status(), Status::Sat);
    assert!(s.theory_lemma_ledger().unwrap().lemmas().is_empty());
    s.set_online(false);
    assert_eq!(s.check_sat_assuming(&[xy, ne]).status(), Status::Unsat);
    assert!(s.theory_lemma_ledger().is_none());
}

#[test]
fn interrupts_and_budget_stops_retire_the_entire_online_query() {
    let mut s = Solver::new();
    s.set_online(true);
    let (x, y) = (s.declare_bv("x", 12), s.declare_bv("y", 12));
    let lt = s.bvult(x, y);
    let stop = Arc::new(AtomicBool::new(true));
    s.set_terminate_flag(stop.clone());
    assert_eq!(s.check_sat_assuming(&[lt]).status(), Status::Unknown);
    stop.store(false, std::sync::atomic::Ordering::Relaxed);
    for ticks in [0, 1, 50, 200] {
        s.set_tick_limit(Some(ticks));
        assert!(matches!(s.check_sat_assuming(&[lt]), SolveResult::Unknown(Reason::TickLimit)));
        assert!(s.last_online_stats().setup_ticks + s.last_check_telemetry().cdcl_ticks <= ticks);
    }
    s.set_tick_limit(None);
    let result = s.check_sat_assuming(&[lt]);
    assert_eq!(result.model().unwrap().eval(&s, lt).as_bool(), Some(true));
    let spent = s.stats().gates;
    s.update_config(|c| c.gate_limit = spent);
    assert!(matches!(s.check_sat_assuming(&[lt]), SolveResult::Unknown(Reason::GateLimit)));
}

#[test]
fn bootstrap_reserves_truth_unit_and_keeps_interrupted_setup_ticks() {
    let mut s = Solver::new();
    s.set_online(true);
    for ticks in 0..4 {
        s.set_tick_limit(Some(ticks));
        assert!(matches!(s.check_sat(), SolveResult::Unknown(Reason::TickLimit)));
        assert_eq!(s.last_check_telemetry().cdcl_ticks, 0);
    }
    s.set_tick_limit(None);
    let a = s.declare_array("a", 3, 3);
    let [i, j, v] = ["i", "j", "v"].map(|n| s.declare_bv(n, 3));
    let store = s.store(a, i, v);
    let read = s.select(store, j);
    let hit = s.eq(read, v);
    let limit = s.len() as u64;
    s.set_term_limit(Some(limit));
    assert!(matches!(s.check_sat_assuming(&[hit]), SolveResult::Unknown(Reason::TermLimit)));
    assert!(s.last_online_stats().setup_ticks > 0);
    assert!(s.last_online_stats().atoms > 0);
    assert_eq!(s.last_check_telemetry().cdcl_ticks, 0);
}

#[test]
fn retired_witness_terms_are_bounded_and_distinct_pairs_can_differ_at_disjoint_indices() {
    let mut s = Solver::new();
    s.set_online(true);
    let (a, b) = (s.declare_array("a", 3, 3), s.declare_array("b", 3, 3));
    let eq = s.eq(a, b);
    let ne = s.not(eq);
    assert_eq!(s.check_sat_assuming(&[ne]).status(), Status::Sat);
    let count = s.len();
    s.set_term_limit(Some(count as u64));
    for _ in 0..64 {
        let result = s.check_sat_assuming(&[ne]);
        assert_eq!(result.model().unwrap().eval(&s, ne).as_bool(), Some(true));
        assert_eq!(s.len(), count);
        assert_eq!(s.last_online_stats().root_expansions, 1);
    }
    s.set_term_limit(None);
    let (zero, one) = (s.bv_zero(3), s.bv_u64(1, 3));
    let base = s.const_array(3, zero);
    let different = [zero, one].map(|index| {
        let stored = s.store(base, index, one);
        let same = s.eq(base, stored);
        s.not(same)
    });
    for _ in 0..2 {
        assert_eq!(s.check_sat_assuming(&different).status(), Status::Sat);
        assert_eq!(s.last_online_stats().root_expansions, 2);
    }
}

struct Cancel(Arc<AtomicBool>, usize);

impl Charge for Cancel {
    fn spend(&mut self, _: usize) -> Result<(), Stop> {
        self.1 += 1;
        self.0.store(true, Ordering::Relaxed);
        Ok(())
    }
}

#[test]
fn registration_interrupts_between_repeated_roots_without_falling_back() {
    let mut ts = Terms::new();
    let roots = [ts.declare_bool("x"); 1024];
    let flag = Arc::new(AtomicBool::new(false));
    let mut meter = Cancel(flag.clone(), 0);
    assert!(matches!(Adapter::prepare(&mut ts, &roots, &[], Some(&flag), &mut meter), Err(Stop::Interrupted)));
    assert!(meter.1 < roots.len());
    let mut ticks = u64::MAX;
    let sink = OnlineSink::new(&mut ts, &roots, &[], &Config::default(), Some(&flag), &mut ticks);
    assert!(matches!(sink, Err(GateLimit::Interrupted)));
    assert_eq!(ticks, u64::MAX);
}

#[test]
fn cancellation_during_an_oversized_root_interrupts_the_empty_fallback() {
    let mut s = Solver::new();
    s.set_online(true);
    let x = s.declare_bool("x");
    let f = s.declare_fun("f", &vec![Sort::Bool; MAX_OPERANDS + 1], Sort::Bool);
    let root = s.apply(f, &vec![x; MAX_OPERANDS + 1]);
    let flag = Arc::new(AtomicBool::new(false));
    let mut meter = Cancel(flag.clone(), 0);
    let plan = Adapter::prepare(&mut s, &[root], &[], Some(&flag), &mut meter);
    assert!(matches!(plan, Err(Stop::Limit)));
    let mut ticks = u64::MAX;
    assert!(matches!(Adapter::fallback(&mut s, Some(&flag), &mut ticks), Err(GateLimit::Interrupted)));

    // No roots or equations to poll: cancellation during setup must still
    // be seen at the adapter's return boundary.
    flag.store(false, Ordering::Relaxed);
    assert!(matches!(Adapter::prepare(&mut s, &[], &[], Some(&flag), &mut meter), Err(Stop::Interrupted)));

    s.set_tick_limit(Some(4));
    assert!(matches!(s.check_sat_assuming(&[root]), SolveResult::Unknown(Reason::TickLimit)));
    assert!(s.last_online_stats().registration_declined);
    assert_eq!(s.last_check_telemetry().cdcl_ticks, 0);
}

#[test]
fn raw_limits_charge_each_assertion_and_assumption_occurrence() {
    let repeated = [0; 1024];
    for (assertions, assumptions) in [(&repeated[..], &[][..]), (&[][..], &repeated[..])] {
        let node = RawNode { sort: Sort::Bool, op: RawOp::Builtin(Kind::Bool(true)), args: Box::default() };
        let raw =
            ProofQuery::from_raw(vec![], vec![node], assertions, assumptions, &[], ProofProfile::default()).unwrap();
        for ticks in [0, 1024, 1025] {
            let config = Config { tick_limit: Some(ticks), ..Config::default() };
            assert!(matches!(raw.solve_online(config), Err(OnlineProofError::SearchLimit(Reason::TickLimit))));
        }
    }
}

fn raw_transitivity(reverse: bool) -> ProofQuery {
    let w = Sort::BitVec(4);
    let b = Sort::Bool;
    let op = |kind, args: &[u32]| RawNode { sort: b, op: RawOp::Builtin(kind), args: args.into() };
    let var = |id| RawNode { sort: w, op: RawOp::Variable(id), args: Box::default() };
    ProofQuery::from_raw(
        [11, 22, 33].into_iter().map(|id| RawDeclaration { id, name: Some("same".into()), sort: w }).collect(),
        vec![
            var(11),
            var(22),
            var(33),
            op(Kind::Eq, &[0, 1]),
            op(Kind::Eq, &[1, 2]),
            op(Kind::Eq, &[0, 2]),
            op(Kind::Not, &[5]),
            var(11),
            op(Kind::Eq, &[7, 1]),
        ],
        if reverse { &[4, 3, 8] } else { &[3, 8, 4] },
        &[6],
        &[7],
        ProofProfile { require_original: true, ..ProofProfile::default() },
    )
    .unwrap()
}

#[test]
fn portable_residual_preserves_source_and_checks_every_negation_before_use() {
    let raw = raw_transitivity(false);
    let original = raw.canonical_cnf().unwrap().original();
    let run = raw.solve_online(Config::default()).unwrap();
    assert_eq!(run.solve().status(), Status::Unsat);
    let ledger = run.ledger();
    assert_eq!(ledger.source(), Some(&raw));
    assert!(ledger.atoms().iter().any(|a| a.raw.len() == 2));
    assert!(ledger.lemmas().iter().any(|l| l.premises.len() == 2 && l.conclusion.is_some()));
    let limits = ElaborationLimits::default();
    let mode = BooleanProofMode::RupOriented;
    let mut proof = raw.prove_online(ledger, mode, limits).unwrap();
    assert_eq!(proof.lemmas.len(), 1);
    assert_eq!(proof.lemmas[0].clause.len(), 3);
    assert_ne!(proof.residual.canonical.original(), original);
    assert_eq!(proof.residual.canonical.query().assumptions().len(), raw.assumptions().len() + 1);
    raw.replay_online(&proof, limits).unwrap();
    assert!(matches!(raw_transitivity(true).prove_online(ledger, mode, limits), Err(OnlineProofError::WrongQuery)));
    proof.lemmas[0].clause[0].positive ^= true;
    assert!(raw.replay_online(&proof, limits).is_err());
    proof.lemmas[0].clause[0].positive ^= true;
    proof.lemmas[0].negation.lrat.steps.clear();
    assert!(matches!(raw.replay_online(&proof, limits), Err(OnlineProofError::Replay(_))));
    proof.lemmas.clear();
    assert!(raw.replay_online(&proof, limits).is_err());
    let tight = ElaborationLimits { max_output_bytes: 0, ..limits };
    assert!(raw.prove_online(ledger, mode, tight).is_err());
}

#[test]
fn a_contradicted_later_raw_occurrence_retains_the_implication() {
    let w = Sort::BitVec(3);
    let op = |kind, args: &[u32]| RawNode { sort: Sort::Bool, op: RawOp::Builtin(kind), args: args.into() };
    let var = |id| RawNode { sort: w, op: RawOp::Variable(id), args: Box::default() };
    let raw = ProofQuery::from_raw(
        (0..3).map(|id| RawDeclaration { id, name: None, sort: w }).collect(),
        vec![
            var(0),
            var(1),
            var(2),
            op(Kind::Eq, &[0, 2]),
            op(Kind::Bool(true), &[]),
            op(Kind::Or, &[3, 4]),
            op(Kind::Eq, &[0, 1]),
            op(Kind::Eq, &[1, 2]),
            op(Kind::Eq, &[0, 2]),
            op(Kind::Not, &[8]),
        ],
        &[5, 6, 7],
        &[9],
        &[],
        ProofProfile::default(),
    )
    .unwrap();
    let run = raw.solve_online(Config::default()).unwrap();
    let proof = raw.prove_online(run.ledger(), BooleanProofMode::RupOriented, ElaborationLimits::default()).unwrap();
    assert_eq!(proof.lemmas.len(), 1);
    assert_eq!(proof.lemmas[0].clause.len(), 3);
}

#[test]
fn repeated_raw_roots_consume_only_the_last_reason_for_the_same_signed_atom() {
    let raw = raw_transitivity(false);
    let run = raw.solve_online(Config::default()).unwrap();
    let mut ledger = TheoryLemmaLedger::default();
    let lowered: Vec<_> = (0..raw.expressions().len()).map(|i| run.term(raw.expression_id(i)).unwrap()).collect();
    let xz = raw.expressions()[raw.assumptions()[0].index()].args[0];
    let [xy, yz, xz] = [raw.assertions()[0], raw.assertions()[2], xz].map(|id| {
        let boolean = Var::from_index(ledger.atoms.len() as u32).positive();
        ledger.atoms.push(AtomBinding { term: lowered[id.index()], boolean, raw: Vec::new() });
        boolean
    });
    ledger.record(Rule::Equality, &[yz, !xz], Some(!xy), None);
    let last = ledger.record(Rule::Equality, &[yz, !xz], Some(!xy), None);
    ledger.bind_raw(raw.clone(), &lowered);
    assert_eq!(ledger.atoms[0].raw, raw.assertions()[..2]);
    let proof = raw.prove_online(&ledger, BooleanProofMode::RupOriented, ElaborationLimits::default()).unwrap();
    assert_eq!(proof.lemmas.len(), 1);
    assert_eq!(proof.lemmas[0].id, last);
}

#[test]
fn forged_raw_mapping_and_unchecked_lemma_are_rejected_even_for_unsat_source() {
    let raw = raw_transitivity(false);
    let run = raw.solve_online(Config::default()).unwrap();
    let mut ledger = TheoryLemmaLedger::default();
    let lowered: Vec<_> = (0..raw.expressions().len()).map(|i| run.term(raw.expression_id(i)).unwrap()).collect();
    let xz = raw.expressions()[raw.assumptions()[0].index()].args[0];
    for (i, id) in [raw.assertions()[0], xz].into_iter().enumerate() {
        ledger.atoms.push(AtomBinding {
            term: lowered[id.index()],
            boolean: Var::from_index(i as u32).positive(),
            raw: Vec::new(),
        });
    }
    let (xy, xz) = (ledger.atoms[0].boolean, ledger.atoms[1].boolean);
    ledger.record(Rule::Equality, &[xy], Some(xz), None);
    ledger.bind_raw(raw.clone(), &lowered);
    let mode = BooleanProofMode::RupOriented;
    let limits = ElaborationLimits::default();
    assert!(matches!(raw.prove_online(&ledger, mode, limits), Err(OnlineProofError::UnprovedLemma(1))));
    ledger.entries[0].premises[0].boolean = !xy;
    assert!(matches!(raw.prove_online(&ledger, mode, limits), Err(OnlineProofError::UnmappedAtom)));
    let optimized = run.solver().proof_query(&[], &[], ProofProfile::default()).unwrap();
    assert!(matches!(optimized.solve_online(Config::default()), Err(OnlineProofError::MissingRawOrigin)));
    assert!(matches!(optimized.prove_online(&ledger, mode, limits), Err(OnlineProofError::MissingRawOrigin)));
}

#[test]
fn raw_read_over_write_uses_an_independent_array_reduction() {
    let (a, w, b) = (Sort::Array { index: 3, value: 3 }, Sort::BitVec(3), Sort::Bool);
    let sorts = [a, w, w, w];
    let decls =
        sorts.into_iter().enumerate().map(|(i, sort)| RawDeclaration { id: i as u32, name: None, sort }).collect();
    let mut nodes: Vec<_> = sorts
        .into_iter()
        .enumerate()
        .map(|(i, sort)| RawNode { sort, op: RawOp::Variable(i as u32), args: Box::default() })
        .collect();
    let op = |sort, kind, args: &[u32]| RawNode { sort, op: RawOp::Builtin(kind), args: args.into() };
    nodes.extend([
        op(a, Kind::Store, &[0, 1, 3]),
        op(w, Kind::Select, &[4, 2]),
        op(b, Kind::Eq, &[1, 2]),
        op(b, Kind::Eq, &[5, 3]),
        op(b, Kind::Not, &[7]),
    ]);
    let query = ProofQuery::from_raw(
        decls,
        nodes,
        &[6],
        &[8],
        &[],
        ProofProfile { require_original: true, ..ProofProfile::default() },
    )
    .unwrap();
    let run = query.solve_online(Config::default()).unwrap();
    assert_eq!(run.solve().status(), Status::Unsat);
    let limits = ElaborationLimits::default();
    let proof = query.prove_online(run.ledger(), BooleanProofMode::RupOriented, limits).unwrap();
    let row = proof.lemmas.iter().find(|l| l.rule == Rule::ReadHit).expect("retained hit");
    assert!(!row.negation.canonical.theory().lemmas.is_empty());
    query.replay_online(&proof, limits).unwrap();
}

#[test]
fn randomized_mixed_euf_difference_array_and_bv_agree_with_fresh_baseline() {
    let mut rng = Rng::new(0x105a);
    let mut seen = [0; 2];
    let mut theory_clauses = 0;
    for case in 0..240 {
        let w = 2 + rng.below(3) as u32;
        let mut s = Solver::with_config(Config {
            cdcl: sat_cdcl::Config {
                mode: sat_cdcl::ModePolicy::Focused,
                restart: sat_cdcl::RestartPolicy::Luby { unit: 1 },
                reduce_base: 1,
                ..sat_cdcl::Config::baseline()
            },
            ..Config::default()
        });
        let [x, y, z] = ["x", "y", "z"].map(|n| s.declare_bv(n, w));
        let (a, b) = (s.declare_array("a", w, w), s.declare_array("b", w, w));
        let sort = Sort::BitVec(w);
        let f = s.declare_fun("f", &[sort], sort);
        let (fx, fy) = (s.apply(f, &[x]), s.apply(f, &[y]));
        let c = s.bv_u64(1 + rng.below((1 << w) - 1), w);
        let sum = if rng.bool() { s.bvadd(x, c) } else { s.bvsub(x, c) };
        let store = s.store(a, x, fx);
        let (read, prior) = (s.select(store, y), s.select(a, y));
        let mix = s.bvxor(z, c);
        let atoms = [
            s.eq(x, y),
            s.eq(y, z),
            s.eq(fx, fy),
            s.eq(read, fx),
            s.eq(read, prior),
            s.eq(prior, mix),
            s.eq(a, b),
            s.bvult(x, y),
            s.bvult(y, z),
            s.bvult(z, x),
            s.bvslt(y, x),
            s.bvslt(sum, z),
            s.bvult(sum, y),
            s.bvult(sum, x),
            s.eq(sum, z),
        ];
        let literal = |s: &mut Solver, rng: &mut Rng| {
            let t = atoms[rng.below(atoms.len() as u64) as usize];
            if rng.bool() { t } else { s.not(t) }
        };
        for _ in 0..6 {
            let (p, q) = (literal(&mut s, &mut rng), literal(&mut s, &mut rng));
            let clause = s.or2(p, q);
            s.assert(clause);
        }
        let probe: Vec<_> = (0..3).map(|_| literal(&mut s, &mut rng)).collect();
        let baseline = s.check_sat_assuming(&probe);
        assert_ne!(baseline.status(), Status::Unknown, "baseline case {case}: {baseline:?}");
        s.set_online(true);
        let result = s.check_sat_assuming(&probe);
        assert_eq!(result.status(), baseline.status(), "case {case}: {result:?}");
        if let Some(model) = result.model() {
            for &root in s.assertions().iter().chain(&probe) {
                assert_eq!(model.eval(&s, root).as_bool(), Some(true));
            }
        }
        seen[usize::from(result.status() == Status::Sat)] += 1;
        theory_clauses += s.last_online_stats().lemmas;
    }
    assert!(seen.into_iter().all(|n| n > 20));
    assert!(theory_clauses > 0);
}
