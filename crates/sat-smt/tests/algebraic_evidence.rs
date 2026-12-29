//! W2-S1. Replay only the frozen expression DAG and proposed rows. The test
//! consumer uses neither solver terms, the two normalizers, nor elimination.

use sat_smt::gf2_linear::Gf2Vector;
use sat_smt::linear_bridge::{self, BridgeOptions, Direction};
use sat_smt::proof::*;
use sat_smt::{BvVal, Config, Kind, SolveResult, Solver, Term, Terms};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

type Id = OriginExprId;

#[derive(Default)]
struct Sink {
    query: Option<ProofQuery>,
    derives: usize,
    finish: Option<ProofResult>,
    interrupt: Option<ProofInterrupt>,
    fail_write: bool,
}

impl ProofSink for Sink {
    fn begin_query(&mut self, q: &ProofQuery) -> Result<QueryId, ProofError> {
        self.query = Some(q.clone());
        Ok(QueryId(8))
    }

    fn expression(&mut self, event: ExpressionEvent<'_>) -> Result<Id, ProofError> {
        assert_eq!(event.expression, &self.query.as_ref().unwrap().expressions()[event.id.index()]);
        Ok(event.id)
    }

    fn derive(&mut self, event: DerivationEvent<'_>) -> Result<ProofNodeId, ProofError> {
        assert_eq!(self.query.as_ref(), Some(event.refutation.query()));
        assert!(!matches!(event.refutation, Refutation::Boolean(_)));
        self.derives += 1;
        if self.fail_write {
            return Err(std::io::Error::other("short algebraic write").into());
        }
        Ok(ProofNodeId(10))
    }

    fn finish_query(&mut self, result: ProofResult) -> Result<(), ProofError> {
        assert!(self.finish.replace(result).is_none());
        Ok(())
    }

    fn interrupt(&self) -> Option<ProofInterrupt> {
        self.interrupt.clone()
    }
}

