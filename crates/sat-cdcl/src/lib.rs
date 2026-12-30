//! Baseline CDCL solver.
//!
//! Deliberately MiniSat/Glucose-shaped so that later experiments (data layout,
//! inprocessing, GPU helpers) have a small, well-understood reference point:
//! two watched literals with blocking literals and binary watches, first-UIP
//! learning with recursive minimisation, VSIDS with phase saving, Glucose or
//! Luby restarts, LBD-based learnt clause reduction, DRAT proof output and
//! IPASIR-style assumptions with failed-assumption cores.

mod clause_db;
mod config;
mod heap;
mod proof;
mod solver;
mod stats;
mod vmtf;
mod walk;

pub use config::{Config, CutSweep, ModePolicy, RestartPolicy, TargetPhases};
pub use proof::ProofFormat;
pub use solver::{LoadStop, Solver, theory};
pub use stats::{Counters, Stats};
