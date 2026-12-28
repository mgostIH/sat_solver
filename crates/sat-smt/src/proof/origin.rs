use super::budget::poll;
use super::{ProofError, ProofLimit, ProofProfile, QueryWork};
use crate::term::FxMap;
use crate::{BvVal, Endian, FunId, Kind, RomId, Sort, Term, Terms};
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

/// Index into the query's reachable declarations, in first-use order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DeclarationId(usize);

impl DeclarationId {
    pub fn index(self) -> usize {
        self.0
    }
}

/// `occurrence` distinguishes fresh symbols declared with identical names
/// and signatures, even when only one of them occurs in this query.
#[derive(Debug, PartialEq, Eq, Hash)]
pub enum Declaration {
    Variable { name: Option<Box<str>>, sort: Sort, occurrence: u32 },
    Function { name: Box<str>, domain: Box<[Sort]>, range: Sort, occurrence: u32 },
    Rom { base: u64, bytes: Arc<[u8]> },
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

/// Scratch is proportional to the bounded *active* DAG, not the lifetime
/// arena. The only history consulted is symbol freshness, never old roots.
pub(super) struct Origins<'a> {
    terms: &'a Terms,
    profile: ProofProfile,
    stop: Option<&'a AtomicBool>,
    work: &'a mut QueryWork,
    seen: FxMap<Term, OriginExprId>,
    stack: Vec<(Term, usize)>,
    functions: FxMap<FunId, DeclarationId>,
    roms: FxMap<RomId, DeclarationId>,
    variable_counts: FxMap<(Option<&'a str>, Sort), u32>,
    last_variable: Option<Term>,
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
            roms: FxMap::default(),
            variable_counts: FxMap::default(),
            last_variable: None,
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
        self.work.reserve_origin::<OriginExprId>(self.terms.eval_args(term).len(), self.profile)?;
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
            Kind::Var(_) => {
                let name = self.terms.var_name(term);
                let sort = self.terms.sort(term);
                self.work.reserve_origin::<Declaration>(1, self.profile)?;
                self.work.reserve_origin::<u8>(name.map_or(0, str::len), self.profile)?;
                self.variable_counts.insert((name, sort), 0);
                self.last_variable = Some(self.last_variable.map_or(term, |last| last.max(term)));
                let id = DeclarationId(self.declarations.len());
                self.declarations.push(Declaration::Variable { name: name.map(Into::into), sort, occurrence: 0 });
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
                    occurrence: 0,
                });
                self.functions.insert(fun, id);
                OriginOp::Apply(id)
            }
            Kind::Const(_) => {
                let value = self.terms.bv_value(term).unwrap();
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

    /// Compute shadow ordinals in declaration order. A query-local first-use
    /// number alone would alias two successive checks of different `x`s;
    /// a global slot would make an unrelated declaration change the identity.
    pub fn number_declarations(&mut self) -> Result<(), ProofError> {
        if let Some(last) = self.last_variable {
            for i in 0..=last.0 {
                poll(self.stop)?;
                let t = Term(i);
                if !self.terms.is_var(t) {
                    continue;
                }
                let key = (self.terms.var_name(t), self.terms.sort(t));
                if let Some(count) = self.variable_counts.get_mut(&key) {
                    if let Some(id) = self.seen.get(&t) {
                        let OriginOp::Variable(d) = self.expressions[id.index()].op else { unreachable!() };
                        let Declaration::Variable { occurrence, .. } = &mut self.declarations[d.index()] else {
                            unreachable!()
                        };
                        *occurrence = *count;
                    }
                    *count += 1;
                }
            }
        }
        if let Some(last) = self.functions.keys().max() {
            let signature = |id| {
                let f = self.terms.fun(id);
                (f.name.as_str(), f.domain.as_slice(), f.range)
            };
            let mut counts: FxMap<_, u32> = self.functions.keys().map(|&id| (signature(id), 0)).collect();
            for i in 0..=last.0 {
                poll(self.stop)?;
                let fun = FunId(i);
                if let Some(count) = counts.get_mut(&signature(fun)) {
                    if let Some(id) = self.functions.get(&fun) {
                        let Declaration::Function { occurrence, .. } = &mut self.declarations[id.index()] else {
                            unreachable!()
                        };
                        *occurrence = *count;
                    }
                    *count += 1;
                }
            }
        }
        Ok(())
    }
}
