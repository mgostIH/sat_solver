//! W1-S: the proof subject is the exact current check, never the last verdict.

use sat_smt::proof::{
    BooleanRefutation, CertifiedQueryResult, Declaration, DerivationEvent, EvidenceResult, ExpressionEvent,
    OriginExprId, OriginOp, ProofError, ProofInterrupt, ProofLimit, ProofNodeId, ProofOrigin, ProofPhase, ProofProfile,
    ProofQuery, ProofResult, ProofSink, QueryId, Refutation, Unsupported,
};
use sat_smt::{BvVal, Config, Endian, Format, Kind, Reason, RomTable, SolveResult, Solver, Sort, Term, UnsatCert};
use sat_types::Status;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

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
    fail_abort: bool,
    interrupt: Option<ProofInterrupt>,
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
    fn interrupt(&self) -> Option<ProofInterrupt> {
        self.interrupt.clone()
    }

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
        assert_eq!(self.query.as_ref(), Some(event.refutation.query()));
        if let Refutation::Boolean(proof) = event.refutation {
            sat_testkit::rup::check_drat(proof.cnf(), std::str::from_utf8(proof.drat()).unwrap()).unwrap();
        }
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
            if self.fail_abort {
                return Err(io::Error::other("rollback failed").into());
            }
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
    assert!(matches!(result.solve(), SolveResult::Unsat(_)));
    let EvidenceResult::Complete(Refutation::Boolean(proof)) = result.evidence() else {
        panic!("{:?}", result.evidence())
    };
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
    assert!(matches!(good.evidence(), EvidenceResult::ValidatedModel));
    assert_eq!(good.solve().model().unwrap().eval_bool(&s, x), Some(true));
    assert_eq!(good.solve().model().unwrap().eval_bool(&s, nx), Some(false));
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
fn certified_model_rejects_another_arena_even_with_identical_slots() {
    let mut source = Solver::new();
    let x = source.declare_bool("x");
    let cnf = source.certified_cnf_assuming(&[x], 0).unwrap();
    let bits = vec![true; cnf.cnf().num_vars() as usize];
    let model = source.certified_model(&cnf, &bits).unwrap();
    assert_eq!(model.eval_bool(&source, x), Some(true));

    let mut other = Solver::new();
    let y = other.declare_bool("y");
    assert_eq!(x.index(), y.index());
    assert!(matches!(other.certified_model(&cnf, &bits), Err(Reason::Internal(_))));
}

#[test]
fn certified_model_requires_exact_assignment_length() {
    let mut s = Solver::new();
    let x = s.declare_bool("x");
    let nx = s.not(x);
    let cnf = s.certified_cnf_assuming(&[nx], 0).unwrap();
    let mut sat = sat_cdcl::Solver::default();
    sat.add_cnf(cnf.cnf());
    assert_eq!(sat.solve(), Status::Sat);
    let mut bits: Vec<_> = cnf.cnf().vars().map(|v| sat.model_value(v.positive()) == Some(true)).collect();
    let model = s.certified_model(&cnf, &bits).unwrap();
    assert_eq!(model.eval_bool(&s, x), Some(false));
    let (&last, truncated) = bits.split_last().unwrap();
    assert!(!last);
    assert!(matches!(s.certified_model(&cnf, truncated), Err(Reason::Internal(_))));
    bits.push(false);
    assert!(matches!(s.certified_model(&cnf, &bits), Err(Reason::Internal(_))));
}

#[test]
fn solve_forwarding_does_not_replace_the_proof_subject() {
    let mut s = Solver::new();
    let m = s.declare_array("m", 8, 8);
    let [i, j, x] = ["i", "j", "x"].map(|n| s.declare_bv(n, 8));
    let stored = s.store(m, i, x);
    let read = s.select(stored, j);
    let hit = s.eq(i, j);
    let old = s.select(m, j);
    let expected = s.ite(hit, x, old);
    let same = s.eq(read, expected);
    let bad = s.not(same);
    let original = s.proof_query(&[bad], &[], ProofProfile::default()).expect("capture");
    let mut sink = Recorder::default();
    let unsat = probe(&mut s, &[bad], &mut sink);
    assert!(matches!(unsat.solve(), SolveResult::Unsat(_)));
    assert_eq!(s.last_check_telemetry().solve_forward.rewritten, 1);
    assert_eq!(sink.query.as_ref(), Some(&original));
    assert!(original.expressions().iter().any(|e| e.op == OriginOp::Builtin(Kind::Store)));
    assert!(original.expressions().iter().any(|e| e.op == OriginOp::Builtin(Kind::Select)));
    assert!(matches!(unsat.evidence(), EvidenceResult::Unsupported(_)));
    assert_eq!(sink.derivations, 0, "a forwarded contradiction is not an origin proof");
    s.reset_engine();
    let sat = probe(&mut s, &[same], &mut sink);
    assert!(matches!(sat.evidence(), EvidenceResult::ValidatedModel));
    assert_eq!(sat.solve().model().expect("checked model").eval_bool(&s, same), Some(true));
}

