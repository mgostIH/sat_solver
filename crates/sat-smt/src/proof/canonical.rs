use super::reduction::Reduction;
use super::{
    OriginExpr, OriginExprId, OriginOp, ProofLimit, ProofOrigin, ProofProfile, ProofQuery, TheoryReductionEvidence,
};
use crate::{Kind, Sort};
use sat_proof_elab::{ElaborationError, OriginalClauseIdentity};
use sat_types::{Cnf, Lit, Var};

/// How to obtain the ordered assertions for [`ProofQuery::from_raw_frame`].
/// Assumptions always follow them as separate roots. The frame itself is
/// not a gate: both representations capture the same ordered occurrences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootFrame<'a> {
    /// Raw node positions, as in [`ProofQuery::from_raw`]. Even an `And`
    /// in this list is one real expression and contributes exactly one unit.
    Ordered(&'a [u32]),
    /// Explicitly designate one synthetic outer `And` by raw node position.
    /// Use only its immediate children, never flatten their conjunctions.
    SyntheticAnd(u32),
}

/// Canonical **captured DAG** circuit profile. The pure Bool/BV V1 profile
/// corresponds to `ir-cert-check::circuit::encode_symbolic_roots` (not the
/// legacy comparison-sharing encoder). Traverse the [`RootFrame`] assertions
/// then assumptions by postorder DFS, visiting args `0..n` and emitting each
/// node ID once, not once per occurrence. Output-only terms are excluded.
/// Equal syntax at distinct node IDs is **not** shared. Never flatten `And`.
///
/// Desugar before DFS: `Ule(a,b) = Not(Ult(b,a))`, `Sle(a,b) = Not(Slt(b,a))`
/// (visit b first; a fresh strict node for each distinct non-strict node),
/// `Implies(a,b) = Or(Not(a),b)`, `ZeroExtend(k,a) = Concat(0_k,a)` for
/// k > 0, identity for k = 0. No comparison cache, including across identity
/// extensions, full-width extracts or repeated variable references.
///
/// DIMACS 1 is T (first clause `[1]`); F is -1. Every allocation uses the next
/// positive number. Scalar variables get consecutive bits at the first node
/// of each declaration ID (never keyed by name); all other nodes naming it reuse that range. Bool
/// has one bit; all words and all per-bit loops are least significant first.
/// Constants are signed references to 1. Arrays have no bits. Selects, array
/// equalities and applications use marked fresh ranges; see
/// [`TheoryReductionEvidence`] for their allocation and lemma order. Following
/// all definitions and theory units, append single-literal units for assertions
/// then assumptions in order, preserving signs, repetitions and constants.
/// Original IDs and SHA-256 use [`OriginalClauseIdentity`] in this exact order:
/// ASCII `p cnf V N\n`, then signed decimal literals each followed by one
/// space and `0\n` per clause, without sorting, deduplication or comments.
///
/// No gate sorting, sharing or extra simplification. NOT negates a literal.
/// AND absorbs F, drops T, maps identical inputs to themselves and complements
/// to F. OR(a,b) = !AND(!a,!b). XOR drops F, complements the other argument
/// for T, maps identical inputs to F and complements to T. ITE selects a branch
/// for constant conditions and returns identical branches. Otherwise allocate
/// fresh z and immediately append these clauses (signed arguments as given):
///
/// * AND(a,b): `[-z,a] [-z,b] [z,-a,-b]`;
/// * XOR(a,b): `[-z,a,b] [-z,-a,-b] [z,-a,b] [z,a,-b]`;
/// * ITE(c,t,e): `[-c,-t,z] [-c,t,-z] [c,-e,z] [c,e,-z]`.
///
/// Boolean AND/OR left-fold from T/F. Bitwise operators and ITE act per bit.
/// Equality folds `q=AND(q,!XOR(a[i],b[i]))` from T. Concat(high,low) emits
/// low then high, Extract(hi,lo) takes bits lo through hi inclusive. Extension
/// appends F (zero extension is concat with zero) or repeats the old sign bit.
/// BV1 is a one-bit word; conversions use ordinary equality or ITE.
///
/// Add starts carry c=F. For each bit: `s=XOR(a,b); sum=XOR(s,c)`; except at
/// the top bit update `c=ITE(s,c,a)`. Subtract uses complemented b with c=T;
/// negation subtracts from zero. LT starts l=F; update `l=ITE(XOR(a,b),b,l)`
/// per bit, complementing both MSBs for signed LT. LE is NOT of reversed LT.
/// Multiplication starts with a zero word: for j=0..w-1 first build row bits
/// `i<j ? F : AND(a[i-j],b[j])`, then add the row to the accumulator modulo 2^w.
///
/// Both constant and variable shifts apply distances `2^j < w` in increasing
/// order. Each stage uses `ITE(amount[j],shifted,current)` on the preceding
/// word, shifting toward higher bit indices for SHL. Fill is F except for
/// ASHR's original sign. OR-fold remaining amount bits from F, then per bit
/// `ITE(oversized,fill,current)`; the amount is never reduced modulo the width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanonicalCircuitProfile {
    V1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CircuitError {
    MissingOriginBridge,
    Unsupported(OriginExprId),
    Budget(ProofLimit),
    Identity(ElaborationError),
}

