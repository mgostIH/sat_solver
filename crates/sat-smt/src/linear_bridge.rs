//! Bounded, scope-local exchange between modular and GF(2) linear systems.
//!
//! Round n uses only consequences checked in earlier rounds. No assertion is
//! rewritten or cached in the arena. On the GF side each exported bit is checked
//! by XORing *original* rows. On the modular side each prefix is checked by a
//! linear combination of *original* rows, scaled to the appropriate precision.
//! Neither a particular solution nor an opaque column is evidence of a fact.

use crate::gf2::Normalizer;
use crate::gf2_linear::{
    self, BitAtom, Gf2Block, Gf2Limit, Gf2Options, Gf2Recovery, Gf2Status, Gf2Vector, Gf2WorkStats, assignable,
};
use crate::mod_linear::{self, ModBlock, ModLimit, ModOptions, ModStatus, ModWorkStats};
use crate::proof::{Links, Trace};
use crate::{BvVal, Kind, Model, Term, Terms, Value};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};

/// One check's remaining allowance, shared by both domains and all rounds.
/// Standalone matrix/bridge APIs use only their own existing hard caps.
#[derive(Default)]
pub(crate) struct Meter<'a> {
    pub limit: Option<u64>,
    pub stop: Option<&'a AtomicBool>,
    /// Only a separate replay on the captured input uses portable rules.
    pub proof: Option<crate::proof::ProofPoll<'a>>,
    pub spent: Cell<u64>,
    pub exhausted: Cell<bool>,
    pub cancelled: Cell<bool>,
}

impl Meter<'_> {
    pub(crate) fn charge(&self, n: usize) -> bool {
        let Some(limit) = self.limit else { return true };
        if self.stop.is_some_and(|flag| flag.load(Ordering::Relaxed))
            || self.proof.as_ref().and_then(|p| p.interrupt).is_some_and(|f| f(crate::proof::ProofPhase::Algebraic))
        {
            self.cancelled.set(true);
            return false;
        }
        let spent = self.spent.get();
        if n as u64 > limit - spent {
            self.exhausted.set(true);
            self.spent.set(limit);
            return false;
        }
        self.spent.set(spent + n as u64);
        true
    }
}

/// Prepared, import-free family base with explicit readiness fields.
/// Only verified base consequences enter `closure`; probe rows and recoveries
/// stay strictly on the stack of the active check.
pub(crate) struct Basis {
    pub options: BridgeOptions,
    modular: ModBlock,
    gf2: gf2_linear::Basis,
    closure: Vec<Exchange>,
    components: Components,
    base_roots: usize,
    base_open: bool,
}

pub(crate) enum Scope<'a> {
    Single,
    Base(&'a mut Option<Box<Basis>>),
    Probe(Option<&'a Basis>),
}

/// The low `value.width()` or `bits` bits, never higher bits. `term` may
/// itself be an extract, so this also represents a constant interior slice.
/// A one-bit prefix is parity. The terms of an equality have the same sort.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WordFact {
    Constant { term: Term, value: BvVal },
    Equal { left: Term, right: Term, bits: u32 },
}

