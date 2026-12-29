//! Compositional Boolean obligation simplification for solve preparation.
//!
//! Traverses Boolean DAGs iteratively with memoization and an explicit work budget,
//! dispatching equality leaves to both [`crate::affine::classify_equality`] and
//! [`crate::gf2::classify_equality`] (without merging modular and GF(2) algebras)
//! and propagating proven constants through `Not`, `And`, `Or`, `Xor`, Bool `Eq`
//! (`iff`), and `Ite`.
//!
//! Soundness invariants:
//! - Runs during solve preparation only; never mutates canonical [`Terms`] rewriting
//!   or eager `certified_cnf` generation.
//! - Uses a read-only [`ObligationContext`] that never incorporates sibling disjuncts
//!   or the assertion currently being simplified (no self-anchoring).
//! - Exhausting any node, equality-call, engine, or term budget fails closed by
//!   returning the unsimplified subterm or root safely.
//! - Never iterates over hash maps; results are deterministic.

use crate::affine;
use crate::gf2;
use crate::gf2_packed::{self, HardStop, PackedOutcome};
use crate::term::{FxMap, Kind, Term, Terms};

/// Default cap on Boolean DAG node visits (including memo hits) per check.
pub(crate) const DEFAULT_MAX_NODES: usize = 4_096;
/// Default cap on equality-leaf classifications per check.
pub(crate) const DEFAULT_MAX_EQ_CALLS: usize = 256;
/// Default cumulative step budget for [`affine::classify_equality`] per check.
pub(crate) const DEFAULT_MAX_AFFINE_FUEL: usize = 8_192;
/// Default cumulative node budget for [`gf2::classify_equality`] per check.
pub(crate) const DEFAULT_MAX_GF2_NODES: usize = 65_536;

/// Exact classification of an equality `lhs == rhs` under an immutable context.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExactEq {
    Equal,
    Different,
    Unknown,
}

/// Budget passed into a single engine's equality classifier.
#[derive(Copy, Clone, Debug)]
pub(crate) struct EqualityBudget {
    pub remaining: usize,
    pub cap_hit: bool,
}

impl EqualityBudget {
    pub(crate) fn new(remaining: usize) -> EqualityBudget {
        EqualityBudget { remaining, cap_hit: false }
    }
}

/// Simplified result for a Boolean obligation node.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SimplifiedObligation {
    True,
    False,
    Term(Term),
}

impl SimplifiedObligation {
    fn from_term(terms: &Terms, t: Term) -> SimplifiedObligation {
        match terms.bool_value(t) {
            Some(true) => SimplifiedObligation::True,
            Some(false) => SimplifiedObligation::False,
            None => SimplifiedObligation::Term(t),
        }
    }

    pub(crate) fn into_term(self, terms: &mut Terms) -> Term {
        match self {
            SimplifiedObligation::True => terms.tt(),
            SimplifiedObligation::False => terms.ff(),
            SimplifiedObligation::Term(t) => t,
        }
    }
}

/// Read-only algebraic anchors visible during simplification.
///
/// Ordinary checks and family base preparation pass empty anchors so assertions
/// cannot anchor themselves or each other. Family probe simplification passes only
/// the retained base anchors.
#[derive(Copy, Clone)]
pub(crate) struct ObligationContext<'a> {
    pub affine: &'a affine::Anchors,
    pub gf2: &'a gf2::Anchors,
}

/// Aggregate work budget shared across all roots of one check's simplification pass.
pub(crate) struct ObligationBudget<'q> {
    pub max_nodes: usize,
    pub nodes_used: usize,
    pub max_eq_calls: usize,
    pub eq_calls_used: usize,
    pub max_affine_fuel: usize,
    pub affine_fuel_used: usize,
    pub gf2: gf2::Gf2WorkBudget,
    pub packed: gf2_packed::Pass<'q>,
}

impl Default for ObligationBudget<'_> {
    fn default() -> Self {
        ObligationBudget {
            max_nodes: DEFAULT_MAX_NODES,
            nodes_used: 0,
            max_eq_calls: DEFAULT_MAX_EQ_CALLS,
            eq_calls_used: 0,
            max_affine_fuel: DEFAULT_MAX_AFFINE_FUEL,
            affine_fuel_used: 0,
            gf2: gf2::Gf2WorkBudget::new(DEFAULT_MAX_GF2_NODES),
            packed: gf2_packed::Pass::default(),
        }
    }
}

/// Deterministic counters emitted by one obligation simplification pass.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ObligationTelemetry {
    pub rewrites: u64,
    pub budget_exits: u64,
    pub affine_attempts: u64,
    pub affine_proved: u64,
    pub affine_cap_exits: u64,
    pub gf2_attempts: u64,
    pub gf2_proved: u64,
    pub gf2_cap_exits: u64,
}

