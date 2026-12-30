//! One-sided array and function reduction. Extend a source model by the
//! actual read results, applications and array equality truth values. For
//! each unequal pair choose one differing index (arbitrary when equal).
//! All emitted implications hold in this extension. Thus SAT(source) implies
//! SAT(circuit); a circuit model alone need not be a source model.

use super::canonical::{Circuit, CircuitError, Result, truth};
use super::{DeclarationId, OriginExpr, OriginExprId, OriginOp};
use crate::{Kind, Sort};
use sat_types::{Lit, Var};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReadIndex {
    Term(OriginExprId),
    /// A private index identified by the array equality, not a source term.
    Witness(OriginExprId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ArrayRead {
    pub array: OriginExprId,
    pub index: ReadIndex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TheorySymbol {
    OneSidedAbstraction(ArrayRead),
    Application(OriginExprId),
    ArrayEquality(OriginExprId),
    Witness(OriginExprId),
}

/// Private positive DIMACS range. The source node (array sort for reads and
/// witnesses) fixes its width; no name or symbol from another query is reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TheoryVariable {
    pub symbol: TheorySymbol,
    pub first: Var,
    pub width: u32,
}

impl TheoryVariable {
    pub fn bits(self) -> impl ExactSizeIterator<Item = Lit> {
        let start = self.first.index() as u32;
        (start..start + self.width).map(|i| Var::from_index(i).positive())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexPremise {
    Equal,
    Disequal,
}

/// The referenced typed origins determine all operands. The two store cases
/// are guarded implications, never unconditional forwarding from a guess.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TheoryRule {
    ReadOverWrite { read: ArrayRead, premise: IndexPremise },
    ConstArray(ArrayRead),
    ArrayIte(ArrayRead),
    ReadConsistency { earlier: ArrayRead, later: ArrayRead },
    EqInstantiation { equality: OriginExprId, index: ReadIndex },
    ExtensionalityWitness { equality: OriginExprId },
    Congruence { earlier: OriginExprId, later: OriginExprId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TheoryLemma {
    pub rule: TheoryRule,
    pub unit: Lit,
}

/// V1 theory order, using the gates and equality fold in
/// [`super::CanonicalCircuitProfile`]. Every implication `a => b` is
/// `OR(!a,b)`. Each consequence emits its unit immediately, even if T.
///
/// 1. At each scalar Select, Apply or array Eq node allocate its fresh range.
///    Memoize every read by `(actual array origin, typed index)` throughout;
///    on first use allocate the value bits and enqueue the read, FIFO.
/// 2. Retain the distinct index origins of all Select and Store nodes in node
///    order (first occurrence). Append one fresh private index per array Eq in
///    node order. Allocate all these witnesses before any consequence.
/// 3. In Eq order, at every retained index of matching width, request left then
///    right read, build `q=Eq(left,right)`, emit `E => q` for equality bit E.
///    At E's own witness also emit `OR(E,!q)`, reusing q.
/// 4. Drain the FIFO including newly enqueued reads. For a base variable, pair
///    with earlier reads of that same base in FIFO order: build index Eq, then
///    value Eq (earlier first), then their implication. For const(v) emit
///    `Eq(read,v)`. For store(A,i,v) at j request A[j], build g=Eq(i,j), then
///    emit `g => Eq(read,v)` and `!g => Eq(read,A[j])` in that order. For an
///    array ITE request then and else reads in order, build the entire bitwise
///    ITE, then emit `Eq(read,ITE)`. No store support or address alias is
///    assumed; a witness can observe any address, including wraparound.
/// 5. In Apply order pair with each earlier application of the same declaration
///    in node order. AND-fold argument equalities from T, in argument order
///    (earlier first), then imply equality of results (earlier first).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TheoryReductionEvidence {
    pub fresh: Vec<TheoryVariable>,
    pub lemmas: Vec<TheoryLemma>,
}

pub(super) struct Reduction<'a> {
    nodes: &'a [OriginExpr],
    evidence: TheoryReductionEvidence,
    reads: HashMap<ArrayRead, TheoryVariable>,
    pending: Vec<ArrayRead>,
    witnesses: HashMap<OriginExprId, TheoryVariable>,
    equalities: Vec<OriginExprId>,
    applications: Vec<OriginExprId>,
}

impl<'a> Reduction<'a> {
    pub(super) fn new(nodes: &'a [OriginExpr]) -> Self {
        Self {
            nodes,
            evidence: TheoryReductionEvidence::default(),
            reads: HashMap::new(),
            pending: Vec::new(),
            witnesses: HashMap::new(),
            equalities: Vec::new(),
            applications: Vec::new(),
        }
    }

    fn fresh(&mut self, c: &mut Circuit, symbol: TheorySymbol, width: u32) -> Result<TheoryVariable> {
        c.reserve::<TheoryVariable>(1)?;
        c.charge(width as usize)?;
        let value = TheoryVariable { symbol, first: c.fresh(width)?, width };
        self.evidence.fresh.push(value);
        Ok(value)
    }

    fn emit(&mut self, c: &mut Circuit, rule: TheoryRule, unit: Lit) -> Result<()> {
        c.reserve::<TheoryLemma>(1)?;
        c.unit(unit)?;
        self.evidence.lemmas.push(TheoryLemma { rule, unit });
        Ok(())
    }

    fn read(&mut self, c: &mut Circuit, array: OriginExprId, index: ReadIndex) -> Result<TheoryVariable> {
        let key = ArrayRead { array, index };
        if let Some(&v) = self.reads.get(&key) {
            return Ok(v);
        }
        let Sort::Array { value, .. } = self.nodes[array.index()].sort else {
            return Err(CircuitError::Unsupported(array));
        };
        let v = self.fresh(c, TheorySymbol::OneSidedAbstraction(key), value)?;
        self.reads.insert(key, v);
        self.pending.push(key);
        Ok(v)
    }

    pub(super) fn select(&mut self, c: &mut Circuit, array: OriginExprId, index: OriginExprId) -> Result<Vec<Lit>> {
        Ok(self.read(c, array, ReadIndex::Term(index))?.bits().collect())
    }

    pub(super) fn application(&mut self, c: &mut Circuit, id: OriginExprId, width: u32) -> Result<Vec<Lit>> {
        self.applications.push(id);
        Ok(self.fresh(c, TheorySymbol::Application(id), width)?.bits().collect())
    }

    pub(super) fn equality(&mut self, c: &mut Circuit, id: OriginExprId) -> Result<Lit> {
        self.equalities.push(id);
        Ok(self.fresh(c, TheorySymbol::ArrayEquality(id), 1)?.first.positive())
    }

    fn index_bits<'w>(&self, words: &'w [Vec<Lit>], index: ReadIndex) -> impl ExactSizeIterator<Item = Lit> + 'w {
        let (width, first) = match index {
            ReadIndex::Term(id) => (words[id.index()].len(), 0),
            ReadIndex::Witness(id) => {
                let witness = self.witnesses[&id];
                (witness.width as usize, witness.first.index())
            }
        };
        (0..width).map(move |i| match index {
            ReadIndex::Term(id) => words[id.index()][i],
            ReadIndex::Witness(_) => Var::from_index((first + i) as u32).positive(),
        })
    }

    fn instantiate(&mut self, c: &mut Circuit, words: &[Vec<Lit>]) -> Result<()> {
        let mut indices = Vec::new();
        let mut seen = HashSet::new();
        for node in self.nodes {
            c.charge(1)?;
            if matches!(node.op, OriginOp::Builtin(Kind::Store | Kind::Select)) && seen.insert(node.args[1]) {
                indices.push(ReadIndex::Term(node.args[1]));
            }
        }
        for pos in 0..self.equalities.len() {
            let id = self.equalities[pos];
            let left = self.nodes[id.index()].args[0];
            let Sort::Array { index, .. } = self.nodes[left.index()].sort else {
                return Err(CircuitError::Unsupported(id));
            };
            let k = self.fresh(c, TheorySymbol::Witness(id), index)?;
            self.witnesses.insert(id, k);
            indices.push(ReadIndex::Witness(id));
        }
        for pos in 0..self.equalities.len() {
            let equality = self.equalities[pos];
            let args = &self.nodes[equality.index()].args;
            let e = words[equality.index()][0];
            for &index in &indices {
                c.charge(1)?;
                if self.index_bits(words, index).len() != self.witnesses[&equality].width as usize {
                    continue;
                }
                let left = self.read(c, args[0], index)?;
                let right = self.read(c, args[1], index)?;
                let same = c.equal(left.bits(), right.bits())?;
                let unit = c.or(!e, same)?;
                self.emit(c, TheoryRule::EqInstantiation { equality, index }, unit)?;
                if index == ReadIndex::Witness(equality) {
                    let ext = c.or(e, !same)?;
                    self.emit(c, TheoryRule::ExtensionalityWitness { equality }, ext)?;
                }
            }
        }
        Ok(())
    }

    fn drain_reads(&mut self, c: &mut Circuit, words: &[Vec<Lit>]) -> Result<()> {
        let mut bases: HashMap<DeclarationId, Vec<ArrayRead>> = HashMap::new();
        let mut next = 0;
        while next < self.pending.len() {
            c.charge(1)?;
            let read = self.pending[next];
            next += 1;
            let result = self.reads[&read];
            let array = &self.nodes[read.array.index()];
            let args = &array.args;
            let word = |n: usize| words[args[n].index()].iter().copied();
            match array.op {
                OriginOp::Variable(declaration) => {
                    let previous = bases.entry(declaration).or_default();
                    for &earlier in previous.iter() {
                        let same_index =
                            c.equal(self.index_bits(words, earlier.index), self.index_bits(words, read.index))?;
                        let same_value = c.equal(self.reads[&earlier].bits(), result.bits())?;
                        let consistent = c.or(!same_index, same_value)?;
                        self.emit(c, TheoryRule::ReadConsistency { earlier, later: read }, consistent)?;
                    }
                    previous.push(read);
                }
                OriginOp::Builtin(Kind::ConstArray) => {
                    let same = c.equal(result.bits(), word(0))?;
                    self.emit(c, TheoryRule::ConstArray(read), same)?;
                }
                OriginOp::Builtin(Kind::Store) => {
                    let old = self.read(c, args[0], read.index)?;
                    let guard = c.equal(word(1), self.index_bits(words, read.index))?;
                    let same = c.equal(result.bits(), word(2))?;
                    let hit = c.or(!guard, same)?;
                    self.emit(c, TheoryRule::ReadOverWrite { read, premise: IndexPremise::Equal }, hit)?;
                    let unchanged = c.equal(result.bits(), old.bits())?;
                    let miss = c.or(guard, unchanged)?;
                    self.emit(c, TheoryRule::ReadOverWrite { read, premise: IndexPremise::Disequal }, miss)?;
                }
                OriginOp::Builtin(Kind::Ite) => {
                    let then = self.read(c, args[1], read.index)?;
                    let other = self.read(c, args[2], read.index)?;
                    let guard = words[args[0].index()][0];
                    let rhs =
                        then.bits().zip(other.bits()).map(|(t, e)| c.ite(guard, t, e)).collect::<Result<Vec<_>>>()?;
                    let same = c.equal(result.bits(), rhs.into_iter())?;
                    self.emit(c, TheoryRule::ArrayIte(read), same)?;
                }
                _ => return Err(CircuitError::Unsupported(read.array)),
            }
        }
        Ok(())
    }

    fn congruence(&mut self, c: &mut Circuit, words: &[Vec<Lit>]) -> Result<()> {
        let mut groups: HashMap<DeclarationId, Vec<OriginExprId>> = HashMap::new();
        let bits = |id: OriginExprId| words[id.index()].iter().copied();
        for pos in 0..self.applications.len() {
            let later = self.applications[pos];
            let app = &self.nodes[later.index()];
            let OriginOp::Apply(fun) = app.op else { return Err(CircuitError::Unsupported(later)) };
            let previous = groups.entry(fun).or_default();
            for &earlier in previous.iter() {
                let mut same_args = truth();
                for (&a, &b) in self.nodes[earlier.index()].args.iter().zip(&app.args) {
                    let same = c.equal(bits(a), bits(b))?;
                    same_args = c.and(same_args, same)?;
                }
                let same_result = c.equal(bits(earlier), bits(later))?;
                let unit = c.or(!same_args, same_result)?;
                self.emit(c, TheoryRule::Congruence { earlier, later }, unit)?;
            }
            previous.push(later);
        }
        Ok(())
    }

    pub(super) fn finish(mut self, c: &mut Circuit, words: &[Vec<Lit>]) -> Result<TheoryReductionEvidence> {
        if !self.equalities.is_empty() {
            self.instantiate(c, words)?;
        }
        self.drain_reads(c, words)?;
        self.congruence(c, words)?;
        Ok(self.evidence)
    }
}