#[test]
fn eager_array_assumptions_cannot_poison_the_live_arena() {
    let mut s = Solver::new();
    let a = s.declare_array("a", 16, 8);
    let b = s.declare_array("b", 16, 8);
    let same = s.eq(a, b);
    let before = s.len();
    s.set_term_limit(Some(before as u64));
    assert_eq!(s.certified_cnf_assuming(&[same], 0).err(), Some(Reason::TermLimit));
    assert_eq!(s.len(), before);
    assert!(!s.over_limit());
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)));

    let flag = Arc::new(AtomicBool::new(true));
    s.set_terminate_flag(flag.clone());
    s.set_term_limit(Some(Config::default().term_limit));
    assert_eq!(s.certified_cnf_assuming(&[same], 0).err(), Some(Reason::Incomplete("cancelled".into())));
    flag.store(false, Ordering::Relaxed);
    assert_eq!(s.len(), before);
    let cnf = s.certified_cnf_assuming(&[same], 0).unwrap();
    assert_eq!(s.len(), before);
    assert!(s.assertions().is_empty());
    assert_eq!(s.stats().checks, 1);

    // Reuse the fork's first private index in the live arena before decoding.
    let later = s.declare_bool("later");
    let mut sat = sat_cdcl::Solver::default();
    sat.add_cnf(cnf.cnf());
    assert_eq!(sat.solve(), Status::Sat);
    let bits: Vec<_> = cnf.cnf().vars().map(|v| sat.model_value(v.positive()) == Some(true)).collect();
    let model = s.certified_model(&cnf, &bits).unwrap();
    assert_eq!(model.eval_bool(&s, same), Some(true));
    assert!(model.var_value(later).is_none());
    assert_eq!(model.assigned(), [a, b]);
    let different = s.not(same);
    let model = s.check_sat_assuming(&[different]);
    assert_eq!(model.model().unwrap().eval_bool(&s, same), Some(false));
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
    assert_eq!(good.solve().model().unwrap().eval_bool(&s, x), Some(true));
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
    assert!(matches!(empty.evidence(), EvidenceResult::ValidatedModel));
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
    assert!(matches!(early.solve(), SolveResult::Unknown(Reason::Incomplete(_))));
    assert!(matches!(early.evidence(), EvidenceResult::Failed(ProofError::Cancelled)));
    assert!(sink.query.is_none());
    stop.store(false, Ordering::Relaxed);
    let late = probe(&mut s, &[nx], &mut sink);
    assert!(matches!(late.solve(), SolveResult::Unsat(_)));
    assert!(matches!(late.evidence(), EvidenceResult::Failed(ProofError::Cancelled)));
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
        assert!(matches!(result.solve(), SolveResult::Unsat(_)));
        if fail == Fail::WrongId {
            assert!(matches!(result.evidence(), EvidenceResult::Failed(ProofError::WrongExpressionId)));
        } else {
            let EvidenceResult::Failed(ProofError::Writer(error)) = result.evidence() else {
                panic!("lost writer error")
            };
            assert_eq!(error.to_string(), "short proof write");
        }
        assert!(sink.pending.is_none() && sink.committed.is_empty());
        let must_abort = matches!(fail, Fail::Expression | Fail::Derive | Fail::WrongId);
        assert_eq!(sink.aborted, usize::from(must_abort));
        sink.fail = None;
        replay(&probe(&mut s, &[nx], &mut sink));
    }
}

