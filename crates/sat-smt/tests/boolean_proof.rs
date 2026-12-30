//! Portable Boolean proofs for exactly the captured, typed constraints.

use sat_smt::proof::{
    BooleanProof, BooleanProofError as Error, BooleanProofMode as Mode, BooleanProofOutcome as Outcome, CircuitError,
    ElaborationError, ElaborationLimit, ElaborationLimits as Limits, IndexPremise, LratArtifact, LratProfile, LratStep,
    ProofLimit, ProofProfile, ProofQuery, ReadIndex, TheoryRule, TheorySymbol,
};
use sat_smt::{ForwardConfig, Solver, Sort, Term, VisibleDiffFormula};
use sat_types::check_model;
use std::io::{self, Write};

fn capture(s: &Solver, assumptions: &[Term]) -> ProofQuery {
    s.proof_query(assumptions, &[], ProofProfile::default()).unwrap()
}

fn refute(query: &ProofQuery, mode: Mode) -> Box<BooleanProof> {
    let limits = Limits::default();
    let proof = match query.prove_boolean(mode, limits) {
        Outcome::Unsat(proof) => proof,
        other => panic!("expected a refutation, got {other:?}"),
    };
    assert_eq!(proof.canonical.query(), query);
    assert_eq!(proof.canonical.original(), proof.lrat.original);
    let bytes = proof.lrat.to_bytes(limits).unwrap();
    assert_eq!(proof.stats.output_bytes, bytes.len());
    assert_eq!(LratArtifact::from_bytes(proof.canonical.cnf(), &bytes, limits).unwrap(), proof.lrat);
    proof
}

fn refuted(s: &Solver, assumptions: &[Term]) -> Box<BooleanProof> {
    refute(&capture(s, assumptions), Mode::RupOriented)
}

fn abstract_sat(s: &Solver, assumptions: &[Term]) {
    let query = capture(s, assumptions);
    let outcome = query.prove_boolean(Mode::General, Limits::default());
    let Outcome::AbstractionSat(model) = outcome else { panic!("expected abstraction SAT: {outcome:?}") };
    check_model(query.canonical_cnf().unwrap().cnf(), &model).unwrap();
}

fn distinct(s: &mut Solver, a: Term, b: Term) -> Term {
    let eq = s.eq(a, b);
    s.not(eq)
}

#[test]
fn exact_units_include_assumptions_preserve_duplicates_and_exclude_outputs() {
    let mut s = Solver::new();
    let x = s.declare_bool("x");
    let y = s.declare_bool("y");
    let nx = s.not(x);
    let unused = s.declare_bool("unused");
    s.assert(x);
    s.push();
    s.assert(y);
    let query = s.proof_query(&[nx, y, nx], &[unused], ProofProfile::default()).unwrap();
    s.pop(1);
    let proof = refute(&query, Mode::General);
    let cnf = proof.canonical.cnf();
    assert_eq!(cnf.num_vars(), 3);
    let units: Vec<_> = cnf
        .clauses()
        .map(|clause| {
            assert_eq!(clause.len(), 1);
            clause[0].to_dimacs()
        })
        .collect();
    assert_eq!(units, [1, 2, 3, -2, 3, -2]);
    assert_eq!(proof.canonical.bits(query.requested_outputs()[0]), None);
    assert_eq!(proof.canonical.original(), refute(&query, Mode::RupOriented).canonical.original());
    let base = capture(&s, &[]);
    let Outcome::Sat(model) = base.prove_boolean(Mode::General, Limits::default()) else { panic!("SAT base") };
    check_model(base.canonical_cnf().unwrap().cnf(), &model).unwrap();
    assert_eq!(
        proof.lrat.validate(base.canonical_cnf().unwrap().cnf(), Limits::default()),
        Err(ElaborationError::OriginalMismatch)
    );
}

#[test]
fn producer_and_elaborator_share_the_64_mib_payload_default() {
    let producer = ProofProfile::default();
    let limits = Limits::default();
    assert_eq!(producer.max_origin_bytes, 64 << 20);
    assert_eq!(producer.max_evidence_bytes, 64 << 20);
    assert_eq!(limits.max_input_bytes, 64 << 20);
    assert_eq!(limits.max_output_bytes, 64 << 20);
    assert_eq!(limits.profile, LratProfile::RupRat);
}

