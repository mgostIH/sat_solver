use sat_smt::proof::{
    BooleanProofMode, BooleanProofOutcome, CircuitError, Declaration, ElaborationLimits, LratProfile, OriginOp,
    ProofError, ProofLimit, ProofOrigin, ProofProfile, ProofQuery, RawDeclaration, RawNode, RawOp, TheoryRule,
};
use sat_smt::{BvVal, Kind, MAX_WIDTH, Solver, Sort};
use sat_types::check_model;

fn original() -> ProofProfile {
    ProofProfile { require_original: true, ..ProofProfile::default() }
}

fn decl(id: u32, sort: Sort) -> RawDeclaration {
    RawDeclaration { id, name: Some("same".into()), sort }
}

fn var(id: u32, sort: Sort) -> RawNode {
    RawNode { sort, op: RawOp::Variable(id), args: Box::default() }
}

fn builtin(sort: Sort, kind: Kind, args: &[u32]) -> RawNode {
    RawNode { sort, op: RawOp::Builtin(kind), args: args.into() }
}

fn refute(query: &ProofQuery) {
    let limits = ElaborationLimits { profile: LratProfile::RupOnly, ..ElaborationLimits::default() };
    let BooleanProofOutcome::Unsat(proof) = query.prove_boolean(BooleanProofMode::RupOriented, limits) else {
        panic!("expected a portable refutation");
    };
    assert_eq!(proof.canonical.query(), query);
    proof.lrat.validate(proof.canonical.cnf(), limits).unwrap();
}

#[test]
fn raw_roots_preserve_occurrences_and_alias_only_by_declaration() {
    let make = |assumptions: &[u32]| {
        ProofQuery::from_raw(
            vec![decl(u32::MAX, Sort::Bool), decl(7, Sort::Bool)],
            vec![
                var(u32::MAX, Sort::Bool),
                var(7, Sort::Bool),
                var(u32::MAX, Sort::Bool),
                builtin(Sort::Bool, Kind::Not, &[0]),
                builtin(Sort::Bool, Kind::Bool(true), &[]),
                builtin(Sort::Bool, Kind::Bool(false), &[]),
            ],
            &[1, 1, 2, 4],
            assumptions,
            &[5, 0, 5],
            original(),
        )
        .unwrap()
    };
    let q = make(&[3]);
    assert_eq!(q.origin(), ProofOrigin::RawTerms);
    assert!(matches!(q.declarations()[0], Declaration::Variable { occurrence: u32::MAX, .. }));
    assert!(matches!(q.expressions()[0].op, OriginOp::Variable(id) if id.index() == 1));
    let roots =
        |ids: &[sat_smt::proof::OriginExprId]| ids.iter().map(|&id| q.raw_node_id(id).unwrap()).collect::<Vec<_>>();
    assert_eq!(roots(q.assertions()), [1, 1, 2, 4]);
    assert_eq!(roots(q.assumptions()), [3]);
    assert_eq!(roots(q.requested_outputs()), [5, 0, 5]);
    let c = q.canonical_cnf().unwrap();
    assert_ne!(q.assertions()[2], q.requested_outputs()[1]);
    assert_eq!(c.bits(q.assertions()[2]), c.bits(q.requested_outputs()[1]));
    assert_eq!(c.bits(q.requested_outputs()[0]), None);
    assert_eq!(c.cnf().num_vars(), 3);
    let units: Vec<_> = c.cnf().clauses().map(|clause| clause[0].to_dimacs()).collect();
    assert_eq!(units, [1, 2, 2, 3, 1, -3]);
    refute(&q);

    let base = make(&[]);
    assert_ne!(q.fingerprint(), base.fingerprint());
    let BooleanProofOutcome::Sat(model) = base.prove_boolean(BooleanProofMode::default(), ElaborationLimits::default())
    else {
        panic!("the assumption cannot leak into the base");
    };
    check_model(base.canonical_cnf().unwrap().cnf(), &model).unwrap();
}

#[test]
fn fingerprint_binds_source_node_ids_order_partition_outputs_and_policy() {
    let make = |assertions: &[u32], assumptions: &[u32], outputs: &[u32], profile| {
        ProofQuery::from_raw(
            vec![decl(1, Sort::Bool)],
            vec![var(1, Sort::Bool), var(1, Sort::Bool)],
            assertions,
            assumptions,
            outputs,
            profile,
        )
        .unwrap()
    };
    let a = make(&[0, 1], &[1], &[0], original());
    assert_eq!(a, make(&[0, 1], &[1], &[0], original()));
    for other in [
        make(&[1, 0], &[1], &[0], original()),
        make(&[0, 1, 1], &[], &[0], original()),
        make(&[0], &[1], &[0], original()),
        make(&[0, 1], &[1], &[1], original()),
        make(&[0, 1], &[1], &[0, 0], original()),
        make(&[0, 1], &[1], &[0], ProofProfile::default()),
        make(&[0, 1], &[1], &[0], ProofProfile { max_proof_ticks: 2, ..original() }),
    ] {
        assert_ne!(a, other);
        assert_ne!(a.fingerprint(), other.fingerprint());
    }
}

