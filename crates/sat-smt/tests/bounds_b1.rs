//! Guarded difference preprocessing. No enumeration, propagation probe or
//! algebraic system can mask a fall-through to the engine in these tests.

use sat_smt::address::classify_address_pair;
use sat_smt::proof::{
    DerivationEvent, EvidenceResult, ExpressionEvent, OriginExprId, ProofError, ProofNodeId, ProofProfile, ProofQuery,
    ProofResult, ProofSink, QueryId,
};
use sat_smt::{AddressRelation, BvVal, Config, Kind, Reason, SolveResult, Solver, Term};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

fn solver() -> Solver {
    Solver::with_config(Config {
        exhaustive_limit: 0,
        prop_steps: 0,
        linear: None,
        eliminate_unconstrained: false,
        ..Config::default()
    })
}

fn before_blast(s: &mut Solver, roots: &[Term]) {
    let answer = s.check_sat_assuming(roots);
    let t = s.last_check_telemetry();
    assert!(matches!(answer, SolveResult::Unsat(_)), "{answer:?}: {t:?}");
    assert_eq!((t.cdcl_calls, t.fresh_gates, t.bounds_cap_exits), (0, 0, 0), "{t:?}");
    assert!(t.bounds_work > 0 && t.bounds_work <= t.linear_work, "{t:?}");
    assert!(t.bounds_discharged + t.bounds_alias_collapsed > 0, "{t:?}");
}

fn validated(s: &Solver, result: &SolveResult, roots: &[Term]) {
    let SolveResult::Sat(m) = result else { panic!("expected SAT, got {result:?}: {:?}", s.last_check_telemetry()) };
    let mut evaluator = m.evaluator(s);
    for &root in s.assertions().iter().chain(roots) {
        assert_eq!(evaluator.eval_bool(root), Some(true), "invalid original root {root:?}");
    }
}

fn counterexample(s: &mut Solver, roots: &[Term]) {
    let answer = s.check_sat_assuming(roots);
    validated(s, &answer, roots);
}

fn changed_byte(s: &mut Solver, ram: Term, write: Term, read: Term) -> Term {
    assert_eq!(classify_address_pair(s, write, read), AddressRelation::MayAlias);
    let value = s.declare_bv("value", 8);
    let store = s.store(ram, write, value);
    let after = s.select(store, read);
    assert_eq!(s.kind(after), Kind::Select);
    let before = s.select(ram, read);
    let same = s.eq(after, before);
    s.not(same)
}

#[test]
fn memmove_unread_source_unread_future_and_copied_range() {
    // Terms limits actual array indices to 64 bits.
    for w in [4, 8, 48, 64] {
        let mut s = solver();
        let [dst, src, i, j, n] = ["dst", "src", "i", "j", "n"].map(|name| s.declare_bv(name, w));
        let ram = s.declare_array("ram", w, 8);
        let dst_end = s.bvadd(dst, n);
        let src_end = s.bvadd(src, n);
        let dst_ok = s.bvule(dst, dst_end);
        let src_ok = s.bvule(src, src_end);
        let i_ok = s.bvult(i, n);
        let j_ok = s.bvult(j, n);
        let write = s.bvadd(dst, i);
        let read = s.bvadd(src, j);
        let copied = s.bvadd(dst, j);
        let clobber = changed_byte(&mut s, ram, write, read);
        let overwrite = changed_byte(&mut s, ram, write, copied);
        let increasing = s.bvule(dst, src);
        let decreasing = s.bvule(src, dst);
        let not_past = s.bvule(i, j);
        let equal = s.eq(i, j);
        let different = s.not(equal);
        let earlier = s.bvult(j, i);
        let unread_source = s.and(&[increasing, not_past, different, clobber]);
        let unread_future = s.and(&[decreasing, earlier, clobber]);
        let copied_range = s.and2(earlier, overwrite);
        let violation = s.or(&[unread_source, unread_future, copied_range]);
        before_blast(&mut s, &[dst_ok, src_ok, i_ok, j_ok, violation]);
        let t = s.last_check_telemetry();
        assert_eq!(t.bounds_alias_collapsed, 3, "{t:?}");
        assert_eq!((t.solve_forward.alias.may_alias, t.solve_forward.nodes, s.stats().conflicts), (0, 0, 0));

        // The boundary byte is not unread. Omitting i != j allows a hit.
        let same_base = s.eq(src, dst);
        counterexample(&mut s, &[dst_ok, src_ok, i_ok, j_ok, same_base, not_past, clobber]);
        assert_eq!(s.last_check_telemetry().bounds_alias_collapsed, 0);
        let zero = s.bv_zero(w);
        let one = s.bv_u64(1, w);
        let max = s.bv_ones(w);
        let pins = [s.eq(src, max), s.eq(dst, zero), s.eq(i, zero), s.eq(j, one)];
        // Missing the source no-wrap condition also permits aliasing.
        counterexample(&mut s, &[increasing, not_past, different, clobber, pins[0], pins[1], pins[2], pins[3]]);
    }
}