#[test]
fn general_cdcl_emits_factoring_rat_while_rup_mode_does_not() {
    // Five objects cannot occupy four distinct slots. The negative binary
    // cliques admit profitable 2x3 factoring after root simplification.
    let mut s = Solver::new();
    let rows: Vec<Vec<_>> = (0..5).map(|p| (0..4).map(|h| s.declare_bool(&format!("p{p}_{h}"))).collect()).collect();
    for (p, row) in rows.iter().enumerate() {
        let some = s.or(row);
        s.assert(some);
        for earlier in &rows[..p] {
            for (&a, &b) in row.iter().zip(earlier) {
                let both = s.and2(a, b);
                let disjoint = s.not(both);
                s.assert(disjoint);
            }
        }
    }
    let q = capture(&s, &[]);
    let rup = refute(&q, Mode::RupOriented);
    assert!(rup.lrat.steps.iter().all(|step| !matches!(step, LratStep::Rat { .. })));
    let general = refute(&q, Mode::General);
    let strict = Limits { profile: LratProfile::RupOnly, ..Limits::default() };
    assert_eq!(general.profile, LratProfile::RupRat);
    assert_eq!(general.lrat.validate(general.canonical.cnf(), strict), Err(ElaborationError::RatForbidden));
    let Outcome::Unsat(proof) = q.prove_boolean(Mode::General, strict) else { panic!("strict RUP proof") };
    assert_eq!(proof.profile, LratProfile::RupOnly);
    proof.lrat.validate(proof.canonical.cnf(), strict).unwrap();
    assert_eq!(general.canonical.original(), rup.canonical.original());
    assert!(general.lrat.steps.iter().any(|step| matches!(step, LratStep::Rat { clause, blocks, .. }
        if clause[0].var().index() >= general.canonical.cnf().num_vars() as usize && blocks.len() >= 2)));
}

#[test]
fn word_circuits_match_small_complete_domains_including_overshifts() {
    for w in [1u32, 3] {
        let mask = (1u64 << w) - 1;
        let signed = |x: u64| ((x << (64 - w)) as i64) >> (64 - w);
        for x in 0..=mask {
            for y in 0..=mask {
                let mut s = Solver::new();
                let a = s.declare_bv("a", w);
                let b = s.declare_bv("b", w);
                let cx = s.bv_u64(x, w);
                let cy = s.bv_u64(y, w);
                let ax = s.eq(a, cx);
                let by = s.eq(b, cy);
                s.assert(ax);
                s.assert(by);
                let pred = s.bvult(a, b);
                let constant = s.bv_u64(2, w);
                let upper = s.extract(a, w - 1, w - 1);
                let words = [
                    (s.bvnot(a), !x, w),
                    (s.bvneg(a), x.wrapping_neg(), w),
                    (s.bvand(a, b), x & y, w),
                    (s.bvor(a, b), x | y, w),
                    (s.bvxor(a, b), x ^ y, w),
                    (s.bvadd(a, b), x + y, w),
                    (s.bvsub(a, b), x.wrapping_sub(y), w),
                    (s.bvmul(a, b), x * y, w),
                    (s.bvshl(a, b), x << y, w),
                    (s.bvlshr(a, b), x >> y, w),
                    (s.bvashr(a, b), (signed(x) >> y) as u64, w),
                    (s.bvshl(a, constant), x << (2 & mask), w),
                    (s.ite(pred, a, b), x.min(y), w),
                    (s.zext(a, 2), x, w + 2),
                    (s.sext(a, 2), signed(x) as u64, w + 2),
                    (s.concat(a, b), (x << w) | y, 2 * w),
                    (upper, x >> (w - 1), 1),
                ];
                let mut facts = Vec::new();
                for (term, expected, width) in words {
                    let value = s.bv_u64(expected & ((1 << width) - 1), width);
                    facts.push(s.eq(term, value));
                }
                for (term, expected) in [
                    (pred, x < y),
                    (s.bvule(a, b), x <= y),
                    (s.bvslt(a, b), signed(x) < signed(y)),
                    (s.bvsle(a, b), signed(x) <= signed(y)),
                ] {
                    facts.push(if expected { term } else { s.not(term) });
                }
                let all = s.and(&facts);
                let wrong = s.not(all);
                let q = capture(&s, &[all]);
                assert!(
                    matches!(q.prove_boolean(Mode::RupOriented, Limits::default()), Outcome::Sat(_)),
                    "{w} {x} {y}"
                );
                refuted(&s, &[wrong]);
            }
        }
    }
}

