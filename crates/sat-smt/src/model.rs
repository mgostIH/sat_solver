//! Models and the reference concrete evaluator.
//!
//! [`Model::eval`] evaluates any term under the model with [`BvVal`]'s SMT-LIB2
//! semantics. The solver checks every satisfying model against the original assertions
//! with this evaluator before it reports `Sat`.

use crate::bv::BvVal;
use crate::rom::{Endian, RomId};
use crate::term::{FunId, FxMap, Kind, Sort, Term, Terms};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// A concrete value of any sort.
#[derive(Clone, Debug)]
pub enum Value {
    Bool(bool),
    Bv(BvVal),
    Array(Rc<ArrayVal>),
}

impl Value {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            Value::Bv(_) | Value::Array(_) => None,
        }
    }

    pub fn as_bv(&self) -> Option<&BvVal> {
        match self {
            Value::Bv(v) => Some(v),
            Value::Bool(_) | Value::Array(_) => None,
        }
    }
}

/// A concrete array, kept in the shape of the term that built it.
#[derive(Debug)]
pub enum ArrayVal {
    /// A declared array: listed entries, `default` elsewhere.
    Base {
        entries: BTreeMap<BvVal, BvVal>,
        default: BvVal,
    },
    Const(BvVal),
    Rom {
        values: RomId,
        free: Option<(RomId, Rc<ArrayVal>)>,
    },
    Store(Rc<ArrayVal>, BvVal, BvVal),
}

/// The model of a declared array: entries at the indices the solver read, and a default.
#[derive(Clone, Debug, Default)]
pub struct ArrayModel {
    pub entries: BTreeMap<BvVal, BvVal>,
    pub default: Option<BvVal>,
}

/// Values of declared constants, arrays and functions.
#[derive(Clone, Debug, Default)]
pub struct Model {
    pub(crate) vars: FxMap<Term, Value>,
    // Private choices needed to evaluate fp.to_ieee_bv, not declared inputs.
    nan_encodings: Vec<(Term, Value)>,
    pub(crate) arrays: FxMap<Term, ArrayModel>,
    pub(crate) funs: FxMap<FunId, BTreeMap<Vec<BvVal>, Value>>,
}

fn bv1(b: bool) -> BvVal {
    BvVal::from_bool(b)
}

/// Bool arguments of functions are keyed as one-bit values.
fn key_of(v: &Value) -> BvVal {
    match v {
        Value::Bool(b) => bv1(*b),
        Value::Bv(x) => x.clone(),
        Value::Array(_) => BvVal::zero(1),
    }
}

fn default_value(sort: Sort) -> Value {
    match sort {
        Sort::Bool => Value::Bool(false),
        Sort::BitVec(w) => Value::Bv(BvVal::zero(w)),
        Sort::Array { value, .. } => Value::Array(Rc::new(ArrayVal::Const(BvVal::zero(value)))),
        Sort::Fp(f) => Value::Bv(f.zero(false)),
        Sort::RoundingMode => Value::Bv(BvVal::zero(3)),
    }
}

/// Counters recorded by [`ModelEvaluator`] across evaluations on one model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvalStats {
    pub visits: u64,
    pub memo_hits: u64,
}

/// Borrowed evaluator over one [`Model`] and [`Terms`] store that reuses its memo
/// table and traversal stack across repeated calls.
pub struct ModelEvaluator<'a> {
    model: &'a Model,
    terms: &'a Terms,
    memo: FxMap<Term, Value>,
    stack: Vec<(Term, bool)>,
    args_scratch: Vec<Value>,
    stats: EvalStats,
}

impl<'a> ModelEvaluator<'a> {
    pub fn eval(&mut self, root: Term) -> Value {
        self.eval_while(root, |_| true).expect("unlimited evaluation")
    }