/// A second pass over residual Boolean obligations only. Positive equations
/// below top-level conjunctions are premises; an equation below any other
/// connective is a query, never a premise (even in a sibling of the goal).
/// `memo` blocks substitution at every leaf, including the premises themselves.
pub(crate) struct Demands {
    pub premises: Vec<Term>,
    pub goals: Vec<Term>,
    pub memo: FxMap<Term, Term>,
    pub inspect_base: bool,
    pub has_rows: bool,
}

impl Demands {
    pub(crate) fn collect(
        terms: &Terms,
        base: &[Term],
        roots: &[Term],
        inspect_base: bool,
        meter: &crate::linear_bridge::Meter,
    ) -> Option<Self> {
        let mut result =
            Self { premises: Vec::new(), goals: Vec::new(), memo: FxMap::default(), inspect_base, has_rows: false };
        let mut seen = FxMap::default();
        let mut left = DEFAULT_MAX_NODES;
        let mut pending = Vec::new();
        for (prefix, group) in [(false, roots), (true, base)] {
            if prefix {
                // A new premise can force a previously unresolved base goal.
                // A pure residual delta need not even walk the base.
                result.inspect_base |= !result.premises.is_empty();
                if !result.inspect_base && result.goals.is_empty() {
                    break;
                }
            }
            left = left.checked_sub(group.len())?;
            meter.charge(group.len()).then_some(())?;
            pending.extend(group.iter().map(|&t| (t, true)));
            while let Some((t, asserted)) = pending.pop() {
                if seen.insert((t, asserted), ()).is_some() {
                    continue;
                }
                // Reuse this metered traversal for the uncached retry gate.
                // Only asserted conjuncts are rows, including Boolean parity.
                if !prefix && asserted && !result.has_rows {
                    result.has_rows = crate::gf2_linear::equation(terms, t).is_some();
                }
                let kind = terms.kind(t);
                if matches!(kind, Kind::And | Kind::Or | Kind::Not | Kind::Xor | Kind::Ite) {
                    if prefix && !result.inspect_base && kind != Kind::And {
                        continue;
                    }
                    let args = terms.args(t);
                    left = left.checked_sub(args.len())?;
                    meter.charge(args.len()).then_some(())?;
                    pending.extend(args.iter().map(|&arg| (arg, asserted && kind == Kind::And)));
                } else {
                    result.memo.insert(t, t);
                    if kind == Kind::Eq && terms.sort(terms.arg(t, 0)).is_bv() {
                        if asserted {
                            result.premises.push(t);
                        } else {
                            if result.goals.len() == DEFAULT_MAX_EQ_CALLS {
                                return None;
                            }
                            result.goals.push(t);
                        }
                    }
                }
            }
        }
        // The same hash-consed Eq may be both asserted and used below a
        // negation. Never override an anchor's identity entry in the memo.
        result.goals.retain(|&t| !seen.contains_key(&(t, true)));
        Some(result)
    }
}

enum Frame {
    Enter(Term),
    Not { orig: Term, child: Term },
    List { orig: Term, is_and: bool, next: usize, kept: Vec<Term>, changed: bool },
    BinaryBool { orig: Term, lhs: Term, rhs: Term, is_eq: bool },
    IteCond { orig: Term, cond: Term, then_t: Term, else_t: Term },
    IteSelected { orig: Term, selected: Term },
    IteBranches { orig: Term, cond: Term, cond_res: Term, then_t: Term, else_t: Term },
}

struct Simplifier<'a, 'q> {
    ctx: ObligationContext<'a>,
    budget: &'a mut ObligationBudget<'q>,
    telemetry: &'a mut ObligationTelemetry,
    memo: FxMap<Term, SimplifiedObligation>,
    stack: Vec<Frame>,
}

impl<'a, 'q> Simplifier<'a, 'q> {
    fn new(
        ctx: ObligationContext<'a>,
        budget: &'a mut ObligationBudget<'q>,
        telemetry: &'a mut ObligationTelemetry,
    ) -> Self {
        Simplifier { ctx, budget, telemetry, memo: FxMap::default(), stack: Vec::new() }
    }

    fn charge_node(&mut self) -> bool {
        self.budget.nodes_used = self.budget.nodes_used.saturating_add(1);
        if self.budget.nodes_used > self.budget.max_nodes {
            self.telemetry.budget_exits += 1;
            return false;
        }
        true
    }

    fn finish(&mut self, orig: Term, value: SimplifiedObligation) {
        if value != SimplifiedObligation::Term(orig) {
            self.telemetry.rewrites += 1;
        }
        self.memo.insert(orig, value);
    }

    fn fallback_root(&mut self, root: Term) -> Result<SimplifiedObligation, HardStop> {
        self.stack.clear();
        Ok(SimplifiedObligation::Term(root))
    }

