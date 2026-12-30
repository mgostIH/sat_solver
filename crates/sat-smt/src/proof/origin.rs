use super::budget::poll;
use super::{ProofError, ProofLimit, ProofProfile, QueryWork};
use crate::term::{DeclarationOrdinals, FxMap};
use crate::{BvVal, Endian, Format, FpOp, FunId, Kind, RomId, Sort, Term, Terms};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// A topological position in one [`super::ProofQuery`], not a solver term ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OriginExprId(pub(super) u32);

impl OriginExprId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Index into this query's declarations: supplied order for raw inputs,
/// first-use order for optimized captures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DeclarationId(pub(super) usize);

impl DeclarationId {
    pub fn index(self) -> usize {
        self.0
    }
}

/// `occurrence` is the caller's declaration ID for raw variables. On optimized
/// captures it distinguishes fresh symbols with identical names and signatures.
#[derive(Debug, PartialEq, Eq, Hash)]
pub enum Declaration {
    Variable {
        name: Option<Box<str>>,
        sort: Sort,
        occurrence: u32,
    },
    /// `fp.to_ieee_bv` shares a private NaN encoding per FP format, not per width.
    NanEncoding(Format),
    Function {
        name: Box<str>,
        domain: Box<[Sort]>,
        range: Sort,
        occurrence: u32,
    },
    Rom {
        base: u64,
        bytes: Arc<[u8]>,
    },
}

/// Operators with arena-specific payloads are resolved at capture time.
#[derive(Debug, PartialEq, Eq, Hash)]
pub enum OriginOp {
    Variable(DeclarationId),
    Apply(DeclarationId),
    Constant(BvVal),
    RomArray {
        values: DeclarationId,
        free: Option<DeclarationId>,
    },
    RomRead {
        rom: DeclarationId,
        bytes: u32,
        endian: Endian,
    },
    /// All other `Kind`s, including their immediate parameters.
    Builtin(Kind),
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub struct OriginExpr {
    pub op: OriginOp,
    pub sort: Sort,
    /// Full evaluation operands, including private FP encoding choices.
    pub args: Box<[OriginExprId]>,
}

/// In addition to the active DAG, an unindexed snapshot may consult a
/// separately bounded declaration prefix for freshness, never old roots.
pub(super) struct Origins<'a> {
    terms: &'a Terms,
    profile: ProofProfile,
    stop: Option<&'a AtomicBool>,
    work: &'a mut QueryWork,
    pub(super) seen: FxMap<Term, OriginExprId>,
    stack: Vec<(Term, usize)>,
    functions: FxMap<FunId, DeclarationId>,
    fallback: DeclarationOrdinals<'a>,
    roms: FxMap<RomId, DeclarationId>,
    nan_encodings: FxMap<Term, Format>,
    pub declarations: Vec<Declaration>,
    pub expressions: Vec<OriginExpr>,
}

impl<'a> Origins<'a> {
    pub fn new(terms: &'a Terms, profile: ProofProfile, stop: Option<&'a AtomicBool>, work: &'a mut QueryWork) -> Self {
        Self {
            terms,
            profile,
            stop,
            work,
            seen: FxMap::default(),
            stack: Vec::new(),
            functions: FxMap::default(),
            fallback: DeclarationOrdinals::default(),
            roms: FxMap::default(),
            nan_encodings: FxMap::default(),
            declarations: Vec::new(),
            expressions: Vec::new(),
        }
    }

    pub fn roots(&mut self, roots: &[Term], boolean: bool) -> Result<Box<[OriginExprId]>, ProofError> {
        self.work.reserve_origin::<OriginExprId>(roots.len(), self.profile)?;
        let mut ids = Vec::with_capacity(roots.len());
        for &root in roots {
            poll(self.stop)?;
            assert!(!boolean || self.terms.sort(root).is_bool(), "proof constraints are Boolean");
            if !self.seen.contains_key(&root) {
                self.visit(root)?;
            }
            ids.push(self.seen[&root]);
        }
        Ok(ids.into_boxed_slice())
    }