    /// Like `eval`, but allow the caller to stop before visiting a frame,
    /// queuing a child or copying an operand. Only complete values enter the
    /// memo, including across interrupted evaluations.
    pub(crate) fn eval_while(&mut self, root: Term, mut visit: impl FnMut(Term) -> bool) -> Option<Value> {
        if let Some(v) = self.memo.get(&root) {
            self.stats.memo_hits += 1;
            return visit(root).then(|| v.clone());
        }
        self.stack.clear();
        self.stack.push((root, false));
        while let Some((t, ready)) = self.stack.pop() {
            if !visit(t) {
                return None;
            }
            if !ready {
                if self.memo.contains_key(&t) {
                    self.stats.memo_hits += 1;
                    continue;
                }
                self.stats.visits += 1;
                self.stack.push((t, true));
                for &a in self.terms.eval_args(t).iter().rev() {
                    if !visit(a) {
                        return None;
                    }
                    if self.memo.contains_key(&a) {
                        self.stats.memo_hits += 1;
                    } else {
                        self.stack.push((a, false));
                    }
                }
                continue;
            }
            if self.memo.contains_key(&t) {
                continue;
            }
            self.args_scratch.clear();
            for &a in self.terms.eval_args(t) {
                if !visit(a) {
                    return None;
                }
                self.args_scratch.push(self.memo[&a].clone());
            }
            let v = self.model.apply(self.terms, t, &self.args_scratch);
            self.memo.insert(t, v);
        }
        Some(self.memo[&root].clone())
    }

    pub fn eval_bool(&mut self, t: Term) -> Option<bool> {
        self.eval(t).as_bool()
    }

    pub fn eval_bv(&mut self, t: Term) -> Option<BvVal> {
        match self.eval(t) {
            Value::Bv(v) => Some(v),
            Value::Bool(_) | Value::Array(_) => None,
        }
    }

    pub fn eval_many_bool(&mut self, terms: impl IntoIterator<Item = Term>) -> Vec<Option<bool>> {
        let iter = terms.into_iter();
        let mut out = Vec::with_capacity(iter.size_hint().0);
        for t in iter {
            out.push(self.eval_bool(t));
        }
        out
    }

    pub fn stats(&self) -> EvalStats {
        self.stats
    }
}

impl Model {
    /// Creates a borrowed evaluator that reuses its memo table and scratch buffers
    /// across multiple term evaluations on this model.
    pub fn evaluator<'a>(&'a self, terms: &'a Terms) -> ModelEvaluator<'a> {
        ModelEvaluator {
            model: self,
            terms,
            memo: FxMap::default(),
            stack: Vec::new(),
            args_scratch: Vec::new(),
            stats: EvalStats::default(),
        }
    }

    /// The value assigned to a declared constant `var`.
    pub fn var_value(&self, var: Term) -> Option<&Value> {
        self.vars.get(&var)
    }

    /// A witness is existential for the solver's lifetime. Exposing its
    /// handle would let a later probe constrain the solver's choice.
    pub(crate) fn discard_auxiliaries(&mut self, terms: &Terms) {
        for var in terms.nan_encodings() {
            if let Some(value) = self.vars.remove(&var) {
                self.nan_encodings.push((var, value));
            }
        }
        self.vars.retain(|&var, _| terms.var_name(var).is_some());
    }

