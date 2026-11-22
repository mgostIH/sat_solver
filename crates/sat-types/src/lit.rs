use std::fmt;
use std::ops::Not;

/// A propositional variable with a 0-based index.
///
/// DIMACS variable `v` (1-based) is `Var::from_index(v - 1)`. The largest
/// index is `Var::MAX_INDEX`, matching the DIMACS limit of `i32::MAX` variables.
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(transparent)]
pub struct Var(u32);

impl Var {
    /// Largest representable 0-based index (DIMACS variable `i32::MAX`).
    pub const MAX_INDEX: u32 = i32::MAX as u32 - 1;

    #[inline]
    pub fn from_index(index: u32) -> Var {
        debug_assert!(index <= Self::MAX_INDEX);
        Var(index)
    }

    /// Converts a positive DIMACS variable number; returns `None` for values ≤ 0.
    #[inline]
    pub fn from_dimacs(number: i32) -> Option<Var> {
        (number > 0).then(|| Var(number as u32 - 1))
    }

    #[inline]
    pub fn index(self) -> usize {
        self.0 as usize
    }

    #[inline]
    pub fn to_dimacs(self) -> i32 {
        (self.0 + 1) as i32
    }

    #[inline]
    pub fn positive(self) -> Lit {
        Lit(self.0 << 1)
    }

    #[inline]
    pub fn negative(self) -> Lit {
        Lit((self.0 << 1) | 1)
    }

    /// The literal of this variable that is true when the variable has `value`.
    #[inline]
    pub fn lit(self, value: bool) -> Lit {
        Lit((self.0 << 1) | (!value) as u32)
    }
}

impl fmt::Debug for Var {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "x{}", self.to_dimacs())
    }
}

impl fmt::Display for Var {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_dimacs())
    }
}

/// A literal encoded as `2 * var_index + negated`.
///
/// The code is dense, so `lit.code()` indexes per-literal arrays (watch lists,
/// literal values) directly, and `!lit` flips the lowest bit.
///
/// Layout contract: `Lit` is `#[repr(transparent)]` over its `u32` code, and
/// solver arenas rely on reinterpreting `[u32]` as `[Lit]`. Keep it that way.
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(transparent)]
pub struct Lit(u32);

impl Lit {
    /// Converts a nonzero DIMACS literal; returns `None` for 0 and `i32::MIN`.
    #[inline]
    pub fn from_dimacs(number: i32) -> Option<Lit> {
        if number == 0 || number == i32::MIN {
            return None;
        }
        let var = Var(number.unsigned_abs() - 1);
        Some(if number > 0 { var.positive() } else { var.negative() })
    }

    #[inline]
    pub fn from_code(code: u32) -> Lit {
        Lit(code)
    }

    #[inline]
    pub fn code(self) -> usize {
        self.0 as usize
    }

    #[inline]
    pub fn var(self) -> Var {
        Var(self.0 >> 1)
    }

    #[inline]
    pub fn is_negative(self) -> bool {
        self.0 & 1 == 1
    }

    #[inline]
    pub fn is_positive(self) -> bool {
        self.0 & 1 == 0
    }

    #[inline]
    pub fn to_dimacs(self) -> i32 {
        let v = self.var().to_dimacs();
        if self.is_negative() { -v } else { v }
    }
}

impl Not for Lit {
    type Output = Lit;

    #[inline]
    fn not(self) -> Lit {
        Lit(self.0 ^ 1)
    }
}

impl fmt::Debug for Lit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_dimacs())
    }
}

impl fmt::Display for Lit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_dimacs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimacs_round_trip_and_negation() {
        for n in [1, -1, 2, -2, 17, -17, i32::MAX, -i32::MAX] {
            let lit = Lit::from_dimacs(n).unwrap();
            assert_eq!(lit.to_dimacs(), n);
            assert_eq!((!lit).to_dimacs(), -n);
            assert_eq!(lit.var(), (!lit).var());
            assert_eq!(lit.var().lit(n > 0), lit);
        }
        assert_eq!(Lit::from_dimacs(0), None);
        assert_eq!(Lit::from_dimacs(i32::MIN), None);
        assert_eq!(Var::from_dimacs(0), None);
    }
}