    fn enter(&mut self, term: Term) -> Result<(), ProofError> {
        if self.work.origin_nodes >= self.profile.max_origin_nodes {
            return Err(ProofError::BudgetExceeded(ProofLimit::OriginNodes));
        }
        self.work.reserve_origin::<OriginExpr>(1, self.profile)?;
        let children = self.terms.eval_args(term);
        self.work.reserve_origin::<OriginExprId>(children.len(), self.profile)?;
        if self.terms.kind(term) == Kind::Fp(FpOp::ToIeee) {
            let Sort::Fp(format) = self.terms.sort(children[0]) else { unreachable!() };
            self.nan_encodings.insert(children[1], format);
        }
        self.work.origin_nodes += 1;
        self.stack.push((term, 0));
        Ok(())
    }

    fn visit(&mut self, root: Term) -> Result<(), ProofError> {
        // Descend one edge at a time: a wide node cannot queue an unchecked
        // number of pending frames, nor can a shared child reserve twice.
        self.enter(root)?;
        while let Some(&mut (term, ref mut next)) = self.stack.last_mut() {
            poll(self.stop)?;
            let children = self.terms.eval_args(term);
            if let Some(&child) = children.get(*next) {
                *next += 1;
                if !self.seen.contains_key(&child) {
                    self.enter(child)?;
                }
                continue;
            }
            let op = self.operator(term)?;
            let args = children.iter().map(|t| self.seen[t]).collect();
            let id = OriginExprId(self.expressions.len() as u32);
            self.expressions.push(OriginExpr { op, sort: self.terms.sort(term), args });
            self.seen.insert(term, id);
            self.stack.pop();
        }
        Ok(())
    }

    fn operator(&mut self, term: Term) -> Result<OriginOp, ProofError> {
        Ok(match self.terms.kind(term) {
            Kind::Var(index) => {
                self.work.reserve_origin::<Declaration>(1, self.profile)?;
                let declaration = if let Some(&format) = self.nan_encodings.get(&term) {
                    Declaration::NanEncoding(format)
                } else {
                    let name = self.terms.var_name(term);
                    self.work.reserve_origin::<u8>(name.map_or(0, str::len), self.profile)?;
                    Declaration::Variable {
                        name: name.map(Into::into),
                        sort: self.terms.sort(term),
                        occurrence: self.terms.var_ordinal(index, &mut self.fallback, || {
                            self.work.scan_declaration(self.profile, self.stop)
                        })?,
                    }
                };
                let id = DeclarationId(self.declarations.len());
                self.declarations.push(declaration);
                OriginOp::Variable(id)
            }
            Kind::Apply(fun) => {
                if let Some(&id) = self.functions.get(&fun) {
                    return Ok(OriginOp::Apply(id));
                }
                let f = self.terms.fun(fun);
                self.work.reserve_origin::<Declaration>(1, self.profile)?;
                self.work.reserve_origin::<u8>(f.name.len(), self.profile)?;
                self.work.reserve_origin::<Sort>(f.domain.len(), self.profile)?;
                let id = DeclarationId(self.declarations.len());
                self.declarations.push(Declaration::Function {
                    name: f.name.as_str().into(),
                    domain: f.domain.as_slice().into(),
                    range: f.range,
                    occurrence: self
                        .terms
                        .fun_ordinal(fun, &mut self.fallback, || self.work.scan_declaration(self.profile, self.stop))?,
                });
                self.functions.insert(fun, id);
                OriginOp::Apply(id)
            }
            Kind::Const(_) => {
                let value = self.terms.bv_value(term).expect("constant payload");
                self.work.reserve_origin::<u64>(value.limbs().len(), self.profile)?;
                OriginOp::Constant(value.clone())
            }
            Kind::RomRead { rom, bytes, endian } => OriginOp::RomRead { rom: self.rom(rom)?, bytes, endian },
            Kind::RomArray { values, free } => {
                OriginOp::RomArray { values: self.rom(values)?, free: free.map(|r| self.rom(r)).transpose()? }
            }
            kind => OriginOp::Builtin(kind),
        })
    }

    fn rom(&mut self, rom: RomId) -> Result<DeclarationId, ProofError> {
        if let Some(&id) = self.roms.get(&rom) {
            return Ok(id);
        }
        let table = self.terms.rom(rom);
        self.work.reserve_origin::<Declaration>(1, self.profile)?;
        self.work.reserve_origin::<u8>(table.bytes.len(), self.profile)?;
        let id = DeclarationId(self.declarations.len());
        self.declarations.push(Declaration::Rom { base: table.base, bytes: table.bytes.clone() });
        self.roms.insert(rom, id);
        Ok(id)
    }
}
