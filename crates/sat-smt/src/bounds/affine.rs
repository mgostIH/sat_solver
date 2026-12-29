//! A demanded inequality, not a row system. Keep unit occurrences (so
//! `j+j` contributes two copies of `j`) and pair positives with negatives.
//! Every matching is an upper bound by addition of proved differences;
//! taking the cheapest one needs at most 2^8 small subproblems.

use super::graph::{Definition, Graph};

const ATOMS: usize = 8;

#[derive(Default)]
pub(super) struct Form {
    positive: [usize; ATOMS],
    negative: [usize; ATOMS],
    pos: usize,
    neg: usize,
    offset: i128,
}

impl Form {
    fn add_constant(&mut self, value: i128, negative: bool) -> Option<()> {
        self.offset = if negative { self.offset.checked_sub(value)? } else { self.offset.checked_add(value)? };
        Some(())
    }

    pub(super) fn difference(graph: &Graph<'_>, x: usize, y: usize) -> Option<Self> {
        let mut form = Self::default();
        let mut stack = vec![(x, false), (y, true)];
        while let Some((id, negative)) = stack.pop() {
            graph.meter.charge(1).then_some(())?;
            match graph.definitions[id] {
                Definition::Constant(c) => form.add_constant(c, negative)?,
                Definition::Arithmetic { x, y, subtract, offset } => {
                    form.add_constant(offset, negative)?;
                    stack.push((x, negative));
                    stack.push((y, negative ^ subtract));
                }
                Definition::Atom => {
                    // Check before insertion: the eighth occurrence fits.
                    (form.pos + form.neg < ATOMS).then_some(())?;
                    if negative {
                        form.negative[form.neg] = id;
                        form.neg += 1;
                    } else {
                        form.positive[form.pos] = id;
                        form.pos += 1;
                    }
                }
            }
        }
        Some(form)
    }

    pub(super) fn upper(&self, graph: &Graph<'_>) -> Option<i128> {
        // Missing terms on either side are the zero vertex, so unmatched
        // summands use their absolute interval. A mask records which right
        // occurrences have already paid for the first popcount(mask) lefts.
        let n = self.pos.max(self.neg);
        let full = (1usize << n) - 1;
        let mut cost = [i128::MAX; 1 << ATOMS];
        cost[0] = self.offset;
        for mask in 0..full {
            let x = self.positive[mask.count_ones() as usize];
            let mut available = full ^ mask;
            while available != 0 {
                let j = available.trailing_zeros() as usize;
                available &= available - 1;
                let next = mask | (1 << j);
                let bound = graph.bound(x, self.negative[j])?;
                cost[next] = cost[next].min(cost[mask].checked_add(bound)?);
            }
        }
        Some(cost[full])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_is_not_a_comparison_proof() {
        let mut form = Form { offset: i128::MAX, ..Form::default() };
        assert_eq!(form.add_constant(1, false), None);
        form.offset = i128::MIN;
        assert_eq!(form.add_constant(1, true), None);
    }
}
