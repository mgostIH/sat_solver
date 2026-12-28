//! W1-S: the proof subject is the exact current check, never the last verdict.

use sat_smt::proof::{
    BooleanRefutation, CertifiedQueryResult, Declaration, DerivationEvent, EvidenceResult, ExpressionEvent,
    OriginExprId, OriginOp, ProofError, ProofLimit, ProofNodeId, ProofOrigin, ProofProfile, ProofQuery, ProofResult,
    ProofSink, QueryId, Unsupported,
};
use sat_smt::{BvVal, Config, Endian, Kind, Reason, RomTable, SolveResult, Solver, Sort, Term, UnsatCert};
use sat_types::Status;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fail {
    Begin,
    Expression,
    Derive,
    Finish,
    WrongId,
}

/// Record only committed transactions. A failed stage must retire its ID
/// even when a later check uses exactly the same expressions.
#[derive(Default)]
struct Recorder {
    fail: Option<Fail>,
    cancel_on_derive: Option<Arc<AtomicBool>>,
    query: Option<ProofQuery>,
    pending: Option<QueryId>,
    next: u64,
    expressions: usize,
    derivations: usize,
    aborted: usize,
    committed: Vec<ProofResult>,
}

impl Recorder {
    fn attempt(&self, stage: Fail) -> Result<(), ProofError> {
        if self.fail == Some(stage) {
            return Err(io::Error::other("short proof write").into());
        }
        Ok(())
    }
}

impl ProofSink for Recorder {
    fn begin_query(&mut self, query: &ProofQuery) -> Result<QueryId, ProofError> {
        self.attempt(Fail::Begin)?;
        let id = QueryId(self.next);
        self.next += 1;
        assert_eq!(self.pending.replace(id), None);
        self.query = Some(query.clone());
        self.expressions = 0;
        Ok(id)
    }

    fn expression(&mut self, event: ExpressionEvent<'_>) -> Result<OriginExprId, ProofError> {
        self.attempt(Fail::Expression)?;
        assert_eq!(self.pending, Some(event.query));
        assert_eq!(event.id.index(), self.expressions);
        assert!(event.expression.args.iter().all(|i| i.index() < self.expressions));
        self.expressions += 1;
        if self.fail == Some(Fail::WrongId) {
            return Ok(self.query.as_ref().unwrap().assumptions()[0]);
        }
        Ok(event.id)
    }

    fn derive(&mut self, event: DerivationEvent<'_>) -> Result<ProofNodeId, ProofError> {
        self.attempt(Fail::Derive)?;
        assert_eq!(self.pending, Some(event.query));
        assert_eq!(self.expressions, self.query.as_ref().unwrap().expressions().len());
        sat_testkit::rup::check_drat(event.cnf, std::str::from_utf8(event.drat).unwrap()).unwrap();
        self.derivations += 1;
        if let Some(flag) = &self.cancel_on_derive {
            flag.store(true, Ordering::Relaxed);
        }
        Ok(ProofNodeId(self.derivations as u64))
    }

    fn finish_query(&mut self, result: ProofResult) -> Result<(), ProofError> {
        let query = self.pending.take().unwrap();
        if let ProofResult::Aborted(id) = result {
            assert_eq!(id, query);
            self.aborted += 1;
        } else {
            self.attempt(Fail::Finish)?;
            self.committed.push(result);
        }
        Ok(())
    }
}

fn probe(s: &mut Solver, assumptions: &[Term], sink: &mut Recorder) -> CertifiedQueryResult {
    s.check_sat_with_proof(assumptions, &[], ProofProfile::default(), Some(sink))
}

fn contradiction() -> (Solver, Term, Term) {
    let mut s = Solver::new();
    let x = s.declare_bool("x");
    let nx = s.not(x);
    s.assert(x);
    (s, x, nx)
}

fn replay(result: &CertifiedQueryResult) -> &BooleanRefutation {
    assert!(matches!(result.solve, SolveResult::Unsat(_)));
    let EvidenceResult::Complete(proof) = &result.evidence else { panic!("{:?}", result.evidence) };
    sat_testkit::rup::check_drat(proof.cnf(), std::str::from_utf8(proof.drat()).unwrap()).unwrap();
    proof
}