#[test]
fn abort_failure_keeps_the_primary_derivation_error() {
    let (mut s, _, nx) = contradiction();
    let mut sink = Recorder { fail: Some(Fail::Derive), fail_abort: true, ..Recorder::default() };
    let result = probe(&mut s, &[nx], &mut sink);
    assert!(matches!(result.solve(), SolveResult::Unsat(_)));
    let EvidenceResult::Failed(ProofError::AbortFailed { primary, cleanup }) = result.evidence() else {
        panic!("lost one of the two failures")
    };
    assert!(matches!(primary.as_ref(), ProofError::Writer(e) if e.to_string() == "short proof write"));
    assert!(matches!(cleanup.as_ref(), ProofError::Writer(e) if e.to_string() == "rollback failed"));
    assert!(sink.pending.is_none() && sink.committed.is_empty());
    assert_eq!(sink.aborted, 1);
}

fn many_units() -> (Solver, Term) {
    let mut s = Solver::new();
    for _ in 0..4096 {
        let v = s.declare_bool("v");
        s.assert(v);
    }
    let impossible = s.ff();
    (s, impossible)
}

#[test]
fn proof_loading_stops_at_the_tick_limit_before_the_last_clause() {
    let (mut s, impossible) = many_units();
    let variables = s.assertions().len() as u64 + 1;
    for ticks in [1, variables + 25] {
        let profile = ProofProfile { max_proof_ticks: ticks, ..ProofProfile::default() };
        let mut sink = Recorder::default();
        let result = s.check_sat_with_proof(&[impossible], &[], profile, Some(&mut sink));
        assert!(matches!(result.solve(), SolveResult::Unsat(_)));
        assert!(matches!(
            result.evidence(),
            EvidenceResult::Failed(ProofError::BudgetExceeded(ProofLimit::ProofTicks))
        ));
        if ticks == 1 {
            assert_eq!(result.work.proof_cdcl_ticks, 0);
        } else {
            assert!((variables + 1..=ticks).contains(&result.work.proof_cdcl_ticks));
        }
        assert_eq!((sink.derivations, sink.aborted), (0, 1));
    }
}

#[test]
fn mid_load_termination_flag_aborts_without_search_or_publication() {
    let (mut s, impossible) = many_units();
    let stop = Arc::new(AtomicBool::new(false));
    s.set_terminate_flag(stop.clone());
    let polls = Arc::new(AtomicUsize::new(0));
    let count = polls.clone();
    let interrupt: ProofInterrupt = Arc::new(move |phase| {
        assert_eq!(phase, ProofPhase::Loading);
        if count.fetch_add(1, Ordering::Relaxed) == 7 {
            stop.store(true, Ordering::Relaxed);
        }
        // Only the solver's actual termination flag can stop this run.
        false
    });
    let mut sink = Recorder { interrupt: Some(interrupt), ..Recorder::default() };
    let result = probe(&mut s, &[impossible], &mut sink);
    assert!(matches!(result.solve(), SolveResult::Unsat(_)));
    assert!(matches!(result.evidence(), EvidenceResult::Failed(ProofError::Cancelled)));
    assert_eq!(polls.load(Ordering::Relaxed), 8);
    let variables = s.assertions().len() as u64 + 1;
    assert!((variables + 1..variables + 100).contains(&result.work.proof_cdcl_ticks));
    assert_eq!((sink.derivations, sink.aborted), (0, 1));
    assert!(sink.committed.is_empty());
}

