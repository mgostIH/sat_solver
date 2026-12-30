//! Portable discharge for online proposals. The only bridge from a live
//! literal to source syntax is *forward* lowering of this exact raw query.
//! Each retained clause has its own proof from no assumptions about the
//! source model. The residual is a new raw query, not a modified DRAT base.

use super::{
    BooleanProof, BooleanProofError, BooleanProofMode, BooleanProofOutcome, Declaration, ElaborationError,
    ElaborationLimits, OriginExprId, OriginOp, ProofError, ProofLimit, ProofOrigin, ProofProfile, ProofQuery,
    RawDeclaration, RawNode, RawOp,
};
use crate::online::{LemmaId, RawLiteral, Rule, TheoryLemmaLedger, TheoryLiteral};
use crate::term::FxMap;
use crate::{Config, Kind, Reason, SolveResult, Solver, Sort, Term};

const MAX_RETAINED: usize = 16;

#[derive(Debug)]
pub enum OnlineProofError {
    MissingRawOrigin,
    WrongQuery,
    UnmappedAtom,
    UnsupportedSort(Sort),
    SearchLimit(Reason),
    Input(ProofError),
    Boolean(BooleanProofError),
    /// A SAT abstraction of a negated proposal is *not* a proof of it.
    UnprovedLemma(LemmaId),
    ResidualNotRefuted,
    Replay(ElaborationError),
}

/// The solving arena is retained so model evaluation and the many-to-one
/// lowering map cannot be confused with those of a sibling solve.
pub struct OnlineSearch {
    solver: Solver,
    result: SolveResult,
    lowering: Vec<Term>,
    ledger: TheoryLemmaLedger,
}

impl OnlineSearch {
    pub fn solver(&self) -> &Solver {
        &self.solver
    }

    pub fn solve(&self) -> &SolveResult {
        &self.result
    }

    pub fn ledger(&self) -> &TheoryLemmaLedger {
        &self.ledger
    }

    pub fn term(&self, id: OriginExprId) -> Option<Term> {
        self.lowering.get(id.index()).copied()
    }
}

#[derive(Debug)]
pub struct CertifiedLemma {
    pub id: LemmaId,
    pub rule: Rule,
    /// Signed disjunction over the *source* origin table, not search vars.
    pub clause: Box<[RawLiteral]>,
    pub negation: Box<BooleanProof>,
}

/// A proposal for an independent consumer. Reconstruct each negation and
/// the residual from `source` and the signed clauses, and replay every SLR1.
/// In derived queries, raw node positions 0..source.expressions().len() are
/// exactly source origin IDs, irrespective of holes in the caller's raw DAG.
#[derive(Debug)]
pub struct OnlineProof {
    pub source: ProofQuery,
    pub lemmas: Vec<CertifiedLemma>,
    pub residual: Box<BooleanProof>,
}

impl ProofQuery {
    pub(crate) fn expression_id(&self, i: usize) -> OriginExprId {
        debug_assert!(i < self.expressions().len());
        OriginExprId(i as u32)
    }

