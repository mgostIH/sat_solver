//! Shared SAT vocabulary: variables, literals, CNF formulas, DIMACS I/O,
//! solver statuses and an independent model checker.
//!
//! Nothing here depends on a particular solver, so the model checker and the
//! DIMACS reader are a trusted base for validating any solver's output.

mod cnf;
pub mod dimacs;
mod lit;
mod model;
mod status;

pub use cnf::Cnf;
pub use lit::{Lit, Var};
pub use model::{Model, UnsatisfiedClause, check_model};
pub use status::Status;