#[test]
fn one_wide_root_unit_is_interruptible_inside_its_watch_list() {
    const WIDTH: usize = 4096;
    let mut s = Solver::new();
    let inputs: Vec<_> = (0..WIDTH).map(|_| s.declare_bool("x")).collect();
    let all = s.and(&inputs);
    s.assert(all);
    let impossible = s.ff();
    let base = probe(&mut s, &[impossible], &mut Recorder::default());
    let proof = replay(&base);
    // Variable initialization, WIDTH binary implications and their reverse,
    // the false definition with its propagation, then the asserted AND unit.
    let variables = u64::from(proof.cnf().num_vars());
    let before_fanout = variables + 5 * WIDTH as u64 + (2 * WIDTH as u64 + 3) + 4 + 3;
    assert_eq!(proof.cnf().num_clauses(), WIDTH + 4);
    assert!(base.work.proof_cdcl_ticks >= before_fanout + WIDTH as u64);

    let limit = before_fanout + 64;
    let profile = ProofProfile { max_proof_ticks: limit, ..ProofProfile::default() };
    let mut sink = Recorder::default();
    let result = s.check_sat_with_proof(&[impossible], &[], profile, Some(&mut sink));
    assert!(matches!(result.solve(), SolveResult::Unsat(_)));
    assert!(matches!(result.evidence(), EvidenceResult::Failed(ProofError::BudgetExceeded(ProofLimit::ProofTicks))));
    assert_eq!(result.work.proof_cdcl_ticks, limit);
    assert_eq!((sink.derivations, sink.aborted), (0, 1));
    assert!(sink.committed.is_empty());

    // Set the actual termination flag on a poll within that same fanout.
    // The following in-loop poll must see it before all WIDTH watches run.
    let flag = Arc::new(AtomicBool::new(false));
    s.set_terminate_flag(flag.clone());
    let polls = AtomicUsize::new(0);
    sink.interrupt = Some(Arc::new(move |phase| {
        assert_eq!(phase, ProofPhase::Loading);
        // Two additional growth polls: the AND output and the false constant.
        if polls.fetch_add(1, Ordering::Relaxed) == WIDTH + 6 {
            flag.store(true, Ordering::Relaxed);
        }
        false
    }));
    let result = probe(&mut s, &[impossible], &mut sink);
    assert!(matches!(result.solve(), SolveResult::Unsat(_)));
    assert!(matches!(result.evidence(), EvidenceResult::Failed(ProofError::Cancelled)));
    assert!((before_fanout + 1..before_fanout + WIDTH as u64).contains(&result.work.proof_cdcl_ticks));
    assert_eq!((sink.derivations, sink.aborted), (0, 2));
    assert!(sink.committed.is_empty());
}

fn needs_search() -> Solver {
    // All four assignments to x,y are forbidden. Unit propagation alone
    // cannot see the contradiction before the first CDCL decision.
    let mut s = Solver::new();
    let x = s.declare_bool("x");
    let y = s.declare_bool("y");
    let nx = s.not(x);
    let ny = s.not(y);
    for a in [x, nx] {
        for b in [y, ny] {
            let clause = s.or2(a, b);
            s.assert(clause);
        }
    }
    s
}

#[test]
fn interrupted_subsumption_cannot_publish_its_cleanup_conflict() {
    let mut s = Solver::new();
    let [x, y, z, w, a, b] = ["x", "y", "z", "w", "a", "b"].map(|name| s.declare_bool(name));
    // Shortening yields (!x | y) and (x | y). Self-subsumption enqueues
    // y; propagating it then forces both w and !w.
    let first = s.ite(x, y, z);
    let second = s.or2(x, y);
    let positive = s.ite(y, w, a);
    let nw = s.not(w);
    let negative = s.ite(y, nw, b);
    for root in [first, second, positive, negative] {
        s.assert(root);
    }
    // Keep the candidate loop running until its next interruption poll.
    for _ in 0..2000 {
        let p = s.declare_bool("p");
        let q = s.declare_bool("q");
        let padding = s.or2(p, q);
        s.assert(padding);
    }

    let polls = Arc::new(AtomicUsize::new(0));
    let count = polls.clone();
    let interrupt: ProofInterrupt =
        Arc::new(move |phase| phase == ProofPhase::Solving && count.fetch_add(1, Ordering::Relaxed) == 3);

    // Check that this is the late-UNSAT case, not an ordinary Unknown.
    let completed = probe(&mut s, &[], &mut Recorder::default());
    let cnf = replay(&completed).cnf();
    let mut raw = sat_cdcl::Solver::new(sat_cdcl::Config::baseline()).load_cnf_bounded(cnf).unwrap();
    let callback = interrupt.clone();
    raw.set_terminate_callback(Some(Arc::new(move || callback(ProofPhase::Solving))));
    assert_eq!(raw.solve(), Status::Unsat);
    assert_eq!(polls.swap(0, Ordering::Relaxed), 4);
    assert!(raw.stats().subsume_units > 0);
    assert_eq!(raw.stats().decisions, 0);

    let mut sink = Recorder { interrupt: Some(interrupt), ..Recorder::default() };
    let result = probe(&mut s, &[], &mut sink);
    assert_eq!(polls.load(Ordering::Relaxed), 4);
    assert!(matches!(result.solve(), SolveResult::Unsat(_)));
    assert!(matches!(result.evidence(), EvidenceResult::Failed(ProofError::Cancelled)));
    assert_eq!((sink.derivations, sink.aborted), (0, 1));
    assert!(sink.pending.is_none() && sink.committed.is_empty());
}

