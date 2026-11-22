use crate::cnf::Cnf;
use crate::lit::{Lit, Var};
use std::fmt;

/// A (possibly partial) assignment indexed by variable.
///
/// Models parsed from external solvers may omit variables; an omitted variable
/// makes no literal true, so checking never silently completes a model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Model {
    values: Vec<Option<bool>>,
}

impl Model {
    pub fn new(num_vars: u32) -> Model {
        Model { values: vec![None; num_vars as usize] }
    }

    /// A total assignment from per-variable values.
    pub fn from_values(values: impl IntoIterator<Item = bool>) -> Model {
        Model { values: values.into_iter().map(Some).collect() }
    }

    pub fn num_vars(&self) -> u32 {
        self.values.len() as u32
    }

    pub fn var_value(&self, var: Var) -> Option<bool> {
        self.values.get(var.index()).copied().flatten()
    }

    pub fn lit_value(&self, lit: Lit) -> Option<bool> {
        self.var_value(lit.var()).map(|v| v != lit.is_negative())
    }

    /// Sets `lit` true. Returns `false` if its variable already had the opposite value.
    pub fn assign(&mut self, lit: Lit) -> bool {
        let index = lit.var().index();
        if index >= self.values.len() {
            self.values.resize(index + 1, None);
        }
        let value = lit.is_positive();
        match self.values[index] {
            Some(old) if old != value => false,
            _ => {
                self.values[index] = Some(value);
                true
            }
        }
    }

    /// The model as DIMACS literals for every variable in `1..=num_vars`; unassigned variables are omitted.
    pub fn dimacs_lits(&self, num_vars: u32) -> impl Iterator<Item = i32> + '_ {
        (0..num_vars).filter_map(move |i| {
            let var = Var::from_index(i);
            self.var_value(var).map(|value| var.lit(value).to_dimacs())
        })
    }
}

/// The first clause a model fails to satisfy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsatisfiedClause {
    pub index: usize,
    pub clause: Vec<Lit>,
}

impl fmt::Display for UnsatisfiedClause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "clause {} not satisfied:", self.index)?;
        for lit in &self.clause {
            write!(f, " {lit}")?;
        }
        Ok(())
    }
}

impl std::error::Error for UnsatisfiedClause {}

/// Checks that every clause of `cnf` has a literal that `model` makes true.
///
/// This is intentionally independent of any solver data structure.
pub fn check_model(cnf: &Cnf, model: &Model) -> Result<(), UnsatisfiedClause> {
    for (index, clause) in cnf.clauses().enumerate() {
        if !clause.iter().any(|&lit| model.lit_value(lit) == Some(true)) {
            return Err(UnsatisfiedClause { index, clause: clause.to_vec() });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_models_do_not_satisfy_by_omission() {
        let mut cnf = Cnf::new();
        cnf.add_dimacs_clause(&[1, 2]);
        cnf.add_dimacs_clause(&[-1]);
        let mut model = Model::new(2);
        assert!(model.assign(Lit::from_dimacs(-1).unwrap()));
        assert_eq!(check_model(&cnf, &model).unwrap_err().index, 0);
        assert!(model.assign(Lit::from_dimacs(2).unwrap()));
        assert!(check_model(&cnf, &model).is_ok());
        assert!(!model.assign(Lit::from_dimacs(1).unwrap()));
    }

    #[test]
    fn empty_clause_is_never_satisfied() {
        let mut cnf = Cnf::new();
        cnf.add_clause(&[]);
        assert!(check_model(&cnf, &Model::new(0)).is_err());
    }
}