pub(super) type Result<T, E = CircuitError> = std::result::Result<T, E>;

/// Immutable proposal. A consumer must independently regenerate the mapping,
/// theory reduction and exact original clause sequence from the typed query.
#[derive(Debug)]
pub struct CanonicalCnf {
    query: ProofQuery,
    cnf: Cnf,
    original: OriginalClauseIdentity,
    words: Vec<Vec<Lit>>,
    theory: TheoryReductionEvidence,
    pub(super) remaining_bytes: usize,
    pub(super) remaining_ticks: u64,
}

impl CanonicalCnf {
    pub fn profile(&self) -> CanonicalCircuitProfile {
        CanonicalCircuitProfile::V1
    }

    pub fn query(&self) -> &ProofQuery {
        &self.query
    }

    pub fn cnf(&self) -> &Cnf {
        &self.cnf
    }

    pub fn original(&self) -> OriginalClauseIdentity {
        self.original
    }

    /// Indexed by query-local origin and then by bit, LSB first. Empty for
    /// array terms; absent for requested outputs not used in the constraints.
    pub fn bits(&self, id: OriginExprId) -> Option<&[Lit]> {
        self.words.get(id.index()).map(Vec::as_slice)
    }

    pub fn theory(&self) -> &TheoryReductionEvidence {
        &self.theory
    }

    pub fn remaining_bytes(&self) -> usize {
        self.remaining_bytes
    }

    pub fn remaining_ticks(&self) -> u64 {
        self.remaining_ticks
    }
}

impl ProofQuery {
    /// Independent of all incremental solver state. Never promotes optimized
    /// terms to a claim about a pre-rewrite source expression.
    pub fn canonical_cnf(&self) -> Result<CanonicalCnf> {
        self.check_origin().map_err(|_| CircuitError::MissingOriginBridge)?;
        let nodes = self.constraint_expressions();
        let mut circuit = Circuit::new(self.profile())?;
        // Optimized captures already intern each variable. Raw nodes need not.
        if self.origin() == ProofOrigin::RawTerms {
            circuit.reserve::<Option<Var>>(self.declarations().len())?;
            circuit.variables.resize(self.declarations().len(), None);
        }
        circuit.reserve::<Vec<Lit>>(nodes.len())?;
        let mut words = Vec::with_capacity(nodes.len());
        let mut reduction = Reduction::new(nodes);
        for (i, node) in nodes.iter().enumerate() {
            let id = OriginExprId(i as u32);
            let width = node.sort.width() as usize;
            circuit.charge(1 + width)?;
            circuit.reserve::<Lit>(width)?;
            let word = circuit.lower(id, node, &words, &mut reduction)?;
            debug_assert_eq!(word.len(), width);
            words.push(word);
        }
        let theory = reduction.finish(&mut circuit, &words)?;
        for &root in self.assertions().iter().chain(self.assumptions()) {
            circuit.unit(words[root.index()][0])?;
        }
        let original = OriginalClauseIdentity::for_cnf(&circuit.cnf).map_err(CircuitError::Identity)?;
        Ok(CanonicalCnf {
            query: self.clone(),
            cnf: circuit.cnf,
            original,
            words,
            theory,
            remaining_bytes: circuit.remaining_bytes,
            remaining_ticks: circuit.remaining_ticks,
        })
    }
}

