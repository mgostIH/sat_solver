//! Exhaustive word-level evaluation over a finite input domain.
//!
//! A query whose (simplified) assertions use only Booleans, bit-vectors of at most 64
//! bits and ROM-table reads compiles into a straight-line [`Program`] over 64-bit
//! registers. A [`WordEvaluator`] runs the program on every point of the inputs'
//! domains (each a sound over-approximation of the values the assertions allow) and
//! returns the first point that satisfies every root, or reports the whole domain
//! exhausted unless interrupted. Exhaustion of a sound over-approximation is an UNSAT proof
//! ([`crate::UnsatCert::Exhaustive`]).
//!
//! Floating-point operators of formats of at most 64 bits run on the reference
//! evaluator ([`crate::fp::soft`]), so a query over one Float16 variable is a search
//! over its 65,536 encodings.
//!
//! [`CpuWordEvaluator`] is the reference implementation. The trait is the seam for
//! other back ends (for example a GPU kernel over the same program).

use crate::bv::{BvVal, mask64, narrow};
use crate::domain::Domain;
use crate::fp::FpOp;
use crate::rom::{Endian, RomTable};
use crate::term::{FxMap, Kind, Sort, Term, Terms};
use std::borrow::Cow;

pub(crate) const MAX_PROBE_INSTRS: usize = 2048;

/// Local part of word eligibility; Terms combines it with operand eligibility
/// once at interning, including hidden operands of floating-point operators.
pub(crate) fn supports(kind: Kind, sort: Sort, arity: usize) -> bool {
    (1..=64).contains(&sort.width())
        && !matches!(kind, Kind::Select | Kind::Store | Kind::ConstArray | Kind::RomArray { .. } | Kind::Apply(_))
        && (!matches!(kind, Kind::Fp(_)) || arity <= 3)
}

/// Fixed bits and intervals apply in addition to the five valid RM encodings.
pub(crate) fn input_domain(domains: &FxMap<Term, Domain>, x: Term, sort: Sort) -> Domain {
    let w = sort.width();
    let d = domains.get(&x).copied().unwrap_or_else(|| Domain::top(w));
    if sort == Sort::RoundingMode { d.meet(Domain { hi: 4, ..Domain::top(w) }, w) } else { d }
}

/// One bounded, immutable compilation, never an assignment or a domain. A
/// term in the same arena fixes its declarations, private inputs and tables.
/// Both routes use the same instruction semantics. Recheck all execution
/// limits and domains per call; never retain an unbounded exhaustive program.
#[derive(Default)]
pub(crate) struct ProgramCache {
    entry: Option<Box<CachedProgram>>,
}

struct CachedProgram {
    arena: u64,
    roots: Box<[Term]>,
    program: Program,
}

impl ProgramCache {
    pub fn lookup(&self, terms: &Terms, roots: &[Term]) -> Option<&Program> {
        let entry = self.entry.as_ref()?;
        (entry.arena == terms.arena_id() && entry.roots.as_ref() == roots).then_some(&entry.program)
    }

    pub fn get(&mut self, terms: &Terms, roots: &[Term], bounded: bool) -> Option<Cow<'_, Program>> {
        if self.lookup(terms, roots).is_none() {
            let (program, fits_probe) = Program::compile_with(terms, roots, bounded)?;
            if !fits_probe {
                return Some(Cow::Owned(program));
            }
            self.entry = Some(Box::new(CachedProgram { arena: terms.arena_id(), roots: roots.into(), program }));
        }
        Some(Cow::Borrowed(&self.entry.as_ref().expect("matching compilation").program))
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Const(u64),
    Input(u32),
    Not,
    And,
    Or,
    Xor,
    Ite,
    Eq,
    BvNot,
    BvNeg,
    BvAnd,
    BvOr,
    BvXor,
    BvAdd,
    BvSub,
    BvMul,
    BvUdiv,
    BvUrem,
    BvSdiv,
    BvSrem,
    BvSmod,
    BvShl,
    BvLshr,
    BvAshr,
    BvRol,
    BvRor,
    BvUlt,
    BvSlt,
    /// Shift right by `lo`, keep the instruction width.
    Extract {
        lo: u32,
    },
    /// `a << low_width | b`.
    Concat {
        low_width: u32,
    },
    /// Sign-extend from `from` bits.
    SignExt {
        from: u32,
    },
    RomRead {
        table: u32,
        bytes: u32,
        endian: Endian,
        addr_width: u32,
    },
    /// A floating-point operator of at most three operands; `signature` indexes
    /// [`Program::signatures`].
    Fp {
        op: FpOp,
        signature: u32,
    },
    /// Structural floating-point equality (every NaN encoding is one value).
    FpEq {
        signature: u32,
    },
}