    /// Use the original declaration table, not names or optimized first use.
    /// Output-only nodes are lowered for model access but are never asserted.
    pub fn solve_online(&self, mut config: Config) -> Result<OnlineSearch, OnlineProofError> {
        if self.origin() != ProofOrigin::RawTerms {
            return Err(OnlineProofError::MissingRawOrigin);
        }
        // Prepay the bounded forward traversal, including declaration slots
        // and operand visits. The remaining allowance is shared with O1.
        if let Some(ticks) = &mut config.tick_limit {
            let mut charge = |n| {
                *ticks = ticks.checked_sub(n).ok_or(OnlineProofError::SearchLimit(Reason::TickLimit))?;
                Ok(())
            };
            charge(self.declarations().len() as u64)?;
            charge(self.assertions().len() as u64)?;
            charge(self.assumptions().len() as u64)?;
            for expr in self.expressions() {
                charge(1 + expr.args.len() as u64 + u64::from(expr.sort.width()))?;
            }
        }
        let mut s = Solver::with_config(config);
        s.set_online(true);
        let mut vars = vec![None; self.declarations().len()];
        let mut lowering = Vec::with_capacity(self.expressions().len());
        let mut args = Vec::new();
        for expr in self.expressions() {
            if matches!(expr.sort, Sort::Array { index: 65.., .. }) {
                return Err(OnlineProofError::UnsupportedSort(expr.sort));
            }
            args.clear();
            args.extend(expr.args.iter().map(|id| lowering[id.index()]));
            let a = &args;
            let term = match &expr.op {
                OriginOp::Variable(id) => {
                    let Declaration::Variable { name, sort, .. } = &self.declarations()[id.index()] else {
                        unreachable!()
                    };
                    *vars[id.index()].get_or_insert_with(|| s.declare(name.as_deref().unwrap_or(""), *sort))
                }
                OriginOp::Constant(c) => s.bv(c.clone()),
                OriginOp::Builtin(kind) => match *kind {
                    Kind::Bool(v) => s.bool_val(v),
                    Kind::Not => s.not(a[0]),
                    Kind::And => s.and(a),
                    Kind::Or => s.or(a),
                    Kind::Xor => s.xor(a[0], a[1]),
                    Kind::Ite => s.ite(a[0], a[1], a[2]),
                    Kind::Eq => s.eq_plain(a[0], a[1]),
                    Kind::BvNot => s.bvnot(a[0]),
                    Kind::BvNeg => s.bvneg(a[0]),
                    Kind::BvAnd => s.bvand(a[0], a[1]),
                    Kind::BvOr => s.bvor(a[0], a[1]),
                    Kind::BvXor => s.bvxor(a[0], a[1]),
                    Kind::BvAdd => s.bvadd(a[0], a[1]),
                    Kind::BvSub => s.bvsub(a[0], a[1]),
                    Kind::BvMul => s.bvmul(a[0], a[1]),
                    Kind::BvShl => s.bvshl(a[0], a[1]),
                    Kind::BvLshr => s.bvlshr(a[0], a[1]),
                    Kind::BvAshr => s.bvashr(a[0], a[1]),
                    Kind::BvUlt => s.bvult(a[0], a[1]),
                    Kind::BvSlt => s.bvslt(a[0], a[1]),
                    Kind::Concat => s.concat(a[0], a[1]),
                    Kind::Extract { hi, lo } => s.extract(a[0], hi, lo),
                    Kind::SignExt(k) => s.sext(a[0], k),
                    Kind::Store => s.store(a[0], a[1], a[2]),
                    Kind::Select => s.select_unexpanded(a[0], a[1]),
                    Kind::ConstArray => {
                        let Sort::Array { index, .. } = expr.sort else { unreachable!() };
                        s.const_array(index, a[0])
                    }
                    _ => return Err(OnlineProofError::MissingRawOrigin),
                },
                _ => return Err(OnlineProofError::MissingRawOrigin),
            };
            lowering.push(term);
            if s.over_limit() {
                return Err(OnlineProofError::SearchLimit(Reason::TermLimit));
            }
        }
        for &id in self.assertions() {
            s.assert(lowering[id.index()]);
        }
        let assumptions: Vec<_> = self.assumptions().iter().map(|id| lowering[id.index()]).collect();
        let result = s.check_sat_assuming_mode(&assumptions, true);
        let mut ledger = s.take_online_ledger().unwrap_or_default();
        ledger.bind_raw(self.clone(), &lowering[..self.constraint_expressions().len()]);
        Ok(OnlineSearch { solver: s, result, lowering, ledger })
    }