    fn classify_bool_eq(&mut self, terms: &Terms, lhs: Term, rhs: Term) -> Result<ExactEq, HardStop> {
        if lhs == rhs {
            return Ok(ExactEq::Equal);
        }
        if self.budget.eq_calls_used >= self.budget.max_eq_calls {
            self.telemetry.budget_exits += 1;
            return Ok(ExactEq::Unknown);
        }
        self.budget.eq_calls_used += 1;
        self.try_gf2(terms, lhs, rhs)
    }

    fn classify_bv_eq(&mut self, terms: &Terms, lhs: Term, rhs: Term) -> Result<ExactEq, HardStop> {
        let eq = self.classify_bv_pair(terms, lhs, rhs)?;
        if eq != ExactEq::Unknown {
            return Ok(eq);
        }
        // Single-level split for matching-condition BV ITEs (e.g. modular arm + GF(2) arm).
        if terms.kind(lhs) == Kind::Ite && terms.kind(rhs) == Kind::Ite && terms.arg(lhs, 0) == terms.arg(rhs, 0) {
            let then_eq = self.classify_bv_pair(terms, terms.arg(lhs, 1), terms.arg(rhs, 1))?;
            if then_eq == ExactEq::Unknown {
                return Ok(ExactEq::Unknown);
            }
            let else_eq = self.classify_bv_pair(terms, terms.arg(lhs, 2), terms.arg(rhs, 2))?;
            if else_eq == then_eq {
                return Ok(then_eq);
            }
        }
        Ok(ExactEq::Unknown)
    }

    fn classify_bv_pair(&mut self, terms: &Terms, lhs: Term, rhs: Term) -> Result<ExactEq, HardStop> {
        if lhs == rhs {
            return Ok(ExactEq::Equal);
        }
        if self.budget.eq_calls_used >= self.budget.max_eq_calls {
            self.telemetry.budget_exits += 1;
            return Ok(ExactEq::Unknown);
        }
        self.budget.eq_calls_used += 1;
        let aff = self.try_affine(terms, lhs, rhs);
        if aff != ExactEq::Unknown {
            return Ok(aff);
        }
        self.try_gf2(terms, lhs, rhs)
    }

    fn try_affine(&mut self, terms: &Terms, lhs: Term, rhs: Term) -> ExactEq {
        let remaining = self.budget.max_affine_fuel.saturating_sub(self.budget.affine_fuel_used);
        let mut eq_budget = EqualityBudget::new(remaining);
        self.telemetry.affine_attempts += 1;
        let result = affine::classify_equality(terms, lhs, rhs, self.ctx.affine, &mut eq_budget);
        let spent = remaining.saturating_sub(eq_budget.remaining);
        self.budget.affine_fuel_used = self.budget.affine_fuel_used.saturating_add(spent);
        if eq_budget.cap_hit {
            self.telemetry.affine_cap_exits += 1;
        }
        if result != ExactEq::Unknown {
            self.telemetry.affine_proved += 1;
        }
        result
    }

    fn try_gf2(&mut self, terms: &Terms, lhs: Term, rhs: Term) -> Result<ExactEq, HardStop> {
        self.telemetry.gf2_attempts += 1;
        let result = match gf2::classify_equality(terms, lhs, rhs, self.ctx.gf2, &mut self.budget.gf2) {
            Ok(eq) => eq,
            Err(gf2::Limit) => {
                self.telemetry.gf2_cap_exits += 1;
                match self.budget.packed.classify(terms, lhs, rhs)? {
                    PackedOutcome::Equal => ExactEq::Equal,
                    PackedOutcome::Different { .. } => ExactEq::Different,
                    PackedOutcome::Mismatch(_) | PackedOutcome::Declined(_) => ExactEq::Unknown,
                }
            }
        };
        if result != ExactEq::Unknown {
            self.telemetry.gf2_proved += 1;
        }
        Ok(result)
    }

    fn try_gf2_bool_const(&mut self, terms: &Terms, term: Term) -> Option<bool> {
        if self.budget.eq_calls_used >= self.budget.max_eq_calls {
            self.telemetry.budget_exits += 1;
            return None;
        }
        self.budget.eq_calls_used += 1;
        self.telemetry.gf2_attempts += 1;
        let result = gf2::classify_bool_constant(terms, term, &mut self.budget.gf2);
        if self.budget.gf2.cap_hit {
            self.telemetry.gf2_cap_exits += 1;
        }
        if result.is_some() {
            self.telemetry.gf2_proved += 1;
        }
        result
    }