/// One instruction; its result is the register with the instruction's own index.
#[derive(Copy, Clone, Debug)]
pub struct Instr {
    pub op: Op,
    pub a: u32,
    pub b: u32,
    pub c: u32,
    /// Operand width for comparisons and signed operations, result width otherwise.
    pub width: u32,
    /// Width of the result register.
    pub out: u32,
}

/// A compiled conjunction of Boolean roots over input registers.
///
/// Slots can include private choices such as NaN encodings. Evaluators
/// receive their indices and widths, not solver handles.
/// ```compile_fail,E0616
/// fn expose(program: &sat_smt::Program) {
///     let _choice = program.inputs[0];
/// }
/// ```
#[derive(Clone)]
pub struct Program {
    pub instrs: Vec<Instr>,
    /// Solver-side model reconstruction, including private choices.
    pub(crate) inputs: Vec<Term>,
    /// `(instruction count, register)`: after that many instructions the register
    /// holds a root, which must be one.
    pub checks: Vec<(usize, u32)>,
    pub tables: Vec<RomTable>,
    /// Result and operand sorts of floating-point instructions.
    pub signatures: Vec<(Sort, Vec<Sort>)>,
}

impl std::fmt::Debug for Program {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Program")
            .field("instrs", &self.instrs)
            .field("num_inputs", &self.num_inputs())
            .field("checks", &self.checks)
            .field("tables", &self.tables)
            .field("signatures", &self.signatures)
            .finish()
    }
}

impl Program {
    /// Number of input slots in evaluator order. Each `Op::Input` instruction
    /// specifies its slot and result width.
    pub fn num_inputs(&self) -> usize {
        self.inputs.len()
    }

    /// Compiles `roots`, or `None` when a term is outside the word fragment (arrays,
    /// functions, or wider than 64 bits).
    pub fn compile(terms: &Terms, roots: &[Term]) -> Option<Program> {
        Self::compile_with(terms, roots, false).map(|(program, _)| program)
    }

    /// Check every probe limit even on the exhaustive route: an instruction
    /// count alone does not bound visits or the pending traversal stack.
    fn compile_with(terms: &Terms, roots: &[Term], bounded: bool) -> Option<(Program, bool)> {
        let mut fits_probe = roots.len() <= MAX_PROBE_INSTRS;
        if (bounded && !fits_probe) || !terms.word_fragment(roots) {
            return None;
        }
        let mut reg: FxMap<Term, u32> = FxMap::default();
        let mut program = Program {
            instrs: Vec::new(),
            inputs: Vec::new(),
            checks: Vec::new(),
            tables: Vec::new(),
            signatures: Vec::new(),
        };
        let mut table_ids: FxMap<u32, u32> = FxMap::default();
        let mut visits = 0usize;
        for &root in roots {
            // Post-order over the terms not compiled for an earlier root: roots often
            // share most of their graph.
            let mut stack = vec![(root, false)];
            while let Some((t, expanded)) = stack.pop() {
                visits += 1;
                fits_probe &= visits <= MAX_PROBE_INSTRS * 4;
                if bounded && !fits_probe {
                    return None;
                }
                if reg.contains_key(&t) {
                    continue;
                }
                if !expanded {
                    let args = terms.eval_args(t);
                    fits_probe &= stack.len().saturating_add(args.len()) < MAX_PROBE_INSTRS;
                    if bounded && !fits_probe {
                        return None;
                    }
                    stack.push((t, true));
                    stack.extend(args.iter().rev().filter(|a| !reg.contains_key(a)).map(|&a| (a, false)));
                    continue;
                }
                let emitted = match terms.kind(t) {
                    Kind::And | Kind::Or => terms.args(t).len() - 1,
                    _ => 1,
                };
                fits_probe &= emitted <= MAX_PROBE_INSTRS.saturating_sub(program.instrs.len());
                if bounded && !fits_probe {
                    return None;
                }
                let instr = program.instr(terms, t, &reg, &mut table_ids)?;
                reg.insert(t, program.instrs.len() as u32);
                program.instrs.push(instr);
            }
            program.checks.push((program.instrs.len(), reg[&root]));
        }
        Some((program, fits_probe))
    }

