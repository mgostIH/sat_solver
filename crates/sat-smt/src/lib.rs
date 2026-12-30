//! Word-level `QF_AUFBV` and `QF_FP` solving with first-class ROM tables, over the
//! `sat-cdcl` core.
//!
//! - [`Terms`]: hash-consed terms over Bool, bit-vectors (1 to 65,535 bits), arrays,
//!   IEEE-754 floating point and rounding modes, built through simplifying
//!   constructors (constant folding with SMT-LIB2 total semantics, algebraic
//!   identities, known bits and intervals, static read-over-write, ROM folding, an exact
//!   soft-float evaluator and a domain of special values: see [`fp`]).
//! - [`Solver`]: assertions, scopes and assumptions; exhaustive word-level search
//!   ([`WordEvaluator`]); a bounded propagation-based SAT probe; gate-level bit-blasting
//!   into `sat-cdcl` with lazy arrays, extensionality, uninterpreted functions and ROM
//!   tables; validated models.
//! - [`smtlib`]: an SMT-LIB2 front end for the same subset.
//!
//! Answers distinguish how UNSAT was established ([`UnsatCert`]) and never turn an
//! exhausted budget into an answer ([`Reason`]).

#![forbid(unsafe_code)]

pub mod address;
mod affine;
pub mod array;
mod blast;
mod bounds;
pub mod bv;
pub mod domain;
pub mod fp;
mod gf2;
pub mod gf2_linear;
mod gf2_packed;
pub mod linear_bridge;
pub mod mod_linear;
mod model;
mod obligation;
pub mod online;
pub mod proof;
mod prop;
mod rom;
pub mod smtlib;
mod solver;
mod term;
mod theory;
pub mod word_eval;

pub use address::{AddressRelation, AliasCache, AliasStats, CanonicalEqKey, CanonicalEqResult};
pub use array::{
    ForwardConfig, ForwardContext, RamDiffFallback, RamDiffOutcome, RamDiffStats, SolveForwardStats, VisibleDiffFormula,
};
pub use bv::{BvVal, MAX_WIDTH};
pub use domain::Domain;
pub use fp::{Format, FpOp, Rounded, RoundingMode};
pub use gf2_packed::{Gf2PackedDecline, Gf2PackedOptions};
pub use model::{ArrayModel, ArrayVal, EvalStats, Model, ModelEvaluator, Value};
pub use rom::{Endian, RomId, RomTable};
pub use sat_cdcl::Counters as CdclCounters;
pub use solver::{
    CertifiedCnf, CheckTelemetry, Config, LinearFallback, QueryOutcome, Reason, SolveResult, Solver, Stats, UnsatCert,
};
pub use term::{FunDecl, FunId, Kind, Sort, Term, Terms};
pub use theory::TheoryStats;
pub use word_eval::{CpuWordEvaluator, Program, WordEvaluator, WordSearch};