#[test]
fn assumptions_alone_are_explicit_units_and_outputs_are_not_constraints() {
    let mut s = Solver::new();
    let x = s.declare_bool("x");
    let nx = s.not(x);
    let word = s.declare_bv("out", 13);
    let mut sink = Recorder::default();
    let result = s.check_sat_with_proof(&[x, nx], &[word, x], ProofProfile::default(), Some(&mut sink));
    let proof = replay(&result);
    let query = proof.query();
    assert_eq!(query, sink.query.as_ref().unwrap());
    assert!(query.assertions().is_empty());
    assert_eq!(query.declarations().len(), 2);
    assert_eq!(query.assumptions().len(), 2);
    assert_eq!(query.requested_outputs()[1], query.assumptions()[0]);
    assert_eq!(query.expressions()[query.requested_outputs()[0].index()].sort, Sort::BitVec(13));
    let cnf = proof.cnf();
    assert_eq!(cnf.num_vars(), 2);
    for (i, id) in query.assumptions().iter().enumerate() {
        let unit = cnf.clause(cnf.num_clauses() - 2 + i);
        assert_eq!(unit.len(), 1);
        assert_eq!(unit[0].to_dimacs(), 1 + id.index() as i32);
    }
    assert!(s.assertions().is_empty());
    assert_eq!(sink.committed, [ProofResult::Refutation { query: QueryId(0), node: ProofNodeId(1) }]);
}

#[test]
fn family_probe_refutation_is_not_a_proof_of_the_base() {
    let (mut s, x, nx) = contradiction();
    s.begin_family();
    let mut sink = Recorder::default();
    let bad = probe(&mut s, &[nx], &mut sink);
    let proof = replay(&bad);
    assert_eq!(proof.query().assertions().len(), 1);
    assert_eq!(proof.query().assumptions().len(), 1);
    let good = probe(&mut s, &[], &mut sink);
    assert!(matches!(good.evidence, EvidenceResult::ValidatedModel));
    assert_eq!(good.solve.model().unwrap().eval_bool(&s, x), Some(true));
    assert_eq!(good.solve.model().unwrap().eval_bool(&s, nx), Some(false));
    let base = sink.query.as_ref().unwrap();
    assert_ne!(base.identity(), proof.query().identity());
    assert!(base.assumptions().is_empty());
    assert_eq!(sink.derivations, 1);
    assert_eq!(sink.committed.last(), Some(&ProofResult::ValidatedModel(QueryId(1))));
    let again = probe(&mut s, &[nx], &mut sink);
    let again = replay(&again);
    assert_eq!(proof.query().identity(), again.query().identity());
    assert_eq!(proof.cnf(), again.cnf());
    assert_eq!(proof.drat(), again.drat());
}

#[test]
fn eager_cnf_and_model_use_the_same_call_local_word_roots() {
    let mut s = Solver::new();
    let x = s.declare_bv("x", 5);
    let zero = s.bv_zero(5);
    let one = s.bv_u64(1, 5);
    let a = s.eq(x, zero);
    let b = s.eq(x, one);
    let local = s.certified_cnf_assuming(&[b], 0).unwrap();
    s.assert(a);
    let mut sat = sat_cdcl::Solver::default();
    sat.add_cnf(local.cnf());
    assert_eq!(sat.solve(), Status::Sat);
    let bits: Vec<_> = local.cnf().vars().map(|v| sat.model_value(v.positive()) == Some(true)).collect();
    let model = s.certified_model(&local, &bits).unwrap();
    assert_eq!(model.eval_bool(&s, b), Some(true));
    assert_eq!(model.eval_bool(&s, a), Some(false));
    let both = s.certified_cnf_assuming(&[b], 0).unwrap();
    sat_testkit::rup::check_drup(both.cnf(), "0\n").unwrap();
    let base = s.certified_cnf(0).unwrap();
    assert!(sat_testkit::rup::check_drup(base.cnf(), "0\n").is_err());
    assert_eq!(s.assertions(), &[a]);
}