    fn instr(&mut self, terms: &Terms, t: Term, reg: &FxMap<Term, u32>, tables: &mut FxMap<u32, u32>) -> Option<Instr> {
        let out = terms.width(t);
        let args = terms.eval_args(t);
        let r = |i: usize| reg[&args[i]];
        let arg_width = args.first().map_or(out, |&a| terms.width(a));
        let mut instr = Instr { op: Op::Const(0), a: 0, b: 0, c: 0, width: out, out };
        let binary = |op: Op, instr: &mut Instr| {
            instr.op = op;
            instr.a = r(0);
            instr.b = r(1);
        };
        match terms.kind(t) {
            Kind::Bool(b) => instr.op = Op::Const(u64::from(b)),
            Kind::Const(_) => instr.op = Op::Const(terms.bv_value(t)?.low_u64()),
            Kind::Var(_) => {
                instr.op = Op::Input(self.inputs.len() as u32);
                self.inputs.push(t);
            }
            Kind::Not => {
                instr.op = Op::Not;
                instr.a = r(0);
            }
            Kind::And | Kind::Or => {
                // Fold n-ary into binary instructions; the last one is this term's register.
                let op = if terms.kind(t) == Kind::And { Op::And } else { Op::Or };
                let mut acc = r(0);
                for i in 1..args.len() - 1 {
                    self.instrs.push(Instr { op, a: acc, b: r(i), c: 0, width: 1, out: 1 });
                    acc = self.instrs.len() as u32 - 1;
                }
                instr.op = op;
                instr.a = acc;
                instr.b = r(args.len() - 1);
            }
            Kind::Xor => binary(Op::Xor, &mut instr),
            Kind::Ite => {
                instr.op = Op::Ite;
                instr.a = r(0);
                instr.b = r(1);
                instr.c = r(2);
            }
            Kind::Eq if terms.sort(args[0]).is_fp() => {
                let signature = self.signatures.len() as u32;
                self.signatures.push((Sort::Bool, vec![terms.sort(args[0]); 2]));
                binary(Op::FpEq { signature }, &mut instr);
            }
            Kind::Eq => binary(Op::Eq, &mut instr),
            Kind::BvNot | Kind::BvNeg => {
                instr.op = if terms.kind(t) == Kind::BvNot { Op::BvNot } else { Op::BvNeg };
                instr.a = r(0);
            }
            Kind::BvAnd => binary(Op::BvAnd, &mut instr),
            Kind::BvOr => binary(Op::BvOr, &mut instr),
            Kind::BvXor => binary(Op::BvXor, &mut instr),
            Kind::BvAdd => binary(Op::BvAdd, &mut instr),
            Kind::BvSub => binary(Op::BvSub, &mut instr),
            Kind::BvMul => binary(Op::BvMul, &mut instr),
            Kind::BvUdiv => binary(Op::BvUdiv, &mut instr),
            Kind::BvUrem => binary(Op::BvUrem, &mut instr),
            Kind::BvSdiv => binary(Op::BvSdiv, &mut instr),
            Kind::BvSrem => binary(Op::BvSrem, &mut instr),
            Kind::BvSmod => binary(Op::BvSmod, &mut instr),
            Kind::BvShl => binary(Op::BvShl, &mut instr),
            Kind::BvLshr => binary(Op::BvLshr, &mut instr),
            Kind::BvAshr => binary(Op::BvAshr, &mut instr),
            Kind::BvRol => binary(Op::BvRol, &mut instr),
            Kind::BvRor => binary(Op::BvRor, &mut instr),
            Kind::BvUlt => {
                binary(Op::BvUlt, &mut instr);
                instr.width = arg_width;
            }
            Kind::BvSlt => {
                binary(Op::BvSlt, &mut instr);
                instr.width = arg_width;
            }
            Kind::Extract { lo, .. } => {
                instr.op = Op::Extract { lo };
                instr.a = r(0);
            }
            Kind::Concat => {
                binary(Op::Concat { low_width: terms.width(args[1]) }, &mut instr);
            }
            Kind::SignExt(_) => {
                instr.op = Op::SignExt { from: arg_width };
                instr.a = r(0);
            }
            Kind::RomRead { rom, bytes, endian } => {
                let next = self.tables.len() as u32;
                let id = *tables.entry(rom.0).or_insert(next);
                if id == next {
                    self.tables.push(terms.rom(rom).clone());
                }
                instr.op = Op::RomRead { table: id, bytes, endian, addr_width: arg_width };
                instr.a = r(0);
            }
            Kind::Fp(op) if args.len() <= 3 => {
                let signature = self.signatures.len() as u32;
                self.signatures.push((terms.sort(t), args.iter().map(|&a| terms.sort(a)).collect()));
                instr.op = Op::Fp { op, signature };
                for (i, slot) in [&mut instr.a, &mut instr.b, &mut instr.c].into_iter().enumerate().take(args.len()) {
                    *slot = r(i);
                }
            }
            Kind::Select | Kind::Store | Kind::ConstArray | Kind::RomArray { .. } | Kind::Apply(_) | Kind::Fp(_) => {
                return None;
            }
        }
        Some(instr)
    }