#[test]
fn one_shot_interruption_inside_proof_solve_is_not_tick_exhaustion() {
    let mut s = needs_search();
    // Locate the final search poll without pinning how often preprocessing
    // (including backward subsumption) checks for interruption.
    let total = Arc::new(AtomicUsize::new(0));
    let observed = total.clone();
    let count: ProofInterrupt = Arc::new(move |phase| {
        if phase == ProofPhase::Solving {
            observed.fetch_add(1, Ordering::Relaxed);
        }
        false
    });
    let mut baseline = Recorder { interrupt: Some(count), ..Recorder::default() };
    let completed = probe(&mut s, &[], &mut baseline);
    replay(&completed);
    assert!(completed.work.proof_cdcl_decisions > 0);

    let stop_at = total.load(Ordering::Relaxed);
    let polls = AtomicUsize::new(0);
    let interrupt: ProofInterrupt =
        Arc::new(move |phase| phase == ProofPhase::Solving && polls.fetch_add(1, Ordering::Relaxed) + 1 == stop_at);
    let mut sink = Recorder { interrupt: Some(interrupt), ..Recorder::default() };
    let result = probe(&mut s, &[], &mut sink);
    assert!(result.work.proof_cdcl_decisions > 0);
    assert!(matches!(result.solve(), SolveResult::Unsat(_)));
    assert!(matches!(result.evidence(), EvidenceResult::Failed(ProofError::Cancelled)));
    assert_eq!((sink.derivations, sink.aborted), (0, 1));
    assert!(sink.committed.is_empty());
    sink.interrupt = None;
    replay(&probe(&mut s, &[], &mut sink));
}

#[test]
fn disabled_collection_does_no_proof_work_and_preserves_ordinary_checks() {
    let (mut plain, _, not_plain) = contradiction();
    let (mut off, x, not_off) = contradiction();
    let profile = ProofProfile {
        require_original: true,
        max_origin_nodes: 0,
        max_origin_bytes: 0,
        max_declaration_scans: 0,
        max_evidence_bytes: 0,
        max_proof_ticks: 0,
    };
    for bad in [true, false] {
        let ordinary = plain.check_sat_assuming(if bad { std::slice::from_ref(&not_plain) } else { &[] });
        let assumptions = if bad { std::slice::from_ref(&not_off) } else { &[] };
        let result = off.check_sat_with_proof(assumptions, &[not_off], profile, None);
        assert_eq!(result.solve().status(), ordinary.status());
        if !bad {
            assert_eq!(result.solve().model().unwrap().eval_bool(&off, x), Some(true));
        }
        assert!(matches!(result.evidence(), EvidenceResult::NotRequested));
        assert_eq!((result.work.origin_nodes, result.work.origin_bytes, result.work.evidence_bytes), (0, 0, 0));
        assert_eq!(result.work.proof_cdcl_ticks, 0);
        assert_eq!(result.work.declaration_scans, 0);
        assert_eq!(off.last_check_telemetry(), plain.last_check_telemetry());
        assert_eq!(off.len(), plain.len());
    }
}

#[test]
fn unknown_does_not_trigger_a_proof_solve() {
    let (mut s, _, nx) = contradiction();
    s.set_term_limit(Some(0));
    let mut sink = Recorder::default();
    let result = probe(&mut s, &[nx], &mut sink);
    assert!(matches!(result.solve(), SolveResult::Unknown(Reason::TermLimit)));
    assert!(matches!(result.evidence(), EvidenceResult::NoProof));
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
        assert!(matches!(result.solve(), SolveResult::Unsat(_)));
        assert!(matches!(result.evidence(), EvidenceResult::Failed(ProofError::BudgetExceeded(why)) if *why == limit));
        assert!(result.work.origin_nodes <= profile.max_origin_nodes);
        assert!(result.work.origin_bytes <= profile.max_origin_bytes);
        assert!(result.work.evidence_bytes <= profile.max_evidence_bytes);
        assert!(sink.committed.is_empty() && sink.pending.is_none());
    }
}

#[test]
fn exact_cnf_budget_cannot_stage_even_the_empty_drat_clause() {
    let (mut s, _, nx) = contradiction();
    let baseline = probe(&mut s, &[nx], &mut Recorder::default());
    let full = replay(&baseline);
    let cnf_bytes = baseline.work.evidence_bytes - full.drat().len();
    for remaining in [0, 1] {
        let profile = ProofProfile { max_evidence_bytes: cnf_bytes + remaining, ..ProofProfile::default() };
        let mut sink = Recorder::default();
        let result = s.check_sat_with_proof(&[nx], &[], profile, Some(&mut sink));
        assert!(matches!(result.solve(), SolveResult::Unsat(_)));
        assert!(matches!(
            result.evidence(),
            EvidenceResult::Failed(ProofError::BudgetExceeded(ProofLimit::EvidenceBytes))
        ));
        assert_eq!(result.work.evidence_bytes, cnf_bytes);
        assert_eq!(result.work.proof_cdcl_ticks, 0);
        assert_eq!((sink.derivations, sink.aborted), (0, 1));
    }
}