pub(super) struct Circuit {
    cnf: Cnf,
    variables: Vec<Option<Var>>,
    remaining_bytes: usize,
    remaining_ticks: u64,
}

pub(super) fn truth() -> Lit {
    Var::from_index(0).positive()
}

fn constant(value: bool) -> Lit {
    if value { truth() } else { !truth() }
}

impl Circuit {
    fn new(profile: ProofProfile) -> Result<Self> {
        let mut out = Self {
            cnf: Cnf::with_vars(1),
            variables: Vec::new(),
            remaining_bytes: profile.max_evidence_bytes,
            remaining_ticks: profile.max_proof_ticks,
        };
        out.unit(truth())?;
        Ok(out)
    }

    pub(super) fn reserve<T>(&mut self, n: usize) -> Result<()> {
        if n > self.remaining_bytes / size_of::<T>() {
            return Err(CircuitError::Budget(ProofLimit::EvidenceBytes));
        }
        self.remaining_bytes -= n * size_of::<T>();
        Ok(())
    }

    pub(super) fn charge(&mut self, n: usize) -> Result<()> {
        self.remaining_ticks =
            self.remaining_ticks.checked_sub(n as u64).ok_or(CircuitError::Budget(ProofLimit::ProofTicks))?;
        Ok(())
    }

    pub(super) fn fresh(&mut self, width: u32) -> Result<Var> {
        let start = self.cnf.num_vars();
        if width > Var::MAX_INDEX + 1 - start {
            return Err(CircuitError::Budget(ProofLimit::EvidenceBytes));
        }
        self.cnf.ensure_vars(start + width);
        Ok(Var::from_index(start))
    }

    fn clause(&mut self, lits: &[Lit]) -> Result<()> {
        self.charge(1 + lits.len())?;
        self.reserve::<usize>(1)?;
        self.reserve::<Lit>(lits.len())?;
        self.cnf.add_clause(lits);
        Ok(())
    }

    pub(super) fn unit(&mut self, lit: Lit) -> Result<()> {
        self.clause(&[lit])
    }

    pub(super) fn and(&mut self, a: Lit, b: Lit) -> Result<Lit> {
        self.charge(1)?;
        let t = truth();
        if a == !t || b == !t || a == !b {
            return Ok(!t);
        }
        if a == t || a == b {
            return Ok(b);
        }
        if b == t {
            return Ok(a);
        }
        let z = self.fresh(1)?.positive();
        self.clause(&[!z, a])?;
        self.clause(&[!z, b])?;
        self.clause(&[z, !a, !b])?;
        Ok(z)
    }

    pub(super) fn or(&mut self, a: Lit, b: Lit) -> Result<Lit> {
        Ok(!self.and(!a, !b)?)
    }

    fn xor(&mut self, a: Lit, b: Lit) -> Result<Lit> {
        self.charge(1)?;
        let t = truth();
        if a == b || a == !b {
            return Ok(constant(a == !b));
        }
        if a.var() == t.var() {
            return Ok(if a == t { !b } else { b });
        }
        if b.var() == t.var() {
            return Ok(if b == t { !a } else { a });
        }
        let z = self.fresh(1)?.positive();
        self.clause(&[!z, a, b])?;
        self.clause(&[!z, !a, !b])?;
        self.clause(&[z, !a, b])?;
        self.clause(&[z, a, !b])?;
        Ok(z)
    }

    pub(super) fn ite(&mut self, c: Lit, t: Lit, e: Lit) -> Result<Lit> {
        self.charge(1)?;
        if c == truth() || t == e {
            return Ok(t);
        }
        if c == !truth() {
            return Ok(e);
        }
        let z = self.fresh(1)?.positive();
        self.clause(&[!c, !t, z])?;
        self.clause(&[!c, t, !z])?;
        self.clause(&[c, !e, z])?;
        self.clause(&[c, e, !z])?;
        Ok(z)
    }

    pub(super) fn equal(
        &mut self,
        a: impl ExactSizeIterator<Item = Lit>,
        b: impl ExactSizeIterator<Item = Lit>,
    ) -> Result<Lit> {
        debug_assert_eq!(a.len(), b.len());
        let mut q = truth();
        for (x, y) in a.zip(b) {
            let same = !self.xor(x, y)?;
            q = self.and(q, same)?;
        }
        Ok(q)
    }