    /// Runs the program on one input point. Returns whether every root holds;
    /// `regs` must have one slot per instruction.
    pub fn run(&self, inputs: &[u64], regs: &mut [u64]) -> bool {
        let mut next_check = 0;
        for (i, ins) in self.instrs.iter().enumerate() {
            regs[i] = self.step(ins, inputs, regs);
            while let Some(&(end, root)) = self.checks.get(next_check) {
                if end != i + 1 {
                    break;
                }
                if regs[root as usize] != 1 {
                    return false;
                }
                next_check += 1;
            }
        }
        true
    }

    #[inline]
    pub(crate) fn step(&self, ins: &Instr, inputs: &[u64], regs: &[u64]) -> u64 {
        let (a, b) = (regs.get(ins.a as usize).copied().unwrap_or(0), regs.get(ins.b as usize).copied().unwrap_or(0));
        let w = ins.width;
        let m = mask64(ins.out);
        let v = match ins.op {
            Op::Const(c) => c,
            Op::Input(slot) => inputs[slot as usize],
            Op::Not => a ^ 1,
            Op::And => a & b,
            Op::Or => a | b,
            Op::Xor => a ^ b,
            Op::Ite => {
                if a == 1 {
                    b
                } else {
                    regs[ins.c as usize]
                }
            }
            Op::Eq => u64::from(a == b),
            Op::BvNot => !a,
            Op::BvNeg => a.wrapping_neg(),
            Op::BvAnd => a & b,
            Op::BvOr => a | b,
            Op::BvXor => a ^ b,
            Op::BvAdd => a.wrapping_add(b),
            Op::BvSub => a.wrapping_sub(b),
            Op::BvMul => a.wrapping_mul(b),
            Op::BvUdiv => narrow::udiv(a, b, w),
            Op::BvUrem => narrow::urem(a, b),
            Op::BvSdiv => narrow::sdiv(a, b, w),
            Op::BvSrem => narrow::srem(a, b, w),
            Op::BvSmod => narrow::smod(a, b, w),
            Op::BvShl => narrow::shl(a, b, w),
            Op::BvLshr => narrow::lshr(a, b, w),
            Op::BvAshr => narrow::ashr(a, b, w),
            Op::BvRol => narrow::rotl(a, b, w),
            Op::BvRor => narrow::rotr(a, b, w),
            Op::BvUlt => u64::from(a < b),
            Op::BvSlt => u64::from(narrow::slt(a, b, w)),
            Op::Extract { lo } => a >> lo,
            Op::Concat { low_width } => (a << low_width) | b,
            Op::SignExt { from } => narrow::sext(a, from) as u64,
            Op::RomRead { table, bytes, endian, addr_width } => {
                self.tables[table as usize].read_u64(a, bytes, endian, addr_width)
            }
            Op::Fp { op, signature } => {
                let (sort, operands) = &self.signatures[signature as usize];
                let c = regs.get(ins.c as usize).copied().unwrap_or(0);
                let values: Vec<BvVal> =
                    operands.iter().zip([a, b, c]).map(|(s, v)| BvVal::from_u64(v, s.width())).collect();
                let refs: Vec<&BvVal> = values.iter().collect();
                crate::term::evaluate_fp(op, *sort, operands, &refs).low_u64()
            }
            Op::FpEq { signature } => {
                let Sort::Fp(f) = self.signatures[signature as usize].1[0] else {
                    unreachable!("an equality of floats")
                };
                let w = f.width();
                u64::from(crate::fp::soft::same(f, &BvVal::from_u64(a, w), &BvVal::from_u64(b, w)))
            }
        };
        v & m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuse_requires_the_ordered_roots_arena_and_probe_limits() {
        let mut cache = ProgramCache::default();
        let mut terms = Terms::new();
        let x = terms.declare_bool("same");
        let y = terms.declare_bool("same");
        let roots = [x, y, x];
        let first = cache.get(&terms, &roots, false).unwrap();
        assert_eq!(first.inputs, [x, y]);
        let code = first.instrs.as_ptr();
        drop(first);
        assert_eq!(cache.get(&terms, &roots, true).unwrap().instrs.as_ptr(), code);
        assert!(cache.lookup(&terms, &[x, y]).is_none());
        assert_eq!(cache.get(&terms, &[y, x, x], true).unwrap().inputs, [y, x]);

        let mut other = Terms::new();
        let a = other.declare_bool("same");
        let b = other.not(a);
        assert_eq!([b, a, a], [y, x, x]); // Same indices, different declarations and meaning.
        let p = cache.get(&other, &[b, a, a], true).unwrap();
        assert_eq!(p.num_inputs(), 1);
        assert!(!p.run(&[1], &mut [0; 2]));
        drop(p);
        let roots = vec![a; MAX_PROBE_INSTRS + 1];
        assert_eq!(cache.get(&other, &roots, false).unwrap().instrs.len(), 1);
        assert!(cache.get(&other, &roots, true).is_none(), "one instruction, too many roots");
    }
}

/// Outcome of an exhaustive search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WordSearch {
    /// Input values (by program input slot) satisfying every root.
    Found(Vec<u64>),
    /// No point of the domain satisfies the roots.
    Exhausted { points: u128 },
    /// The search stopped before covering the domain. This proves nothing.
    Interrupted { points: u128 },
}

