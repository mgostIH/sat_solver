//! Testing infrastructure shared by solver crates: deterministic instance
//! generators, a brute-force oracle, an independent naive DRUP checker and
//! metamorphic transformations. Nothing here may depend on solver internals.

pub mod generate;
pub mod oracle;
mod rng;
pub mod rup;
pub mod transform;

pub use rng::Rng;