impl WordFact {
    pub(crate) fn parts(&self) -> (Term, Option<Term>, Option<&BvVal>, u32) {
        match self {
            Self::Constant { term, value } => (*term, None, Some(value), value.width()),
            Self::Equal { left, right, bits } => (*left, Some(*right), None, *bits),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    ModToGf2,
    Gf2ToMod,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exchange {
    /// One-based round in which this fact was proved.
    pub round: usize,
    pub direction: Direction,
    pub fact: WordFact,
}

/// Domain limits apply per round. Each GF normalizer also retains the hard
/// MAX_TOTAL_ATOMS, MAX_XOR_WORK and MAX_BIT_COMPARISONS sub-caps in gf2.rs;
/// hitting one propagates as Gf2(Normalization), never a truncated extraction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BridgeOptions {
    pub max_rounds: usize,
    pub max_facts: usize,
    /// Aggregate additional proof, query, coverage and recovery work. Includes
    /// modular prefix discovery and verification and GF(2) query normalization,
    /// not the domain solves themselves (which have their own per-round limits).
    pub max_work: usize,
    pub gf2: Gf2Options,
    pub modular: ModOptions,
}

impl Default for BridgeOptions {
    fn default() -> Self {
        Self {
            max_rounds: 3,
            max_facts: 4096,
            max_work: 1 << 24,
            gf2: Gf2Options::default(),
            modular: ModOptions::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeLimit {
    Rounds,
    Facts,
    Work,
    Gf2(Gf2Limit),
    Modular(ModLimit),
    Verification,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BridgeStats {
    pub rounds: usize,
    pub mod_to_gf2: usize,
    pub gf2_to_mod: usize,
    /// Per attempted call, including the first rejected charge on failure.
    pub gf2: Vec<Gf2WorkStats>,
    pub modular: Vec<ModWorkStats>,
    pub work: usize,
}

/// The refuted matrix includes only the original scope and earlier proved
/// imports. The trace in [`BridgeResult::exchanges`] records their provenance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgeWitness {
    Modular(Box<ModBlock>),
    Gf2(Box<Gf2Block>),
}

impl BridgeWitness {
    pub fn verify(&self) -> bool {
        match self {
            Self::Modular(block) => block.verified_contradiction(),
            Self::Gf2(block) => block.verified_contradiction(),
        }
    }
}

#[derive(Debug)]
pub enum BridgeOutcome {
    Unsat(BridgeWitness),
    ClosedSat(Model),
    /// Only consequences and a recovery plan, never a verdict.
    Simplified,
    Fallback(BridgeLimit),
}

#[derive(Debug)]
pub struct BridgeResult {
    pub outcome: BridgeOutcome,
    pub stats: BridgeStats,
    pub exchanges: Vec<Exchange>,
    pub recovery: Option<BridgeRecovery>,
}

/// `target = constant + sum(coefficient * input)` modulo the target width.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordSubstitution {
    pub target: Term,
    pub constant: BvVal,
    pub inputs: Vec<(Term, BvVal)>,
}

/// Word RHSs use only unmodified declared inputs. Apply those words first,
/// then the GF simultaneous substitutions. The two target sets are disjoint;
/// GF inputs (including opaque cones) may read the reconstructed words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeRecovery {
    arena_id: u64,
    roots: Vec<Term>,
    words: Vec<WordSubstitution>,
    bits: Gf2Recovery,
}

impl BridgeRecovery {
    pub fn words(&self) -> &[WordSubstitution] {
        &self.words
    }

    pub fn bits(&self) -> &Gf2Recovery {
        &self.bits
    }

    /// Use only with a residual rewritten for these substitutions in this
    /// scope. On failure no partially modified model is returned.
    pub fn checked_model(&self, terms: &Terms, mut model: Model) -> Option<Model> {
        if self.arena_id != terms.arena_id() {
            return None;
        }
        for word in &self.words {
            let mut value = word.constant.clone();
            for (term, coefficient) in &word.inputs {
                value = value.add(&coefficient.mul(&model.eval_bv(terms, *term)?));
            }
            model.vars.insert(word.target, Value::Bv(value));
        }
        self.bits.apply(terms, &mut model);
        let mut evaluator = model.evaluator(terms);
        self.roots.iter().all(|&root| evaluator.eval_bool(root) == Some(true)).then_some(model)
    }
}

struct Work<'a> {
    meter: &'a Meter<'a>,
    options: BridgeOptions,
    stats: BridgeStats,
    exchanges: Vec<Exchange>,
    to_mod: Vec<WordFact>,
    to_gf2: Vec<WordFact>,
    seen: BTreeSet<WordFact>,
    active: Option<BTreeSet<Term>>,
}

impl<'a> Work<'a> {
    fn new(options: BridgeOptions, meter: &'a Meter) -> Self {
        Self {
            meter,
            options,
            stats: BridgeStats::default(),
            exchanges: Vec::new(),
            to_mod: Vec::new(),
            to_gf2: Vec::new(),
            seen: BTreeSet::new(),
            active: None,
        }
    }

    /// Admit just one class of cached facts, reserving every row of the
    /// preceding reduction. Optional imports never displace existing facts.
    fn import_base(&mut self, closure: &[Exchange], touched: bool) -> Result<bool, BridgeLimit> {
        let before = self.seen.len();
        let mut gf_rows = self.options.gf2.max_rows - self.stats.gf2.last().expect("preceding GF reduction").rows;
        let mut mod_rows =
            self.options.modular.max_rows - self.stats.modular.last().expect("preceding ring reduction").rows;
        if before == self.options.max_facts || (gf_rows == 0 && mod_rows == 0) {
            return Ok(false);
        }
        self.charge(closure.len())?;
        for exchange in closure {
            if self.seen.len() == self.options.max_facts || (gf_rows == 0 && mod_rows == 0) {
                break;
            }
            let (left, right, _, bits) = exchange.fact.parts();
            let active = self.active.as_ref().expect("probe columns");
            if touched != (active.contains(&left) || right.is_some_and(|t| active.contains(&t))) {
                continue;
            }
            let (space, needed) = match exchange.direction {
                Direction::ModToGf2 => (&mut gf_rows, bits as usize),
                Direction::Gf2ToMod => (&mut mod_rows, 1),
            };
            let Some(left) = space.checked_sub(needed) else { continue };
            self.charge((bits as usize).div_ceil(64))?;
            if !self.seen.insert(exchange.fact.clone()) {
                continue;
            }
            *space = left;
            match exchange.direction {
                Direction::ModToGf2 => self.to_gf2.push(exchange.fact.clone()),
                Direction::Gf2ToMod => self.to_mod.push(exchange.fact.clone()),
            }
        }
        Ok(self.seen.len() != before)
    }

    fn charge(&mut self, n: usize) -> Result<(), BridgeLimit> {
        if !self.meter.charge(n) {
            return Err(BridgeLimit::Work);
        }
        self.account(n)
    }

    fn account(&mut self, n: usize) -> Result<(), BridgeLimit> {
        self.stats.work = self.stats.work.saturating_add(n);
        if self.stats.work > self.options.max_work || self.stats.work == usize::MAX {
            return Err(BridgeLimit::Work);
        }
        Ok(())
    }

    fn modular_consequences(
        &mut self,
        terms: &Terms,
        modular: &mut ModBlock,
        trace: Option<&mut Trace>,
    ) -> Result<Vec<WordFact>, BridgeLimit> {
        let before = modular.work.limb_work;
        let remaining = self.options.max_work - self.stats.work;
        let facts =
            modular.consequences(terms, self.options.modular, remaining, self.meter, self.active.as_ref(), trace);
        *self.stats.modular.last_mut().expect("queries follow extraction") = modular.work;
        // The shared meter already charged these limbs. Debit the bridge
        // allowance too, including the first rejected charge on failure.
        self.account(modular.work.limb_work - before)?;
        facts.map_err(BridgeLimit::Modular)
    }

    fn publish(&mut self, direction: Direction, fact: WordFact) -> Result<(), BridgeLimit> {
        if !self.seen.insert(fact.clone()) {
            return Ok(());
        }
        if self.seen.len() > self.options.max_facts {
            return Err(BridgeLimit::Facts);
        }
        let queue = match direction {
            Direction::ModToGf2 => {
                self.stats.mod_to_gf2 += 1;
                &mut self.to_gf2
            }
            Direction::Gf2ToMod => {
                self.stats.gf2_to_mod += 1;
                &mut self.to_mod
            }
        };
        // At the horizon the fact can still guide recovery, but cannot
        // supply an extra reduction round during an inactive-model retry.
        if self.stats.rounds < self.options.max_rounds {
            queue.push(fact.clone());
        }
        self.exchanges.push(Exchange { round: self.stats.rounds, direction, fact });
        Ok(())
    }
}

/// Undirected connectivity of the nonconstant syntax of extracted rows. This
/// over-approximates both domains: even a cancelled or opaque operand may join
/// components. Constants must not connect every equation with the same RHS.
/// The reverse edges are immutable; a probe seeds *all* its new rows at once,
/// so a merge visits both old components without mutating either one.
struct Components {
    parents: BTreeMap<Term, Vec<Term>>,
}

impl Components {
    const MAX_EDGES: usize = 1 << 16;

    fn index(terms: &Terms, rows: &[Term], work: &mut Work) -> Result<Self, BridgeLimit> {
        work.charge(rows.len())?;
        let mut parents = BTreeMap::<Term, Vec<Term>>::new();
        let mut pending = Vec::new();
        for &row in rows {
            if parents.insert(row, Vec::new()).is_none() {
                pending.push(row);
            }
        }
        let mut edges = 0;
        while let Some(t) = pending.pop() {
            let args = terms.args(t);
            edges += args.len();
            if edges > Self::MAX_EDGES {
                return Err(BridgeLimit::Work);
            }
            work.charge(1 + args.len())?;
            for &arg in args {
                if !matches!(terms.kind(arg), Kind::Const(_) | Kind::Bool(_)) {
                    parents
                        .entry(arg)
                        .or_insert_with(|| {
                            pending.push(arg);
                            Vec::new()
                        })
                        .push(t);
                }
            }
        }
        Ok(Self { parents })
    }

    fn connected(&self, terms: &Terms, seeds: &[Term], work: &mut Work) -> Result<BTreeSet<Term>, BridgeLimit> {
        work.charge(seeds.len())?;
        let mut pending = seeds.to_vec();
        let mut reached = BTreeSet::new();
        while let Some(t) = pending.pop() {
            if matches!(terms.kind(t), Kind::Const(_) | Kind::Bool(_)) || !reached.insert(t) {
                continue;
            }
            let args = terms.args(t);
            let users = self.parents.get(&t).map_or(&[][..], Vec::as_slice);
            work.charge(1 + args.len() + users.len())?;
            if reached.len() + pending.len() + args.len() + users.len() > 2 * Self::MAX_EDGES {
                return Err(BridgeLimit::Work);
            }
            pending.extend_from_slice(args);
            pending.extend_from_slice(users);
        }
        Ok(reached)
    }
}

/// Split only asserted conjunctions, exactly as extraction does. Anything
/// missed by GF(2) is also missed by modular extraction, so precludes a
/// closed-block model; it remains a constraint for ordinary search.
fn linear_rows(
    terms: &Terms,
    roots: &[Term],
    mut charge: impl FnMut(usize) -> Result<(), BridgeLimit>,
) -> Result<(Vec<Term>, bool), BridgeLimit> {
    charge(roots.len())?;
    let mut pending = roots.to_vec();
    let mut seen = BTreeSet::new();
    let mut rows = Vec::new();
    let mut open = false;
    while let Some(t) = pending.pop() {
        if !seen.insert(t) {
            continue;
        }
        match terms.kind(t) {
            Kind::Bool(true) => {}
            Kind::And => {
                let args = terms.args(t);
                charge(args.len())?;
                pending.extend_from_slice(args);
            }
            _ if gf2_linear::equation(terms, t).is_some() => rows.push(t),
            _ => open = true,
        }
    }
    Ok((rows, open))
}

/// A capped demand traversal or a changed suffix has no reusable row
/// classification. Mirror modular extraction's visit check *before* each
/// debit, independently of the optional exchange allowance.
pub(crate) fn has_row(terms: &Terms, roots: &[Term], mut visits: usize, meter: &Meter) -> bool {
    linear_rows(terms, roots, |n| {
        visits = visits.checked_sub(n).ok_or(BridgeLimit::Work)?;
        meter.charge(n).then_some(()).ok_or(BridgeLimit::Work)
    })
    .is_ok_and(|(rows, _)| !rows.is_empty())
}

struct Queries<'a> {
    norm: Normalizer<'a>,
    block: &'a Gf2Block,
    indices: BTreeMap<BitAtom, usize>,
    proofs: &'a [Gf2Vector],
}

impl<'a> Queries<'a> {
    fn new(
        norm: Normalizer<'a>,
        block: &'a Gf2Block,
        proofs: &'a [Gf2Vector],
        work: &mut Work,
    ) -> Result<Self, BridgeLimit> {
        work.charge(block.columns().len())?;
        let indices = block.columns().iter().copied().enumerate().map(|(i, a)| (a, i)).collect();
        Ok(Self { norm, block, indices, proofs })
    }