/// A back end that searches a program's input domain exhaustively.
pub trait WordEvaluator {
    fn name(&self) -> &'static str;
    /// `domains[slot]` lists every value input `slot` may take. Poll `cancelled`
    /// between batches; a partial search must return [`WordSearch::Interrupted`].
    fn search(&mut self, program: &Program, domains: &[Vec<u64>], cancelled: &dyn Fn() -> bool) -> WordSearch;
}

/// Single-threaded reference evaluator.
#[derive(Default, Clone, Copy, Debug)]
pub struct CpuWordEvaluator;

impl WordEvaluator for CpuWordEvaluator {
    fn name(&self) -> &'static str {
        "cpu"
    }

    fn search(&mut self, program: &Program, domains: &[Vec<u64>], cancelled: &dyn Fn() -> bool) -> WordSearch {
        if domains.iter().any(Vec::is_empty) {
            return WordSearch::Exhausted { points: 0 };
        }
        let mut regs = vec![0u64; program.instrs.len()];
        let mut digits = vec![0usize; domains.len()];
        let mut inputs: Vec<u64> = domains.iter().map(|d| d[0]).collect();
        let mut points = 0u128;
        loop {
            if points.is_multiple_of(256) && cancelled() {
                return WordSearch::Interrupted { points };
            }
            points += 1;
            if program.run(&inputs, &mut regs) {
                return WordSearch::Found(inputs);
            }
            // Odometer increment, least significant input first.
            let mut k = 0;
            loop {
                if k == domains.len() {
                    return WordSearch::Exhausted { points };
                }
                digits[k] += 1;
                if digits[k] < domains[k].len() {
                    inputs[k] = domains[k][digits[k]];
                    break;
                }
                digits[k] = 0;
                inputs[k] = domains[k][0];
                k += 1;
            }
        }
    }
}