#[test]
fn read_over_write_requires_the_correct_premise() {
    let mut s = Solver::new();
    let array = s.declare_array("a", 3, 4);
    let i = s.declare_bv("i", 3);
    let j = s.declare_bv("j", 3);
    let value = s.declare_bv("v", 4);
    let written = s.store(array, i, value);
    let read = s.select(written, j);
    let old = s.select(array, j);
    let same = s.eq(i, j);
    let different = s.not(same);
    let not_value = distinct(&mut s, read, value);
    let changed = distinct(&mut s, read, old);
    for (premise, mismatch, kind) in
        [(same, not_value, IndexPremise::Equal), (different, changed, IndexPremise::Disequal)]
    {
        let proof = refuted(&s, &[premise, mismatch]);
        let theory = proof.canonical.theory();
        assert!(theory.fresh.iter().any(|v| matches!(v.symbol, TheorySymbol::OneSidedAbstraction(_))));
        assert!(
            theory
                .lemmas
                .iter()
                .any(|l| matches!(l.rule, TheoryRule::ReadOverWrite { premise, .. } if premise == kind))
        );
        abstract_sat(&s, &[mismatch]);
    }
}

#[test]
fn extensionality_has_distinct_private_indices_and_instantiates_retained_reads() {
    let mut s = Solver::new();
    let a = s.declare_array("a", 3, 2);
    let b = s.declare_array("b", 3, 2);
    let c = s.declare_array("c", 3, 2);
    let i = s.declare_bv("i", 3);
    let ab = s.eq(a, b);
    let bc = s.eq(b, c);
    let ac = distinct(&mut s, a, c);
    let proof = refuted(&s, &[ab, bc, ac]);
    let t = proof.canonical.theory();
    let witnesses: Vec<_> = t.fresh.iter().filter(|v| matches!(v.symbol, TheorySymbol::Witness(_))).collect();
    assert_eq!(witnesses.len(), 3);
    for witness in witnesses {
        assert_eq!(witness.width, 3);
        let TheorySymbol::Witness(id) = witness.symbol else { unreachable!() };
        assert!(t.lemmas.iter().any(|l| l.rule == TheoryRule::ExtensionalityWitness { equality: id }));
        assert_eq!(
            t.lemmas
                .iter()
                .filter(
                    |l| matches!(l.rule, TheoryRule::EqInstantiation { index: ReadIndex::Witness(k), .. } if k == id)
                )
                .count(),
            3
        );
    }
    for pair in t.fresh.windows(2) {
        assert!(pair[0].first.index() + pair[0].width as usize <= pair[1].first.index());
    }
    let ai = s.select(a, i);
    let bi = s.select(b, i);
    let mismatch = distinct(&mut s, ai, bi);
    let proof = refuted(&s, &[ab, mismatch]);
    assert!(
        proof
            .canonical
            .theory()
            .lemmas
            .iter()
            .any(|l| matches!(l.rule, TheoryRule::EqInstantiation { index: ReadIndex::Term(_), .. }))
    );
    abstract_sat(&s, &[ac]);
}

#[test]
fn same_base_and_same_function_require_consistency_but_shadow_declarations_do_not() {
    let mut s = Solver::new();
    let a = s.declare_array("a", 3, 3);
    let i = s.declare_bv("i", 3);
    let j = s.declare_bv("j", 3);
    let p = s.declare_bool("p");
    let ai = s.select(a, i);
    let aj = s.select(a, j);
    let equal = s.eq(i, j);
    let diff = distinct(&mut s, ai, aj);
    let read = refuted(&s, &[equal, diff]);
    assert!(read.canonical.theory().lemmas.iter().any(|l| matches!(l.rule, TheoryRule::ReadConsistency { .. })));
    let f = s.declare_fun("f", &[Sort::BitVec(3), Sort::Bool], Sort::BitVec(4));
    let g = s.declare_fun("f", &[Sort::BitVec(3), Sort::Bool], Sort::BitVec(4));
    let fi = s.apply(f, &[i, p]);
    let fj = s.apply(f, &[j, p]);
    let gj = s.apply(g, &[j, p]);
    let diff = distinct(&mut s, fi, fj);
    let proof = refuted(&s, &[equal, diff]);
    assert!(proof.canonical.theory().lemmas.iter().any(|l| matches!(l.rule, TheoryRule::Congruence { .. })));
    let shadow = distinct(&mut s, fi, gj);
    abstract_sat(&s, &[equal, shadow]);
}

#[test]
fn guarded_stores_and_constant_arrays_use_guarded_consequences() {
    let mut s = Solver::new();
    let g = s.declare_bool("g");
    let zero = s.bv_zero(4);
    let one = s.bv_u64(1, 4);
    let i = s.declare_bv("i", 3);
    let base = s.const_array(3, zero);
    let store = s.store(base, i, one);
    let guarded = s.ite(g, store, base);
    let changed = distinct(&mut s, guarded, base);
    let off = s.not(g);
    let proof = refuted(&s, &[off, changed]);
    let lemmas = &proof.canonical.theory().lemmas;
    assert!(lemmas.iter().any(|l| matches!(l.rule, TheoryRule::ConstArray(_))));
    assert!(lemmas.iter().any(|l| matches!(l.rule, TheoryRule::ArrayIte(_))));
    abstract_sat(&s, &[g, changed]);
}