    // Propose the XOR of the pivot combinations for all pivot columns in
    // this expression. Verify that XOR on the unreduced matrix: every input
    // coefficient must cancel, including any opaque/free bit. Unknown atoms
    // cannot be set to their value in one particular solution.
    fn bit(
        &mut self,
        a: Term,
        b: Option<Term>,
        bit: u32,
        work: &mut Work,
    ) -> Result<Option<(bool, Gf2Vector)>, BridgeLimit> {
        work.charge(1)?;
        let remaining = work.options.max_work - work.stats.work;
        let (form, spent) = self.norm.query_bit(a, b, bit, remaining);
        // Normalization charged the solver meter in flight, including on failure.
        work.account(spent)?;
        let form = form.map_err(|_| BridgeLimit::Gf2(Gf2Limit::Normalization))?;
        let system = self.block.system();
        let rows = system.rhs().len();
        let cols = system.columns();
        let row_words = rows.div_ceil(64);
        let col_words = cols.div_ceil(64);
        work.charge(row_words + col_words + form.atoms().len())?;
        let mut lambda = Gf2Vector::zero(rows);
        let mut sum = Gf2Vector::zero(cols);
        for atom in form.atoms() {
            let Some(&j) = self.indices.get(atom) else { return Ok(None) };
            sum.toggle(j);
            if let Some(i) = self.block.factorization().pivot_row(j) {
                work.charge(row_words)?;
                lambda.xor_assign(&self.proofs[i]);
            }
        }
        // equation_bit(a, None) represents a XOR true.
        let mut value = form.constant ^ b.is_none();
        work.charge(row_words + col_words)?;
        for i in lambda.ones() {
            work.charge(col_words + 1)?;
            sum.xor_assign(&system.matrix()[i]);
            value ^= system.rhs()[i];
        }
        Ok((sum.weight() == 0).then_some((value, lambda)))
    }

