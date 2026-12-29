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
        let mut eq_seen = [0u64; 4];
        let mut eq_steps = 0usize;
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
                    if eq_steps < 4
                        && id < 256
                        && (eq_seen[id / 64] & (1u64 << (id % 64))) == 0
                        && let Some(rep) = graph.eq_arithmetic_rep(id, &eq_seen)
                    {
                        eq_seen[id / 64] |= 1u64 << (id % 64);
                        eq_seen[rep / 64] |= 1u64 << (rep % 64);
                        eq_steps += 1;
                        stack.push((rep, negative));
                        continue;
                    }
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

    fn cancel(&mut self) {
        let mut i = 0;
        while i < self.pos {
            let id = self.positive[i];
            if let Some(j) = self.negative[..self.neg].iter().position(|&neg| neg == id) {
                self.pos -= 1;
                self.positive[i] = self.positive[self.pos];
                self.positive[self.pos] = 0;
                self.neg -= 1;
                self.negative[j] = self.negative[self.neg];
                self.negative[self.neg] = 0;
            } else {
                i += 1;
            }
        }
    }

    fn clone_form(&self) -> Self {
        Self {
            positive: self.positive,
            negative: self.negative,
            pos: self.pos,
            neg: self.neg,
            offset: self.offset,
        }
    }

    fn push_pos(&mut self, id: usize) -> Option<()> {
        (self.pos + self.neg < ATOMS).then_some(())?;
        self.positive[self.pos] = id;
        self.pos += 1;
        Some(())
    }

    fn push_neg(&mut self, id: usize) -> Option<()> {
        (self.pos + self.neg < ATOMS).then_some(())?;
        self.negative[self.neg] = id;
        self.neg += 1;
        Some(())
    }

    fn remove_pos(&mut self, idx: usize) {
        self.pos -= 1;
        self.positive[idx] = self.positive[self.pos];
        self.positive[self.pos] = 0;
    }

    fn remove_neg(&mut self, idx: usize) {
        self.neg -= 1;
        self.negative[idx] = self.negative[self.neg];
        self.negative[self.neg] = 0;
    }

    /// Soundly rewrite `self` into an upper-bounding form by applying exact
    /// `extra_le` constraints (`a + len <= b`), `Sum`-derived tightening
    /// (`a - b <= -y + (bound(a, x) + bound(z, b) - offset)`), and one-step
    /// `Sum` expansion of an atom `z = x + y + offset`. Only pure checked
    /// `i128` additions/subtractions are ever performed.
    pub(super) fn proves_at_most(&self, graph: &Graph<'_>, limit: i128) -> Option<bool> {
        let mut base = self.clone_form();
        base.cancel();
        let check_with_le = |f: &Self| -> Option<bool> {
            let mut cur = f.clone_form();
            cur.cancel();
            if cur.upper(graph)? <= limit {
                return Some(true);
            }
            // Apply explicit `a + len - b <= 0` arm constraints: replace `+a - b` with `-len`.
            let mut changed = true;
            let mut rounds = 0;
            while changed && rounds < 2 {
                changed = false;
                rounds += 1;
                for &(a, len, b) in graph.extra_le() {
                    graph.meter.charge(1).then_some(())?;
                    if let (Some(pi), Some(ni)) = (
                        cur.positive[..cur.pos].iter().position(|&id| id == a),
                        cur.negative[..cur.neg].iter().position(|&id| id == b),
                    ) {
                        cur.remove_pos(pi);
                        cur.remove_neg(ni);
                        cur.push_neg(len)?;
                        cur.cancel();
                        changed = true;
                        if cur.upper(graph)? <= limit {
                            return Some(true);
                        }
                    }
                }
            }
            // Apply one `Sum`-derived tightening: `z = x + y + c`, `a - x <= 0`, `z - b <= 0`
            // implies `a - b <= -y - c`.
            for sum in graph.resolved_sums() {
                graph.meter.charge(1).then_some(())?;
                for (p, q) in [(sum.x, sum.y), (sum.y, sum.x)] {
                    for pi in 0..cur.pos {
                        let a = cur.positive[pi];
                        if graph.bound(a, p).is_some_and(|d| d <= 0) {
                            let da = graph.bound(a, p)?;
                            for ni in 0..cur.neg {
                                let b = cur.negative[ni];
                                if graph.bound(sum.z, b).is_some_and(|d| d <= 0) {
                                    let dz = graph.bound(sum.z, b)?;
                                    let mut next = cur.clone_form();
                                    next.remove_pos(pi);
                                    next.remove_neg(ni);
                                    if next.push_neg(q).is_some()
                                        && let Some(off) = next
                                            .offset
                                            .checked_add(da)
                                            .and_then(|v| v.checked_add(dz))
                                            .and_then(|v| v.checked_sub(sum.offset))
                                    {
                                        next.offset = off;
                                        next.cancel();
                                        if next.upper(graph)? <= limit {
                                            return Some(true);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Some(false)
        };
        if check_with_le(&base)? {
            return Some(true);
        }
        // Expand one atom `z` via an exact resolved `Sum { z, x, y, offset }`
        // (covers `BvSub`-defined atoms such as `j = (j - src) + src`).
        for sum in graph.resolved_sums() {
            graph.meter.charge(1).then_some(())?;
            if let Some(pi) = base.positive[..base.pos].iter().position(|&id| id == sum.z) {
                let mut next = base.clone_form();
                next.remove_pos(pi);
                if next.push_pos(sum.x).is_some()
                    && next.push_pos(sum.y).is_some()
                    && let Some(off) = next.offset.checked_add(sum.offset)
                {
                    next.offset = off;
                    if check_with_le(&next)? {
                        return Some(true);
                    }
                }
            }
            if let Some(ni) = base.negative[..base.neg].iter().position(|&id| id == sum.z) {
                let mut next = base.clone_form();
                next.remove_neg(ni);
                if next.push_neg(sum.x).is_some()
                    && next.push_neg(sum.y).is_some()
                    && let Some(off) = next.offset.checked_sub(sum.offset)
                {
                    next.offset = off;
                    if check_with_le(&next)? {
                        return Some(true);
                    }
                }
            }
        }
        Some(false)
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