#[test]
fn overlapping_copy_wraparound_and_finite_support_fallback() {
    let mut s = Solver::new();
    let base = s.declare_array("m", 3, 4);
    let start = s.declare_bv("p", 3);
    let max = s.bv_u64(7, 3);
    let wraps = s.eq(start, max);
    let one = s.bv_u64(1, 3);
    let next = s.bvadd(start, one);
    let last = s.bvadd(next, one);
    let first_byte = s.select(base, start);
    let original_next = s.select(base, next);
    let once = s.store(base, next, first_byte);
    let copied = s.select(once, next);
    let forward = s.store(once, last, copied);
    let snapshot = s.store(once, last, original_next);
    let changed = distinct(&mut s, forward, snapshot);
    let equal_bytes = s.eq(first_byte, original_next);
    let unequal_bytes = s.not(equal_bytes);
    refuted(&s, &[wraps, equal_bytes, changed]);
    abstract_sat(&s, &[wraps, unequal_bytes, changed]);
    let zero = s.bv_zero(3);
    let wrapped = s.select(once, zero);
    let mismatch = distinct(&mut s, wrapped, first_byte);
    refuted(&s, &[wraps, mismatch]);
    let cap = ForwardConfig { max_support: 0, ..ForwardConfig::default() };
    let diff = s.visible_ram_diff_or_witness(forward, snapshot, "k", &cap, |t, _| t.tt());
    let VisibleDiffFormula::PositiveWitness { term, .. } = diff else { panic!("requires positive fallback") };
    refuted(&s, &[wraps, equal_bytes, term]);
    // A negated positive witness is NOT equality: k can miss the changed byte.
    let miss = s.not(term);
    abstract_sat(&s, &[wraps, unequal_bytes, miss]);
}

struct MirrorFailure {
    on_write: bool,
    kind: io::ErrorKind,
}

impl Write for MirrorFailure {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.on_write { Err(self.kind.into()) } else { Ok(data.len()) }
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.on_write { Ok(()) } else { Err(self.kind.into()) }
    }
}

#[test]
fn interrupted_writer_and_elaboration_limits_cannot_publish_drat() {
    let mut s = Solver::new();
    let x = s.declare_bool("x");
    let nx = s.not(x);
    let q = capture(&s, &[x, nx]);
    for (on_write, kind) in
        [(false, io::ErrorKind::Interrupted), (false, io::ErrorKind::FileTooLarge), (true, io::ErrorKind::FileTooLarge)]
    {
        let writer = Box::new(MirrorFailure { on_write, kind });
        let outcome = q.prove_boolean_with_writer(Mode::General, Limits::default(), writer);
        assert!(matches!(outcome, Outcome::UnsatWithoutProof(Error::Writer(e)) if e.kind() == kind));
    }
    for (limits, expected) in [
        (Limits { max_input_bytes: 0, ..Limits::default() }, ElaborationLimit::InputBytes),
        (Limits { max_emitted_hints: 0, ..Limits::default() }, ElaborationLimit::EmittedHints),
        (Limits { max_output_bytes: 0, ..Limits::default() }, ElaborationLimit::OutputBytes),
    ] {
        assert!(
            matches!(q.prove_boolean(Mode::General, limits), Outcome::UnsatWithoutProof(Error::Elaboration(ElaborationError::Budget(limit))) if limit == expected)
        );
    }
    refute(&q, Mode::General);
}

#[test]
fn unsupported_and_bounded_queries_have_no_invented_verdict() {
    let mut s = Solver::new();
    let x = s.declare_bv("x", 8);
    let y = s.declare_bv("y", 8);
    let q = s.bvudiv(x, y);
    let root = s.eq(q, x);
    let unsupported = capture(&s, &[root]);
    assert!(matches!(
        unsupported.prove_boolean(Mode::General, Limits::default()),
        Outcome::Incomplete(Error::Circuit(CircuitError::Unsupported(_)))
    ));
    let less = s.bvult(x, y);
    for (profile, expected) in [
        (ProofProfile { require_original: true, ..ProofProfile::default() }, CircuitError::MissingOriginBridge),
        (
            ProofProfile { max_evidence_bytes: 1, ..ProofProfile::default() },
            CircuitError::Budget(ProofLimit::EvidenceBytes),
        ),
        (ProofProfile { max_proof_ticks: 1, ..ProofProfile::default() }, CircuitError::Budget(ProofLimit::ProofTicks)),
    ] {
        let query = s.proof_query(&[less], &[], profile).unwrap();
        assert_eq!(query.canonical_cnf().unwrap_err(), expected);
    }
}