    fn add(&mut self, a: &[Lit], b: &[Lit], subtract: bool) -> Result<Vec<Lit>> {
        let mut carry = constant(subtract);
        let mut out = Vec::with_capacity(a.len());
        for (i, (&x, &y)) in a.iter().zip(b).enumerate() {
            let s = self.xor(x, if subtract { !y } else { y })?;
            out.push(self.xor(s, carry)?);
            if i + 1 < a.len() {
                carry = self.ite(s, carry, x)?;
            }
        }
        Ok(out)
    }

    fn less(&mut self, a: &[Lit], b: &[Lit], signed: bool) -> Result<Lit> {
        let mut less = !truth();
        for (i, (&x, &y)) in a.iter().zip(b).enumerate() {
            let (x, y) = if signed && i + 1 == a.len() { (!x, !y) } else { (x, y) };
            let different = self.xor(x, y)?;
            less = self.ite(different, y, less)?;
        }
        Ok(less)
    }

    fn multiply(&mut self, a: &[Lit], b: &[Lit]) -> Result<Vec<Lit>> {
        let mut sum = vec![!truth(); a.len()];
        let mut row = vec![!truth(); a.len()];
        for (j, &y) in b.iter().enumerate() {
            if j != 0 {
                row[j - 1] = !truth();
            }
            for (slot, &x) in row[j..].iter_mut().zip(a) {
                *slot = self.and(x, y)?;
            }
            sum = self.add(&sum, &row, false)?;
        }
        Ok(sum)
    }

    fn shift(&mut self, a: &[Lit], amount: &[Lit], kind: Kind) -> Result<Vec<Lit>> {
        let width = a.len();
        let fill = if kind == Kind::BvAshr { a[width - 1] } else { !truth() };
        let mut current = a.to_vec();
        let mut shifted = vec![fill; width];
        let stages = width.next_power_of_two().trailing_zeros() as usize;
        let (low, high) = amount.split_at(stages);
        for (j, &select) in low.iter().enumerate() {
            let step = 1 << j;
            for (i, slot) in shifted.iter_mut().enumerate() {
                let src = if kind == Kind::BvShl { i.checked_sub(step) } else { Some(i + step) };
                let other = src.and_then(|k| current.get(k)).copied().unwrap_or(fill);
                *slot = self.ite(select, other, current[i])?;
            }
            std::mem::swap(&mut shifted, &mut current);
        }
        let oversized = high.iter().try_fold(!truth(), |big, &bit| self.or(big, bit))?;
        for value in &mut current {
            *value = self.ite(oversized, fill, *value)?;
        }
        Ok(current)
    }

