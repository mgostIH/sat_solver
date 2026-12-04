//! Word-level `QF_AUFBV` solving with first-class ROM tables, over the `sat-cdcl` core.
//!
//! - [`Terms`]: hash-consed terms over Bool, bit-vectors (1 to 65,535 bits) and arrays,
//!   built through simplifying constructors (constant folding with SMT-LIB2 total
//!   semantics, algebraic identities, known bits and intervals, static read-over-write,
//!   ROM folding).
//! - [`Solver`]: assertions, scopes and assumptions; an exhaustive word-level fast path
//!   ([`WordEvaluator`]); gate-level bit-blasting into `sat-cdcl` with lazy arrays,
//!   extensionality, uninterpreted functions and ROM tables; validated models.
//! - [`smtlib`]: an SMT-LIB2 front end for the same subset.
//!
//! Answers distinguish how UNSAT was established ([`UnsatCert`]) and never turn an
//! exhausted budget into an answer ([`Reason`]).

#![forbid(unsafe_code)]

mod blast;
pub mod bv;
pub mod domain;
mod model;
mod rom;
pub mod smtlib;
mod solver;
mod term;
mod theory;
pub mod word_eval;

pub use bv::{BvVal, MAX_WIDTH};
pub use domain::Domain;
pub use model::{ArrayModel, ArrayVal, Model, Value};
pub use rom::{Endian, RomId, RomTable};
pub use solver::{CertifiedCnf, Config, Reason, SolveResult, Solver, Stats, UnsatCert};
pub use term::{FunDecl, FunId, Kind, Sort, Term, Terms};
pub use theory::TheoryStats;
pub use word_eval::{CpuWordEvaluator, Program, WordEvaluator, WordSearch};