    /// Retain the last conflict and reasons feeding it or a contradicted
    /// query root. Discard local-only auxiliary literals and Skolem steps:
    /// the canonical one-sided reduction supplies its *own* witnesses.
    fn useful(&self, ledger: &TheoryLemmaLedger) -> Result<Vec<Proposal>, OnlineProofError> {
        if self.origin() != ProofOrigin::RawTerms {
            return Err(OnlineProofError::MissingRawOrigin);
        }
        if ledger.source() != Some(self) {
            return Err(OnlineProofError::WrongQuery);
        }
        // bind_raw assigns each source position to at most one proxy.
        // Consume a signed demand once, regardless of its raw multiplicity.
        let mut canonical = FxMap::default();
        for binding in ledger.atoms() {
            for &id in &binding.raw {
                if canonical.insert(id, binding.raw[0]).is_some() {
                    return Err(OnlineProofError::UnmappedAtom);
                }
            }
        }
        let mut needed = FxMap::default();
        for &root in self.assertions().iter().chain(self.assumptions()) {
            let expr = &self.expressions()[root.index()];
            let (atom, positive) =
                if expr.op == OriginOp::Builtin(Kind::Not) { (expr.args[0], true) } else { (root, false) };
            if let Some(&id) = canonical.get(&atom) {
                needed.insert((id, positive), ());
            }
        }
        let raw = |lit: TheoryLiteral| -> Result<RawLiteral, OnlineProofError> {
            let binding = ledger.atoms().get(lit.boolean.var().index()).ok_or(OnlineProofError::UnmappedAtom)?;
            let atom = *binding.raw.first().ok_or(OnlineProofError::UnmappedAtom)?;
            let expected = RawLiteral { atom, positive: binding.boolean == lit.boolean };
            if binding.boolean.var() != lit.boolean.var() || lit.raw != Some(expected) {
                return Err(OnlineProofError::UnmappedAtom);
            }
            Ok(expected)
        };
        let mut keep = Vec::new();
        let mut conflict = false;
        for e in ledger.lemmas().iter().rev() {
            if e.fresh.is_some() || e.premises.iter().chain(&e.conclusion).any(|l| l.raw.is_none()) {
                continue;
            }
            let conclusion = e.conclusion.map(raw).transpose()?;
            if let Some(q) = conclusion {
                if needed.remove(&(q.atom, q.positive)).is_none() {
                    continue;
                }
            } else if conflict {
                continue;
            } else {
                conflict = true;
            }
            let mut clause = Vec::with_capacity(e.premises.len() + 1);
            for &l in &e.premises {
                let a = raw(l)?;
                needed.insert((a.atom, a.positive), ());
                clause.push(RawLiteral { atom: a.atom, positive: !a.positive });
            }
            clause.extend(conclusion);
            keep.push(Proposal { id: e.id, rule: e.rule, clause: clause.into() });
            if keep.len() == MAX_RETAINED {
                break;
            }
        }
        keep.reverse();
        Ok(keep)
    }

    /// Produce one self-contained negation proof per retained explanation,
    /// then one fresh Boolean proof of the complete frozen augmented query.
    /// No dependence on online variable IDs, search order or learnt clauses.
    pub fn prove_online(
        &self,
        ledger: &TheoryLemmaLedger,
        mode: BooleanProofMode,
        limits: ElaborationLimits,
    ) -> Result<OnlineProof, OnlineProofError> {
        let useful = self.useful(ledger)?;
        let (profile, limits) = shares(self.profile(), limits, useful.len() + 1);
        let mut lemmas = Vec::with_capacity(useful.len());
        for Proposal { id, rule, clause } in useful {
            let query = self.derive(profile, Frame::Negate(&clause))?;
            let negation = discharge(&query, mode, limits, Some(id))?;
            lemmas.push(CertifiedLemma { id, rule, clause, negation });
        }
        let query = self.derive(profile, Frame::Residual(&lemmas))?;
        let residual = discharge(&query, mode, limits, None)?;
        Ok(OnlineProof { source: self.clone(), lemmas, residual })
    }

    /// Producer-side consistency replay from the expected input, without a
    /// ledger or solver. This is not a replacement for an independent checker.
    pub fn replay_online(&self, proof: &OnlineProof, limits: ElaborationLimits) -> Result<(), OnlineProofError> {
        if self.origin() != ProofOrigin::RawTerms || self != &proof.source || proof.lemmas.len() > MAX_RETAINED {
            return Err(OnlineProofError::WrongQuery);
        }
        let (profile, limits) = shares(self.profile(), limits, proof.lemmas.len() + 1);
        let check = |frame, artifact: &BooleanProof| {
            let expected = self.derive(profile, frame)?;
            if artifact.canonical.query() != &expected {
                return Err(OnlineProofError::WrongQuery);
            }
            let frozen =
                expected.canonical_cnf().map_err(|e| OnlineProofError::Boolean(BooleanProofError::Circuit(e)))?;
            artifact.lrat.validate(frozen.cnf(), limits).map_err(OnlineProofError::Replay)
        };
        for lemma in &proof.lemmas {
            check(Frame::Negate(&lemma.clause), &lemma.negation)?;
        }
        check(Frame::Residual(&proof.lemmas), &proof.residual)
    }