#[test]
fn memmove_65_bit_widened_endpoints() {
    let mut s = solver();
    let [dst, src, i, j] = ["dst", "src", "i", "j"].map(|name| s.declare_bv(name, 64));
    let forward = s.bvule(dst, src);
    let future = s.bvult(i, j);
    let [d, a, x, y] = [dst, src, i, j].map(|t| s.zext(t, 1));
    let write = s.bvadd(d, x);
    let read = s.bvadd(a, y);
    let crossed = s.bvuge(write, read);
    before_blast(&mut s, &[forward, future, crossed]);
    let equal = s.eq(i, j);
    counterexample(&mut s, &[forward, equal, crossed]);
}

#[test]
fn rle_72_bit_encoded_runs_doubled_offsets_and_contextual_forwarding() {
    for packed_input in [false, true] {
        let mut s = solver();
        let [runs, k, n] = ["runs", "k", "n"].map(|name| s.declare_bv(name, 64));
        let (j, encoded) = if packed_input {
            let packed = s.declare_bv("packed", 72);
            (s.extract(packed, 71, 8), packed)
        } else {
            let j = s.declare_bv("j", 64);
            let d = s.declare_bv("d", 8);
            (j, s.concat(j, d))
        };
        let zero = s.bv_zero(8);
        let end = s.concat(runs, zero);
        let in_runs = s.bvult(encoded, end);
        let runs_ok = s.bvule(runs, k);
        let k_ok = s.bvule(k, n);
        let half = s.bv_u64(u64::MAX / 2, 64);
        let small = s.bvule(n, half);
        let offset = s.bvadd(j, j);
        let one = s.bv_u64(1, 64);
        let second = s.bvadd(offset, one);
        let cursor = s.bvadd(k, k);
        let crossed = s.bvuge(second, cursor);
        let ram = s.declare_array("ram", 64, 8);
        let changed = changed_byte(&mut s, ram, cursor, offset);
        let violation = s.or2(crossed, changed);
        before_blast(&mut s, &[small, in_runs, runs_ok, k_ok, violation]);
        let t = s.last_check_telemetry();
        assert!(t.bounds_discharged > 0 && t.bounds_alias_collapsed == 1, "{t:?}");
        assert_eq!(s.stats().conflicts, 0);
        // A non-strict encoded interval includes (runs, 0); j may be k.
        let inclusive = s.bvule(encoded, end);
        let same = s.eq(runs, k);
        counterexample(&mut s, &[small, inclusive, same, k_ok, changed]);
    }
}

#[test]
fn crc_window_all_64_offsets_symbolic_k_and_off_by_one() {
    for w in [8, 48, 64, 65, 72] {
        let mut s = solver();
        let [i, n, k] = ["i", "n", "k"].map(|name| s.declare_bv(name, w));
        let valid = s.bvule(i, n);
        let difference = s.bvsub(n, i);
        let chunk = s.bv_u64(64, w);
        let enough = s.bvuge(difference, chunk);
        let offsets: Vec<_> = (0..64)
            .map(|offset| {
                let c = s.bv_u64(offset, w);
                let address = s.bvadd(i, c);
                s.bvuge(address, n)
            })
            .collect();
        let outside = s.or(&offsets);
        before_blast(&mut s, &[valid, enough, outside]);
        assert_eq!(s.last_check_telemetry().bounds_discharged, 64);
        let index = s.bvadd(i, k);
        let crossed = s.bvuge(index, n);
        let inside = s.bvult(k, chunk);
        before_blast(&mut s, &[valid, enough, inside, crossed]);
        let off_by_one = s.bvule(k, chunk);
        let zero = s.bv_zero(w);
        let start = s.eq(i, zero);
        counterexample(&mut s, &[valid, enough, off_by_one, crossed, start]);
        // Omitting i <= n permits a borrowing difference.
        let one = s.bv_u64(1, w);
        let i_one = s.eq(i, one);
        let n_zero = s.eq(n, zero);
        counterexample(&mut s, &[i_one, n_zero, enough, inside, crossed]);
    }
}