#[test]
fn optimized_capture_cannot_be_promoted_even_when_the_residual_is_false() {
    let mut solver = Solver::new();
    let x = solver.declare_bool("same");
    let nx = solver.not(x);
    let folded = solver.and2(x, nx);
    solver.assert(folded);
    let optimized = solver.proof_query(&[], &[], original()).unwrap();
    assert_eq!(optimized.origin(), ProofOrigin::OptimizedTerms);
    assert_eq!(optimized.raw_node_id(optimized.assertions()[0]), None);
    assert_eq!(optimized.canonical_cnf().unwrap_err(), CircuitError::MissingOriginBridge);
    let q = ProofQuery::from_raw(
        vec![decl(0, Sort::Bool)],
        vec![var(0, Sort::Bool), builtin(Sort::Bool, Kind::Not, &[0]), builtin(Sort::Bool, Kind::And, &[0, 1])],
        &[2],
        &[],
        &[],
        original(),
    )
    .unwrap();
    assert!(matches!(q.expressions()[2].op, OriginOp::Builtin(Kind::And)));
    assert_ne!(q.fingerprint(), optimized.fingerprint());
    refute(&q);
}

#[test]
fn duplicate_word_and_array_declaration_references_are_consistent() {
    let bv = Sort::BitVec(129);
    let array = Sort::Array { index: 129, value: 8 };
    let byte = Sort::BitVec(8);
    let query = ProofQuery::from_raw(
        vec![decl(1, bv), decl(2, array)],
        vec![
            var(1, bv),
            var(1, bv),
            var(2, array),
            var(2, array),
            builtin(byte, Kind::Select, &[2, 0]),
            builtin(byte, Kind::Select, &[3, 1]),
            builtin(Sort::Bool, Kind::Eq, &[4, 5]),
            builtin(Sort::Bool, Kind::Not, &[6]),
            RawNode { sort: bv, op: RawOp::Constant(BvVal::ones(129)), args: Box::default() },
        ],
        &[7],
        &[],
        &[0, 1, 8],
        original(),
    )
    .unwrap();
    let c = query.canonical_cnf().unwrap();
    let [a, b, unused] = query.requested_outputs() else { unreachable!() };
    assert_eq!(c.bits(*a).unwrap().len(), 129);
    assert_eq!(c.bits(*a), c.bits(*b));
    assert_eq!(c.bits(*unused), None);
    assert!(c.theory().lemmas.iter().any(|l| matches!(l.rule, TheoryRule::ReadConsistency { .. })));
    refute(&query);
}

#[test]
fn malformed_nodes_roots_and_untranslated_operators_fail_closed() {
    let b = Sort::Bool;
    let w = Sort::BitVec(8);
    let base = [var(4, w), var(7, b)];
    let import = |node: RawNode| {
        let mut nodes = base.to_vec();
        nodes.push(node);
        ProofQuery::from_raw(vec![decl(4, w), decl(7, b)], nodes, &[1], &[], &[], original())
    };
    for bad in [
        var(5, w),
        var(4, b),
        var(7, Sort::BitVec(1)),
        RawNode { sort: w, op: RawOp::Constant(BvVal::zero(9)), args: Box::default() },
        builtin(b, Kind::Not, &[2]),
        builtin(b, Kind::Not, &[3]),
        builtin(b, Kind::Not, &[]),
        builtin(b, Kind::Not, &[1, 1]),
        builtin(b, Kind::And, &[1]),
        builtin(b, Kind::Eq, &[0, 1]),
        builtin(b, Kind::BvUlt, &[1, 1]),
        builtin(w, Kind::BvAdd, &[0, 1]),
        builtin(w, Kind::BvShl, &[0, 1]),
        builtin(w, Kind::Ite, &[0, 0, 0]),
        builtin(w, Kind::Ite, &[1, 0, 1]),
        builtin(w, Kind::Extract { hi: 8, lo: 1 }, &[0]),
        builtin(w, Kind::Extract { hi: 0, lo: 1 }, &[0]),
        builtin(w, Kind::SignExt(u32::MAX), &[0]),
        builtin(w, Kind::Concat, &[0, 0]),
        builtin(Sort::BitVec(0), Kind::BvNot, &[0]),
        builtin(Sort::BitVec(MAX_WIDTH + 1), Kind::SignExt(MAX_WIDTH - 7), &[0]),
    ] {
        assert!(matches!(import(bad), Err(ProofError::InvalidRawNode(2))));
    }
    for kind in [Kind::BvUdiv, Kind::BvRor, Kind::Var(4), Kind::Const(0)] {
        assert!(matches!(
            import(builtin(w, kind, &[0, 0])),
            Err(ProofError::UnsupportedRawOperator { node: 2, kind: rejected }) if rejected == kind
        ));
    }
    for (assertions, assumptions, outputs) in [(&[0][..], &[][..], &[][..]), (&[], &[0], &[]), (&[], &[], &[2])] {
        let result = ProofQuery::from_raw(
            vec![decl(4, w), decl(7, b)],
            base.to_vec(),
            assertions,
            assumptions,
            outputs,
            original(),
        );
        assert!(matches!(result, Err(ProofError::InvalidRawRoot(_))));
    }
    for declarations in [vec![decl(4, w), decl(4, b)], vec![decl(4, Sort::BitVec(0))]] {
        assert!(matches!(
            ProofQuery::from_raw(declarations, vec![], &[], &[], &[], original()),
            Err(ProofError::InvalidRawDeclaration(4))
        ));
    }
}

#[test]
fn raw_import_checks_node_and_payload_limits_before_publication() {
    for (profile, limit) in [
        (ProofProfile { max_origin_nodes: 0, ..original() }, ProofLimit::OriginNodes),
        (ProofProfile { max_origin_bytes: 0, ..original() }, ProofLimit::OriginBytes),
    ] {
        let result = ProofQuery::from_raw(vec![decl(1, Sort::Bool)], vec![var(1, Sort::Bool)], &[0], &[], &[], profile);
        assert!(matches!(result, Err(ProofError::BudgetExceeded(why)) if why == limit));
    }
}