    fn lower(
        &mut self,
        id: OriginExprId,
        node: &OriginExpr,
        words: &[Vec<Lit>],
        reduction: &mut Reduction<'_>,
    ) -> Result<Vec<Lit>> {
        if !matches!(node.sort, Sort::Bool | Sort::BitVec(_) | Sort::Array { .. }) {
            return Err(CircuitError::Unsupported(id));
        }
        let width = node.sort.width();
        let args = &node.args;
        let word = |n: usize| words[args[n].index()].as_slice();
        let bits = |n: usize| word(n).iter().copied();
        let kind = match &node.op {
            OriginOp::Variable(_) if node.sort.is_array() => return Ok(Vec::new()),
            OriginOp::Variable(declaration) => {
                let first = if self.variables.is_empty() {
                    self.fresh(width)?
                } else if let Some(first) = self.variables[declaration.index()] {
                    first
                } else {
                    let first = self.fresh(width)?;
                    self.variables[declaration.index()] = Some(first);
                    first
                };
                let first = first.index() as u32;
                return Ok((first..first + width).map(|i| Var::from_index(i).positive()).collect());
            }
            OriginOp::Constant(value) => return Ok((0..width).map(|i| constant(value.bit(i))).collect()),
            OriginOp::Apply(_) => return reduction.application(self, id, width),
            OriginOp::Builtin(kind) => *kind,
            _ => return Err(CircuitError::Unsupported(id)),
        };
        Ok(match kind {
            Kind::Bool(value) => vec![constant(value)],
            Kind::Not | Kind::BvNot => bits(0).map(|x| !x).collect(),
            Kind::And | Kind::Or => {
                let mut value = constant(kind == Kind::And);
                for arg in args {
                    let next = words[arg.index()][0];
                    value = if kind == Kind::And { self.and(value, next)? } else { self.or(value, next)? };
                }
                vec![value]
            }
            Kind::Xor | Kind::BvXor => bits(0).zip(bits(1)).map(|(x, y)| self.xor(x, y)).collect::<Result<_>>()?,
            Kind::BvAnd => bits(0).zip(bits(1)).map(|(x, y)| self.and(x, y)).collect::<Result<_>>()?,
            Kind::BvOr => bits(0).zip(bits(1)).map(|(x, y)| self.or(x, y)).collect::<Result<_>>()?,
            Kind::Ite if node.sort.is_array() => Vec::new(),
            Kind::Ite => bits(1).zip(bits(2)).map(|(t, e)| self.ite(word(0)[0], t, e)).collect::<Result<_>>()?,
            Kind::Eq if word(0).is_empty() => vec![reduction.equality(self, id)?],
            Kind::Eq => vec![self.equal(bits(0), bits(1))?],
            Kind::BvAdd | Kind::BvSub => self.add(word(0), word(1), kind == Kind::BvSub)?,
            Kind::BvNeg => self.add(&vec![!truth(); width as usize], word(0), true)?,
            Kind::BvUlt | Kind::BvSlt => vec![self.less(word(0), word(1), kind == Kind::BvSlt)?],
            Kind::BvMul => self.multiply(word(0), word(1))?,
            Kind::BvShl | Kind::BvLshr | Kind::BvAshr => self.shift(word(0), word(1), kind)?,
            Kind::Concat => bits(1).chain(bits(0)).collect(),
            Kind::Extract { hi, lo } => word(0)[lo as usize..=hi as usize].to_vec(),
            Kind::SignExt(_) => {
                let mut out = word(0).to_vec();
                out.resize(width as usize, out[out.len() - 1]);
                out
            }
            Kind::Select => reduction.select(self, args[0], args[1])?,
            Kind::Store | Kind::ConstArray => Vec::new(),
            _ => return Err(CircuitError::Unsupported(id)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sat_types::{Model, check_model};

    #[test]
    fn exact_signed_gate_polarity_and_degenerate_cases() {
        let mut c = Circuit::new(ProofProfile::default()).unwrap();
        let a = c.fresh(1).unwrap().negative();
        let b = c.fresh(1).unwrap().positive();
        let d = c.fresh(1).unwrap().negative();
        let and = c.and(a, b).unwrap();
        let xor = c.xor(a, b).unwrap();
        let ite = c.ite(a, b, d).unwrap();
        assert_eq!([and, xor, ite].map(Lit::to_dimacs), [5, 6, 7]);
        let actual: Vec<Vec<_>> = c.cnf.clauses().map(|cl| cl.iter().map(|l| l.to_dimacs()).collect()).collect();
        assert_eq!(
            actual,
            [
                vec![1],
                vec![-5, -2],
                vec![-5, 3],
                vec![5, 2, -3],
                vec![-6, -2, 3],
                vec![-6, 2, -3],
                vec![6, 2, 3],
                vec![6, -2, -3],
                vec![2, -3, 7],
                vec![2, 3, -7],
                vec![-2, 4, 7],
                vec![-2, -4, -7],
            ]
        );
        for mask in 0..64 {
            let [x, y, z, p, q, r] = std::array::from_fn(|i| mask & (1 << i) != 0);
            let model = Model::from_values([true, x, y, z, p, q, r]);
            assert_eq!(check_model(&c.cnf, &model).is_ok(), [p, q, r] == [!x && y, !x ^ y, if !x { y } else { !z }]);
        }
        let t = truth();
        for x in [a, !a] {
            assert_eq!(c.xor(x, x).unwrap(), !t);
            assert_eq!(c.xor(x, !x).unwrap(), t);
            assert_eq!(c.xor(x, t).unwrap(), !x);
            assert_eq!(c.and(x, x).unwrap(), x);
            assert_eq!(c.and(x, !x).unwrap(), !t);
            assert_eq!(c.and(t, x).unwrap(), x);
            assert_eq!(c.ite(x, d, d).unwrap(), d);
            assert_eq!(c.ite(t, x, !x).unwrap(), x);
            assert_eq!(c.ite(!t, x, !x).unwrap(), !x);
        }
        assert_eq!(c.cnf.num_vars(), 7);
    }
}