#[test]
fn pop_and_reset_drop_old_roots_and_preserve_scope_boundaries() {
    let (mut s, x, nx) = contradiction();
    let profile = ProofProfile::default();
    let initial = s.proof_query(&[], &[], profile).unwrap();
    s.push();
    let pushed = s.proof_query(&[], &[], profile).unwrap();
    assert_ne!(initial.identity(), pushed.identity());
    s.push();
    s.assert(nx);
    let mut sink = Recorder::default();
    let bad = probe(&mut s, &[], &mut sink);
    let saved = replay(&bad).query();
    assert_eq!(saved.scope_starts(), &[1, 1]);
    assert_eq!(saved.assertions().len(), 2);
    s.pop(1);
    let good = probe(&mut s, &[], &mut sink);
    assert_eq!(good.solve.model().unwrap().eval_bool(&s, x), Some(true));
    assert_eq!(sink.query.as_ref().unwrap().identity(), pushed.identity());
    s.assert(nx);
    s.push();
    let nested = s.proof_query(&[], &[], profile).unwrap();
    assert_eq!(saved.assertions(), nested.assertions());
    assert_ne!(saved.identity(), nested.identity());
    s.pop(2);
    assert_eq!(s.proof_query(&[], &[], profile).unwrap().identity(), initial.identity());
    s.reset_assertions();
    let empty = probe(&mut s, &[], &mut sink);
    assert!(matches!(empty.evidence, EvidenceResult::ValidatedModel));
    assert!(sink.query.as_ref().unwrap().expressions().is_empty());
    assert_eq!(sink.derivations, 1);
}

#[test]
fn cancellation_before_capture_and_after_derivation_cannot_publish() {
    let (mut s, _, nx) = contradiction();
    let stop = Arc::new(AtomicBool::new(true));
    s.set_terminate_flag(stop.clone());
    let mut sink = Recorder { cancel_on_derive: Some(stop.clone()), ..Recorder::default() };
    let early = probe(&mut s, &[nx], &mut sink);
    assert!(matches!(early.solve, SolveResult::Unknown(Reason::Incomplete(_))));
    assert!(matches!(early.evidence, EvidenceResult::Failed(ProofError::Cancelled)));
    assert!(sink.query.is_none());
    stop.store(false, Ordering::Relaxed);
    let late = probe(&mut s, &[nx], &mut sink);
    assert!(matches!(late.solve, SolveResult::Unsat(_)));
    assert!(matches!(late.evidence, EvidenceResult::Failed(ProofError::Cancelled)));
    assert_eq!((sink.derivations, sink.aborted), (1, 1));
    assert!(sink.committed.is_empty());
    sink.cancel_on_derive = None;
    stop.store(false, Ordering::Relaxed);
    replay(&probe(&mut s, &[nx], &mut sink));
    assert_eq!(sink.committed, [ProofResult::Refutation { query: QueryId(1), node: ProofNodeId(2) }]);
}

#[test]
fn failed_writes_including_the_final_commit_are_not_complete_proofs() {
    let (mut s, _, nx) = contradiction();
    for fail in [Fail::Begin, Fail::Expression, Fail::Derive, Fail::Finish, Fail::WrongId] {
        let mut sink = Recorder { fail: Some(fail), ..Recorder::default() };
        let result = probe(&mut s, &[nx], &mut sink);
        assert!(matches!(result.solve, SolveResult::Unsat(_)));
        if fail == Fail::WrongId {
            assert!(matches!(result.evidence, EvidenceResult::Failed(ProofError::WrongExpressionId)));
        } else {
            let EvidenceResult::Failed(ProofError::Writer(error)) = result.evidence else {
                panic!("lost writer error")
            };
            assert_eq!(error.to_string(), "short proof write");
        }
        assert!(sink.pending.is_none() && sink.committed.is_empty());
        sink.fail = None;
        replay(&probe(&mut s, &[nx], &mut sink));
    }
}

#[test]
fn disabled_collection_does_no_proof_work_and_preserves_ordinary_checks() {
    let (mut plain, _, not_plain) = contradiction();
    let (mut off, x, not_off) = contradiction();
    let profile = ProofProfile {
        require_original: true,
        max_origin_nodes: 0,
        max_origin_bytes: 0,
        max_evidence_bytes: 0,
        max_proof_ticks: 0,
    };
    for bad in [true, false] {
        let ordinary = plain.check_sat_assuming(if bad { std::slice::from_ref(&not_plain) } else { &[] });
        let assumptions = if bad { std::slice::from_ref(&not_off) } else { &[] };
        let result = off.check_sat_with_proof(assumptions, &[not_off], profile, None);
        assert_eq!(result.solve.status(), ordinary.status());
        if !bad {
            assert_eq!(result.solve.model().unwrap().eval_bool(&off, x), Some(true));
        }
        assert!(matches!(result.evidence, EvidenceResult::NotRequested));
        assert_eq!((result.work.origin_nodes, result.work.origin_bytes, result.work.evidence_bytes), (0, 0, 0));
        assert_eq!(result.work.proof_cdcl_ticks, 0);
        assert_eq!(off.last_check_telemetry(), plain.last_check_telemetry());
        assert_eq!(off.len(), plain.len());
    }
}

