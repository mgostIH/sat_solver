use std::fmt;

/// Cumulative counters over all `solve` calls of a solver.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub solves: u64,
    pub decisions: u64,
    pub random_decisions: u64,
    /// Literals dequeued by unit propagation.
    pub propagations: u64,
    pub conflicts: u64,
    pub restarts: u64,
    pub reductions: u64,
    pub simplifications: u64,
    pub garbage_collections: u64,
    pub learnt_clauses: u64,
    pub learnt_units: u64,
    /// Learnt literals before and after minimisation.
    pub learnt_literals_raw: u64,
    pub learnt_literals: u64,
    pub deleted_learnts: u64,
    pub deleted_satisfied: u64,
}

impl fmt::Display for Stats {
    /// One `name value` pair per line, ready to be prefixed with `c ` by a CLI.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let minimised = if self.learnt_literals_raw == 0 {
            0.0
        } else {
            100.0 * (1.0 - self.learnt_literals as f64 / self.learnt_literals_raw as f64)
        };
        let rows: [(&str, String); 15] = [
            ("solves", self.solves.to_string()),
            ("decisions", self.decisions.to_string()),
            ("random_decisions", self.random_decisions.to_string()),
            ("propagations", self.propagations.to_string()),
            ("conflicts", self.conflicts.to_string()),
            ("restarts", self.restarts.to_string()),
            ("reductions", self.reductions.to_string()),
            ("simplifications", self.simplifications.to_string()),
            ("garbage_collections", self.garbage_collections.to_string()),
            ("learnt_clauses", self.learnt_clauses.to_string()),
            ("learnt_units", self.learnt_units.to_string()),
            ("learnt_literals", self.learnt_literals.to_string()),
            ("minimised_percent", format!("{minimised:.1}")),
            ("deleted_learnts", self.deleted_learnts.to_string()),
            ("deleted_satisfied", self.deleted_satisfied.to_string()),
        ];
        for (name, value) in rows {
            writeln!(f, "{name:<20} {value}")?;
        }
        Ok(())
    }
}