    fn derive(&self, profile: ProofProfile, frame: Frame<'_>) -> Result<Self, OnlineProofError> {
        let declarations = self
            .declarations()
            .iter()
            .map(|decl| {
                let Declaration::Variable { name, sort, occurrence } = decl else { unreachable!("raw declaration") };
                RawDeclaration { id: *occurrence, name: name.clone(), sort: *sort }
            })
            .collect();
        let mut nodes = Vec::with_capacity(self.expressions().len());
        for expr in self.expressions() {
            let op = match &expr.op {
                OriginOp::Variable(id) => {
                    let Declaration::Variable { occurrence, .. } = self.declarations()[id.index()] else {
                        unreachable!()
                    };
                    RawOp::Variable(occurrence)
                }
                OriginOp::Constant(c) => RawOp::Constant(c.clone()),
                OriginOp::Builtin(kind) => RawOp::Builtin(*kind),
                _ => return Err(OnlineProofError::MissingRawOrigin),
            };
            nodes.push(RawNode { sort: expr.sort, op, args: expr.args.iter().map(|a| a.0).collect() });
        }
        let mut append = |op, args| {
            if nodes.len() >= profile.max_origin_nodes.min(u32::MAX as usize) {
                return Err(OnlineProofError::Input(ProofError::BudgetExceeded(ProofLimit::OriginNodes)));
            }
            let id = nodes.len() as u32;
            nodes.push(RawNode { sort: Sort::Bool, op: RawOp::Builtin(op), args });
            Ok(id)
        };
        let mut assertions = Vec::new();
        let mut assumptions = Vec::new();
        let mut outputs = Vec::new();
        let signed = |lit: &RawLiteral, negate: bool| {
            if !self.constraint_expressions().get(lit.atom.index()).is_some_and(|e| e.sort.is_bool()) {
                return Err(OnlineProofError::UnmappedAtom);
            }
            Ok((lit.atom.0, lit.positive == negate))
        };
        match frame {
            Frame::Negate(clause) => {
                if clause.len() > crate::online::MAX_LITERALS {
                    return Err(OnlineProofError::UnmappedAtom);
                }
                for l in clause {
                    let (id, not) = signed(l, true)?;
                    assertions.push(if not { append(Kind::Not, Box::new([id]))? } else { id });
                }
            }
            Frame::Residual(lemmas) => {
                assertions.extend(self.assertions().iter().map(|id| id.0));
                assumptions.extend(self.assumptions().iter().map(|id| id.0));
                outputs.extend(self.requested_outputs().iter().map(|id| id.0));
                // Preserve both original root sequences as exact prefixes.
                for lemma in lemmas {
                    let mut args = Vec::with_capacity(lemma.clause.len());
                    for l in &lemma.clause {
                        let (id, not) = signed(l, false)?;
                        args.push(if not { append(Kind::Not, Box::new([id]))? } else { id });
                    }
                    assumptions.push(match args.as_slice() {
                        [] => append(Kind::Bool(false), Box::default())?,
                        [id] => *id,
                        _ => append(Kind::Or, args.into())?,
                    });
                }
            }
        }
        Self::from_raw(declarations, nodes, &assertions, &assumptions, &outputs, profile)
            .map_err(OnlineProofError::Input)
    }
}

struct Proposal {
    id: LemmaId,
    rule: Rule,
    clause: Box<[RawLiteral]>,
}

enum Frame<'a> {
    Negate(&'a [RawLiteral]),
    Residual(&'a [CertifiedLemma]),
}

// A ledger does not multiply the caller's search/evidence budget. Split work
// across the finite set of discharges (and replay visits); peak limits still
// apply per CDCL instance. An insufficient share declines the whole artifact.
fn shares(mut p: ProofProfile, mut l: ElaborationLimits, n: usize) -> (ProofProfile, ElaborationLimits) {
    p.max_proof_ticks /= n as u64;
    p.max_evidence_bytes /= n;
    p.max_origin_bytes /= n;
    l.max_input_bytes /= n;
    l.max_output_bytes /= n;
    l.max_literal_visits /= 2 * n;
    l.max_propagation_steps /= 2 * n;
    l.max_emitted_hints /= 2 * n;
    (p, l)
}

fn discharge(
    query: &ProofQuery,
    mode: BooleanProofMode,
    limits: ElaborationLimits,
    lemma: Option<LemmaId>,
) -> Result<Box<BooleanProof>, OnlineProofError> {
    match query.prove_boolean(mode, limits) {
        BooleanProofOutcome::Unsat(proof) => {
            proof.lrat.validate(proof.canonical.cnf(), limits).map_err(OnlineProofError::Replay)?;
            Ok(proof)
        }
        BooleanProofOutcome::Sat(_) | BooleanProofOutcome::AbstractionSat(_) => {
            Err(lemma.map_or(OnlineProofError::ResidualNotRefuted, OnlineProofError::UnprovedLemma))
        }
        BooleanProofOutcome::Incomplete(e) | BooleanProofOutcome::UnsatWithoutProof(e) => {
            Err(OnlineProofError::Boolean(e))
        }
    }
}