#[test]
fn unknown_does_not_trigger_a_proof_solve() {
    let (mut s, _, nx) = contradiction();
    s.config_mut().term_limit = 0;
    let mut sink = Recorder::default();
    let result = probe(&mut s, &[nx], &mut sink);
    assert!(matches!(result.solve, SolveResult::Unknown(Reason::TermLimit)));
    assert!(matches!(result.evidence, EvidenceResult::NoProof));
    assert_eq!(sink.committed, [ProofResult::NoProof(QueryId(0))]);
    assert_eq!((sink.derivations, result.work.proof_cdcl_ticks), (0, 0));
}

#[test]
fn exact_limits_succeed_and_short_limits_preserve_the_logical_verdict() {
    let (mut s, _, nx) = contradiction();
    let mut sink = Recorder::default();
    let baseline = probe(&mut s, &[nx], &mut sink);
    let proof = replay(&baseline);
    let work = baseline.work;
    assert_eq!(work.origin_nodes, proof.query().expressions().len());
    assert_eq!(
        work.evidence_bytes,
        proof.cnf().num_lits() * size_of::<sat_types::Lit>()
            + proof.cnf().num_clauses() * size_of::<usize>()
            + proof.drat().len()
    );
    let exact = ProofProfile {
        max_origin_nodes: work.origin_nodes,
        max_origin_bytes: work.origin_bytes,
        max_evidence_bytes: work.evidence_bytes,
        ..ProofProfile::default()
    };
    let bounded = s.check_sat_with_proof(&[nx], &[], exact, Some(&mut sink));
    assert_eq!(replay(&bounded).query().identity(), proof.query().identity());
    for (profile, limit) in [
        (ProofProfile { max_origin_nodes: work.origin_nodes - 1, ..exact }, ProofLimit::OriginNodes),
        (ProofProfile { max_origin_bytes: work.origin_bytes - 1, ..exact }, ProofLimit::OriginBytes),
        (ProofProfile { max_evidence_bytes: 0, ..exact }, ProofLimit::EvidenceBytes),
        (ProofProfile { max_evidence_bytes: work.evidence_bytes - 1, ..exact }, ProofLimit::EvidenceBytes),
        (ProofProfile { max_proof_ticks: 0, ..exact }, ProofLimit::ProofTicks),
    ] {
        let mut sink = Recorder::default();
        let result = s.check_sat_with_proof(&[nx], &[], profile, Some(&mut sink));
        assert!(matches!(result.solve, SolveResult::Unsat(_)));
        assert!(matches!(result.evidence, EvidenceResult::Failed(ProofError::BudgetExceeded(why)) if why == limit));
        assert!(result.work.origin_nodes <= profile.max_origin_nodes);
        assert!(result.work.origin_bytes <= profile.max_origin_bytes);
        assert!(result.work.evidence_bytes <= profile.max_evidence_bytes);
        assert!(sink.committed.is_empty() && sink.pending.is_none());
    }
}

#[test]
fn payload_caps_cover_repeated_roots_names_constants_and_shared_roms() {
    let mut s = Solver::new();
    let x = s.declare_bool(&"x".repeat(4096));
    let word = s.bv_ones(65535);
    let rom = s.add_rom(RomTable::new(1, vec![1u8; 4096]));
    let array = s.rom_array(rom, 12, None);
    let tt = s.tt();
    let cap = ProofProfile { max_origin_bytes: 1024, ..ProofProfile::default() };
    for outputs in [&[x][..], &[word], &[array], &[tt; 1024]] {
        let err = s.proof_query(&[], outputs, cap).unwrap_err();
        assert!(matches!(err, ProofError::BudgetExceeded(ProofLimit::OriginBytes)));
    }
    let snapshot = s.proof_query(&[tt; 6], &[tt; 6], cap).unwrap();
    assert_eq!(snapshot.expressions().len(), 1);
    assert_eq!(snapshot.assumptions(), snapshot.requested_outputs());
}

