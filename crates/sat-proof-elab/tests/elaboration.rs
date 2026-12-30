use sat_proof_elab::{
    DratArtifact, DratFormat, ElaborationError as Error, ElaborationLimit as Limit, ElaborationLimits as Limits,
    LratArtifact, LratProfile, LratStep, OriginalClauseIdentity, RatBlock, elaborate,
};
use sat_types::{Cnf, Lit};

fn text(bytes: &[u8]) -> DratArtifact {
    DratArtifact { format: DratFormat::Text, bytes: bytes.to_vec() }
}

// No unit conflict until one of the variables is assumed.
fn square() -> Cnf {
    let mut cnf = Cnf::new();
    for clause in [[1, 2], [-1, 2], [1, -2], [-1, -2]] {
        cnf.add_dimacs_clause(&clause);
    }
    cnf
}

fn rat() -> (Cnf, DratArtifact) {
    let mut cnf = square();
    for clause in [[-3, -4], [-3, 5], [-3, 6], [4, 5], [4, 6]] {
        cnf.add_dimacs_clause(&clause);
    }
    cnf.add_dimacs_clause(&[-3, -4, -4]); // distinct active ID, same literal set as clause 5
    (cnf, text(b"3 4 0\n1 0\n0\n"))
}

fn round_trip(cnf: &Cnf, proof: &DratArtifact) -> LratArtifact {
    let limits = Limits::default();
    let (artifact, stats) = elaborate(cnf, proof, limits).unwrap();
    let bytes = artifact.to_bytes(limits).unwrap();
    assert_eq!(bytes.len(), stats.output_bytes);
    assert_eq!(LratArtifact::from_bytes(cnf, &bytes, limits).unwrap(), artifact);
    artifact.validate(cnf, limits).unwrap();
    artifact
}

#[test]
fn explicit_rup_order_and_binary_multibyte_pivot() {
    let cnf = square();
    let a = round_trip(&cnf, &text(b"-129 0\nd -129 0\n1 0\n0\n"));
    let binary = DratArtifact {
        format: DratFormat::Binary,
        bytes: vec![b'a', 0x83, 2, 0, b'd', 0x83, 2, 0, b'a', 2, 0, b'a', 0],
    };
    assert_eq!(a, round_trip(&cnf, &binary));
    assert_eq!(
        a.steps,
        [
            LratStep::Rat { id: 5, clause: vec![Lit::from_dimacs(-129).unwrap()], blocks: vec![] },
            LratStep::Delete { id: 5 },
            LratStep::Rup { id: 6, clause: vec![Lit::from_dimacs(1).unwrap()], hints: vec![1, 3] },
            LratStep::Rup { id: 7, clause: vec![], hints: vec![6, 2, 4] },
        ]
    );
}

#[test]
fn rup_only_forbids_rat_even_without_opposite_occurrences() {
    let strict = Limits { profile: LratProfile::RupOnly, ..Limits::default() };
    let general = Limits { profile: LratProfile::RupRat, ..Limits::default() };
    for (cnf, drat) in [(square(), text(b"3 0\n1 0\n0\n")), rat()] {
        assert_eq!(elaborate(&cnf, &drat, strict), Err(Error::RatForbidden));
        let (proof, _) = elaborate(&cnf, &drat, general).unwrap();
        let wire = proof.to_bytes(general).unwrap();
        assert_eq!(wire[48], 2);
        assert_eq!(proof.to_bytes(strict), Err(Error::RatForbidden));
        assert_eq!(proof.validate(&cnf, strict), Err(Error::RatForbidden));
        assert_eq!(LratArtifact::from_bytes(&cnf, &wire, strict), Err(Error::RatForbidden));
        assert_eq!(LratArtifact::from_bytes(&cnf, &wire, general).unwrap(), proof);
    }
}