#[test]
fn zero_extended_narrow_addition_is_not_widened_arithmetic() {
    for w in [1, 4, 8, 48, 64] {
        let mut s = solver();
        let x = s.declare_bv("x", w);
        let y = s.declare_bv("y", w);
        let sum = s.bvadd(x, y);
        let wrapped = s.zext(sum, 1);
        let xx = s.zext(x, 1);
        let yy = s.zext(y, 1);
        let full = s.bvadd(xx, yy);
        let equal = s.eq(wrapped, full);
        let different = s.not(equal);
        let carry = s.bvult(sum, x);
        let no_carry = s.not(carry);
        before_blast(&mut s, &[no_carry, different]);
        before_blast(&mut s, &[carry, equal]);
        counterexample(&mut s, &[carry, different]);
        counterexample(&mut s, &[no_carry, equal]);
    }
}

#[test]
fn order_and_alias_facts_do_not_cross_disjuncts_or_family_probes() {
    let mut s = solver();
    let [x, y, z] = ["x", "y", "z"].map(|n| s.declare_bv(n, 8));
    let ram = s.declare_array("ram", 8, 8);
    let changed = changed_byte(&mut s, ram, x, z);
    let xy = s.bvule(x, y);
    let yz = s.bvult(y, z);
    let xz = s.eq(x, z);
    let first = s.and2(yz, changed);
    let second = s.and2(xz, changed);
    let either = s.or2(first, second);
    s.assert(xy);
    s.begin_family();
    counterexample(&mut s, &[either]);
    // The first branch proves a miss, the second proves a hit.
    assert_eq!(s.last_check_telemetry().bounds_alias_collapsed, 2);
    before_blast(&mut s, &[yz, changed]);
    counterexample(&mut s, &[xz, changed]);
    assert_eq!(s.last_check_telemetry().bounds_alias_collapsed, 1);
    counterexample(&mut s, &[changed]);
    assert_eq!(s.last_check_telemetry().bounds_alias_collapsed, 0);
    before_blast(&mut s, &[first]);
    counterexample(&mut s, &[either]);
    s.end_family();
    counterexample(&mut s, &[second]);
    assert_eq!(s.telemetry().bounds_alias_collapsed, s.stats().bounds_alias_collapsed);
    assert_eq!(s.telemetry().bounds_work, s.stats().bounds_work);
}

#[test]
fn word_bounds_never_escape_a_negation_or_an_unselected_ite() {
    let mut s = solver();
    let [x, y] = ["x", "y"].map(|n| s.declare_bv(n, 8));
    let lt = s.bvult(x, y);
    let le = s.bvule(x, y);
    let eq = s.eq(x, y);
    let p = s.declare_bool("p");
    let q = s.declare_bool("q");
    let selected = s.ite(p, lt, q);
    let hidden = s.and2(lt, q);
    let negated = s.not(hidden);
    counterexample(&mut s, &[le, eq, selected, negated]);
    // A non-premise comparison below a Boolean mux can be discharged, but
    // its premise must still constrain the model on the next SAT query.
    let routed = s.ite(p, le, q);
    let bad = s.not(routed);
    before_blast(&mut s, &[lt, p, bad]);
    counterexample(&mut s, &[lt, routed]);
}

#[derive(Default)]
struct Recorder {
    started: usize,
    finished: Vec<ProofResult>,
}

impl ProofSink for Recorder {
    fn begin_query(&mut self, _: &ProofQuery) -> Result<QueryId, ProofError> {
        self.started += 1;
        Ok(QueryId(self.started as u64))
    }