fn typed_snapshot(noise: bool, rom_byte: u8, high: u64) -> ProofQuery {
    let mut s = Solver::new();
    if noise {
        s.declare_bool("dead");
        s.bv_u64(1234, 33);
        s.declare_fun("unused", &[Sort::Bool], Sort::Bool);
        s.add_rom(RomTable::new(0, vec![9u8]));
    }
    let x = s.declare_bv("x", 8);
    let f = s.declare_fun("f", &[Sort::BitVec(8)], Sort::Bool);
    let fx = s.apply(f, &[x]);
    let rom = s.add_rom(RomTable::new(42, vec![rom_byte, 4]));
    let read = s.rom_read(rom, x, 2, Endian::Big);
    let wide = s.bv(BvVal::from_limbs(128, &[7, high]));
    s.proof_query(&[fx], &[read, wide], ProofProfile::default()).unwrap()
}

#[test]
fn structural_identity_ignores_arena_slots_but_not_payloads_or_binding() {
    let a = typed_snapshot(false, 23, 9);
    let b = typed_snapshot(true, 23, 9);
    assert_eq!(a.identity(), b.identity());
    assert_eq!(a.identity().fingerprint(), b.identity().fingerprint());
    assert_ne!(a.identity(), typed_snapshot(false, 22, 9).identity());
    assert_ne!(a.identity(), typed_snapshot(false, 23, 8).identity());
    assert!(matches!(&a.declarations()[1], Declaration::Function { name, domain, range: Sort::Bool, .. }
        if name.as_ref() == "f" && domain.as_ref() == [Sort::BitVec(8)]));
    let mut s = Solver::new();
    let x = s.declare_bool("same");
    let y = s.declare_bool("same");
    let f = s.declare_fun("same", &[Sort::Bool], Sort::Bool);
    let g = s.declare_fun("same", &[Sort::Bool], Sort::Bool);
    let fx = s.apply(f, &[x]);
    let gx = s.apply(g, &[x]);
    let profile = ProofProfile::default();
    let snap = |roots: &[Term], outputs: &[Term]| s.proof_query(roots, outputs, profile).unwrap();
    let first = snap(&[x], &[]);
    assert_ne!(first.identity(), snap(&[y], &[]).identity());
    assert_ne!(snap(&[fx], &[]).identity(), snap(&[gx], &[]).identity());
    assert_ne!(snap(&[x, y], &[]).identity(), snap(&[y, x], &[]).identity());
    assert_ne!(first.identity(), snap(&[], &[x]).identity());
    s.assert(x);
    assert_ne!(first.identity(), s.proof_query(&[], &[], profile).unwrap().identity());
}