#[test]
fn strict_rup_round_trip_has_the_same_wire_and_requires_a_final_empty_step() {
    let cnf = square();
    let strict = Limits { profile: LratProfile::RupOnly, ..Limits::default() };
    let drat = text(b"1 2 0\nd 1 2 0\n1 0\n0\n");
    let (a, _) = elaborate(&cnf, &drat, strict).unwrap();
    let mut bytes = a.to_bytes(strict).unwrap();
    assert_eq!(&bytes[..4], b"SLR1");
    assert_eq!(&bytes[4..36], &a.original.sha256);
    assert_eq!(&bytes[36..40], &cnf.num_vars().to_le_bytes());
    assert_eq!(&bytes[40..48], &(cnf.num_clauses() as u64).to_le_bytes());
    assert_eq!(bytes[48], 1);
    assert_eq!(bytes, round_trip(&cnf, &drat).to_bytes(Limits::default()).unwrap());
    assert_eq!(LratArtifact::from_bytes(&cnf, &bytes, strict).unwrap(), a);
    a.validate(&cnf, strict).unwrap();
    assert_eq!(LratArtifact::from_bytes(&cnf, &bytes[..48], strict), Err(Error::MissingEmptyClause));
    bytes.push(0);
    bytes.extend(1u64.to_le_bytes());
    assert_eq!(LratArtifact::from_bytes(&cnf, &bytes, strict), Err(Error::AfterEmptyClause));
}

#[test]
fn pivot_tautology_requires_coverage_and_a_rup_resolvent_until_deleted() {
    let mut cnf = square();
    cnf.add_dimacs_clause(&[3, -3]);
    let limits = Limits::default();
    // SLR1 resolves [3] with [3, -3] to [3], not a tautology. Clause 5
    // cannot be skipped or justified by an empty chain while active.
    assert_eq!(elaborate(&cnf, &text(b"3 0\n1 0\n0\n"), limits), Err(Error::InvalidRat));
    let mut proof = round_trip(&cnf, &text(b"d 3 -3 0\n3 0\n1 0\n0\n"));
    assert_eq!(proof.steps.remove(0), LratStep::Delete { id: 5 });
    assert_eq!(proof.validate(&cnf, limits), Err(Error::InvalidRat));
    let LratStep::Rat { blocks, .. } = &mut proof.steps[0] else { panic!("expected RAT") };
    blocks.push(RatBlock { opposite: 5, hints: vec![] });
    assert_eq!(proof.validate(&cnf, limits), Err(Error::InvalidHints));
}

#[test]
fn rat_covers_each_opposite_and_only_tautologies_have_empty_hints() {
    let (cnf, proof) = rat();
    let mut a = round_trip(&cnf, &proof);
    let LratStep::Rat { id, clause, blocks } = &mut a.steps[0] else { panic!("expected RAT") };
    assert_eq!(*id, 11);
    assert_eq!(clause[0].to_dimacs(), 3);
    assert_eq!(
        *blocks,
        [
            RatBlock { opposite: 5, hints: vec![] },
            RatBlock { opposite: 6, hints: vec![8] },
            // Under !4 and !6, clause 8 propagates 5 before 9 conflicts.
            RatBlock { opposite: 7, hints: vec![8, 9] },
            RatBlock { opposite: 10, hints: vec![] },
        ]
    );
    blocks.swap(0, 1);
    let general = Limits { profile: LratProfile::RupRat, ..Limits::default() };
    let swapped = a.to_bytes(general).unwrap();
    assert_eq!(LratArtifact::from_bytes(&cnf, &swapped, general), Err(Error::InvalidRat));
    let LratStep::Rat { blocks, .. } = &mut a.steps[0] else { unreachable!() };
    blocks.remove(0);
    assert_eq!(a.validate(&cnf, general), Err(Error::InvalidRat));
    let mut b = round_trip(&cnf, &proof);
    let LratStep::Rat { blocks, .. } = &mut b.steps[0] else { panic!("expected RAT") };
    blocks[1].hints.clear();
    assert_eq!(b.validate(&cnf, Limits::default()), Err(Error::InvalidHints));
}