    fn expression(&mut self, event: ExpressionEvent<'_>) -> Result<OriginExprId, ProofError> {
        Ok(event.id)
    }

    fn derive(&mut self, _: DerivationEvent<'_>) -> Result<ProofNodeId, ProofError> {
        panic!("no relational derivation can enter this proof stream")
    }

    fn finish_query(&mut self, result: ProofResult) -> Result<(), ProofError> {
        self.finished.push(result);
        Ok(())
    }
}

#[test]
fn proof_sink_bypasses_even_a_cached_family_rewrite_and_capture_failure() {
    let mut s = solver();
    let [x, y] = ["x", "y"].map(|n| s.declare_bv(n, 8));
    let order = s.bvult(x, y);
    let ram = s.declare_array("ram", 8, 8);
    let changed = changed_byte(&mut s, ram, x, y);
    let preserved = s.not(changed);
    s.assert(order);
    s.assert(preserved);
    s.begin_family();
    let profile = ProofProfile::default();
    let ordinary = s.check_sat_with_proof(&[], &[], profile, None);
    validated(&s, ordinary.solve(), &[]);
    assert!(matches!(ordinary.evidence(), EvidenceResult::NotRequested));
    assert_eq!(s.last_check_telemetry().bounds_alias_collapsed, 1);
    let mut sink = Recorder::default();
    let recorded = s.check_sat_with_proof(&[], &[], profile, Some(&mut sink));
    validated(&s, recorded.solve(), &[]);
    assert!(matches!(recorded.evidence(), EvidenceResult::ValidatedModel));
    assert_eq!(sink.finished, [ProofResult::ValidatedModel(QueryId(1))]);
    let t = s.last_check_telemetry();
    assert_eq!((t.bounds_work, t.bounds_alias_collapsed, t.bounds_discharged), (0, 0, 0));
    assert_eq!(t.solve_forward.alias.may_alias, 1, "a proof check must rebuild from the retained input");
    let failed = ProofProfile { max_origin_nodes: 0, ..profile };
    let result = s.check_sat_with_proof(&[order], &[], failed, Some(&mut sink));
    validated(&s, result.solve(), &[order]);
    assert!(matches!(result.evidence(), EvidenceResult::Failed(ProofError::BudgetExceeded(_))));
    assert_eq!(sink.started, 1);
    assert_eq!(s.last_check_telemetry().bounds_work, 0);
    counterexample(&mut s, &[]);
    assert_eq!(s.last_check_telemetry().bounds_alias_collapsed, 1);
}

#[test]
fn bounds_local_cap_vs_tick_limit_cancellation_and_wide_decline() {
    let mut s = solver();
    let mut independent = Vec::new();
    for i in 0..130 {
        let x = s.declare_bv(&format!("x{i}"), 4);
        let y = s.declare_bv(&format!("y{i}"), 4);
        independent.push(s.bvult(x, y));
    }
    counterexample(&mut s, &independent);
    assert_eq!(s.last_check_telemetry().bounds_cap_exits, 1);
    let [x, y, z] = ["x", "y", "z"].map(|name| s.declare_bv(name, 8));
    let cycle = [s.bvult(x, y), s.bvule(y, z), s.bvule(z, x)];
    s.set_tick_limit(Some(4));
    assert!(matches!(s.check_sat_assuming(&cycle), SolveResult::Unknown(Reason::TickLimit)));
    let t = s.last_check_telemetry();
    assert_eq!((t.bounds_work, t.linear_work, t.bounds_cap_exits), (4, 4, 0));
    s.set_tick_limit(None);
    let cancelled = Arc::new(AtomicBool::new(true));
    s.set_terminate_flag(Arc::clone(&cancelled));
    assert!(
        matches!(s.check_sat_assuming(&cycle), SolveResult::Unknown(Reason::Incomplete(why)) if why == "cancelled")
    );
    cancelled.store(false, Ordering::Relaxed);
    before_blast(&mut s, &cycle);
    for w in [73, 128] {
        let word = s.declare_bv("wide", w);
        let high = s.bv(BvVal::from_u128(1u128 << 72, w));
        let order = s.bvuge(word, high);
        counterexample(&mut s, &[order]);
        assert_eq!(s.last_check_telemetry().bounds_work, 0);
    }
}