    fn simplify_root(&mut self, terms: &mut Terms, root: Term) -> Result<SimplifiedObligation, HardStop> {
        debug_assert!(terms.sort(root).is_bool());
        if terms.over_limit() || !self.charge_node() {
            return Ok(SimplifiedObligation::Term(root));
        }
        if let Some(&cached) = self.memo.get(&root) {
            return Ok(cached);
        }
        self.stack.clear();
        self.stack.push(Frame::Enter(root));
        // Root already paid for its initial Enter check.
        let mut root_entered = false;
        'frames: while let Some(frame) = self.stack.pop() {
            if terms.over_limit() {
                return self.fallback_root(root);
            }
            match frame {
                Frame::Enter(t) => {
                    if root_entered && !self.charge_node() {
                        return self.fallback_root(root);
                    }
                    root_entered = true;
                    if self.memo.contains_key(&t) {
                        continue;
                    }
                    if let Some(b) = terms.bool_value(t) {
                        let res = if b { SimplifiedObligation::True } else { SimplifiedObligation::False };
                        self.memo.insert(t, res);
                        continue;
                    }
                    match terms.kind(t) {
                        Kind::Not => {
                            let child = terms.arg(t, 0);
                            if let Some(&val) = self.memo.get(&child) {
                                if !self.charge_node() {
                                    return self.fallback_root(root);
                                }
                                let res = self.eval_not(terms, t, child, val);
                                self.finish(t, res);
                            } else {
                                self.stack.push(Frame::Not { orig: t, child });
                                self.stack.push(Frame::Enter(child));
                            }
                        }
                        Kind::And => {
                            self.stack.push(Frame::List {
                                orig: t,
                                is_and: true,
                                next: 0,
                                kept: Vec::new(),
                                changed: false,
                            });
                        }
                        Kind::Or => {
                            self.stack.push(Frame::List {
                                orig: t,
                                is_and: false,
                                next: 0,
                                kept: Vec::new(),
                                changed: false,
                            });
                        }
                        Kind::Xor => {
                            let (lhs, rhs) = (terms.arg(t, 0), terms.arg(t, 1));
                            self.stack.push(Frame::BinaryBool { orig: t, lhs, rhs, is_eq: false });
                            if self.memo.contains_key(&rhs) {
                                if !self.charge_node() {
                                    return self.fallback_root(root);
                                }
                            } else {
                                self.stack.push(Frame::Enter(rhs));
                            }
                            if self.memo.contains_key(&lhs) {
                                if !self.charge_node() {
                                    return self.fallback_root(root);
                                }
                            } else {
                                self.stack.push(Frame::Enter(lhs));
                            }
                        }
                        Kind::Ite => {
                            let (cond, then_t, else_t) = (terms.arg(t, 0), terms.arg(t, 1), terms.arg(t, 2));
                            self.stack.push(Frame::IteCond { orig: t, cond, then_t, else_t });
                            if self.memo.contains_key(&cond) {
                                if !self.charge_node() {
                                    return self.fallback_root(root);
                                }
                            } else {
                                self.stack.push(Frame::Enter(cond));
                            }
                        }
                        Kind::Eq => {
                            let (lhs, rhs) = (terms.arg(t, 0), terms.arg(t, 1));
                            if lhs == rhs {
                                self.finish(t, SimplifiedObligation::True);
                            } else if terms.sort(lhs).is_bool() {
                                self.stack.push(Frame::BinaryBool { orig: t, lhs, rhs, is_eq: true });
                                if self.memo.contains_key(&rhs) {
                                    if !self.charge_node() {
                                        return self.fallback_root(root);
                                    }
                                } else {
                                    self.stack.push(Frame::Enter(rhs));
                                }
                                if self.memo.contains_key(&lhs) {
                                    if !self.charge_node() {
                                        return self.fallback_root(root);
                                    }
                                } else {
                                    self.stack.push(Frame::Enter(lhs));
                                }
                            } else if terms.sort(lhs).is_bv() {
                                let res = match self.classify_bv_eq(terms, lhs, rhs)? {
                                    ExactEq::Equal => SimplifiedObligation::True,
                                    ExactEq::Different => SimplifiedObligation::False,
                                    ExactEq::Unknown => SimplifiedObligation::Term(t),
                                };
                                self.finish(t, res);
                            } else {
                                self.memo.insert(t, SimplifiedObligation::Term(t));
                            }
                        }
                        _ => {
                            self.memo.insert(t, SimplifiedObligation::Term(t));
                        }
                    }
                }
                Frame::Not { orig, child } => {
                    let val = self.memo[&child];
                    let res = self.eval_not(terms, orig, child, val);
                    self.finish(orig, res);
                }
                Frame::List { orig, is_and, mut next, mut kept, mut changed } => {
                    let arg_count = terms.args(orig).len();
                    if next > 0 {
                        let prev_orig = terms.arg(orig, next - 1);
                        match self.memo[&prev_orig] {
                            SimplifiedObligation::False if is_and => {
                                self.finish(orig, SimplifiedObligation::False);
                                continue;
                            }
                            SimplifiedObligation::True if !is_and => {
                                self.finish(orig, SimplifiedObligation::True);
                                continue;
                            }
                            SimplifiedObligation::True | SimplifiedObligation::False => {
                                changed = true;
                            }
                            SimplifiedObligation::Term(new_child) => {
                                if new_child != prev_orig {
                                    changed = true;
                                }
                                kept.push(new_child);
                            }
                        }
                    }
                    while next < arg_count {
                        let child = terms.arg(orig, next);
                        let Some(&cached) = self.memo.get(&child) else {
                            self.stack.push(Frame::List { orig, is_and, next: next + 1, kept, changed });
                            self.stack.push(Frame::Enter(child));
                            continue 'frames;
                        };
                        if !self.charge_node() {
                            return self.fallback_root(root);
                        }
                        next += 1;
                        match cached {
                            SimplifiedObligation::False if is_and => {
                                self.finish(orig, SimplifiedObligation::False);
                                continue 'frames;
                            }
                            SimplifiedObligation::True if !is_and => {
                                self.finish(orig, SimplifiedObligation::True);
                                continue 'frames;
                            }
                            SimplifiedObligation::True | SimplifiedObligation::False => {
                                changed = true;
                            }
                            SimplifiedObligation::Term(new_child) => {
                                if new_child != child {
                                    changed = true;
                                }
                                kept.push(new_child);
                            }
                        }
                    }
                    let res = if kept.is_empty() {
                        if is_and { SimplifiedObligation::True } else { SimplifiedObligation::False }
                    } else if !changed {
                        SimplifiedObligation::Term(orig)
                    } else if kept.len() == 1 {
                        SimplifiedObligation::from_term(terms, kept[0])
                    } else {
                        let rebuilt = if is_and { terms.and(&kept) } else { terms.or(&kept) };
                        SimplifiedObligation::from_term(terms, rebuilt)
                    };
                    self.finish(orig, res);
                }
                Frame::BinaryBool { orig, lhs, rhs, is_eq } => {
                    let Some(&lv) = self.memo.get(&lhs) else {
                        self.stack.push(Frame::BinaryBool { orig, lhs, rhs, is_eq });
                        self.stack.push(Frame::Enter(lhs));
                        continue;
                    };
                    let Some(&rv) = self.memo.get(&rhs) else {
                        self.stack.push(Frame::BinaryBool { orig, lhs, rhs, is_eq });
                        self.stack.push(Frame::Enter(rhs));
                        continue;
                    };
                    let res = if is_eq {
                        self.eval_bool_eq(terms, orig, lhs, rhs, lv, rv)?
                    } else {
                        self.eval_xor(terms, orig, lhs, rhs, lv, rv)?
                    };
                    self.finish(orig, res);
                }
                Frame::IteCond { orig, cond, then_t, else_t } => {
                    let cv = self.memo[&cond];
                    match cv {
                        SimplifiedObligation::True => {
                            if let Some(&tv) = self.memo.get(&then_t) {
                                if !self.charge_node() {
                                    return self.fallback_root(root);
                                }
                                self.finish(orig, tv);
                            } else {
                                self.stack.push(Frame::IteSelected { orig, selected: then_t });
                                self.stack.push(Frame::Enter(then_t));
                            }
                        }
                        SimplifiedObligation::False => {
                            if let Some(&ev) = self.memo.get(&else_t) {
                                if !self.charge_node() {
                                    return self.fallback_root(root);
                                }
                                self.finish(orig, ev);
                            } else {
                                self.stack.push(Frame::IteSelected { orig, selected: else_t });
                                self.stack.push(Frame::Enter(else_t));
                            }
                        }
                        SimplifiedObligation::Term(cond_res) => {
                            self.stack.push(Frame::IteBranches { orig, cond, cond_res, then_t, else_t });
                            if self.memo.contains_key(&else_t) {
                                if !self.charge_node() {
                                    return self.fallback_root(root);
                                }
                            } else {
                                self.stack.push(Frame::Enter(else_t));
                            }
                            if self.memo.contains_key(&then_t) {
                                if !self.charge_node() {
                                    return self.fallback_root(root);
                                }
                            } else {
                                self.stack.push(Frame::Enter(then_t));
                            }
                        }
                    }
                }
                Frame::IteSelected { orig, selected } => {
                    let res = self.memo[&selected];
                    self.finish(orig, res);
                }
                Frame::IteBranches { orig, cond, cond_res, then_t, else_t } => {
                    let tv = self.memo[&then_t];
                    let ev = self.memo[&else_t];
                    let res = if tv == ev {
                        tv
                    } else if tv == SimplifiedObligation::True && ev == SimplifiedObligation::False {
                        SimplifiedObligation::Term(cond_res)
                    } else if tv == SimplifiedObligation::False && ev == SimplifiedObligation::True {
                        let flipped = terms.not(cond_res);
                        SimplifiedObligation::from_term(terms, flipped)
                    } else if cond_res == cond
                        && tv == SimplifiedObligation::Term(then_t)
                        && ev == SimplifiedObligation::Term(else_t)
                    {
                        match self.try_gf2_bool_const(terms, orig) {
                            Some(true) => SimplifiedObligation::True,
                            Some(false) => SimplifiedObligation::False,
                            None => SimplifiedObligation::Term(orig),
                        }
                    } else {
                        let tt = tv.into_term(terms);
                        let ee = ev.into_term(terms);
                        let rebuilt = terms.ite(cond_res, tt, ee);
                        if !terms.over_limit()
                            && let Some(val) = self.try_gf2_bool_const(terms, rebuilt)
                        {
                            if val { SimplifiedObligation::True } else { SimplifiedObligation::False }
                        } else {
                            SimplifiedObligation::from_term(terms, rebuilt)
                        }
                    };
                    self.finish(orig, res);
                }
            }
        }
        Ok(self.memo[&root])
    }

    fn eval_not(&self, terms: &mut Terms, orig: Term, child: Term, val: SimplifiedObligation) -> SimplifiedObligation {
        match val {
            SimplifiedObligation::True => SimplifiedObligation::False,
            SimplifiedObligation::False => SimplifiedObligation::True,
            SimplifiedObligation::Term(new_child) if new_child == child => SimplifiedObligation::Term(orig),
            SimplifiedObligation::Term(new_child) => {
                let flipped = terms.not(new_child);
                SimplifiedObligation::from_term(terms, flipped)
            }
        }
    }

    fn eval_xor(
        &mut self,
        terms: &mut Terms,
        orig: Term,
        lhs: Term,
        rhs: Term,
        lv: SimplifiedObligation,
        rv: SimplifiedObligation,
    ) -> Result<SimplifiedObligation, HardStop> {
        Ok(match (lv, rv) {
            (SimplifiedObligation::True, SimplifiedObligation::True)
            | (SimplifiedObligation::False, SimplifiedObligation::False) => SimplifiedObligation::False,
            (SimplifiedObligation::True, SimplifiedObligation::False)
            | (SimplifiedObligation::False, SimplifiedObligation::True) => SimplifiedObligation::True,
            (SimplifiedObligation::True, SimplifiedObligation::Term(y))
            | (SimplifiedObligation::Term(y), SimplifiedObligation::True) => {
                let flipped = terms.not(y);
                SimplifiedObligation::from_term(terms, flipped)
            }
            (SimplifiedObligation::False, SimplifiedObligation::Term(y))
            | (SimplifiedObligation::Term(y), SimplifiedObligation::False) => SimplifiedObligation::Term(y),
            (SimplifiedObligation::Term(x), SimplifiedObligation::Term(y)) if x == y => SimplifiedObligation::False,
            (SimplifiedObligation::Term(x), SimplifiedObligation::Term(y)) => {
                match self.classify_bool_eq(terms, x, y)? {
                    ExactEq::Equal => SimplifiedObligation::False,
                    ExactEq::Different => SimplifiedObligation::True,
                    ExactEq::Unknown if x == lhs && y == rhs => SimplifiedObligation::Term(orig),
                    ExactEq::Unknown => {
                        let rebuilt = terms.xor(x, y);
                        SimplifiedObligation::from_term(terms, rebuilt)
                    }
                }
            }
        })
    }

    fn eval_bool_eq(
        &mut self,
        terms: &mut Terms,
        orig: Term,
        lhs: Term,
        rhs: Term,
        lv: SimplifiedObligation,
        rv: SimplifiedObligation,
    ) -> Result<SimplifiedObligation, HardStop> {
        Ok(match (lv, rv) {
            (SimplifiedObligation::True, SimplifiedObligation::True)
            | (SimplifiedObligation::False, SimplifiedObligation::False) => SimplifiedObligation::True,
            (SimplifiedObligation::True, SimplifiedObligation::False)
            | (SimplifiedObligation::False, SimplifiedObligation::True) => SimplifiedObligation::False,
            (SimplifiedObligation::True, SimplifiedObligation::Term(y))
            | (SimplifiedObligation::Term(y), SimplifiedObligation::True) => SimplifiedObligation::Term(y),
            (SimplifiedObligation::False, SimplifiedObligation::Term(y))
            | (SimplifiedObligation::Term(y), SimplifiedObligation::False) => {
                let flipped = terms.not(y);
                SimplifiedObligation::from_term(terms, flipped)
            }
            (SimplifiedObligation::Term(x), SimplifiedObligation::Term(y)) => {
                match self.classify_bool_eq(terms, x, y)? {
                    ExactEq::Equal => SimplifiedObligation::True,
                    ExactEq::Different => SimplifiedObligation::False,
                    ExactEq::Unknown if x == lhs && y == rhs => SimplifiedObligation::Term(orig),
                    ExactEq::Unknown => {
                        let rebuilt = terms.eq(x, y);
                        SimplifiedObligation::from_term(terms, rebuilt)
                    }
                }
            }
        })
    }
}