#[test]
fn deletion_is_lifo_by_literal_set_and_deleted_hints_are_rejected() {
    let cnf = square();
    let mut a = round_trip(&cnf, &text(b"2 1 1 0\n1 2 0\nd 2 1 0\nd 1 2 0\n1 0\n0\n"));
    assert_eq!(a.steps[2..4], [LratStep::Delete { id: 6 }, LratStep::Delete { id: 5 }]);
    let LratStep::Rup { hints, .. } = &mut a.steps[4] else { panic!("expected RUP") };
    assert_eq!(hints, &[1, 3]);
    hints[0] = 5;
    assert_eq!(a.validate(&cnf, Limits::default()), Err(Error::InactiveClause(5)));
    let bytes = a.to_bytes(Limits::default()).unwrap();
    assert_eq!(LratArtifact::from_bytes(&cnf, &bytes, Limits::default()), Err(Error::InactiveClause(5)));
    assert_eq!(elaborate(&cnf, &text(b"d 3 0\n"), Limits::default()), Err(Error::UnknownDeletion));
}

#[test]
fn wire_rejects_corruption_truncation_overflow_and_different_original() {
    let cnf = square();
    let a = round_trip(&cnf, &text(b"1 0\n0\n"));
    let limits = Limits::default();
    let bytes = a.to_bytes(limits).unwrap();
    for end in 0..bytes.len() {
        assert!(LratArtifact::from_bytes(&cnf, &bytes[..end], limits).is_err());
    }
    let mut corrupt = bytes.clone();
    corrupt[65..69].copy_from_slice(&(-1i32).to_le_bytes());
    assert_eq!(LratArtifact::from_bytes(&cnf, &corrupt, limits), Err(Error::InvalidHints));
    corrupt[57..65].fill(255);
    assert_eq!(LratArtifact::from_bytes(&cnf, &corrupt, limits), Err(Error::InvalidWire));
    let mut permuted = Cnf::new();
    for clause in cnf.clauses() {
        permuted.add_clause(&[clause[1], clause[0]]);
    }
    assert_eq!(LratArtifact::from_bytes(&permuted, &bytes, limits), Err(Error::OriginalMismatch));
}

#[test]
fn incomplete_invalid_and_satisfiable_inputs_have_no_refutation() {
    let limits = Limits::default();
    for bytes in [&b"a\x01\x00"[..], b"a\x80\x00", b"a\x80\x80\x80\x80\x10\x00", b"d\x82", b"z\0"] {
        let bad = DratArtifact { format: DratFormat::Binary, bytes: bytes.to_vec() };
        assert_eq!(elaborate(&square(), &bad, limits), Err(Error::InvalidDrat));
    }
    for bytes in [&b"-2147483648 0"[..], b"1", b"d", b"-0", b"1 x 0"] {
        assert_eq!(elaborate(&square(), &text(bytes), limits), Err(Error::InvalidDrat));
    }
    assert_eq!(elaborate(&square(), &text(b"1 0\n"), limits), Err(Error::MissingEmptyClause));
    assert_eq!(elaborate(&square(), &text(b"1 0\n0\n0\n"), limits), Err(Error::AfterEmptyClause));
    let mut sat = Cnf::new();
    sat.add_dimacs_clause(&[-1, 2]);
    assert_eq!(elaborate(&sat, &text(b"1 0\n0\n"), limits), Err(Error::InvalidRat));
    assert_eq!(elaborate(&sat, &text(b"0\n"), limits), Err(Error::InvalidHints));
}

#[test]
fn literal_visit_limit_includes_hashing_singleton_keys() {
    let mut cnf = Cnf::new();
    cnf.add_dimacs_clause(&[1]);
    cnf.add_dimacs_clause(&[-1]);
    let limits = Limits { max_literal_visits: 8, ..Limits::default() };
    assert_eq!(elaborate(&cnf, &text(b"0\n"), limits), Err(Error::Budget(Limit::LiteralVisits)));
}