    fn publish(
        &mut self,
        terms: &Terms,
        modular: &ModBlock,
        work: &mut Work,
        mut trace: Option<&mut Trace>,
    ) -> Result<(), BridgeLimit> {
        for (&w, group) in modular.groups() {
            work.charge(group.columns().len())?;
            for (i, &term) in group.columns().iter().enumerate() {
                if terms.width(term) != w || work.active.as_ref().is_some_and(|active| !active.contains(&term)) {
                    continue;
                }
                work.charge((w as usize).div_ceil(64))?;
                let mut value = BvVal::zero(w);
                let mut bits = 0;
                while bits < w
                    && let Some((v, lambda)) = self.bit(term, None, bits, work)?
                {
                    if let Some(proof) = trace.as_deref_mut() {
                        proof.gf2_bit(lambda);
                    }
                    value.set_bit(bits, v);
                    bits += 1;
                }
                if bits != 0 {
                    let fact = WordFact::Constant { term, value: value.resize(bits) };
                    if let Some(proof) = trace.as_deref_mut() {
                        proof.gf2_prefix(self.block, &fact).ok_or(BridgeLimit::Verification)?;
                    }
                    work.publish(Direction::Gf2ToMod, fact)?;
                }
                work.charge(group.columns().len() - i - 1)?;
                for &right in &group.columns()[i + 1..] {
                    if terms.width(right) != w || work.active.as_ref().is_some_and(|active| !active.contains(&right)) {
                        continue;
                    }
                    let mut bits = 0;
                    while bits < w
                        && let Some((false, lambda)) = self.bit(term, Some(right), bits, work)?
                    {
                        if let Some(proof) = trace.as_deref_mut() {
                            proof.gf2_bit(lambda);
                        }
                        bits += 1;
                    }
                    if bits != 0 {
                        let fact = WordFact::Equal { left: term, right, bits };
                        if let Some(proof) = trace.as_deref_mut() {
                            proof.gf2_prefix(self.block, &fact).ok_or(BridgeLimit::Verification)?;
                        }
                        work.publish(Direction::Gf2ToMod, fact)?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn gf2_consequences(
    terms: &Terms,
    gf2: &Gf2Block,
    proofs: &[Gf2Vector],
    modular: &ModBlock,
    work: &mut Work,
    trace: Option<&mut Trace>,
) -> Result<(), BridgeLimit> {
    let nodes = work.options.gf2.max_nodes - gf2.factorization().work.normalized_nodes;
    let mut queries = Queries::new(Normalizer::for_system(terms, nodes, work.meter), gf2, proofs, work)?;
    let result = queries.publish(terms, modular, work, trace);
    let (nodes, entries, xor) = queries.norm.system_work();
    let stats = work.stats.gf2.last_mut().expect("queries follow extraction");
    stats.normalized_nodes += nodes;
    stats.atom_entries += entries;
    stats.xor_work += xor;
    result
}

/// Check demanded BV equalities on a *relaxation* of the retained premises.
/// One normalization memo and one factorization serve all goals. A free bit
/// rules out proving equality, but a later fixed difference can still prove
/// disequality. No witness is inferred from a particular solution.
pub(crate) fn implications(
    terms: &Terms,
    mut premises: Vec<Term>,
    goals: &[Term],
    mut options: BridgeOptions,
    meter: &Meter,
    stats: &mut Gf2WorkStats,
) -> Result<Vec<(Term, bool)>, BridgeLimit> {
    options.gf2.max_rows = options.gf2.max_rows.min(4096);
    options.gf2.max_cols = options.gf2.max_cols.min(4096);
    options.gf2.max_nodes = options.gf2.max_nodes.min(1 << 17);
    options.gf2.max_visits = options.gf2.max_visits.min(1 << 18);
    let mut work = Work::new(options, meter);
    let connected = Components::index(terms, &premises, &mut work)?.connected(terms, goals, &mut work)?;
    premises.retain(|t| connected.contains(t));
    if premises.is_empty() {
        return Ok(Vec::new());
    }

    let mut norm = Normalizer::for_system(terms, options.gf2.max_nodes, meter);
    let mut proofs = Vec::new();
    let block = gf2_linear::solve_linked(
        terms,
        &premises,
        options.gf2,
        Links::default(),
        gf2_linear::Reduction { output: gf2_linear::Output::Queries, proofs: Some(&mut proofs), base: None },
        meter,
        &mut norm,
    )
    .map_err(|e| {
        *stats = e.work;
        BridgeLimit::Gf2(e.reason)
    })?;
    *stats = block.factorization().work;
    let mut queries = Queries::new(norm, &block, &proofs, &mut work)?;
    let mut forced = Vec::new();
    for &goal in goals {
        let (lhs, rhs) = (terms.arg(goal, 0), terms.arg(goal, 1));
        let mut equal = Some(true);
        for bit in 0..terms.width(lhs) {
            match queries.bit(lhs, Some(rhs), bit, &mut work)? {
                Some((true, _)) => {
                    equal = Some(false);
                    break;
                }
                Some((false, _)) => {}
                None => equal = None,
            }
        }
        if let Some(value) = equal {
            forced.push((goal, value));
        }
    }
    Ok(forced)
}

// A conjunct must be fully represented by at least one domain. In particular
// a satisfiable relaxation of a nonlinear atom is not a closed block. Also
// check hidden evaluation operands, even if a private variable cancelled.
fn closed(
    terms: &Terms,
    roots: &[Term],
    modular: &ModBlock,
    gf2: &Gf2Block,
    work: &mut Work,
) -> Result<bool, BridgeLimit> {
    work.charge(modular.unextracted().len())?;
    let outside = modular.unextracted().iter().copied().collect::<BTreeSet<_>>();
    let needs_gf2 = |t: &Term| outside.contains(t) || modular.opaque_sources.contains(t);
    for t in gf2.unextracted() {
        work.charge(1)?;
        if needs_gf2(t) {
            return Ok(false);
        }
    }
    for (row, (t, _)) in gf2.system().matrix().iter().zip(gf2.sources()) {
        work.charge(1)?;
        if needs_gf2(t) {
            work.charge(row.words().len())?;
            for i in row.ones() {
                work.charge(1)?;
                if !assignable(terms, gf2.columns()[i].term) {
                    return Ok(false);
                }
            }
        }
    }
    work.charge(roots.len())?;
    let mut stack = roots.to_vec();
    let mut seen = BTreeSet::new();
    while let Some(t) = stack.pop() {
        if seen.insert(t) {
            if terms.is_var(t) && !assignable(terms, t) {
                return Ok(false);
            }
            let args = terms.eval_args(t);
            work.charge(args.len())?;
            stack.extend_from_slice(args);
        }
    }
    Ok(true)
}

fn recovery(
    terms: &Terms,
    roots: &[Term],
    modular: &ModBlock,
    mut bits: Gf2Recovery,
    work: &mut Work,
) -> Result<BridgeRecovery, BridgeLimit> {
    let mut words = Vec::new();
    let mut reserved = BTreeSet::new();
    // Only imported base facts and verified discoveries of this run are
    // eligible. A partial prefix must not overwrite free high bits.
    for fact in &work.seen {
        if let WordFact::Constant { term, value } = fact
            && assignable(terms, *term)
            && terms.width(*term) == value.width()
            && reserved.insert(*term)
        {
            words.push(WordSubstitution { target: *term, constant: value.clone(), inputs: Vec::new() });
        }
    }
    // Use unit-coefficient input equations with independent, named supports.
    // Reserve the entire support, not just the target: no later word or bit
    // substitution can change an input behind the first substitution's back.
    for (&w, group) in modular.groups() {
        let system = group.system();
        for (row, rhs) in system.matrix().iter().zip(system.rhs()) {
            work.charge((row.len() + 1) * (w as usize).div_ceil(64))?;
            let support = || group.columns().iter().copied().zip(row).filter(|(_, c)| !c.is_zero());
            if support().any(|(t, _)| reserved.contains(&t) || !assignable(terms, t) || terms.width(t) != w) {
                continue;
            }
            let Some((target, c)) = support().find(|(_, c)| c.is_one() || c.is_ones()) else { continue };
            let positive = c.is_one();
            let mut inputs = Vec::new();
            for (t, coefficient) in support() {
                reserved.insert(t);
                if t != target {
                    inputs.push((t, if positive { coefficient.neg() } else { coefficient.clone() }));
                }
            }
            words.push(WordSubstitution { target, constant: if positive { rhs.clone() } else { rhs.neg() }, inputs });
        }
    }
    bits.exclude_targets(&reserved);
    Ok(BridgeRecovery { arena_id: terms.arena_id(), roots: roots.to_vec(), words, bits })
}

fn run_probe(
    terms: &Terms,
    roots: &[Term],
    base: &Basis,
    work: &mut Work,
) -> Result<(BridgeOutcome, Option<BridgeRecovery>), BridgeLimit> {
    let mut visits = work.options.modular.max_visits.saturating_sub(base.base_roots);
    let (rows, open) = linear_rows(terms, &roots[base.base_roots..], |n| {
        visits = visits.checked_sub(n).ok_or(BridgeLimit::Modular(ModLimit::Visits))?;
        work.charge(n)
    })?;
    if rows.is_empty() && (base.base_open || open) {
        // Demanded leaves were queried separately. No additional linear
        // premise, and no closed model possible: nothing to exchange.
        return Ok((BridgeOutcome::Simplified, None));
    }
    let active = base.components.connected(terms, &rows, work)?;
    let query = !active.is_empty();
    work.active = Some(active);
    // Imports name columns of this exact modular extraction. A later slice
    // can change carry recognition in a fresh extraction of the same roots.
    // Only the GF pivots may be recomputed for the final model candidate.
    let probe =
        |work: &mut Work, gf_base, query| rounds(terms, roots, Scope::Probe(Some(base)), gf_base, work, None, query);
    let gf_base = Some(&base.gf2);
    if base.closure.is_empty() {
        return probe(work, gf_base, query);
    }

    // Step 1: Give original rows first claim on both matrices (no optional imports).
    let mut result = probe(work, gf_base, false)?;
    // Step 2: Import touched base facts only when the probe connects to a base component.
    if query && matches!(result.0, BridgeOutcome::Simplified) {
        work.import_base(&base.closure, true)?;
        result = probe(work, gf_base, true)?;
    }
    // Step 3: Only a covered scope with a failed model reaches inactive-recovery.
    if !matches!(result, (BridgeOutcome::Simplified, Some(_))) {
        return Ok(result);
    }
    let mut seed = Model::default();
    work.charge(base.closure.len())?;
    for exchange in &base.closure {
        if let WordFact::Constant { term, value } = &exchange.fact
            && assignable(terms, *term)
            && terms.width(*term) == value.width()
        {
            work.charge((value.width() as usize).div_ceil(64))?;
            seed.vars.insert(*term, Value::Bv(value.clone()));
        }
    }
    if !work.import_base(&base.closure, false)? && seed.vars.is_empty() {
        return Ok(result);
    }
    // Reorient only the failed recovery, not the immutable prefix. A known
    // free input can seed the checked model even with no room for its rows.
    let mut recovered = probe(work, None, false)?;
    if let (BridgeOutcome::Simplified, Some(plan)) = &recovered
        && !seed.vars.is_empty()
        && let Some(model) = plan.checked_model(terms, seed)
    {
        recovered.0 = BridgeOutcome::ClosedSat(model);
    }
    Ok(recovered)
}

fn run(
    terms: &Terms,
    roots: &[Term],
    scope: Scope<'_>,
    work: &mut Work,
    trace: Option<&mut Trace>,
) -> Result<(BridgeOutcome, Option<BridgeRecovery>), BridgeLimit> {
    match scope {
        Scope::Probe(Some(base)) => run_probe(terms, roots, base, work),
        _ => rounds(terms, roots, scope, None, work, trace, true),
    }
}

fn rounds(
    terms: &Terms,
    roots: &[Term],
    mut scope: Scope<'_>,
    gf_base: Option<&gf2_linear::Basis>,
    work: &mut Work,
    mut trace: Option<&mut Trace>,
    query: bool,
) -> Result<(BridgeOutcome, Option<BridgeRecovery>), BridgeLimit> {
    let mod_base = match &scope {
        Scope::Probe(Some(base)) => Some(&base.modular),
        _ => None,
    };
    let family = !matches!(scope, Scope::Single);
    let mut building: Option<Box<Basis>> = None;
    for round in 1..=work.options.max_rounds {
        let (mod_base, gf_base) = building.as_deref().map_or((mod_base, gf_base), |b| (Some(&b.modular), Some(&b.gf2)));
        work.stats.rounds = work.stats.rounds.max(round);
        if let Some(proof) = trace.as_deref_mut() {
            proof.begin_round(round);
        }
        let mut modular = mod_linear::solve_linked(
            terms,
            roots,
            work.options.modular,
            Links { facts: &work.to_mod, trace: trace.as_deref_mut() },
            mod_base,
            work.meter,
        )
        .map_err(|e| {
            work.stats.modular.push(e.work);
            BridgeLimit::Modular(e.reason)
        })?;
        work.stats.modular.push(modular.work);
        if modular.groups().values().any(|g| matches!(g.factorization().status, ModStatus::Inconsistent { .. })) {
            let witness = BridgeWitness::Modular(Box::new(modular));
            // In proof mode reuse reduce's metered check on the unreduced rows.
            if trace.is_none() && !witness.verify() {
                return Err(BridgeLimit::Verification);
            }
            return Ok((BridgeOutcome::Unsat(witness), None));
        }
        // Preserve the single-check/proof order. Families check both direct
        // contradictions before spending any optional prefix-query allowance.
        let mut from_mod = Vec::new();
        if !family {
            from_mod = work.modular_consequences(terms, &mut modular, trace.as_deref_mut())?;
        }
        let mut proofs = Vec::new();
        let output = match scope {
            Scope::Base(_) => gf2_linear::Output::Queries,
            Scope::Probe(_) => gf2_linear::Output::ClosedModel,
            Scope::Single => gf2_linear::Output::Projection,
        };
        let gf2 = gf2_linear::solve_linked(
            terms,
            roots,
            work.options.gf2,
            Links { facts: &work.to_gf2, trace: trace.as_deref_mut() },
            gf2_linear::Reduction { output, proofs: Some(&mut proofs), base: gf_base },
            work.meter,
            &mut Normalizer::for_system(terms, work.options.gf2.max_nodes, work.meter),
        )
        .map_err(|e| {
            work.stats.gf2.push(e.work);
            BridgeLimit::Gf2(e.reason)
        })?;
        work.stats.gf2.push(gf2.factorization().work);
        if let Gf2Status::Inconsistent { lambda } = &gf2.factorization().status {
            if trace.is_some() {
                // Fund the shape scan, counting and iterating the multiplier,
                // and initializing/testing the sum before reading any words.
                let words = gf2.system().columns().div_ceil(64);
                work.charge(gf2.system().matrix().len() + 2 * lambda.words().len() + 2 * words)?;
                work.charge(lambda.weight().saturating_mul(words + 1))?;
            }
            let witness = BridgeWitness::Gf2(Box::new(gf2));
            if !witness.verify() {
                return Err(BridgeLimit::Verification);
            }
            return Ok((BridgeOutcome::Unsat(witness), None));
        }
        let previous = work.exchanges.len();
        if query {
            if family {
                from_mod = work.modular_consequences(terms, &mut modular, None)?;
            }
            for fact in from_mod {
                work.publish(Direction::ModToGf2, fact)?;
            }
            gf2_consequences(terms, &gf2, &proofs, &modular, work, trace.as_deref_mut())?;
        }
        let done = previous == work.exchanges.len() || round == work.options.max_rounds;
        if let Scope::Base(slot) = &mut scope {
            if building.is_none() {
                let (rows, open) = linear_rows(terms, roots, |n| work.charge(n))?;
                let components = Components::index(terms, &rows, work)?;
                building = Some(Box::new(Basis {
                    options: work.options,
                    modular,
                    gf2: gf2_linear::Basis::new(gf2, proofs),
                    closure: Vec::new(),
                    components,
                    base_roots: roots.len(),
                    base_open: open,
                }));
            }
            if done {
                // Commit atomically, after all checks. At the round horizon
                // this is a verified prefix, not necessarily a fixed point.
                let mut basis = building.expect("base factored in round one");
                basis.closure = std::mem::take(&mut work.exchanges);
                **slot = Some(basis);
                return Ok((BridgeOutcome::Simplified, None));
            }
            continue;
        }
        if done {
            if trace.is_some() {
                // A proof-only replay never proposes a model or projection.
                return Ok((BridgeOutcome::Simplified, None));
            }
            let covered = closed(terms, roots, &modular, &gf2, work)?;
            if !covered && matches!(scope, Scope::Probe(_)) {
                return Ok((BridgeOutcome::Simplified, None));
            }
            let model = if covered { modular.closed_model(terms).or_else(|| gf2.closed_model(terms)) } else { None };
            let plan = recovery(terms, roots, &modular, gf2.into_recovery(), work)?;
            let model = model.or_else(|| covered.then(|| plan.checked_model(terms, Model::default())).flatten());
            let outcome = model.map_or(BridgeOutcome::Simplified, BridgeOutcome::ClosedSat);
            return Ok((outcome, Some(plan)));
        }
    }
    Err(BridgeLimit::Rounds)
}

/// Alternate on one immutable set of roots. At a positive round horizon the
/// proved facts remain useful even if the fixed point has not been reached.
/// A hard resource failure returns no partial facts or recovery plan.
pub fn solve_assertions(terms: &Terms, roots: &[Term], options: BridgeOptions) -> BridgeResult {
    solve_metered(terms, roots, options, Scope::Single, &Meter::default())
}

pub(crate) fn solve_metered(
    terms: &Terms,
    roots: &[Term],
    options: BridgeOptions,
    scope: Scope<'_>,
    meter: &Meter,
) -> BridgeResult {
    solve(terms, roots, options, scope, meter, None)
}

/// Proof mode cannot consume a cached basis or a preprocessed probe delta.
pub(crate) fn solve_proof(
    terms: &Terms,
    roots: &[Term],
    options: BridgeOptions,
    meter: &Meter,
    trace: &mut Trace,
) -> BridgeResult {
    solve(terms, roots, options, Scope::Single, meter, Some(trace))
}

fn solve(
    terms: &Terms,
    roots: &[Term],
    options: BridgeOptions,
    scope: Scope<'_>,
    meter: &Meter,
    trace: Option<&mut Trace>,
) -> BridgeResult {
    let mut work = Work::new(options, meter);
    let (outcome, recovery) = run(terms, roots, scope, &mut work, trace).unwrap_or_else(|limit| {
        work.exchanges.clear();
        (BridgeOutcome::Fallback(limit), None)
    });
    BridgeResult { outcome, stats: work.stats, exchanges: work.exchanges, recovery }
}

#[cfg(test)]
mod tests;