/// Simplifies a single Boolean obligation root under an immutable algebraic context.
#[cfg(test)]
pub(crate) fn simplify_obligation(
    terms: &mut Terms,
    root: Term,
    ctx: ObligationContext<'_>,
    budget: &mut ObligationBudget,
    telemetry: &mut ObligationTelemetry,
) -> SimplifiedObligation {
    if terms.over_limit() {
        telemetry.budget_exits += 1;
        return SimplifiedObligation::Term(root);
    }
    let mut simplifier = Simplifier::new(ctx, budget, telemetry);
    let res = simplifier.simplify_root(terms, root).unwrap();
    if terms.over_limit() {
        telemetry.budget_exits += 1;
        return SimplifiedObligation::Term(root);
    }
    res
}

/// Simplifies a conjunction of Boolean roots using one shared memo table and budget.
/// Returns `true` if any root simplifies to `False` (short-circuiting the remainder).
pub(crate) fn simplify_obligations(
    terms: &mut Terms,
    roots: &[Term],
    ctx: ObligationContext<'_>,
    budget: &mut ObligationBudget,
    telemetry: &mut ObligationTelemetry,
) -> Result<(Vec<Term>, bool), HardStop> {
    if roots.is_empty() {
        return Ok((Vec::new(), false));
    }
    if terms.over_limit() {
        telemetry.budget_exits += 1;
        return Ok((roots.to_vec(), false));
    }
    let mut simplifier = Simplifier::new(ctx, budget, telemetry);
    let mut out = Vec::with_capacity(roots.len());
    for (i, &root) in roots.iter().enumerate() {
        let simplified =
            simplifier.simplify_root(terms, root).inspect_err(|_| simplifier.telemetry.budget_exits += 1)?;
        if terms.over_limit() {
            telemetry.budget_exits += 1;
            out.push(root);
            out.extend_from_slice(&roots[i + 1..]);
            return Ok((out, false));
        }
        match simplified {
            SimplifiedObligation::True => simplifier.budget.packed.note_disequality(terms, root),
            SimplifiedObligation::False => return Ok((Vec::new(), true)),
            SimplifiedObligation::Term(t) => out.push(t),
        }
    }
    Ok((out, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memo_hits_charge_node_budget() {
        let mut terms = Terms::new();
        let a = terms.declare_bv("a", 8);
        let b = terms.declare_bv("b", 8);
        let mut node = terms.eq(a, b);
        for i in 0..8 {
            let p = terms.declare_bool(&format!("p{i}"));
            let left = terms.and2(node, p);
            let right = terms.or2(node, p);
            node = terms.xor(left, right);
        }
        let distinct_bool_nodes = terms.topological(&[node]).into_iter().filter(|&t| terms.sort(t).is_bool()).count();
        let aff = affine::Anchors::default();
        let gf2 = gf2::Anchors::default();
        let ctx = ObligationContext { affine: &aff, gf2: &gf2 };
        let mut full_budget = ObligationBudget::default();
        let mut full_tel = ObligationTelemetry::default();
        let _ = simplify_obligation(&mut terms, node, ctx, &mut full_budget, &mut full_tel);
        assert!(
            full_budget.nodes_used > distinct_bool_nodes,
            "expected charged visits {} > distinct Bool nodes {}",
            full_budget.nodes_used,
            distinct_bool_nodes
        );
        // Pick a cap strictly above distinct nodes so this fails if memo hits are free.
        let mut budget = ObligationBudget { max_nodes: distinct_bool_nodes, ..ObligationBudget::default() };
        let mut tel = ObligationTelemetry::default();
        let res = simplify_obligation(&mut terms, node, ctx, &mut budget, &mut tel);
        assert_eq!(res, SimplifiedObligation::Term(node));
        assert_eq!(tel.budget_exits, 1);
        assert!(budget.nodes_used > budget.max_nodes);
    }

    #[test]
    fn matching_condition_bv_ite_combines_affine_and_gf2() {
        let mut terms = Terms::new();
        let g = terms.declare_bool("g");
        let x = terms.declare_bv("x", 8);
        let y = terms.declare_bv("y", 8);
        let xy_xor = terms.bvxor(x, y);
        let xy_and = terms.bvand(x, y);
        let two = terms.bv_u64(2, 8);
        let two_and = terms.bvmul(two, xy_and);
        let mod_lhs = terms.bvadd(xy_xor, two_and);
        let mod_rhs = terms.bvadd(x, y);

        let gf2_lhs = terms.bvxor(xy_xor, y);
        let gf2_rhs = x;
        let lhs = terms.ite(g, mod_lhs, gf2_lhs);
        let rhs = terms.ite(g, mod_rhs, gf2_rhs);
        let eq = terms.eq(lhs, rhs);

        let aff = affine::Anchors::default();
        let gf2 = gf2::Anchors::default();
        let ctx = ObligationContext { affine: &aff, gf2: &gf2 };
        let mut budget = ObligationBudget::default();
        let mut tel = ObligationTelemetry::default();
        let res = simplify_obligation(&mut terms, eq, ctx, &mut budget, &mut tel);
        assert_eq!(res, SimplifiedObligation::True);
        assert!(tel.affine_proved >= 1);
    }

    #[test]
    fn cumulative_gf2_work_budget_stops_repeated_heavy_leaves() {
        let mut terms = Terms::new();
        let vars: Vec<Term> = (0..64).map(|i| terms.declare_bv(&format!("v{i}"), 1)).collect();
        let mut leaves = Vec::new();
        // Build 16 distinct ~64-atom XOR leaves; each fits comfortably inside per-leaf
        // limits, while their cumulative `xor_work` exceeds the shared budget below.
        for k in 0..16usize {
            let mut acc = vars[k];
            for step in 1..64usize {
                acc = terms.bvxor(acc, vars[(k + step) % 64]);
            }
            let target = terms.declare_bv(&format!("t{k}"), 1);
            leaves.push(terms.eq(acc, target));
        }

        let aff = affine::Anchors::default();
        let gf2 = gf2::Anchors::default();
        let ctx = ObligationContext { affine: &aff, gf2: &gf2 };
        let mut gf2_budget = gf2::Gf2WorkBudget::new(65_536);
        gf2_budget.xor_work = 6_000;
        let mut budget = ObligationBudget { gf2: gf2_budget, ..ObligationBudget::default() };
        let mut tel = ObligationTelemetry::default();
        let (out, unsat) = simplify_obligations(&mut terms, &leaves, ctx, &mut budget, &mut tel).unwrap();
        assert!(!unsat);
        assert_eq!(out, leaves);
        assert!(tel.gf2_cap_exits >= 1, "expected GF(2) work cap exit: {tel:?}");
        assert_eq!(budget.gf2.xor_work, 0, "expected cumulative xor_work drained: {:?}", budget.gf2);
        assert!(budget.gf2.nodes > 0, "node budget must remain unused when xor_work triggers: {:?}", budget.gf2);
        assert!(budget.gf2.total_atoms < gf2_budget.total_atoms);
        assert!(budget.gf2.steps < gf2_budget.steps);
        assert!(budget.gf2.bit_comparisons < gf2_budget.bit_comparisons);
        assert!(tel.gf2_cap_exits >= 2, "subsequent leaves should fail fast once xor_work is exhausted: {tel:?}");
    }

    #[test]
    fn simplify_obligations_breaks_early_on_term_limit() {
        let mut terms = Terms::new();
        let a = terms.declare_bool("a");
        let b = terms.declare_bool("b");
        let c = terms.declare_bool("c");
        let roots = [a, b, c];
        terms.set_limit(Some(0));
        let aff = affine::Anchors::default();
        let gf2 = gf2::Anchors::default();
        let ctx = ObligationContext { affine: &aff, gf2: &gf2 };
        let mut budget = ObligationBudget::default();
        let mut tel = ObligationTelemetry::default();
        let (out, unsat) = simplify_obligations(&mut terms, &roots, ctx, &mut budget, &mut tel).unwrap();
        assert!(!unsat);
        assert_eq!(out, roots);
        assert_eq!(tel.budget_exits, 1, "expected a single budget exit on term limit: {tel:?}");
    }

    #[test]
    fn final_rebuild_crossing_term_limit_records_single_budget_exit() {
        let mut terms = Terms::new();
        let p = terms.declare_bool("p");
        let q = terms.declare_bool("q");
        let x = terms.declare_bv("x", 16);
        let y = terms.declare_bv("y", 16);
        let xy_xor = terms.bvxor(x, y);
        let xy_and = terms.bvand(x, y);
        let two = terms.bv_u64(2, 16);
        let two_and = terms.bvmul(two, xy_and);
        let lhs = terms.bvadd(xy_xor, two_and);
        let rhs = terms.bvadd(x, y);
        let eq = terms.eq(lhs, rhs);
        let neq = terms.not(eq);
        let root = terms.or(&[p, q, neq]);

        // Set limit exactly at current store size so the final `or(&[p, q])` rebuild
        // crosses `over_limit()` on the last frame of the only root.
        terms.set_limit(Some(terms.len()));
        let aff = affine::Anchors::default();
        let gf2 = gf2::Anchors::default();
        let ctx = ObligationContext { affine: &aff, gf2: &gf2 };
        let mut budget = ObligationBudget::default();
        let mut tel = ObligationTelemetry::default();
        let (out, unsat) = simplify_obligations(&mut terms, &[root], ctx, &mut budget, &mut tel).unwrap();
        assert!(terms.over_limit(), "expected final rebuild to cross term limit");
        assert!(!unsat);
        assert_eq!(out, [root]);
        assert_eq!(tel.budget_exits, 1, "expected exactly one budget exit: {tel:?}");
    }
}