#[test]
fn duplicate_key_comparisons_count_on_insert_and_delete() {
    let mut cnf = Cnf::new();
    for unit in [1, 1, -1] {
        cnf.add_dimacs_clause(&[unit]);
    }
    // Four visits per inserted unit, three propagation visits and three
    // for the original identity. Deleting a copy costs seven but saves one
    // propagation visit: both content lookup and ID removal compare keys.
    for (proof, exact) in [(text(b"0\n"), 18), (text(b"d 1 0\n0\n"), 24)] {
        for max_literal_visits in [15, exact - 1] {
            let limits = Limits { max_literal_visits, ..Limits::default() };
            assert_eq!(elaborate(&cnf, &proof, limits), Err(Error::Budget(Limit::LiteralVisits)));
        }
        let limits = Limits { max_literal_visits: exact, ..Limits::default() };
        assert_eq!(elaborate(&cnf, &proof, limits).unwrap().1.literal_visits, exact);
    }
}

#[test]
fn valid_wire_reports_operational_limits_not_malformed_counts() {
    for (cnf, drat) in [(square(), text(b"1 0\n0\n")), rat()] {
        let bytes = round_trip(&cnf, &drat).to_bytes(Limits::default()).unwrap();
        let limits = Limits { max_emitted_hints: 1, ..Limits::default() };
        assert_eq!(LratArtifact::from_bytes(&cnf, &bytes, limits), Err(Error::Budget(Limit::EmittedHints)));
        // At most five visits per original literal, before the first addition.
        let limits = Limits { max_literal_visits: 5 * cnf.num_lits(), ..Limits::default() };
        assert_eq!(LratArtifact::from_bytes(&cnf, &bytes, limits), Err(Error::Budget(Limit::LiteralVisits)));
    }
}

#[test]
fn public_encoders_reject_out_of_range_raw_literals() {
    for code in [u32::MAX, u32::MAX - 1] {
        let lit = Lit::from_code(code);
        let mut cnf = Cnf::new();
        cnf.add_clause(&[lit]);
        assert_eq!(OriginalClauseIdentity::for_cnf(&cnf), Err(Error::InvalidLiteral));
        let mut proof = round_trip(&square(), &text(b"1 0\n0\n"));
        let LratStep::Rup { clause, .. } = &mut proof.steps[0] else { panic!("expected RUP") };
        clause[0] = lit;
        assert_eq!(proof.to_bytes(Limits::default()), Err(Error::InvalidLiteral));
    }
}

#[test]
fn all_nine_budgets_are_inclusive_and_fail_closed() {
    let (cnf, proof) = rat();
    let (artifact, s) = elaborate(&cnf, &proof, Limits::default()).unwrap();
    let exact = Limits {
        profile: LratProfile::RupRat,
        max_input_bytes: s.input_bytes,
        max_clauses: s.clauses,
        max_variables: s.variables,
        max_active_occurrences: s.active_occurrences,
        max_literal_visits: s.literal_visits,
        max_resolvent_size: s.resolvent_size,
        max_propagation_steps: s.propagation_steps,
        max_emitted_hints: s.emitted_hints,
        max_output_bytes: s.output_bytes,
    };
    assert_eq!(elaborate(&cnf, &proof, exact).unwrap(), (artifact, s));
    for (limits, expected) in [
        (Limits { max_input_bytes: s.input_bytes - 1, ..exact }, Limit::InputBytes),
        (Limits { max_clauses: s.clauses - 1, ..exact }, Limit::Clauses),
        (Limits { max_variables: s.variables - 1, ..exact }, Limit::Variables),
        (Limits { max_active_occurrences: s.active_occurrences - 1, ..exact }, Limit::ActiveOccurrences),
        (Limits { max_literal_visits: s.literal_visits - 1, ..exact }, Limit::LiteralVisits),
        (Limits { max_resolvent_size: s.resolvent_size - 1, ..exact }, Limit::ResolventSize),
        (Limits { max_propagation_steps: s.propagation_steps - 1, ..exact }, Limit::PropagationSteps),
        (Limits { max_emitted_hints: s.emitted_hints - 1, ..exact }, Limit::EmittedHints),
        (Limits { max_output_bytes: s.output_bytes - 1, ..exact }, Limit::OutputBytes),
    ] {
        assert_eq!(elaborate(&cnf, &proof, limits), Err(Error::Budget(expected)));
    }
}