    /// Publicly declared constants with a value, in declaration order.
    pub fn assigned(&self) -> Vec<Term> {
        let mut v: Vec<Term> = self.vars.keys().copied().chain(self.arrays.keys().copied()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    pub fn array(&self, var: Term) -> Option<&ArrayModel> {
        self.arrays.get(&var)
    }

    /// Entries of an uninterpreted function's table.
    pub fn function(&self, f: FunId) -> Option<&BTreeMap<Vec<BvVal>, Value>> {
        self.funs.get(&f)
    }

    pub fn eval_bool(&self, terms: &Terms, t: Term) -> Option<bool> {
        self.eval(terms, t).as_bool()
    }

    pub fn eval_bv(&self, terms: &Terms, t: Term) -> Option<BvVal> {
        self.eval(terms, t).as_bv().cloned()
    }

    pub fn eval(&self, terms: &Terms, t: Term) -> Value {
        let mut memo = FxMap::default();
        self.eval_memo(terms, t, &mut memo)
    }

    pub(crate) fn eval_memo(&self, terms: &Terms, root: Term, memo: &mut FxMap<Term, Value>) -> Value {
        let mut stack = vec![(root, false)];
        while let Some((t, ready)) = stack.pop() {
            if memo.contains_key(&t) {
                continue;
            }
            if !ready {
                stack.push((t, true));
                for &a in terms.eval_args(t).iter().rev() {
                    if !memo.contains_key(&a) {
                        stack.push((a, false));
                    }
                }
                continue;
            }
            let args: Vec<Value> = terms.eval_args(t).iter().map(|a| memo[a].clone()).collect();
            let v = self.apply(terms, t, &args);
            memo.insert(t, v);
        }
        memo[&root].clone()
    }

    fn apply(&self, terms: &Terms, t: Term, a: &[Value]) -> Value {
        let bv = |i: usize| a[i].as_bv().cloned().unwrap_or_else(|| BvVal::zero(1));
        let b = |i: usize| a[i].as_bool().unwrap_or(false);
        match terms.kind(t) {
            Kind::Bool(x) => Value::Bool(x),
            Kind::Const(_) => Value::Bv(terms.bv_value(t).cloned().unwrap_or_else(|| BvVal::zero(1))),
            Kind::Var(_) => match terms.sort(t) {
                Sort::Array { value, .. } => {
                    let m = self.arrays.get(&t);
                    Value::Array(Rc::new(ArrayVal::Base {
                        entries: m.map(|m| m.entries.clone()).unwrap_or_default(),
                        default: m.and_then(|m| m.default.clone()).unwrap_or_else(|| BvVal::zero(value)),
                    }))
                }
                sort => self
                    .vars
                    .get(&t)
                    .or_else(|| self.nan_encodings.iter().find_map(|(id, v)| (*id == t).then_some(v)))
                    .cloned()
                    .unwrap_or_else(|| default_value(sort)),
            },
            Kind::Not => Value::Bool(!b(0)),
            Kind::And => Value::Bool((0..a.len()).all(b)),
            Kind::Or => Value::Bool((0..a.len()).any(b)),
            Kind::Xor => Value::Bool(b(0) != b(1)),
            Kind::Ite => {
                if b(0) {
                    a[1].clone()
                } else {
                    a[2].clone()
                }
            }
            Kind::Eq => Value::Bool(values_equal(terms, &a[0], &a[1], terms.sort(terms.arg(t, 0)))),
            Kind::BvNot => Value::Bv(bv(0).not()),
            Kind::BvNeg => Value::Bv(bv(0).neg()),
            Kind::BvAnd => Value::Bv(bv(0).and(&bv(1))),
            Kind::BvOr => Value::Bv(bv(0).or(&bv(1))),
            Kind::BvXor => Value::Bv(bv(0).xor(&bv(1))),
            Kind::BvAdd => Value::Bv(bv(0).add(&bv(1))),
            Kind::BvSub => Value::Bv(bv(0).sub(&bv(1))),
            Kind::BvMul => Value::Bv(bv(0).mul(&bv(1))),
            Kind::BvUdiv => Value::Bv(bv(0).udiv(&bv(1))),
            Kind::BvUrem => Value::Bv(bv(0).urem(&bv(1))),
            Kind::BvSdiv => Value::Bv(bv(0).sdiv(&bv(1))),
            Kind::BvSrem => Value::Bv(bv(0).srem(&bv(1))),
            Kind::BvSmod => Value::Bv(bv(0).smod(&bv(1))),
            Kind::BvShl => Value::Bv(bv(0).shl(&bv(1))),
            Kind::BvLshr => Value::Bv(bv(0).lshr(&bv(1))),
            Kind::BvAshr => Value::Bv(bv(0).ashr(&bv(1))),
            Kind::BvRol => Value::Bv(bv(0).rotate_left(&bv(1))),
            Kind::BvRor => Value::Bv(bv(0).rotate_right(&bv(1))),
            Kind::BvUlt => Value::Bool(bv(0).ult(&bv(1))),
            Kind::BvSlt => Value::Bool(bv(0).slt(&bv(1))),
            Kind::Extract { hi, lo } => Value::Bv(bv(0).extract(hi, lo)),
            Kind::Concat => Value::Bv(bv(0).concat(&bv(1))),
            Kind::SignExt(k) => Value::Bv(bv(0).sign_extend(k)),
            Kind::Select => match &a[0] {
                Value::Array(arr) => Value::Bv(select(terms, arr, &bv(1))),
                Value::Bool(_) | Value::Bv(_) => Value::Bv(BvVal::zero(terms.width(t))),
            },
            Kind::Store => {
                let base = match &a[0] {
                    Value::Array(arr) => arr.clone(),
                    Value::Bool(_) | Value::Bv(_) => {
                        Rc::new(ArrayVal::Const(BvVal::zero(terms.width(terms.arg(t, 2)))))
                    }
                };
                Value::Array(Rc::new(ArrayVal::Store(base, bv(1), bv(2))))
            }
            Kind::ConstArray => Value::Array(Rc::new(ArrayVal::Const(bv(0)))),
            Kind::RomArray { values, free } => {
                let free = free.and_then(|f| match &a[0] {
                    Value::Array(arr) => Some((f, arr.clone())),
                    Value::Bool(_) | Value::Bv(_) => None,
                });
                Value::Array(Rc::new(ArrayVal::Rom { values, free }))
            }
            Kind::Apply(f) => {
                let key: Vec<BvVal> = a.iter().map(key_of).collect();
                self.funs
                    .get(&f)
                    .and_then(|table| table.get(&key))
                    .cloned()
                    .unwrap_or_else(|| default_value(terms.sort(t)))
            }
            Kind::RomRead { rom, bytes, endian } => {
                let addr = bv(0);
                let aw = addr.width();
                Value::Bv(terms.rom(rom).read(addr.low_u64(), bytes, endian, aw))
            }
            Kind::Fp(op) => {
                let sorts: Vec<Sort> = terms.eval_args(t).iter().map(|&x| terms.sort(x)).collect();
                let values: Vec<BvVal> = a.iter().map(key_of).collect();
                let refs: Vec<&BvVal> = values.iter().collect();
                let sort = terms.sort(t);
                let v = crate::term::evaluate_fp(op, sort, &sorts, &refs);
                if sort.is_bool() { Value::Bool(v.is_one()) } else { Value::Bv(v) }
            }
        }
    }
}

/// `array[index]`.
pub fn select(terms: &Terms, array: &ArrayVal, index: &BvVal) -> BvVal {
    let mut a = array;
    loop {
        match a {
            ArrayVal::Base { entries, default } => {
                return entries.get(index).cloned().unwrap_or_else(|| default.clone());
            }
            ArrayVal::Const(v) => return v.clone(),
            ArrayVal::Rom { values, free } => {
                let aw = index.width();
                let addr = index.low_u64();
                let fixed = terms.rom(*values).read(addr, 1, Endian::Little, aw);
                return match free {
                    None => fixed,
                    Some((mask, base)) => {
                        let m = terms.rom(*mask).read(addr, 1, Endian::Little, aw);
                        fixed.or(&select(terms, base, index).and(&m))
                    }
                };
            }
            ArrayVal::Store(inner, i, v) => {
                if i == index {
                    return v.clone();
                }
                a = inner;
            }
        }
    }
}

/// Indices at which an array may differ from a uniform background.
fn interesting(a: &ArrayVal, out: &mut BTreeSet<BvVal>, roms: &mut Vec<RomId>) {
    match a {
        ArrayVal::Base { entries, .. } => out.extend(entries.keys().cloned()),
        ArrayVal::Const(_) => {}
        ArrayVal::Rom { values, free } => {
            roms.push(*values);
            if let Some((mask, base)) = free {
                roms.push(*mask);
                interesting(base, out, roms);
            }
        }
        ArrayVal::Store(inner, i, _) => {
            out.insert(i.clone());
            interesting(inner, out, roms);
        }
    }
}

/// Extensional equality of two concrete arrays over `index_width`-bit indices.
pub fn arrays_equal(terms: &Terms, a: &ArrayVal, b: &ArrayVal, index_width: u32) -> bool {
    let mut indices = BTreeSet::new();
    let mut roms = Vec::new();
    interesting(a, &mut indices, &mut roms);
    interesting(b, &mut indices, &mut roms);
    let limit = if index_width >= 64 { u64::MAX } else { (1u64 << index_width) - 1 };
    for r in roms {
        let table = terms.rom(r);
        for k in 0..table.len() as u64 {
            let addr = table.base.wrapping_add(k);
            if addr <= limit {
                indices.insert(BvVal::from_u64(addr, index_width));
            }
        }
    }
    // Every index outside the set sees only defaults and constants: one represents them all.
    let mut probe = 0u64;
    while probe <= limit {
        let v = BvVal::from_u64(probe, index_width);
        if !indices.contains(&v) {
            indices.insert(v);
            break;
        }
        if probe == limit {
            break;
        }
        probe += 1;
    }
    indices.iter().all(|i| select(terms, a, i) == select(terms, b, i))
}

fn values_equal(terms: &Terms, a: &Value, b: &Value, sort: Sort) -> bool {
    match (a, b, sort) {
        (Value::Bool(x), Value::Bool(y), _) => x == y,
        (Value::Bv(x), Value::Bv(y), Sort::Fp(f)) => crate::fp::soft::same(f, x, y),
        (Value::Bv(x), Value::Bv(y), _) => x == y,
        (Value::Array(x), Value::Array(y), Sort::Array { index, .. }) => arrays_equal(terms, x, y, index),
        _ => false,
    }
}