#[test]
fn folded_input_has_no_pre_rewrite_authority() {
    let mut s = Solver::new();
    let x = s.declare_bool("source");
    let nx = s.not(x);
    let folded = s.and2(x, nx);
    s.assert(folded);
    let mut sink = Recorder::default();
    let profile = ProofProfile { require_original: true, ..ProofProfile::default() };
    let result = s.check_sat_with_proof(&[], &[], profile, Some(&mut sink));
    assert!(matches!(result.solve, SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert!(matches!(result.evidence, EvidenceResult::Unsupported(Unsupported::MissingOriginBridge)));
    assert_eq!(sink.derivations, 0);
    let q = sink.query.as_ref().unwrap().clone();
    assert_eq!(q.origin(), ProofOrigin::OptimizedTerms);
    assert!(q.declarations().is_empty());
    assert!(matches!(q.expressions()[0].op, OriginOp::Builtin(Kind::Bool(false))));
    let result = probe(&mut s, &[], &mut sink);
    assert_eq!(replay(&result).query().identity(), q.identity());
}

#[test]
fn unsupported_linear_contradiction_never_exports_an_smt_flag_as_a_proof() {
    let mut s = Solver::new();
    let x = s.declare_bv("x", 5);
    let three = s.bv_u64(3, 5);
    let product = s.bvmul(x, three);
    let nine = s.bv_u64(9, 5);
    let twelve = s.bv_u64(12, 5);
    let a = s.eq(product, nine);
    let b = s.eq(product, twelve);
    s.assert(a);
    let mut sink = Recorder::default();
    let result = probe(&mut s, &[b], &mut sink);
    assert!(matches!(result.solve, SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert_eq!(s.stats().linear_unsat, 1);
    assert!(matches!(result.evidence, EvidenceResult::Unsupported(Unsupported::NonBoolean)));
    assert_eq!(sink.committed, [ProofResult::Unsupported { query: QueryId(0), reason: Unsupported::NonBoolean }]);
    assert_eq!((sink.derivations, result.work.evidence_bytes), (0, 0));
    assert!(result.work.linear_work > 0);
    assert_eq!(result.work.linear_work, s.last_check_telemetry().linear_work);
    assert_eq!(result.work.gf2_packed_work, 0);
}

#[test]
fn packed_work_is_not_charged_twice_or_carried_to_the_next_query() {
    let mut s = Solver::with_config(Config { linear: None, gate_limit: 0, ..Config::default() });
    let xs: Vec<_> = (0..257).map(|i| s.declare_bv(&format!("p{i}"), 4)).collect();
    let left = xs.iter().copied().reduce(|a, b| s.bvxor(a, b)).unwrap();
    let right = xs.iter().rev().copied().reduce(|a, b| s.bvxor(a, b)).unwrap();
    let eq = s.eq(left, right);
    let ne = s.not(eq);
    let mut sink = Recorder::default();
    let result = probe(&mut s, &[ne], &mut sink);
    assert!(matches!(result.solve, SolveResult::Unsat(_)));
    assert!(matches!(result.evidence, EvidenceResult::Unsupported(Unsupported::NonBoolean)));
    let last = s.last_check_telemetry();
    assert!(last.gf2_packed_proofs > 0 && result.work.gf2_packed_work > 0);
    assert_eq!(result.work.gf2_packed_work, last.gf2_packed_work);
    assert_eq!(result.work.linear_work + result.work.gf2_packed_work, last.linear_work);
    assert_eq!(result.work.linear_work, 0);
    let next = probe(&mut s, &[], &mut sink);
    assert!(matches!(next.evidence, EvidenceResult::ValidatedModel));
    assert_eq!((next.work.linear_work, next.work.gf2_packed_work), (0, 0));
    assert_eq!(s.stats().linear_work, result.work.gf2_packed_work);
    assert_eq!(s.telemetry().gf2_packed_work, s.stats().linear_work);
}

#[test]
fn boolean_definitions_are_exact_not_just_an_unsatisfiable_cnf() {
    let mut s = Solver::new();
    let [c, x, y] = ["c", "x", "y"].map(|name| s.declare_bool(name));
    let mux = s.ite(c, x, y);
    let nc = s.not(c);
    let left = s.and2(c, x);
    let right = s.and2(nc, y);
    let expanded = s.or2(left, right);
    let bad = s.xor(mux, expanded);
    let result = probe(&mut s, &[bad], &mut Recorder::default());
    let proof = replay(&result);
    let cnf = proof.cnf();
    let nodes = proof.query().expressions();
    let mut valid = 0;
    for assignment in 0..1usize << nodes.len() {
        let bit = |i| assignment & (1usize << i) != 0;
        let clauses_hold = cnf
            .clauses()
            .take(cnf.num_clauses() - 1)
            .all(|clause| clause.iter().any(|lit| bit(lit.var().index()) == lit.is_positive()));
        let definitions_hold = nodes.iter().enumerate().all(|(i, e)| {
            let arg = |j: usize| bit(e.args[j].index());
            let value = match e.op {
                OriginOp::Variable(_) => return true,
                OriginOp::Builtin(Kind::And) => arg(0) && arg(1),
                OriginOp::Builtin(Kind::Or) => arg(0) || arg(1),
                OriginOp::Builtin(Kind::Not) => !arg(0),
                OriginOp::Builtin(Kind::Xor) => arg(0) != arg(1),
                OriginOp::Builtin(Kind::Ite) => {
                    if arg(0) {
                        arg(1)
                    } else {
                        arg(2)
                    }
                }
                _ => panic!("unexpected operator {:?}", e.op),
            };
            bit(i) == value
        });
        assert_eq!(definitions_hold, clauses_hold, "assignment {assignment:b}");
        valid += usize::from(clauses_hold);
    }
    assert_eq!(valid, 8);
}