#[test]
fn unbuffered_text_applies_the_output_limit_at_the_first_write() {
    struct Reject(Arc<AtomicUsize>);
    impl io::Write for Reject {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0.fetch_add(data.len(), Ordering::Relaxed);
            Err(io::ErrorKind::FileTooLarge.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let attempts = Arc::new(AtomicUsize::new(0));
    let mut sat = sat_cdcl::Solver::default();
    sat.set_proof(Box::new(Reject(attempts.clone())), sat_cdcl::ProofFormat::UnbufferedText);
    sat.add_clause(&[]);
    assert_eq!(attempts.load(Ordering::Relaxed), b"0\n".len());
    assert_eq!(sat.finish_proof().unwrap_err().kind(), io::ErrorKind::FileTooLarge);
}

#[test]
fn a_longer_than_minimum_drat_stream_cannot_overrun_the_remaining_bytes() {
    let mut s = needs_search();
    let baseline = probe(&mut s, &[], &mut Recorder::default());
    let proof = replay(&baseline);
    assert!(proof.drat().len() > 2);
    let cnf_bytes = baseline.work.evidence_bytes - proof.drat().len();
    let profile = ProofProfile { max_evidence_bytes: cnf_bytes + 2, ..ProofProfile::default() };
    let mut sink = Recorder::default();
    let result = s.check_sat_with_proof(&[], &[], profile, Some(&mut sink));
    assert!(matches!(result.evidence(), EvidenceResult::Failed(ProofError::BudgetExceeded(ProofLimit::EvidenceBytes))));
    assert!(result.work.evidence_bytes <= cnf_bytes + 2);
    assert!(result.work.proof_cdcl_ticks > 0);
    assert_eq!((sink.derivations, sink.aborted), (0, 1));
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
fn unrelated_nan_witnesses_of_the_same_width_do_not_renumber_the_input() {
    let other = Format::new(7, 25).unwrap();
    let snapshot = |noise: bool| {
        let mut s = Solver::new();
        if noise {
            let unused = s.fp_nan(other);
            s.fp_to_ieee(unused);
        }
        let x = s.declare("x", Sort::Fp(Format::F32));
        let bits = s.fp_to_ieee(x);
        s.proof_query(&[], &[bits], ProofProfile::default()).unwrap()
    };
    let a = snapshot(false);
    let b = snapshot(true);
    assert_eq!(a.identity(), b.identity());
    assert_eq!(a.identity().fingerprint(), b.identity().fingerprint());
    assert_eq!(a.declarations()[1], Declaration::NanEncoding(Format::F32));
    let mut s = Solver::new();
    let both = [other, Format::F32].map(|format| {
        let nan = s.fp_nan(format);
        s.fp_to_ieee(nan)
    });
    let query = s.proof_query(&[], &both, ProofProfile::default()).unwrap();
    assert_eq!(query.declarations(), [Declaration::NanEncoding(other), Declaration::NanEncoding(Format::F32)]);
}

#[test]
fn profile_is_not_part_of_the_mathematical_input_identity() {
    let (s, x, nx) = contradiction();
    let a = s.proof_query(&[nx], &[x], ProofProfile::default()).unwrap();
    let alternate = ProofProfile {
        require_original: true,
        max_origin_nodes: 2,
        max_origin_bytes: 4096,
        max_declaration_scans: 1,
        max_evidence_bytes: 0,
        max_proof_ticks: 0,
    };
    let b = s.proof_query(&[nx], &[x], alternate).unwrap();
    assert_ne!(a.profile(), b.profile());
    assert_eq!(a.identity(), b.identity());
    assert_eq!(a.identity().fingerprint(), b.identity().fingerprint());
}

#[test]
fn unindexed_declaration_scans_are_bounded_shared_and_query_local() {
    let mut s = Solver::new();
    let domain = &[Sort::Bool];
    let x = s.declare_bool("x");
    let f = s.declare_fun("f", domain, Sort::Bool);
    let y = s.declare_bool("x");
    let g = s.declare_fun("f", domain, Sort::Bool);
    let fx = s.apply(f, &[x]);
    let gy = s.apply(g, &[y]);
    let no_scan = ProofProfile { max_declaration_scans: 0, ..ProofProfile::default() };
    assert!(matches!(s.proof_query(&[y], &[], no_scan), Err(ProofError::BudgetExceeded(ProofLimit::DeclarationScans))));

    // Two variable and two function slots. Visiting earlier declarations
    // out of order must not scan the same prefix again.
    let mut sink = Recorder::default();
    let short = ProofProfile { max_declaration_scans: 3, ..no_scan };
    let result = s.check_sat_with_proof(&[], &[gy, fx], short, Some(&mut sink));
    assert!(matches!(result.solve(), SolveResult::Sat(_)));
    assert!(matches!(
        result.evidence(),
        EvidenceResult::Failed(ProofError::BudgetExceeded(ProofLimit::DeclarationScans))
    ));
    assert_eq!(result.work.declaration_scans, 3);
    assert!(sink.query.is_none());

    let exact = ProofProfile { max_declaration_scans: 4, ..no_scan };
    let result = s.check_sat_with_proof(&[], &[gy, fx], exact, Some(&mut sink));
    assert!(matches!(result.evidence(), EvidenceResult::ValidatedModel));
    assert_eq!(result.work.declaration_scans, 4);
    let snapshot = sink.query.unwrap();
    assert!(matches!(snapshot.declarations()[0], Declaration::Variable { occurrence: 1, .. }));
    assert!(matches!(snapshot.declarations()[1], Declaration::Function { occurrence: 1, .. }));
    assert!(matches!(
        s.proof_query(&[], &[gy, fx], short),
        Err(ProofError::BudgetExceeded(ProofLimit::DeclarationScans))
    ));

    // Turning indexing on after declarations must cover the existing prefix
    // as well as future shadowing, without changing mathematical identity.
    s.set_proof_origin_index(true);
    let indexed = s.proof_query(&[], &[gy, fx], no_scan).unwrap();
    assert_eq!(indexed.identity(), snapshot.identity());
    let z = s.declare_bool("x");
    let h = s.declare_fun("f", domain, Sort::Bool);
    let hz = s.apply(h, &[z]);
    let latest = s.proof_query(&[hz], &[], no_scan).unwrap();
    assert!(matches!(latest.declarations()[0], Declaration::Variable { occurrence: 2, .. }));
    assert!(matches!(latest.declarations()[1], Declaration::Function { occurrence: 2, .. }));
    s.set_proof_origin_index(false);
    assert!(matches!(s.proof_query(&[hz], &[], exact), Err(ProofError::BudgetExceeded(ProofLimit::DeclarationScans))));
    let scanned = s.proof_query(&[hz], &[], ProofProfile { max_declaration_scans: 6, ..exact }).unwrap();
    assert_eq!(latest.identity(), scanned.identity());
}

#[test]
fn small_snapshots_keep_exact_shadow_ordinals_after_dead_declarations() {
    let mut s = Solver::new();
    s.set_proof_origin_index(true);
    let domain = &[Sort::Bool];
    for _ in 0..32_768 {
        s.declare_bool("dead");
        s.declare_fun("dead", domain, Sort::Bool);
    }
    let x = s.declare_bool("live");
    let f = s.declare_fun("live", domain, Sort::Bool);
    let fx = s.apply(f, &[x]);
    let one = ProofProfile {
        max_origin_nodes: 1,
        max_origin_bytes: 1024,
        max_declaration_scans: 0,
        ..ProofProfile::default()
    };
    let two = ProofProfile { max_origin_nodes: 2, ..one };
    let var = s.proof_query(&[x], &[], one).unwrap();
    let app = s.proof_query(&[fx], &[], two).unwrap();
    assert_eq!(var.expressions().len(), 1);
    assert!(matches!(var.declarations()[0], Declaration::Variable { occurrence: 0, .. }));
    assert!(matches!(app.declarations()[1], Declaration::Function { occurrence: 0, .. }));
    let shadow = s.declare_bool("dead");
    let shadow_fun = s.declare_fun("dead", domain, Sort::Bool);
    let applied = s.apply(shadow_fun, &[shadow]);
    let query = s.proof_query(&[applied], &[], two).unwrap();
    assert!(matches!(query.declarations()[0], Declaration::Variable { occurrence: 32_768, .. }));
    assert!(matches!(query.declarations()[1], Declaration::Function { occurrence: 32_768, .. }));
    assert_ne!(var.identity(), s.proof_query(&[shadow], &[], one).unwrap().identity());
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
    assert!(matches!(result.solve(), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert!(matches!(result.evidence(), EvidenceResult::Unsupported(Unsupported::MissingOriginBridge)));
    assert_eq!(sink.derivations, 0);
    let q = sink.query.as_ref().unwrap().clone();
    assert_eq!(q.origin(), ProofOrigin::OptimizedTerms);
    assert!(q.declarations().is_empty());
    assert!(matches!(q.expressions()[0].op, OriginOp::Builtin(Kind::Bool(false))));
    let result = probe(&mut s, &[], &mut sink);
    assert_eq!(replay(&result).query().identity(), q.identity());
}

#[test]
fn linear_contradiction_exports_a_modular_witness_not_an_smt_flag() {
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
    assert!(matches!(result.solve(), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert_eq!(s.stats().linear_unsat, 1);
    assert!(matches!(result.evidence(), EvidenceResult::Complete(Refutation::Modular(_))));
    assert_eq!(sink.committed, [ProofResult::Refutation { query: QueryId(0), node: ProofNodeId(1) }]);
    assert_eq!(sink.derivations, 1);
    assert!(result.work.evidence_bytes > 0 && result.work.proof_algebraic_ticks > 0);
    assert_eq!(result.work.proof_cdcl_ticks, 0);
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
    assert!(matches!(result.solve(), SolveResult::Unsat(_)));
    assert!(matches!(result.evidence(), EvidenceResult::Complete(Refutation::AffineEquality(_))));
    assert!(result.work.proof_algebraic_ticks > 0);
    assert_eq!(result.work.proof_cdcl_ticks, 0);
    let last = s.last_check_telemetry();
    assert!(last.gf2_packed_proofs > 0 && result.work.gf2_packed_work > 0);
    assert_eq!(result.work.gf2_packed_work, last.gf2_packed_work);
    assert_eq!(result.work.linear_work + result.work.gf2_packed_work, last.linear_work);
    assert_eq!(result.work.linear_work, 0);
    let next = probe(&mut s, &[], &mut sink);
    assert!(matches!(next.evidence(), EvidenceResult::ValidatedModel));
    assert_eq!((next.work.linear_work, next.work.gf2_packed_work), (0, 0));
    assert_eq!(s.stats().linear_work, result.work.gf2_packed_work);
    assert_eq!(s.telemetry().gf2_packed_work, s.stats().linear_work);
}

#[test]
fn mixed_linear_work_is_disjoint_and_shares_one_tick_limit() {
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
    let baseline = probe(&mut s, &[b], &mut sink);
    assert!(matches!(baseline.solve(), SolveResult::Unsat(_)));
    assert!(baseline.work.linear_work > 0);
    assert_eq!(baseline.work.gf2_packed_work, 0);

    let xs: Vec<_> = (0..257).map(|i| s.declare_bv(&format!("v{i}"), 2)).collect();
    let left = xs.iter().copied().reduce(|a, b| s.bvxor(a, b)).unwrap();
    let right = xs.iter().rev().copied().reduce(|a, b| s.bvxor(a, b)).unwrap();
    let same = s.eq(left, right);
    let mixed = probe(&mut s, &[b, same], &mut sink);
    assert!(matches!(mixed.solve(), SolveResult::Unsat(_)));
    assert_eq!(mixed.work.linear_work, baseline.work.linear_work);
    assert!(mixed.work.gf2_packed_work > 0);
    let cost = mixed.work.linear_work + mixed.work.gf2_packed_work;
    assert_eq!(s.last_check_telemetry().linear_work, cost);
    assert_eq!(s.stats().linear_work, baseline.work.linear_work + cost);
    s.set_tick_limit(Some(cost - 1));
    let short = probe(&mut s, &[b, same], &mut sink);
    assert!(matches!(short.solve(), SolveResult::Unknown(Reason::TickLimit)));
    assert_eq!(short.work.gf2_packed_work, mixed.work.gf2_packed_work);
    assert_eq!(short.work.linear_work + 1, mixed.work.linear_work);
    assert_eq!(s.telemetry().linear_work, s.stats().linear_work);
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
