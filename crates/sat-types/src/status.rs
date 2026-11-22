/// Outcome of a solver run.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    Sat,
    Unsat,
    /// Interrupted, limit reached, or otherwise undecided.
    Unknown,
}

impl Status {
    /// The word after `s ` in competition output.
    pub fn competition_name(self) -> &'static str {
        match self {
            Status::Sat => "SATISFIABLE",
            Status::Unsat => "UNSATISFIABLE",
            Status::Unknown => "UNKNOWN",
        }
    }

    /// Customary process exit status: 10 SAT, 20 UNSAT, 0 unknown.
    pub fn exit_code(self) -> i32 {
        match self {
            Status::Sat => 10,
            Status::Unsat => 20,
            Status::Unknown => 0,
        }
    }
}