fn check(s: &mut Solver, roots: &[Term]) -> CertifiedQueryResult {
    let mut sink = Sink::default();
    let result = s.check_sat_with_proof(roots, &[], ProofProfile::default(), Some(&mut sink));
    match result.evidence() {
        EvidenceResult::Complete(proof) => {
            assert!(matches!(result.solve(), SolveResult::Unsat(_)));
            assert_eq!(sink.query.as_ref(), Some(proof.query()));
            assert_eq!(sink.derives, 1);
            assert_eq!(sink.finish, Some(ProofResult::Refutation { query: QueryId(8), node: ProofNodeId(10) }));
            assert!(result.work.proof_algebraic_ticks > 0 && result.work.evidence_bytes > 0);
        }
        EvidenceResult::ValidatedModel => {
            let model = result.solve().model().unwrap();
            for &root in s.assertions().iter().chain(roots) {
                assert_eq!(model.eval_bool(s, root), Some(true));
            }
            assert_eq!(sink.derives, 0);
            assert_eq!(sink.finish, Some(ProofResult::ValidatedModel(QueryId(8))));
            assert_eq!(result.work.proof_algebraic_ticks, 0);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(result.work.proof_cdcl_ticks, 0);
    assert_eq!(result.work.linear_work + result.work.gf2_packed_work, s.last_check_telemetry().linear_work);
    result
}

fn node(q: &ProofQuery, id: Id) -> &OriginExpr {
    &q.expressions()[id.index()]
}

fn asserted(q: &ProofQuery, target: Id) -> bool {
    let mut stack: Vec<_> = q.assertions().iter().chain(q.assumptions()).copied().collect();
    let mut seen = HashSet::new();
    while let Some(id) = stack.pop() {
        if id == target {
            return true;
        }
        let n = node(q, id);
        if seen.insert(id) && n.op == OriginOp::Builtin(Kind::And) {
            stack.extend(&n.args);
        }
    }
    false
}

fn constant(q: &ProofQuery, id: Id) -> Option<&BvVal> {
    match &node(q, id).op {
        OriginOp::Constant(v) => Some(v),
        _ => None,
    }
}

// A variable-length XOR polynomial. Unlike the producer, no slab, column
// zero, private domain information or solver-local term numbering is used.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Form {
    words: Vec<u64>,
    c: bool,
}

impl Form {
    fn unit(i: usize) -> Self {
        let mut words = vec![0; i / 64 + 1];
        words[i / 64] = 1 << (i % 64);
        Self { words, c: false }
    }

    fn flip(mut self, flip: bool) -> Self {
        self.c ^= flip;
        self
    }

    fn xor(mut self, other: &Self) -> Self {
        self.words.resize(self.words.len().max(other.words.len()), 0);
        for (x, y) in self.words.iter_mut().zip(&other.words) {
            *x ^= y;
        }
        while self.words.last() == Some(&0) {
            self.words.pop();
        }
        self.flip(other.c)
    }
}

#[derive(Clone, Copy)]
enum Op {
    Const(bool),
    Atom,
    Copy(AtomOrigin, bool),
    Xor(AtomOrigin, AtomOrigin, bool),
    Select(AtomOrigin, AtomOrigin, AtomOrigin),
}

fn decode(q: &ProofQuery, key: AtomOrigin) -> Op {
    let n = node(q, key.expr);
    let bit = key.bit;
    let arg = |i: usize, bit| AtomOrigin { expr: n.args[i], bit };
    let width = |i: usize| node(q, n.args[i]).sort.width();
    let val = |i: usize| constant(q, n.args[i]);
    let OriginOp::Builtin(op) = n.op else {
        return constant(q, key.expr).map_or(Op::Atom, |v| Op::Const(v.bit(bit)));
    };
    match op {
        Kind::Bool(v) => Op::Const(v),
        Kind::Not | Kind::BvNot => Op::Copy(arg(0, bit), true),
        Kind::Xor | Kind::BvXor => Op::Xor(arg(0, bit), arg(1, bit), false),
        Kind::BvAdd | Kind::BvSub if bit == 0 => Op::Xor(arg(0, 0), arg(1, 0), false),
        Kind::BvNeg if bit == 0 => Op::Copy(arg(0, 0), false),
        Kind::BvSlt if val(1).is_some_and(BvVal::is_zero) => Op::Copy(arg(0, width(0) - 1), false),
        Kind::Eq if width(0) == 1 => Op::Xor(arg(0, 0), arg(1, 0), true),
        Kind::Extract { lo, .. } => Op::Copy(arg(0, lo + bit), false),
        Kind::Concat if bit < width(1) => Op::Copy(arg(1, bit), false),
        Kind::Concat => Op::Copy(arg(0, bit - width(1)), false),
        Kind::SignExt(_) => Op::Copy(arg(0, bit.min(width(0) - 1)), false),
        Kind::BvAnd | Kind::BvOr => {
            for i in [0, 1] {
                if let Some(mask) = val(i) {
                    let forced = op == Kind::BvOr;
                    return if mask.bit(bit) == forced { Op::Const(forced) } else { Op::Copy(arg(1 - i, bit), false) };
                }
            }
            Op::Atom
        }
        Kind::Ite => match (val(1), val(2)) {
            (Some(a), Some(b)) if a.bit(bit) == b.bit(bit) => Op::Const(a.bit(bit)),
            (Some(_), Some(b)) => Op::Copy(arg(0, 0), b.bit(bit)),
            _ => Op::Select(arg(1, bit), arg(2, bit), arg(0, 0)),
        },
        _ => Op::Atom,
    }
}

#[derive(Default)]
struct Replay {
    forms: HashMap<AtomOrigin, Form>,
    atoms: Vec<AtomOrigin>,
}

impl Replay {
    fn bit(&mut self, q: &ProofQuery, expr: Id, bit: u32) -> Form {
        let root = AtomOrigin { expr, bit };
        let mut stack = vec![(root, false)];
        while let Some((key, ready)) = stack.pop() {
            if self.forms.contains_key(&key) {
                continue;
            }
            let op = decode(q, key);
            if !ready {
                stack.push((key, true));
                match op {
                    Op::Const(_) | Op::Atom => {}
                    Op::Copy(a, _) => stack.push((a, false)),
                    Op::Xor(a, b, _) => stack.extend([(b, false), (a, false)]),
                    Op::Select(t, e, c) => stack.extend([(c, false), (e, false), (t, false)]),
                }
                continue;
            }
            let mut opaque = || {
                let result = Form::unit(self.atoms.len());
                self.atoms.push(key);
                result
            };
            let form = match op {
                Op::Const(c) => Form { c, ..Form::default() },
                Op::Atom => opaque(),
                Op::Copy(a, flip) => self.forms[&a].clone().flip(flip),
                Op::Xor(a, b, flip) => self.forms[&a].clone().xor(&self.forms[&b]).flip(flip),
                Op::Select(t, e, c) => {
                    let diff = self.forms[&t].clone().xor(&self.forms[&e]);
                    if !diff.words.is_empty() {
                        opaque()
                    } else if diff.c {
                        self.forms[&e].clone().xor(&self.forms[&c])
                    } else {
                        self.forms[&e].clone()
                    }
                }
            };
            self.forms.insert(key, form);
        }
        self.forms[&root].clone()
    }
}

fn equality(p: &AffineEqualityEvidence) -> bool {
    let q = &p.query;
    if !asserted(q, p.assertion) || p.normalization_profile != AffineProfile::BitwiseV1 {
        return false;
    }
    let root = node(q, p.assertion);
    let negated = root.op == OriginOp::Builtin(Kind::Not);
    let eq = if negated { node(q, root.args[0]) } else { root };
    if eq.op != OriginOp::Builtin(Kind::Eq) || *eq.args != [p.left, p.right] {
        return false;
    }
    let width = node(q, p.left).sort.width();
    let order = if node(q, p.left).args.is_empty() { [p.right, p.left] } else { [p.left, p.right] };
    let roots = order.into_iter().flat_map(|expr| (0..width).rev().map(move |bit| BitRoot { expr, bit }));
    if !roots.eq(p.demanded_roots.iter().copied()) {
        return false;
    }
    let mut replay = Replay::default();
    for r in &p.demanded_roots {
        replay.bit(q, r.expr, r.bit);
    }
    if replay.atoms != *p.shared_atoms {
        return false;
    }
    let mut diff = |bit| replay.bit(q, p.left, bit).xor(&replay.bit(q, p.right, bit));
    match p.conclusion {
        AffineConclusion::Equal => negated && (0..width).all(|bit| diff(bit) == Form::default()),
        AffineConclusion::Different { bit } => !negated && bit < width && diff(bit) == Form::default().flip(true),
    }
}

// The actual R94 four-lane reflected CRC32C Barrett map, not a narrow analogue.
fn times(t: &mut Terms, x: Term, mut k: u64) -> Term {
    let x = t.zext(x, 128 - t.width(x));
    let mut sum = t.bv_zero(128);
    while k != 0 {
        let amount = t.bv_u64(u64::from(k.trailing_zeros()), 128);
        let column = t.bvshl(x, amount);
        sum = t.bvxor(sum, column);
        k &= k - 1;
    }
    sum
}

fn barrett(t: &mut Terms, z: Term) -> Term {
    let mut x = t.extract(z, 127, 0);
    for lo in [128, 256, 384] {
        let next = t.extract(z, lo + 127, lo);
        let a = t.extract(x, 63, 0);
        let b = t.extract(x, 127, 64);
        let a = times(t, a, 0xf20c_0dfe);
        let b = times(t, b, 0x1_4cd0_0bd6);
        let folded = t.bvxor(a, b);
        x = t.bvxor(folded, next);
    }
    for (bits, factor) in [(64, 0x1_4cd0_0bd6), (32, 0xdd45_aab8)] {
        let n = t.bv_u64(bits, 128);
        let hi = t.bvlshr(x, n);
        let lo = t.extract(x, bits as u32 - 1, 0);
        let product = times(t, lo, factor);
        x = t.bvxor(hi, product);
    }
    let r = t.extract(x, 63, 0);
    let quotient = times(t, r, 0xdea7_13f1);
    let q = t.extract(quotient, 31, 0);
    let correction = times(t, q, 0x1_05ec_76f1);
    let reduced = t.bvxor(x, correction);
    t.extract(reduced, 63, 32)
}

fn crc_query(mutant: bool) -> (Solver, Term) {
    let mut s = Solver::with_config(Config { gate_limit: 0, tick_limit: Some(8_000_000_000), ..Config::default() });
    let z = s.declare_bv("z", 512);
    let left = barrett(&mut s, z);
    let mut columns = [0u32; 512];
    let mut lfsr = 1u32;
    for value in columns.iter_mut().rev() {
        lfsr = (lfsr >> 1) ^ (0x82f6_3b78 & 0u32.wrapping_sub(lfsr & 1));
        *value = lfsr;
    }
    if mutant {
        columns[257] ^= 1 << 11;
    }
    let one = s.bv_u64(1, 1);
    let zero = s.bv_zero(32);
    let mut right = zero;
    for (i, c) in columns.into_iter().enumerate() {
        let bit = s.extract(z, i as u32, i as u32);
        let select = s.eq(bit, one);
        let column = s.bv_u64(u64::from(c), 32);
        let piece = s.ite(select, column, zero);
        right = s.bvxor(right, piece);
    }
    let eq = s.eq(left, right);
    let bad = s.not(eq);
    (s, bad)
}

#[test]
fn r94_barrett_512_to_32_is_a_compact_independently_replayed_identity() {
    let (mut s, bad) = crc_query(false);
    let result = check(&mut s, &[bad]);
    let EvidenceResult::Complete(Refutation::AffineEquality(p)) = result.evidence() else { panic!() };
    assert_eq!(p.conclusion, AffineConclusion::Equal);
    assert_eq!((p.demanded_roots.len(), p.shared_atoms.len()), (64, 512));
    assert!(equality(p));
    assert!(result.work.gf2_packed_work > 0);
    assert!(result.work.evidence_bytes < 8192);
    assert_eq!((result.work.fresh_gates, result.work.cdcl_ticks), (0, 0));
}

#[test]
fn mutated_barrett_column_has_a_concrete_counterexample_not_a_certificate() {
    let (mut s, bad) = crc_query(true);
    let result = check(&mut s, &[bad]);
    assert!(matches!(result.evidence(), EvidenceResult::ValidatedModel));
    assert_eq!(result.work.evidence_bytes, 0);
    assert_eq!(s.last_check_telemetry().gf2_packed_proofs, 0);
}

fn ite_query(nonlinear: bool) -> (Solver, Term, Term, Term) {
    let mut s = Solver::new();
    let x = s.declare_bv("x", 5);
    let y = s.declare_bv("y", 5);
    let mask = s.bv_u64(0b10101, 5);
    let zero = s.bv_zero(5);
    let guard = s.bvslt(x, zero);
    let changed = s.bvxor(if nonlinear { y } else { x }, mask);
    let left = s.ite(guard, changed, x);
    let selector = s.ite(guard, mask, zero);
    let right = s.bvxor(x, selector);
    let eq = s.eq(left, right);
    let bad = s.not(eq);
    (s, left, right, bad)
}

fn ite_proof() -> AffineEqualityEvidence {
    let (mut s, _, _, bad) = ite_query(false);
    let result = check(&mut s, &[bad]);
    let EvidenceResult::Complete(Refutation::AffineEquality(p)) = result.evidence() else { panic!() };
    p.clone()
}

#[test]
fn coincident_ite_coefficients_allow_the_guard_to_flip_only_selected_bits() {
    let p = ite_proof();
    assert!(p.query.expressions().iter().any(|e| e.op == OriginOp::Builtin(Kind::BvSlt)));
    assert_eq!(p.shared_atoms.len(), 5);
    assert!(p.query.expressions().iter().any(
        |e| e.op == OriginOp::Builtin(Kind::Ite) && e.args[1..].iter().all(|&id| constant(&p.query, id).is_none())
    ));
    assert!(equality(&p));
}

#[test]
fn mismatching_ite_coefficients_are_not_a_linear_selector() {
    let (mut s, _, _, bad) = ite_query(true);
    assert!(matches!(check(&mut s, &[bad]).evidence(), EvidenceResult::ValidatedModel));
    // Substitute the actual nonlinear DAG under the original proposal. Even
    // relabelling the two demanded roots cannot prove the identity.
    let mut p = ite_proof();
    p.query = s.proof_query(&[bad], &[], ProofProfile::default()).unwrap();
    p.assertion = p.query.assumptions()[0];
    let eq = node(&p.query, p.assertion).args[0];
    let args = &node(&p.query, eq).args;
    for root in &mut p.demanded_roots {
        root.expr = if root.expr == p.left { args[0] } else { args[1] };
    }
    (p.left, p.right) = (args[0], args[1]);
    let mut replay = Replay::default();
    for root in &p.demanded_roots {
        replay.bit(&p.query, root.expr, root.bit);
    }
    p.shared_atoms = replay.atoms.into_boxed_slice();
    assert!(!equality(&p));
}

#[test]
fn a_different_atom_is_not_the_same_expression_bit() {
    let mut p = ite_proof();
    assert!(equality(&p));
    p.shared_atoms[0].expr = p.left;
    assert!(!equality(&p));
}

#[test]
fn wrong_output_bit_is_rejected_for_both_polarities() {
    let mut p = ite_proof();
    p.demanded_roots[0].bit -= 1;
    assert!(!equality(&p));
    let (mut s, left, right, _) = ite_query(false);
    let flip = s.bv_u64(4, 5);
    let wrong = s.bvxor(right, flip);
    let eq = s.eq(left, wrong);
    let result = check(&mut s, &[eq]);
    let EvidenceResult::Complete(Refutation::AffineEquality(p)) = result.evidence() else { panic!() };
    assert_eq!(p.conclusion, AffineConclusion::Different { bit: 2 });
    assert!(equality(p));
    let mut forged = p.clone();
    forged.conclusion = AffineConclusion::Different { bit: 3 };
    assert!(!equality(&forged));
}

fn pin(s: &mut Solver, term: Term, value: u64) -> Term {
    let width = s.width(term);
    let k = s.bv_u64(value, width);
    s.eq(term, k)
}

#[test]
fn negated_vector_equality_never_supplies_equality_rows() {
    let mut s = Solver::new();
    let x = s.declare_bv("x", 5);
    let y = s.declare_bv("y", 5);
    let eq = s.eq(x, y);
    let ne = s.not(eq);
    let roots = [ne, pin(&mut s, x, 4), pin(&mut s, y, 5)];
    assert!(matches!(check(&mut s, &roots).evidence(), EvidenceResult::ValidatedModel));
    let block = sat_smt::gf2_linear::solve_assertions(&s, &roots, Default::default()).unwrap();
    assert_eq!(block.unextracted(), &[ne]);
    assert!(block.sources().iter().all(|&(t, _)| t != eq && t != ne));
}

fn fact_width(q: &ProofQuery, fact: &WordFact) -> Option<u32> {
    let width = match *fact {
        WordFact::Constant { term, .. } => node(q, term).sort.width(),
        WordFact::Equal { left, right, .. } => {
            if node(q, left).sort != node(q, right).sort {
                return None;
            }
            node(q, left).sort.width()
        }
    };
    (1..=width).contains(&fact.bits()).then_some(width)
}

fn fact_bit(replay: &mut Replay, q: &ProofQuery, fact: &WordFact, bit: u32) -> Option<Form> {
    fact_width(q, fact)?;
    if bit >= fact.bits() {
        return None;
    }
    Some(match fact {
        WordFact::Constant { term, value } => replay.bit(q, *term, bit).flip(value.bit(bit)),
        WordFact::Equal { left, right, .. } => replay.bit(q, *left, bit).xor(&replay.bit(q, *right, bit)),
    })
}

fn imported(proven: &[ProvenExchange], id: ExchangeId, round: usize, direction: Direction) -> Option<&WordFact> {
    let e = proven.get(id.0)?;
    (e.id == id && e.round() < round && e.direction() == direction).then_some(&e.fact)
}

fn gf_row(q: &ProofQuery, replay: &mut Replay, r: &Gf2Row, round: usize, proven: &[ProvenExchange]) -> Option<Form> {
    match r.origin {
        RowOrigin::Exchange { id, bit } => {
            (r.rule == Gf2Rule::LowPrefix).then_some(())?;
            fact_bit(replay, q, imported(proven, id, round, Direction::ModToGf2)?, bit)
        }
        RowOrigin::Input { expr, bit } => {
            asserted(q, expr).then_some(())?;
            let n = node(q, expr);
            match r.rule {
                Gf2Rule::PositiveWordEquality if n.op == OriginOp::Builtin(Kind::Eq) => {
                    let [a, b] = *n.args else { return None };
                    (bit < node(q, a).sort.width()).then_some(())?;
                    Some(replay.bit(q, a, bit).xor(&replay.bit(q, b, bit)))
                }
                Gf2Rule::Boolean { positive } if bit == 0 => {
                    if positive == (n.op == OriginOp::Builtin(Kind::Not)) {
                        return None;
                    }
                    Some(replay.bit(q, expr, 0).flip(true))
                }
                _ => None,
            }
        }
    }
}

fn gf_combination(
    q: &ProofQuery,
    system: &Gf2ExtractionEvidence,
    lambda: &Gf2Vector,
    proven: &[ProvenExchange],
    goal: Option<(&WordFact, u32)>,
    dependencies: &mut BTreeSet<ExchangeId>,
) -> Option<()> {
    (system.normalization_profile == AffineProfile::BitwiseV1 && lambda.width() == system.rows.len()).then_some(())?;
    let mut seen = HashSet::new();
    system.columns.iter().all(|atom| seen.insert(atom)).then_some(())?;
    let mut replay = Replay::default();
    let mut sum = Form::default();
    for (i, row) in system.rows.iter().enumerate() {
        let expected = gf_row(q, &mut replay, row, system.round, proven)?;
        (row.coefficients.width() == system.columns.len()).then_some(())?;
        let mut actual = Form::default().flip(row.rhs);
        for col in row.coefficients.ones() {
            let atom = system.columns[col];
            let j = replay.atoms.iter().position(|&a| a == atom)?;
            actual = actual.xor(&Form::unit(j));
        }
        (expected == actual).then_some(())?;
        if lambda.bit(i) {
            if let RowOrigin::Exchange { id, .. } = row.origin {
                dependencies.insert(id);
            }
            sum = sum.xor(&actual);
        }
    }
    let target = match goal {
        None => Form::default().flip(true),
        Some((fact, bit)) => fact_bit(&mut replay, q, fact, bit)?,
    };
    (sum == target).then_some(())
}

fn direct_gf() -> Gf2ContradictionEvidence {
    let mut s = Solver::new();
    let x = s.declare_bv("x", 5);
    let y = s.declare_bv("x", 5);
    let xor = s.bvxor(x, y);
    let roots = [pin(&mut s, x, 3), pin(&mut s, y, 7), pin(&mut s, xor, 12)];
    let result = check(&mut s, &roots);
    let EvidenceResult::Complete(Refutation::Gf2(p)) = result.evidence() else { panic!("{:?}", result.evidence()) };
    p.clone()
}

fn gf_refuted(p: &Gf2ContradictionEvidence, proven: &[ProvenExchange]) -> bool {
    gf_combination(&p.query, &p.extraction, &p.lambda, proven, None, &mut BTreeSet::new()).is_some()
}

#[test]
fn direct_gf_contradiction_replays_over_original_rows_and_distinct_shadow_names() {
    let p = direct_gf();
    assert_eq!(p.extraction.columns.len(), 10);
    assert_eq!(p.lambda.weight(), 3);
    assert!(gf_refuted(&p, &[]));
    let mut wrong = p.clone();
    wrong.lambda = Gf2Vector::zero(p.lambda.width());
    assert!(!gf_refuted(&wrong, &[]));
    // Even an unused alias violates the one-column-per-atom contract.
    let mut duplicate = p;
    let system = Arc::make_mut(&mut duplicate.extraction);
    let mut columns = system.columns.to_vec();
    columns.push(columns[0]);
    system.columns = columns.into_boxed_slice();
    for row in &mut system.rows {
        row.coefficients = Gf2Vector::from_indices(system.columns.len(), row.coefficients.ones());
    }
    assert!(!gf_refuted(&duplicate, &[]));
}

#[test]
fn correct_multiplier_cannot_certify_a_forged_extraction() {
    let mut p = direct_gf();
    let rows = &mut Arc::make_mut(&mut p.extraction).rows;
    // Two wrong RHSs cancel in the dot product, so checking the matrix
    // alone still succeeds even though both source equations are false.
    for i in p.lambda.ones().take(2) {
        rows[i].rhs ^= true;
    }
    let matrix: Vec<_> = rows.iter().map(|r| r.coefficients.clone()).collect();
    let rhs: Vec<_> = rows.iter().map(|r| r.rhs).collect();
    assert!(sat_smt::gf2_linear::verify_contradiction(&matrix, &rhs, &p.lambda));
    assert!(!gf_refuted(&p, &[]));
    let mut p = direct_gf();
    let row = &mut Arc::make_mut(&mut p.extraction).rows[0];
    let RowOrigin::Input { bit, .. } = &mut row.origin else { panic!() };
    *bit = 1;
    assert!(!gf_refuted(&p, &[]));
}

// The modular gates use widths below 64. Plain machine integers here avoid
// sharing the producer's limb arithmetic or its logged row transformations.
fn scaled_fact(q: &ProofQuery, s: &ModExtractionEvidence, fact: &WordFact) -> Option<(Vec<u64>, u64)> {
    let w = s.width;
    (fact_width(q, fact)? == w).then_some(())?;
    let shift = w - fact.bits();
    let mut row = vec![0; s.columns.len()];
    let col = |t| s.columns.iter().position(|c| c.expr == t);
    let rhs = match *fact {
        WordFact::Constant { term, ref value } => {
            row[col(term)?] = 1 << shift;
            value.to_u64()? << shift
        }
        WordFact::Equal { left, right, .. } => {
            (left != right).then_some(())?;
            row[col(left)?] = 1 << shift;
            row[col(right)?] = (1 << w) - (1 << shift);
            0
        }
    };
    Some((row, rhs))
}

// Check the proposed sum against the frozen syntax, not the term builder's
// private cache. Doubling can be an addition or a one-bit left shift.
fn matches_carry(q: &ProofQuery, sum: &OriginExpr, pair: [Id; 2]) -> bool {
    if sum.op != OriginOp::Builtin(Kind::BvAdd) {
        return false;
    }
    let same = |args: &[Id]| args == pair || args == [pair[1], pair[0]];
    let low = |id| {
        let n = node(q, id);
        matches!(n.op, OriginOp::Builtin(Kind::Extract { lo: 0, .. })).then(|| n.args[0])
    };
    let both = |id| {
        let n = node(q, id);
        n.op == OriginOp::Builtin(Kind::BvAnd) && same(&n.args)
    };
    for i in [0, 1] {
        let xor = node(q, sum.args[i]);
        if xor.op != OriginOp::Builtin(Kind::BvXor) || !same(&xor.args) {
            continue;
        }
        let carry = node(q, sum.args[1 - i]);
        match carry.op {
            OriginOp::Builtin(Kind::BvAdd) if carry.args[0] == carry.args[1] => return both(carry.args[0]),
            OriginOp::Builtin(Kind::Concat)
                if constant(q, carry.args[1]).is_some_and(|v| v.width() == 1 && v.is_zero()) =>
            {
                let hi = node(q, carry.args[0]);
                if hi.op == OriginOp::Builtin(Kind::BvAnd) {
                    return matches!((low(hi.args[0]), low(hi.args[1])), (Some(x), Some(y)) if same(&[x, y]));
                }
                return low(carry.args[0]).is_some_and(both);
            }
            _ => {}
        }
    }
    false
}

fn mod_row(
    q: &ProofQuery,
    s: &ModExtractionEvidence,
    row: &ModRow,
    proven: &[ProvenExchange],
) -> Option<(Vec<u64>, u64)> {
    let expr = match row.origin {
        RowOrigin::Exchange { id, bit: 0 } if row.steps.is_empty() => {
            return scaled_fact(q, s, imported(proven, id, s.round, Direction::Gf2ToMod)?);
        }
        RowOrigin::Input { expr, bit: 0 } if asserted(q, expr) => expr,
        _ => return None,
    };
    let eq = node(q, expr);
    (eq.op == OriginOp::Builtin(Kind::Eq) && node(q, eq.args[0]).sort.width() == s.width).then_some(())?;
    let mask = (1u64 << s.width) - 1;
    let mut pending = HashMap::from([(eq.args[0], 1u64), (eq.args[1], mask)]);
    let mut seen = HashSet::new();
    let mut coefficients = vec![0u64; s.columns.len()];
    let mut rhs = 0u64;
    for step in &row.steps {
        let t = step.expr;
        let scale = pending.remove(&t)?;
        if !seen.insert(t) || step.scale.width() != s.width || step.scale.to_u64()? != scale {
            return None;
        }
        let n = node(q, t);
        let fits = n.sort.width() + scale.trailing_zeros() >= s.width;
        let mut add = |t: Id, k: u64| {
            let old = pending.entry(t).or_default();
            *old = old.wrapping_add(k) & mask;
        };
        let args = &n.args;
        if let Some(pair) = step.carry_sum {
            (fits && matches_carry(q, n, pair)).then_some(())?;
            add(pair[0], scale);
            add(pair[1], scale);
            continue;
        }
        match &n.op {
            OriginOp::Constant(c) => rhs = rhs.wrapping_sub(scale.wrapping_mul(c.to_u64()?)),
            OriginOp::Builtin(Kind::BvAdd | Kind::BvSub) if fits => {
                let sub = n.op == OriginOp::Builtin(Kind::BvSub);
                add(args[0], scale);
                add(args[1], if sub { scale.wrapping_neg() } else { scale });
            }
            OriginOp::Builtin(Kind::BvMul) if fits && constant(q, args[1]).is_some() => {
                add(args[0], scale.wrapping_mul(constant(q, args[1])?.to_u64()?));
            }
            OriginOp::Builtin(Kind::BvNeg | Kind::BvNot) if fits => {
                add(args[0], scale.wrapping_neg());
                if n.op == OriginOp::Builtin(Kind::BvNot) {
                    rhs = rhs.wrapping_add(scale);
                }
            }
            OriginOp::Builtin(Kind::Concat) if fits && constant(q, args[1]).is_some_and(BvVal::is_zero) => {
                add(args[0], scale << node(q, args[1]).sort.width());
            }
            OriginOp::Builtin(Kind::Concat) if constant(q, args[0]).is_some_and(BvVal::is_zero) => {
                add(args[1], scale);
            }
            OriginOp::Builtin(Kind::Extract { lo: 0, .. }) if fits && node(q, args[0]).sort.width() == s.width => {
                add(args[0], scale);
            }
            _ if scale == 0 => {}
            _ => coefficients[s.columns.iter().position(|c| c.expr == t)?] = scale,
        }
    }
    pending.is_empty().then_some((coefficients, rhs & mask))
}

fn mod_combination(
    q: &ProofQuery,
    system: &ModExtractionEvidence,
    lambda: &[BvVal],
    proven: &[ProvenExchange],
    deps: &mut BTreeSet<ExchangeId>,
) -> Option<(Vec<u64>, u64)> {
    let w = system.width;
    ((1..64).contains(&w) && lambda.len() == system.rows.len()).then_some(())?;
    let mask = (1u64 << w) - 1;
    let mut sum = vec![0u64; system.columns.len()];
    let mut rhs = 0u64;
    let mut seen = HashSet::new();
    for col in &system.columns {
        let n = node(q, col.expr).sort.width();
        let resize = match n.cmp(&w) {
            std::cmp::Ordering::Equal => ResizeRule::Exact,
            std::cmp::Ordering::Less => ResizeRule::ZeroExtend,
            std::cmp::Ordering::Greater => ResizeRule::LowBits,
        };
        if !seen.insert(col.expr) || col.matrix_width != w || col.source_width != n || col.resize != resize {
            return None;
        }
    }
    for (row, multiplier) in system.rows.iter().zip(lambda) {
        let (a, b) = mod_row(q, system, row, proven)?;
        if row.coefficients.len() != a.len()
            || row.rhs.width() != w
            || row.rhs.to_u64()? != b
            || multiplier.width() != w
        {
            return None;
        }
        let k = multiplier.to_u64()?;
        if k != 0
            && let RowOrigin::Exchange { id, .. } = row.origin
        {
            deps.insert(id);
        }
        for (i, coefficient) in row.coefficients.iter().enumerate() {
            (coefficient.width() == w && coefficient.to_u64()? == a[i]).then_some(())?;
            sum[i] = sum[i].wrapping_add(a[i].wrapping_mul(k)) & mask;
        }
        rhs = rhs.wrapping_add(b.wrapping_mul(k)) & mask;
    }
    Some((sum, rhs))
}

fn mod_refuted(p: &ModContradictionEvidence, proven: &[ProvenExchange]) -> bool {
    let Some((a, b)) = mod_combination(&p.query, &p.extraction, &p.lambda, proven, &mut BTreeSet::new()) else {
        return false;
    };
    (1..=p.extraction.width).contains(&p.valuation)
        && a.iter().all(|c| c.trailing_zeros() >= p.valuation)
        && b.trailing_zeros() < p.valuation
}

fn modular_query() -> (Solver, Term) {
    let mut s = Solver::new();
    let x = s.declare_bv("x", 5);
    let three = s.bv_u64(3, 5);
    let tx = s.bvmul(x, three);
    let a = pin(&mut s, tx, 9);
    s.assert(a);
    let b = pin(&mut s, tx, 12);
    (s, b)
}

#[test]
fn modular_contradiction_replays_from_the_original_weighted_equations() {
    let (mut s, b) = modular_query();
    let result = check(&mut s, &[b]);
    let EvidenceResult::Complete(Refutation::Modular(p)) = result.evidence() else { panic!() };
    assert!(mod_refuted(p, &[]));
    let mut forged = p.clone();
    forged.valuation = 0;
    assert!(!mod_refuted(&forged, &[]));
    let mut forged = p.clone();
    Arc::make_mut(&mut forged.extraction).columns[0].resize = ResizeRule::ZeroExtend;
    assert!(!mod_refuted(&forged, &[]));
}

#[test]
fn modular_carry_requires_the_matching_and_operands_in_the_frozen_query() {
    for doubled_by_add in [false, true] {
        let mut s = Solver::new();
        let [x, y] = ["x", "y"].map(|name| s.declare_bv(name, 5));
        let parity = s.bvxor(x, y);
        let both = s.bvand(x, y);
        let two = s.bv_u64(2, 5);
        let carry = if doubled_by_add { s.bvadd(both, both) } else { s.bvmul(both, two) };
        let mba = s.bvadd(parity, carry);
        let sum = s.bvadd(x, y);
        let roots = [pin(&mut s, mba, 5), pin(&mut s, sum, 9)];
        let result = check(&mut s, &roots);
        let EvidenceResult::Complete(Refutation::Modular(p)) = result.evidence() else { panic!() };
        assert!(mod_refuted(p, &[]));
        let mut forged = p.clone();
        let step =
            Arc::make_mut(&mut forged.extraction).rows[0].steps.iter_mut().find(|s| s.carry_sum.is_some()).unwrap();
        let [x, _] = step.carry_sum.unwrap();
        step.carry_sum = Some([x, x]);
        assert!(!mod_refuted(&forged, &[]));
    }
}

#[test]
fn distributed_low_product_is_not_portable_carry_evidence() {
    let mut s = Solver::new();
    let [u, y] = ["u", "y"].map(|name| s.declare_bv(name, 5));
    let three = s.bv_u64(3, 5);
    let x = s.bvmul(u, three);
    let parity = s.bvxor(x, y);
    let both = s.bvand(x, y);
    let two = s.bv_u64(2, 5);
    let carry = s.bvmul(both, two);
    let mba = s.bvadd(parity, carry);
    let roots = [pin(&mut s, mba, 5), pin(&mut s, mba, 9)];
    // The ordinary extractor still knows low(3*u) = 3*low(u).
    let ordinary = sat_smt::mod_linear::solve_assertions(&s, &roots, Default::default()).unwrap();
    assert_eq!(ordinary.groups()[&5].columns(), &[u, y]);
    let result = check(&mut s, &roots);
    let EvidenceResult::Complete(Refutation::Modular(p)) = result.evidence() else { panic!() };
    assert!(mod_refuted(p, &[]));
    assert!(p.query.expressions().iter().any(|e| e.sort.width() == 4 && e.op == OriginOp::Builtin(Kind::BvMul)));
    assert!(p.extraction.rows.iter().flat_map(|r| &r.steps).all(|s| s.carry_sum.is_none()));
    let sum = node(&p.query, node(&p.query, p.query.assumptions()[0]).args[0]);
    let xor = sum.args.iter().map(|&id| node(&p.query, id)).find(|n| n.op == OriginOp::Builtin(Kind::BvXor)).unwrap();
    assert!(!matches_carry(&p.query, sum, [xor.args[0], xor.args[1]]));
}

#[test]
fn modular_sign_extension_is_an_opaque_exact_width_term() {
    let mut s = Solver::new();
    let x = s.declare_bv("x", 3);
    let y = s.declare_bv("y", 5);
    let sx = s.sext(x, 2);
    let sum = s.bvadd(sx, y);
    let roots = [pin(&mut s, sum, 1), pin(&mut s, sum, 3)];
    let result = check(&mut s, &roots);
    let EvidenceResult::Complete(Refutation::Modular(p)) = result.evidence() else { panic!() };
    assert!(mod_refuted(p, &[]));
    let col = p
        .extraction
        .columns
        .iter()
        .find(|col| node(&p.query, col.expr).op == OriginOp::Builtin(Kind::SignExt(2)))
        .unwrap();
    assert_eq!((col.source_width, col.matrix_width, col.resize), (5, 5, ResizeRule::Exact));
}

#[test]
fn unscaled_zero_extended_sum_is_one_opaque_narrow_column() {
    let mut s = Solver::new();
    let [a, b] = ["a", "b"].map(|name| s.declare_bv(name, 3));
    let sum = s.bvadd(a, b);
    let wrapped = s.zext(sum, 2);
    let z = s.declare_bv("z", 5);
    let lhs = s.bvadd(wrapped, z);
    let roots = [pin(&mut s, lhs, 1), pin(&mut s, lhs, 3)];
    let result = check(&mut s, &roots);
    let EvidenceResult::Complete(Refutation::Modular(p)) = result.evidence() else { panic!() };
    assert!(mod_refuted(p, &[]));
    let columns = &p.extraction.columns;
    assert_eq!(columns.len(), 2);
    let i = columns.iter().position(|c| c.resize == ResizeRule::ZeroExtend).unwrap();
    let atom = columns[i];
    assert_eq!((atom.source_width, atom.matrix_width), (3, 5));
    assert_eq!(node(&p.query, atom.expr).op, OriginOp::Builtin(Kind::BvAdd));
    for row in &p.extraction.rows {
        let step = row.steps.iter().find(|step| step.expr == atom.expr).unwrap();
        assert_eq!(step.scale.to_u64(), Some(1));
        assert_eq!(row.coefficients[i], step.scale);
    }
}

#[test]
fn narrow_wraparound_must_be_annihilated_before_distributing() {
    let mut s = Solver::new();
    let [a, b] = ["a", "b"].map(|name| s.declare_bv(name, 3));
    let sum = s.bvadd(a, b);
    let wrapped = s.zext(sum, 2);
    let aw = s.zext(a, 2);
    let bw = s.zext(b, 2);
    let wide = s.bvadd(aw, bw);
    let delta = s.bvsub(wide, wrapped);
    let possible = [pin(&mut s, delta, 8), pin(&mut s, a, 7), pin(&mut s, b, 1)];
    assert!(matches!(check(&mut s, &possible).evidence(), EvidenceResult::ValidatedModel));

    // Here the contribution really is shifted two bits, so 2+3 >= 5.
    let low = s.bv_zero(2);
    let scaled = s.concat(sum, low);
    let z = s.declare_bv("z", 5);
    let lhs = s.bvadd(scaled, z);
    let roots = [pin(&mut s, lhs, 1), pin(&mut s, lhs, 3)];
    let result = check(&mut s, &roots);
    let EvidenceResult::Complete(Refutation::Modular(p)) = result.evidence() else { panic!() };
    assert!(mod_refuted(p, &[]));
    assert!(p.extraction.columns.iter().any(|c| c.resize == ResizeRule::ZeroExtend));
    let mut forged = p.clone();
    let step = Arc::make_mut(&mut forged.extraction).rows[0]
        .steps
        .iter_mut()
        .find(|step| {
            let n = node(&p.query, step.expr);
            n.sort.width() == 3 && n.op == OriginOp::Builtin(Kind::BvAdd)
        })
        .unwrap();
    assert_eq!(step.scale.to_u64(), Some(4));
    step.scale = BvVal::from_u64(1, 5);
    assert!(!mod_refuted(&forged, &[]));
}

fn mixed(p: &MixedExchangeRefutation) -> Option<()> {
    let q = p.contradiction.query();
    let mut previous = 0;
    for (i, exchange) in p.exchanges.iter().enumerate() {
        let prior = &p.exchanges[..i];
        let round = exchange.round();
        if exchange.id != ExchangeId(i) || exchange.proof != ProofNodeId(i as u64 + 1) || round == 0 || round < previous
        {
            return None;
        }
        previous = round;
        let mut deps = BTreeSet::new();
        let fact = &exchange.fact;
        match &exchange.derivation {
            ExchangeDerivation::Modular { source, lambda } => {
                let expected = scaled_fact(q, source, fact)?;
                (mod_combination(q, source, lambda, prior, &mut deps)? == expected).then_some(())?;
            }
            ExchangeDerivation::Gf2 { source, width, lambdas } => {
                (fact_width(q, fact)? == *width && lambdas.len() == fact.bits() as usize).then_some(())?;
                for (bit, lambda) in lambdas.iter().enumerate() {
                    gf_combination(q, source, lambda, prior, Some((fact, bit as u32)), &mut deps)?;
                }
            }
        }
        deps.into_iter().eq(exchange.dependencies.iter().copied()).then_some(())?;
    }
    let valid = match &p.contradiction {
        LinearContradiction::Gf2(proof) => previous < proof.extraction.round && gf_refuted(proof, &p.exchanges),
        LinearContradiction::Modular(proof) => previous < proof.extraction.round && mod_refuted(proof, &p.exchanges),
    };
    valid.then_some(())
}

#[test]
fn reflexive_exchange_cannot_turn_a_satisfiable_pin_into_minus_x_equals_zero() {
    let mut s = Solver::new();
    let x = s.declare_bv("x", 5);
    let pin = pin(&mut s, x, 1);
    assert!(matches!(check(&mut s, &[pin]).evidence(), EvidenceResult::ValidatedModel));
    let query = s.proof_query(&[pin], &[], ProofProfile::default()).unwrap();
    let expr = query.assumptions()[0];
    let [x, one] = *node(&query, expr).args else { panic!() };
    let bv = |v| BvVal::from_u64(v, 5);
    let id = ExchangeId(0);
    // Each bit of x XOR x = 0 follows from the empty combination. But the
    // modular import has no right to replace x - x by just its second term.
    let exchange = ProvenExchange {
        id,
        proof: ProofNodeId(1),
        fact: WordFact::Equal { left: x, right: x, bits: 5 },
        derivation: ExchangeDerivation::Gf2 {
            source: Arc::new(Gf2ExtractionEvidence {
                round: 1,
                normalization_profile: AffineProfile::BitwiseV1,
                columns: Box::default(),
                rows: Box::default(),
            }),
            width: 5,
            lambdas: vec![Gf2Vector::zero(0); 5].into_boxed_slice(),
        },
        dependencies: Box::default(),
    };
    let input = ModRow {
        origin: RowOrigin::Input { expr, bit: 0 },
        steps: Box::new([
            ModStep { expr: x, scale: bv(1), carry_sum: None },
            ModStep { expr: one, scale: bv(31), carry_sum: None },
        ]),
        coefficients: Box::new([bv(1)]),
        rhs: bv(1),
    };
    let forged = ModRow {
        origin: RowOrigin::Exchange { id, bit: 0 },
        steps: Box::default(),
        coefficients: Box::new([bv(31)]),
        rhs: bv(0),
    };
    let extraction = ModExtractionEvidence {
        round: 2,
        width: 5,
        columns: Box::new([ModAtom { expr: x, source_width: 5, matrix_width: 5, resize: ResizeRule::Exact }]),
        rows: Box::new([input, forged]),
    };
    assert!(scaled_fact(&query, &extraction, &exchange.fact).is_none());
    let contradiction = LinearContradiction::Modular(ModContradictionEvidence {
        query,
        extraction: Arc::new(extraction),
        lambda: Box::new([bv(1), bv(1)]),
        valuation: 5,
    });
    assert!(mixed(&MixedExchangeRefutation { exchanges: Box::new([exchange]), contradiction }).is_none());
}

fn chain() -> (Solver, Term) {
    let mut s = Solver::with_config(Config { exhaustive_limit: 0, prop_steps: 0, ..Config::default() });
    let [x, y, z] = ["x", "y", "z"].map(|name| s.declare_bv(name, 5));
    let three = s.bv_u64(3, 5);
    let tx = s.bvmul(x, three);
    let ty = s.bvmul(y, three);
    let xy = s.bvxor(x, y);
    let xz = s.bvxor(x, z);
    let sum = s.bvadd(ty, z);
    for (t, v) in [(tx, 9), (xy, 5), (xz, 4)] {
        let root = pin(&mut s, t, v);
        s.assert(root);
    }
    let bad = pin(&mut s, sum, 27);
    (s, bad)
}

fn mixed_proof() -> MixedExchangeRefutation {
    let (mut s, bad) = chain();
    let result = check(&mut s, &[bad]);
    let EvidenceResult::Complete(Refutation::Mixed(p)) = result.evidence() else { panic!("{:?}", result.evidence()) };
    p.clone()
}

#[test]
fn mod_to_gf_to_mod_chain_replays_both_prefix_directions() {
    let p = mixed_proof();
    let LinearContradiction::Modular(proof) = &p.contradiction else { panic!() };
    assert_eq!(proof.extraction.round, 3);
    assert!(p.exchanges.iter().any(|e| e.source_system() == SystemId::Modular { round: 1, width: 5 }
        && e.destination_system() == SystemId::Gf2 { round: 2 }));
    assert!(p.exchanges.iter().any(|e| e.source_system() == SystemId::Gf2 { round: 2 }
        && e.destination_system() == SystemId::Modular { round: 3, width: 5 }
        && !e.dependencies.is_empty()));
    assert!(mixed(&p).is_some());
}

#[test]
fn missing_bit_missing_exchange_and_future_dependency_are_rejected() {
    let original = mixed_proof();
    assert!(mixed(&original).is_some());
    let mut missing = original.clone();
    missing.exchanges = Box::default();
    assert!(mixed(&missing).is_none());
    let mut short = original.clone();
    let e = short.exchanges.iter_mut().find(|e| e.direction() == Direction::Gf2ToMod).unwrap();
    let ExchangeDerivation::Gf2 { lambdas, .. } = &mut e.derivation else { panic!() };
    *lambdas = lambdas[1..].into();
    assert!(mixed(&short).is_none());
    let mut future = original;
    let e = future
        .exchanges
        .iter_mut()
        .find(|e| e.direction() == Direction::Gf2ToMod && !e.dependencies.is_empty())
        .unwrap();
    let ExchangeDerivation::Gf2 { source, .. } = &mut e.derivation else { panic!() };
    let row = Arc::make_mut(source).rows.iter_mut().find(|r| matches!(r.origin, RowOrigin::Exchange { .. })).unwrap();
    row.origin = RowOrigin::Exchange { id: e.id, bit: 0 };
    assert!(mixed(&future).is_none());
}

#[test]
fn a_valid_modular_producer_cannot_support_a_same_round_gf_exchange() {
    let p = mixed_proof();
    let consumer =
        p.exchanges.iter().find(|e| e.direction() == Direction::Gf2ToMod && !e.dependencies.is_empty()).unwrap();
    let ExchangeDerivation::Gf2 { source, lambdas, .. } = &consumer.derivation else { panic!() };
    let id = consumer.dependencies[0];
    let mut prior = p.exchanges[..consumer.id.0].to_vec();
    // Replay the actual combination in isolation so list order cannot reject
    // the forgery before the strict import-round check sees it.
    let (bit, lambda) = lambdas
        .iter()
        .enumerate()
        .find(|(_, lambda)| {
            lambda.ones().any(|i| matches!(source.rows[i].origin, RowOrigin::Exchange { id: used, .. } if used == id))
        })
        .unwrap();
    let replay = |prior: &[ProvenExchange]| {
        let goal = Some((&consumer.fact, bit as u32));
        gf_combination(p.contradiction.query(), source, lambda, prior, goal, &mut BTreeSet::new())
    };
    assert!(replay(&prior).is_some());
    let ExchangeDerivation::Modular { source: producer, .. } = &mut prior[id.0].derivation else { panic!() };
    Arc::make_mut(producer).round = source.round;
    assert!(replay(&prior).is_none());
}

#[test]
fn a_nonunit_prefix_is_not_an_assignment_to_the_next_bit() {
    let mut s = Solver::new();
    let x = s.declare_bv("x", 5);
    let y = s.declare_bv("y", 5);
    let xx = s.bvadd(x, x);
    let yy = s.bvadd(y, y);
    let same_low = s.eq(xx, yy);
    let xor = s.bvxor(x, y);
    let good = pin(&mut s, xor, 16);
    let bad = pin(&mut s, xor, 4);
    assert!(matches!(check(&mut s, &[same_low, good]).evidence(), EvidenceResult::ValidatedModel));
    let result = check(&mut s, &[same_low, bad]);
    let EvidenceResult::Complete(Refutation::Mixed(p)) = result.evidence() else { panic!("{:?}", result.evidence()) };
    assert!(mixed(p).is_some());
    let mut forged = p.clone();
    let e = forged.exchanges.iter_mut().find(|e| matches!(e.fact, WordFact::Equal { bits: 4, .. })).unwrap();
    let WordFact::Equal { bits, .. } = &mut e.fact else { panic!() };
    *bits = 5;
    assert!(mixed(&forged).is_none());
}

#[test]
fn opaque_nonlinear_columns_cannot_produce_a_sat_verdict() {
    let mut s = Solver::new();
    let x = s.declare_bv("x", 5);
    let y = s.declare_bv("y", 5);
    let xy = s.bvmul(x, y);
    let zero = pin(&mut s, xy, 0);
    let one = pin(&mut s, xy, 1);
    let pass = linear_bridge::solve_assertions(&s, &[zero], BridgeOptions::default());
    assert!(matches!(pass.outcome, linear_bridge::BridgeOutcome::Simplified));
    assert!(matches!(check(&mut s, &[zero]).evidence(), EvidenceResult::ValidatedModel));
    let result = check(&mut s, &[zero, one]);
    let EvidenceResult::Complete(Refutation::Modular(p)) = result.evidence() else { panic!() };
    assert!(mod_refuted(p, &[]));
}

#[test]
fn local_packed_exhaustion_preserves_bridge_headroom_and_spent_ticks() {
    let (mut s, bad) = chain();
    let assumptions = vec![bad; 4096];
    s.update_config(|cfg| cfg.gf2_packed.max_work = 0);
    let bridge = check(&mut s, &assumptions);
    s.update_config(|cfg| cfg.gf2_packed.max_work = 1);
    let profile = ProofProfile { max_proof_ticks: bridge.work.proof_algebraic_ticks + 1, ..ProofProfile::default() };
    let mut sink = Sink::default();
    let result = s.check_sat_with_proof(&assumptions, &[], profile, Some(&mut sink));
    let EvidenceResult::Complete(Refutation::Mixed(p)) = result.evidence() else { panic!("{:?}", result.evidence()) };
    assert!(mixed(p).is_some());
    assert_eq!(sink.derives, 1);
    assert_eq!(result.work.proof_algebraic_ticks, profile.max_proof_ticks);
}

#[test]
fn gf_witness_verification_must_be_funded_before_publication() {
    let mut s = Solver::new();
    let b = s.declare_bool("b");
    let not_b = s.not(b);
    // A non-Boolean subject with no modular rows: the first extra bridge
    // work is checking the GF witness against the two original literals.
    let [x, y] = ["x", "y"].map(|name| s.declare_bv(name, 5));
    let eq = s.eq(x, y);
    let roots = [b, not_b, s.not(eq)];
    let complete = check(&mut s, &roots);
    let EvidenceResult::Complete(Refutation::Gf2(p)) = complete.evidence() else { panic!() };
    assert!(gf_refuted(p, &[]));
    let linear = s.config().linear;
    s.update_config(|cfg| cfg.linear.as_mut().unwrap().max_work = 0);
    let mut sink = Sink::default();
    let stopped = s.check_sat_with_proof(&roots, &[], ProofProfile::default(), Some(&mut sink));
    assert!(matches!(stopped.solve(), SolveResult::Unsat(_)));
    assert!(matches!(stopped.evidence(), EvidenceResult::Unsupported(Unsupported::NoAlgebraicRefutation)));
    assert_eq!(sink.derives, 0);
    assert!(stopped.work.proof_algebraic_ticks < complete.work.proof_algebraic_ticks);

    // Fund the shape scan but not the selected-row XORs, now with the
    // normal bridge allowance and only the global proof limit binding.
    s.update_config(|cfg| cfg.linear = linear);
    let profile = ProofProfile { max_proof_ticks: stopped.work.proof_algebraic_ticks, ..ProofProfile::default() };
    let mut sink = Sink::default();
    let short = s.check_sat_with_proof(&roots, &[], profile, Some(&mut sink));
    assert!(matches!(short.evidence(), EvidenceResult::Failed(ProofError::BudgetExceeded(ProofLimit::ProofTicks))));
    assert_eq!(short.work.proof_algebraic_ticks, profile.max_proof_ticks);
    assert_eq!(short.work.evidence_bytes, stopped.work.evidence_bytes);
    assert_eq!((sink.derives, sink.finish), (0, Some(ProofResult::Aborted(QueryId(8)))));
}

fn two_round_query(width: u32) -> (Solver, [Term; 3]) {
    let mut s = Solver::new();
    let x = s.declare_bv("x", width);
    let z = s.declare_bv("z", width);
    let three = s.bv_u64(3, width);
    let triple = s.bvmul(x, three);
    let xor = s.bvxor(x, z);
    let roots = [pin(&mut s, triple, 12), pin(&mut s, z, 0), pin(&mut s, xor, 5)];
    (s, roots)
}

fn word_array_bytes(values: &[BvVal]) -> usize {
    size_of_val(values) + values.iter().map(|v| size_of_val(v.limbs())).sum::<usize>()
}

fn mod_payload(s: &ModExtractionEvidence) -> usize {
    let mut bytes = size_of_val(s) + size_of_val(&*s.columns) + size_of_val(&*s.rows);
    for row in &s.rows {
        bytes += word_array_bytes(&row.coefficients) + size_of_val(row.rhs.limbs()) + size_of_val(&*row.steps);
        for step in &row.steps {
            bytes += size_of_val(step.scale.limbs());
        }
    }
    bytes
}

// Walk this query's retained payload independently of QueryWork. All first-
// round systems contribute exchanges; round two ends at modular elimination.
// Return both the total and the payload preceding the first GF combination.
fn two_round_bytes(p: &MixedExchangeRefutation) -> (usize, usize) {
    let mut modular = HashSet::new();
    let mut gf = HashSet::new();
    let mut before_gf = None;
    let mut bytes = 0;
    for e in &p.exchanges {
        assert_eq!(e.round(), 1);
        match &e.derivation {
            ExchangeDerivation::Modular { source, lambda } => {
                if modular.insert(Arc::as_ptr(source)) {
                    bytes += mod_payload(source);
                }
                bytes += word_array_bytes(lambda);
            }
            ExchangeDerivation::Gf2 { source, lambdas, .. } => {
                if gf.insert(Arc::as_ptr(source)) {
                    // Input row descriptors are staged at extraction, before
                    // discovering the combination and copying its matrix.
                    bytes += size_of_val(&*source.rows);
                    before_gf.get_or_insert(bytes);
                    bytes += size_of_val(source.as_ref()) + size_of_val(&*source.columns);
                    for row in &source.rows {
                        bytes += size_of_val(row.coefficients.words());
                    }
                }
                bytes += size_of_val(&**lambdas);
                for l in lambdas {
                    bytes += size_of_val(l.words());
                }
            }
        }
        bytes += size_of_val(e) + size_of_val(&*e.dependencies);
        if let WordFact::Constant { value, .. } = &e.fact {
            bytes += size_of_val(value.limbs());
        }
    }
    let LinearContradiction::Modular(last) = &p.contradiction else { panic!() };
    assert_eq!(last.extraction.round, 2);
    bytes += size_of_val(p) + mod_payload(&last.extraction) + word_array_bytes(&last.lambda);
    (bytes, before_gf.unwrap())
}

#[test]
fn mixed_payload_includes_the_terminal_wrapper_and_shared_snapshots_once() {
    let (mut s, roots) = two_round_query(5);
    let result = check(&mut s, &roots);
    let EvidenceResult::Complete(Refutation::Mixed(p)) = result.evidence() else { panic!() };
    assert!(mixed(p).is_some());
    let (expected, _) = two_round_bytes(p);
    assert_eq!(result.work.evidence_bytes, expected);
    let mut sink = Sink::default();
    let profile = ProofProfile { max_evidence_bytes: expected - 1, ..ProofProfile::default() };
    let short = s.check_sat_with_proof(&roots, &[], profile, Some(&mut sink));
    assert!(matches!(short.evidence(), EvidenceResult::Failed(ProofError::BudgetExceeded(ProofLimit::EvidenceBytes))));
    assert_eq!((sink.derives, sink.finish), (0, Some(ProofResult::Aborted(QueryId(8)))));
}

#[test]
fn wide_gf_prefix_cannot_stage_a_partial_vector_array_on_a_short_budget() {
    let (mut s, roots) = two_round_query(1024);
    let result = check(&mut s, &roots);
    let EvidenceResult::Complete(Refutation::Mixed(p)) = result.evidence() else { panic!() };
    let (_, staged) = two_round_bytes(p);
    let first = p.exchanges.iter().find(|e| e.direction() == Direction::Gf2ToMod).unwrap();
    let ExchangeDerivation::Gf2 { source, lambdas, .. } = &first.derivation else { panic!() };
    assert_eq!((source.rows.len(), lambdas.len()), (3072, 1024));
    // One byte, then exactly the headers without their packed words. Neither
    // allowance can commit even the headers for this prefix.
    for remaining in [1, size_of_val(&**lambdas)] {
        let mut sink = Sink::default();
        let profile = ProofProfile { max_evidence_bytes: staged + remaining, ..ProofProfile::default() };
        let short = s.check_sat_with_proof(&roots, &[], profile, Some(&mut sink));
        assert!(matches!(
            short.evidence(),
            EvidenceResult::Failed(ProofError::BudgetExceeded(ProofLimit::EvidenceBytes))
        ));
        assert_eq!(short.work.evidence_bytes, staged);
        assert_eq!((sink.derives, sink.finish), (0, Some(ProofResult::Aborted(QueryId(8)))));
    }
}

#[test]
fn repeated_gf_prefix_does_not_spend_evidence_bytes() {
    // Modular elimination fixes x=1, y=3, z=5 and proves all their common
    // low prefixes. GF rediscovers one bit of x=y or two bits of x=z from
    // the XOR. Both contradictions have the same retained certificate size.
    let run = |two_bits, profile| {
        let mut s = Solver::new();
        let [x, y, z] = ["x", "y", "z"].map(|name| s.declare_bv(name, 5));
        let three = s.bv_u64(3, 5);
        for (t, value) in [(x, 3), (y, 9), (z, 15)] {
            let triple = s.bvmul(t, three);
            let root = pin(&mut s, triple, value);
            s.assert(root);
        }
        let xor = s.bvxor(x, if two_bits { z } else { y });
        let bad = pin(&mut s, xor, if two_bits { 20 } else { 18 });
        let mut sink = Sink::default();
        let result = s.check_sat_with_proof(&[bad], &[], profile, Some(&mut sink));
        let EvidenceResult::Complete(Refutation::Mixed(p)) = result.evidence() else {
            panic!("{:?}", result.evidence())
        };
        assert!(mixed(p).is_some());
        assert!(p.exchanges.iter().all(|e| e.direction() == Direction::ModToGf2));
        result.work.evidence_bytes
    };
    let bytes = run(false, ProofProfile::default());
    assert_eq!(run(true, ProofProfile { max_evidence_bytes: bytes, ..ProofProfile::default() }), bytes);
}

#[test]
fn fallback_keeps_spent_work_and_never_issues_a_partial_derivation() {
    let (mut s, bad) = chain();
    s.update_config(|cfg| cfg.linear.as_mut().unwrap().gf2.max_nodes = 0);
    let mut sink = Sink::default();
    let result = s.check_sat_with_proof(&[bad], &[], ProofProfile::default(), Some(&mut sink));
    assert!(matches!(result.solve(), SolveResult::Unsat(_)));
    assert!(matches!(result.evidence(), EvidenceResult::Unsupported(Unsupported::NoAlgebraicRefutation)));
    assert_eq!(sink.derives, 0);
    assert!(matches!(sink.finish, Some(ProofResult::Unsupported { .. })));
    assert!(result.work.linear_work > 0 && result.work.proof_algebraic_ticks > 0);
    assert_eq!(result.work.linear_work + result.work.gf2_packed_work, s.last_check_telemetry().linear_work);
    assert!(s.stats().linear_fallbacks > 0);
    let spent = s.last_check_telemetry().linear_work;
    s.set_tick_limit(Some(spent - 1));
    let mut sink = Sink::default();
    let short = s.check_sat_with_proof(&[bad], &[], ProofProfile::default(), Some(&mut sink));
    assert!(matches!(short.solve(), SolveResult::Unknown(sat_smt::Reason::TickLimit)));
    assert!(matches!(short.evidence(), EvidenceResult::NoProof));
    assert_eq!(short.work.linear_work + short.work.gf2_packed_work, spent - 1);
    assert_eq!((sink.derives, short.work.proof_algebraic_ticks), (0, 0));
}

#[test]
fn exact_algebraic_caps_succeed_one_short_aborts_without_changing_the_solver_budget() {
    let (mut s, bad) = chain();
    let baseline = check(&mut s, &[bad]);
    let ordinary = baseline.work.linear_work;
    let profile = ProofProfile {
        max_proof_ticks: baseline.work.proof_algebraic_ticks,
        max_evidence_bytes: baseline.work.evidence_bytes,
        ..ProofProfile::default()
    };
    let mut sink = Sink::default();
    let exact = s.check_sat_with_proof(&[bad], &[], profile, Some(&mut sink));
    assert!(matches!(exact.evidence(), EvidenceResult::Complete(Refutation::Mixed(_))));
    assert_eq!(exact.work, baseline.work);
    for (profile, limit) in [
        (ProofProfile { max_evidence_bytes: profile.max_evidence_bytes - 1, ..profile }, ProofLimit::EvidenceBytes),
        (ProofProfile { max_proof_ticks: profile.max_proof_ticks - 1, ..profile }, ProofLimit::ProofTicks),
        (ProofProfile { max_proof_ticks: 0, ..profile }, ProofLimit::ProofTicks),
    ] {
        let mut sink = Sink::default();
        let short = s.check_sat_with_proof(&[bad], &[], profile, Some(&mut sink));
        assert!(matches!(short.solve(), SolveResult::Unsat(_)));
        assert!(matches!(short.evidence(), EvidenceResult::Failed(ProofError::BudgetExceeded(why)) if *why == limit));
        assert_eq!(short.work.linear_work, ordinary);
        assert!(short.work.proof_algebraic_ticks <= profile.max_proof_ticks);
        assert!(short.work.evidence_bytes <= profile.max_evidence_bytes);
        assert_eq!(sink.derives, 0);
        assert_eq!(sink.finish, Some(ProofResult::Aborted(QueryId(8))));
    }
}

#[test]
fn algebraic_cancellation_writer_failure_and_original_requirement_are_transactional() {
    let (mut s, bad) = modular_query();
    s.begin_family();
    let mut sink = Sink::default();
    let original = ProofProfile { require_original: true, ..ProofProfile::default() };
    let denied = s.check_sat_with_proof(&[bad], &[], original, Some(&mut sink));
    assert!(matches!(denied.evidence(), EvidenceResult::Unsupported(Unsupported::MissingOriginBridge)));
    assert_eq!((sink.derives, denied.work.proof_algebraic_ticks), (0, 0));
    let calls = AtomicUsize::new(0);
    let interrupt = Arc::new(move |phase| {
        assert_eq!(phase, ProofPhase::Algebraic);
        calls.fetch_add(1, Ordering::Relaxed) == 12
    });
    let mut sink = Sink { interrupt: Some(interrupt), ..Sink::default() };
    let cancelled = s.check_sat_with_proof(&[bad], &[], ProofProfile::default(), Some(&mut sink));
    assert!(matches!(cancelled.evidence(), EvidenceResult::Failed(ProofError::Cancelled)));
    assert!(cancelled.work.proof_algebraic_ticks > 0);
    assert_eq!((sink.derives, sink.finish), (0, Some(ProofResult::Aborted(QueryId(8)))));
    let mut sink = Sink { fail_write: true, ..Sink::default() };
    let failed = s.check_sat_with_proof(&[bad], &[], ProofProfile::default(), Some(&mut sink));
    assert!(matches!(failed.evidence(), EvidenceResult::Failed(ProofError::Writer(_))));
    assert_eq!((sink.derives, sink.finish), (1, Some(ProofResult::Aborted(QueryId(8)))));
    let disabled = s.check_sat_with_proof(&[bad], &[], ProofProfile::default(), None);
    assert!(matches!(disabled.evidence(), EvidenceResult::NotRequested));
    assert_eq!(
        (disabled.work.origin_nodes, disabled.work.evidence_bytes, disabled.work.proof_algebraic_ticks),
        (0, 0, 0)
    );
    let base = check(&mut s, &[]);
    assert!(matches!(base.evidence(), EvidenceResult::ValidatedModel));
    let next = check(&mut s, &[bad]);
    let EvidenceResult::Complete(Refutation::Modular(p)) = next.evidence() else { panic!() };
    assert!(mod_refuted(p, &[]));
}

#[test]
fn a_panicking_evaluator_cannot_leave_a_probe_installed() {
    struct Panic;
    impl sat_smt::WordEvaluator for Panic {
        fn name(&self) -> &'static str {
            "panic"
        }
        fn search(&mut self, _: &sat_smt::Program, _: &[Vec<u64>], _: &dyn Fn() -> bool) -> sat_smt::WordSearch {
            panic!("test evaluator stopped");
        }
    }
    let mut s = Solver::with_config(Config { linear: None, ..Config::default() });
    let x = s.declare_bv("x", 4);
    let a = pin(&mut s, x, 1);
    let b = pin(&mut s, x, 2);
    s.begin_family();
    s.set_word_evaluator(Box::new(Panic));
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.check_sat_assuming(&[a])));
    assert!(stopped.is_err());
    s.set_word_evaluator(Box::new(sat_smt::CpuWordEvaluator));
    assert!(matches!(check(&mut s, &[b]).evidence(), EvidenceResult::ValidatedModel));
    assert!(s.last_check_telemetry().family_active);
}
