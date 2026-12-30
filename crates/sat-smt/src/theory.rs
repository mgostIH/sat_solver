//! Lazy theory refinement: arrays (read-over-write, functional consistency,
//! extensionality), uninterpreted functions (Ackermann) and ROM tables.
//!
//! Every lemma is a valid formula of the theory, independent of the assertions, so it
//! is added as a permanent clause and stays sound across checks, scopes and
//! assumptions. A lemma is produced only when the current propositional model violates
//! it (or, for extensionality, when an equality is assumed true), and each lemma term
//! is added at most once, so refinement terminates on every finite index set.

use crate::blast::{Blaster, GateLimit, Sink};
use crate::bv::{BvVal, mask64};
use crate::solver::Reason;
use crate::term::{FxMap, Kind, Sort, Term, Terms};
use sat_types::Lit;
use std::collections::{BTreeMap, BTreeSet};

/// Most indices an array equality instantiates for the ROM tables under it.
const ROM_EXTENSIONALITY_LIMIT: u64 = 1 << 16;

/// Sorts inclusive spans and joins overlapping or adjacent ones.
fn merge_spans(mut spans: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    spans.sort_unstable();
    let mut out: Vec<(u64, u64)> = Vec::with_capacity(spans.len());
    for (lo, hi) in spans {
        match out.last_mut() {
            Some(last) if lo <= last.1.saturating_add(1) => last.1 = last.1.max(hi),
            _ => out.push((lo, hi)),
        }
    }
    out
}

/// Number of indices in disjoint inclusive spans.
fn span_len(spans: &[(u64, u64)]) -> u64 {
    spans.iter().fold(0u64, |n, &(lo, hi)| n.saturating_add(hi - lo).saturating_add(1))
}

/// A Boolean or interned constant: two distinct ones are distinct values.
fn is_constant(terms: &Terms, t: Term) -> bool {
    matches!(terms.kind(t), Kind::Bool(_) | Kind::Const(_))
}

/// Applications by their constant at one position, and those symbolic there.
type Split = (FxMap<Term, Vec<Term>>, Vec<Term>);

/// The applications in `set` with a constant at position `k`, by that constant, and
/// those with a symbolic argument there.
fn split(terms: &Terms, set: &[Term], k: usize) -> Split {
    let (mut groups, mut open) = (FxMap::<Term, Vec<Term>>::default(), Vec::new());
    for &app in set {
        let arg = terms.arg(app, k);
        if is_constant(terms, arg) { groups.entry(arg).or_default().push(app) } else { open.push(app) }
    }
    (groups, open)
}

/// Whether `a` and `b` have no position among `positions` where both arguments are
/// distinct constants. Each position inspected takes one unit from `budget`.
fn agree(terms: &Terms, a: Term, b: Term, positions: &[usize], budget: &mut u64) -> Result<bool, GateLimit> {
    let mut inspected = 0;
    let all = positions.iter().all(|&k| {
        inspected += 1;
        let (p, q) = (terms.arg(a, k), terms.arg(b, k));
        p == q || !is_constant(terms, p) || !is_constant(terms, q)
    });
    charge(budget, inspected)?;
    Ok(all)
}

/// Takes `n` units of work from `budget`.
fn charge(budget: &mut u64, n: usize) -> Result<(), GateLimit> {
    *budget = budget.checked_sub(n as u64).ok_or(GateLimit::Lifetime)?;
    Ok(())
}

/// Least work the certified Ackermann join may spend per run; the allowance is the gate
/// limit when that is larger.
const PAIR_WORK_FLOOR: u64 = 1 << 24;

/// Appends to `out` every pair of `apps` (applications of one function) with no position
/// where both arguments are distinct constants. Each set is split at the remaining
/// position where it has the fewest symbolic arguments: pairs within a constant group or
/// within the symbolic part continue with the other positions, and each constant-group
/// member looks up its partners in the symbolic part through an index of the remaining
/// positions, starting from its most selective one.
///
/// Some inputs still make the lookups scan many candidates that are then rejected:
/// deciding whether any pair is compatible is orthogonal-vectors-hard. So each argument
/// inspected takes one unit from `budget`, each emitted pair takes one per argument and
/// per bit its lemma compares (arguments and results), and running out is a
/// [`GateLimit`].
fn compatible_pairs(
    terms: &Terms,
    apps: &[Term],
    out: &mut Vec<(Term, Term)>,
    budget: &mut u64,
) -> Result<(), GateLimit> {
    let arity = terms.args(apps[0]).len();
    let bits = |t: Term| terms.width(t) as usize + 1;
    let pair_cost = bits(apps[0]) + terms.args(apps[0]).iter().map(|&a| bits(a)).sum::<usize>();
    let mut work = vec![(apps.to_vec(), (0..arity).collect::<Vec<usize>>())];
    while let Some((set, mut rest)) = work.pop() {
        if set.len() < 2 {
            continue;
        }
        charge(budget, set.len() * (rest.len() + 1))?;
        let symbolic_at = |k: usize| set.iter().filter(|&&a| !is_constant(terms, terms.arg(a, k))).count();
        let Some(at) = (0..rest.len()).min_by_key(|&i| symbolic_at(rest[i])) else {
            charge(budget, (set.len() * (set.len() - 1) / 2).saturating_mul(pair_cost))?;
            for (x, &a) in set.iter().enumerate() {
                out.extend(set[x + 1..].iter().map(|&b| (a, b)));
            }
            continue;
        };
        let k = rest.swap_remove(at);
        let (groups, open) = split(terms, &set, k);
        if !open.is_empty() && !groups.is_empty() {
            // Per remaining position: the symbolic part's members by constant, and those
            // symbolic there.
            charge(budget, open.len() * rest.len())?;
            let index: Vec<Split> = rest.iter().map(|&k| split(terms, &open, k)).collect();
            for &b in groups.values().flatten() {
                charge(budget, rest.len())?;
                let mut best: Option<(&[Term], &[Term])> = None;
                for (&k, (constants, symbolic)) in rest.iter().zip(&index) {
                    let arg = terms.arg(b, k);
                    if !is_constant(terms, arg) {
                        continue;
                    }
                    let same = constants.get(&arg).map_or(&[][..], Vec::as_slice);
                    if best.is_none_or(|(s, w)| same.len() + symbolic.len() < s.len() + w.len()) {
                        best = Some((same, symbolic));
                    }
                }
                match best {
                    None => {
                        charge(budget, open.len().saturating_mul(pair_cost))?;
                        out.extend(open.iter().map(|&a| (a, b)));
                    }
                    Some((same, symbolic)) => {
                        for &a in same.iter().chain(symbolic) {
                            if agree(terms, a, b, &rest, budget)? {
                                charge(budget, pair_cost)?;
                                out.push((a, b));
                            }
                        }
                    }
                }
            }
        }
        work.extend(groups.into_values().map(|group| (group, rest.clone())));
        work.push((open, rest));
    }
    Ok(())
}

/// Inclusive index spans (within `index`-bit indices) of the ROM tables an array
/// term reads through stores, `ite`s and overlays: the indices where it need not
/// equal its uniform background.
fn rom_spans(terms: &Terms, array: Term, index: u32, out: &mut Vec<(u64, u64)>) {
    let top = mask64(index);
    let mut seen = BTreeSet::new();
    let mut stack = vec![array];
    while let Some(t) = stack.pop() {
        if !seen.insert(t) {
            continue;
        }
        match terms.kind(t) {
            Kind::Store => stack.push(terms.arg(t, 0)),
            Kind::Ite => stack.extend([terms.arg(t, 1), terms.arg(t, 2)]),
            Kind::RomArray { values, free } => {
                for rom in std::iter::once(values).chain(free) {
                    let table = terms.rom(rom);
                    if table.is_empty() || table.base > top {
                        continue;
                    }
                    let last = table.base.saturating_add(table.len() as u64 - 1).min(top);
                    out.push((table.base, last));
                }
                stack.extend(terms.args(t).iter().copied());
            }
            _ => {}
        }
    }
}

/// Values of the current propositional model.
pub(crate) trait Assignment {
    fn lit_value(&self, l: Lit) -> bool;
}

impl Assignment for sat_cdcl::Solver {
    fn lit_value(&self, l: Lit) -> bool {
        self.model_value(l).unwrap_or(false)
    }
}

impl Assignment for [bool] {
    fn lit_value(&self, l: Lit) -> bool {
        self[l.var().index()] != l.is_negative()
    }
}

pub(crate) fn word_value<S: Sink>(blaster: &Blaster<S>, assignment: &(impl Assignment + ?Sized), t: Term) -> BvVal {
    let bits = blaster.bits(t);
    let mut limbs = vec![0u64; bits.len().div_ceil(64)];
    for (i, &l) in bits.iter().enumerate() {
        if assignment.lit_value(l) {
            limbs[i / 64] |= 1 << (i % 64);
        }
    }
    BvVal::from_limbs(bits.len() as u32, &limbs)
}

#[derive(Default, Clone, Copy, Debug)]
pub struct TheoryStats {
    pub row_lemmas: u64,
    pub congruence_lemmas: u64,
    pub extensionality_lemmas: u64,
    pub ackermann_lemmas: u64,
    pub rom_lemmas: u64,
    pub rom_grouped: u64,
}

impl TheoryStats {
    pub(crate) fn saturating_add(self, other: Self) -> Self {
        Self {
            row_lemmas: self.row_lemmas.saturating_add(other.row_lemmas),
            congruence_lemmas: self.congruence_lemmas.saturating_add(other.congruence_lemmas),
            extensionality_lemmas: self.extensionality_lemmas.saturating_add(other.extensionality_lemmas),
            ackermann_lemmas: self.ackermann_lemmas.saturating_add(other.ackermann_lemmas),
            rom_lemmas: self.rom_lemmas.saturating_add(other.rom_lemmas),
            rom_grouped: self.rom_grouped.saturating_add(other.rom_grouped),
        }
    }
}

#[derive(Default)]
pub(crate) struct Theory {
    asserted: FxMap<Term, ()>,
    skolems: FxMap<Term, Term>,
    rom_refinements: FxMap<Term, u32>,
    rom_grouped: FxMap<Term, ()>,
    /// The generic index of each index width (see `equalities`).
    generic: FxMap<u32, Term>,
    /// The ROM spans each generic index has been asserted to avoid: sorted, disjoint.
    generic_spans: FxMap<u32, Vec<(u64, u64)>>,
    /// ROM reads at symbolic indices of array equalities: grouped by value on their
    /// first refinement, over up to `ROM_EXTENSIONALITY_LIMIT` addresses, since a table
    /// with short runs would otherwise take one refinement per address.
    eager_groups: FxMap<Term, ()>,
    /// Set when no complete instantiation exists; the check must answer `Unknown`.
    pub incomplete: Option<String>,
    /// The function applications each Ackermann lemma of the last `check` relates, and
    /// how many of its lemmas were of other kinds: a refinement is charged to the
    /// current check unless every lemma only relates applications outside it.
    pub ackermann_pairs: Vec<(Term, Term)>,
    pub other_lemmas: usize,
    pub stats: TheoryStats,
    /// Generic-index exclusion lemmas pushed for `CheckTelemetry::refinements_array`
    /// without altering `TheoryStats`.
    pub extensionality_exclusions: u64,
    pub rom_group_after: u32,
    pub rom_group_domain: u64,
    /// How many of the blaster's applications the last certified Ackermann join paired:
    /// a saturation pass that blasted no new application has no new pair to find.
    paired_applies: usize,
}

/// Peels one `Ite` layer over arrays using non-expanding branch reads so deep guarded
/// chains never trigger recursive `Terms::select` traversal.
fn select_ite_step(terms: &mut Terms, array: Term, index: Term) -> Term {
    debug_assert_eq!(terms.kind(array), Kind::Ite);
    let (c, t, e) = (terms.arg(array, 0), terms.arg(array, 1), terms.arg(array, 2));
    let rt = terms.select_unexpanded(t, index);
    let re = terms.select_unexpanded(e, index);
    terms.ite(c, rt, re)
}

/// One instantiated lemma: the Boolean term to assert.
pub(crate) type Lemma = Term;

impl Theory {
    pub fn new(rom_group_after: u32, rom_group_domain: u64) -> Theory {
        Theory { rom_group_after, rom_group_domain, ..Theory::default() }
    }

    fn push(&mut self, out: &mut Vec<Lemma>, lemma: Term, terms: &Terms) -> bool {
        if terms.bool_value(lemma) == Some(true) || self.asserted.contains_key(&lemma) {
            return false;
        }
        self.asserted.insert(lemma, ());
        out.push(lemma);
        true
    }

    /// The same witness semantics for eager and demand-driven instantiation.
    pub fn witness(&mut self, terms: &mut Terms, e: Term, k: Term) -> Term {
        self.skolems.insert(e, k);
        let (a, b) = (terms.arg(e, 0), terms.arg(e, 1));
        let (ra, rb) = (terms.select_unexpanded(a, k), terms.select_unexpanded(b, k));
        terms.eq(ra, rb)
    }

    /// The online session owns the deferred pairs, all others stay eager.
    pub fn eager<S: Sink>(
        &mut self,
        terms: &mut Terms,
        blaster: &Blaster<S>,
        deferred: impl Fn(Term) -> bool,
    ) -> Vec<Lemma> {
        let mut out = Vec::new();
        for &e in &blaster.array_eqs {
            // Past the term limit the check stops; the rest wait for a later check.
            if terms.over_limit() {
                break;
            }
            if self.skolems.contains_key(&e) || deferred(e) {
                continue;
            }
            let Sort::Array { index, .. } = terms.sort(terms.arg(e, 0)) else { continue };
            let k = terms.auxiliary(Sort::BitVec(index));
            let same = self.witness(terms, e, k);
            let differ = terms.not(same);
            let lemma = terms.or2(e, differ);
            self.stats.extensionality_lemmas += u64::from(self.push(&mut out, lemma, terms));
        }
        out
    }

    /// Lemmas the current model violates (empty: the model is theory-consistent).
    pub fn check<S: Sink>(
        &mut self,
        terms: &mut Terms,
        blaster: &Blaster<S>,
        assignment: &(impl Assignment + ?Sized),
    ) -> Vec<Lemma> {
        let mut out = Vec::new();
        self.ackermann_pairs.clear();
        let val = |t: Term| word_value(blaster, assignment, t);
        self.read_over_write(terms, blaster, assignment, &mut out);
        // Past the term limit the check stops (it then answers nothing).
        if terms.over_limit() {
            return out;
        }
        self.congruence(terms, blaster, assignment, &mut out);
        self.extensionality(terms, blaster, assignment, &mut out);
        if terms.over_limit() {
            return out;
        }
        let before = out.len();
        self.ackermann(terms, blaster, &val, &mut out);
        let ackermann = out.len() - before;
        self.rom(terms, blaster, &val, &mut out);
        self.other_lemmas = out.len() - ackermann;
        out
    }

    fn read_over_write<S: Sink>(
        &mut self,
        terms: &mut Terms,
        blaster: &Blaster<S>,
        assignment: &(impl Assignment + ?Sized),
        out: &mut Vec<Lemma>,
    ) {
        let val = |t: Term| word_value(blaster, assignment, t);
        for &s in &blaster.selects {
            let (array, i) = (terms.arg(s, 0), terms.arg(s, 1));
            if !matches!(terms.kind(array), Kind::Store | Kind::Ite | Kind::RomArray { .. } | Kind::ConstArray) {
                continue;
            }
            let iv = val(i);
            let sv = val(s);
            let mut premises = Vec::new();
            let mut cur = array;
            let (target, consistent) = loop {
                // A long run of misses yields one implication to an opaque
                // suffix read. Its own ROW obligation remains in the registry.
                if premises.len() == 128 {
                    let suffix = terms.select_unexpanded(cur, i);
                    if terms.over_limit() {
                        return;
                    }
                    break (suffix, blaster.is_blasted(suffix) && val(suffix) == sv);
                }
                match terms.kind(cur) {
                    Kind::Store => {
                        let (base, j, v) = (terms.arg(cur, 0), terms.arg(cur, 1), terms.arg(cur, 2));
                        if val(j) == iv {
                            premises.push(terms.eq(i, j));
                            break (v, val(v) == sv);
                        }
                        let e = terms.eq(i, j);
                        premises.push(terms.not(e));
                        cur = base;
                    }
                    Kind::Ite => {
                        // Peel one Ite layer at a time with unexpanded child reads so deep
                        // guarded chains stay iterative across refinement rounds.
                        let read = select_ite_step(terms, cur, i);
                        let consistent = blaster.is_blasted(read) && val(read) == sv;
                        break (read, consistent);
                    }
                    _ => {
                        // A declared, constant or ROM-backed array: its read at `i`.
                        let read = terms.select_unexpanded(cur, i);
                        if terms.over_limit() {
                            return;
                        }
                        let consistent = blaster.is_blasted(read) && val(read) == sv;
                        break (read, consistent);
                    }
                }
            };
            if consistent {
                continue;
            }
            let premise = terms.and(&premises);
            let conclusion = terms.eq(s, target);
            let lemma = terms.implies(premise, conclusion);
            self.stats.row_lemmas += u64::from(self.push(out, lemma, terms));
        }
    }

    fn congruence<S: Sink>(
        &mut self,
        terms: &mut Terms,
        blaster: &Blaster<S>,
        assignment: &(impl Assignment + ?Sized),
        out: &mut Vec<Lemma>,
    ) {
        let val = |t: Term| word_value(blaster, assignment, t);
        let mut seen: BTreeMap<(Term, BvVal), Term> = BTreeMap::new();
        for &s in &blaster.selects {
            let (base, i) = (terms.arg(s, 0), terms.arg(s, 1));
            if !terms.is_var(base) {
                continue;
            }
            match seen.get(&(base, val(i))) {
                None => {
                    seen.insert((base, val(i)), s);
                }
                Some(&other) => {
                    if val(other) != val(s) {
                        let j = terms.arg(other, 1);
                        let same_index = terms.eq(i, j);
                        let same_value = terms.eq(s, other);
                        let lemma = terms.implies(same_index, same_value);
                        self.stats.congruence_lemmas += u64::from(self.push(out, lemma, terms));
                    }
                }
            }
        }
    }

    fn extensionality<S: Sink>(
        &mut self,
        terms: &mut Terms,
        blaster: &Blaster<S>,
        assignment: &(impl Assignment + ?Sized),
        out: &mut Vec<Lemma>,
    ) {
        let true_eqs: Vec<Term> =
            blaster.array_eqs.iter().copied().filter(|&e| assignment.lit_value(blaster.lit(e))).collect();
        self.equalities(terms, blaster, &true_eqs, out);
    }

    /// Instantiates `e -> a[i] = b[i]` for each equality `e` at enough indices that a
    /// model satisfying the lemmas makes the arrays equal everywhere:
    /// - index sorts of at most 8 bits: every constant index;
    /// - wider sorts: every index term of the problem, every index a ROM table under
    ///   either side covers (where a ROM array is not uniform), and one generic index
    ///   `u` per width, kept distinct from all index terms and from every ROM span of
    ///   every equality so far. While those leave some index value free, such a `u`
    ///   exists in every model, so constraining it is satisfiability-preserving; both
    ///   arrays read their uniform background at `u`, so the lemma there equates the
    ///   backgrounds (the arrays' values at every unmentioned index). When no value is
    ///   guaranteed to stay free, every index is instantiated if the sort is small
    ///   enough, else the check is incomplete.
    fn equalities<S: Sink>(&mut self, terms: &mut Terms, blaster: &Blaster<S>, eqs: &[Term], out: &mut Vec<Lemma>) {
        if eqs.is_empty() {
            return;
        }
        let mut indices: BTreeMap<u32, BTreeSet<Term>> = BTreeMap::new();
        for &s in &blaster.selects {
            let i = terms.arg(s, 1);
            indices.entry(terms.width(i)).or_default().insert(i);
        }
        for &i in &blaster.store_indices {
            indices.entry(terms.width(i)).or_default().insert(i);
        }
        for &k in self.skolems.values() {
            indices.entry(terms.width(k)).or_default().insert(k);
        }
        for &e in eqs {
            // Past the term limit instantiation stops; callers then answer nothing.
            if terms.over_limit() {
                return;
            }
            let (a, b) = (terms.arg(e, 0), terms.arg(e, 1));
            let Sort::Array { index, .. } = terms.sort(a) else { continue };
            let set: Vec<Term> = if index <= 8 {
                let mut set = Vec::new();
                for c in 0..1u64 << index {
                    if terms.over_limit() {
                        return;
                    }
                    set.push(terms.bv_u64(c, index));
                }
                set
            } else {
                let mut spans = Vec::new();
                rom_spans(terms, a, index, &mut spans);
                rom_spans(terms, b, index, &mut spans);
                let spans = merge_spans(spans);
                let mut set: Vec<Term> = indices.get(&index).map(|s| s.iter().copied().collect()).unwrap_or_default();
                let u = *self.generic.entry(index).or_insert_with(|| terms.auxiliary(Sort::BitVec(index)));
                set.retain(|&i| i != u);
                // `u` must avoid the index terms and the spans of all equalities, not
                // just this one's: they share it.
                let mut excluded = self.generic_spans.get(&index).cloned().unwrap_or_default();
                excluded.extend_from_slice(&spans);
                let excluded = merge_spans(excluded);
                // Constant index terms inside the spans are excluded by the span lemmas:
                // they are counted once and need no lemma of their own.
                let in_spans = |c: u64| {
                    let k = excluded.partition_point(|&(lo, _)| lo <= c);
                    k > 0 && c <= excluded[k - 1].1
                };
                let outside: Vec<Term> = set
                    .iter()
                    .copied()
                    .filter(|&i| !terms.bv_value(i).and_then(|v| v.to_u64()).is_some_and(in_spans))
                    .collect();
                let blocked = (outside.len() as u64).saturating_add(span_len(&excluded));
                let room = index == 64 || blocked.saturating_add(1) < 1u64 << index;
                if room && span_len(&spans) <= ROM_EXTENSIONALITY_LIMIT {
                    self.generic_spans.insert(index, excluded);
                    for i in outside {
                        let same = terms.eq(u, i);
                        let apart = terms.not(same);
                        self.extensionality_exclusions += u64::from(self.push(out, apart, terms));
                    }
                    for &(lo, hi) in &spans {
                        let (lo_t, hi_t) = (terms.bv_u64(lo, index), terms.bv_u64(hi, index));
                        let below = terms.bvult(u, lo_t);
                        let above = terms.bvult(hi_t, u);
                        let outside = terms.or2(below, above);
                        self.extensionality_exclusions += u64::from(self.push(out, outside, terms));
                    }
                    for c in spans.iter().flat_map(|&(lo, hi)| lo..=hi) {
                        if terms.over_limit() {
                            return;
                        }
                        set.push(terms.bv_u64(c, index));
                    }
                    set.push(u);
                    set
                } else if 1u64 << index.min(63) <= ROM_EXTENSIONALITY_LIMIT {
                    // Every constant, and still the index terms: a read at a symbolic
                    // index then meets the other side through its own lemma (and the
                    // ROM's run lemmas) instead of one constant read per refinement.
                    for c in 0..1u64 << index {
                        if terms.over_limit() {
                            return;
                        }
                        set.push(terms.bv_u64(c, index));
                    }
                    set
                } else {
                    self.incomplete = Some(format!("no free {index}-bit index for the generic array index"));
                    return;
                }
            };
            for i in set {
                if terms.over_limit() {
                    return;
                }
                let (ra, rb) = (terms.select_unexpanded(a, i), terms.select_unexpanded(b, i));
                if terms.bv_value(i).is_none() {
                    for r in [ra, rb] {
                        if matches!(terms.kind(r), Kind::RomRead { .. }) {
                            self.eager_groups.insert(r, ());
                        }
                    }
                }
                let same = terms.eq(ra, rb);
                let lemma = terms.implies(e, same);
                self.stats.extensionality_lemmas += u64::from(self.push(out, lemma, terms));
            }
        }
    }

    fn ackermann<S: Sink>(
        &mut self,
        terms: &mut Terms,
        blaster: &Blaster<S>,
        val: &impl Fn(Term) -> BvVal,
        out: &mut Vec<Lemma>,
    ) {
        let mut seen: BTreeMap<(crate::term::FunId, Vec<BvVal>), Term> = BTreeMap::new();
        for &app in &blaster.applies {
            let Kind::Apply(f) = terms.kind(app) else { continue };
            let key: Vec<BvVal> = terms.args(app).iter().map(|&a| val(a)).collect();
            match seen.get(&(f, key.clone())) {
                None => {
                    seen.insert((f, key), app);
                }
                Some(&other) => {
                    if val(other) != val(app) {
                        let pairs: Vec<(Term, Term)> =
                            terms.args(app).iter().copied().zip(terms.args(other).iter().copied()).collect();
                        let eqs: Vec<Term> = pairs.into_iter().map(|(x, y)| terms.eq(x, y)).collect();
                        let premise = terms.and(&eqs);
                        let conclusion = terms.eq(app, other);
                        let lemma = terms.implies(premise, conclusion);
                        if self.push(out, lemma, terms) {
                            self.stats.ackermann_lemmas += 1;
                            self.ackermann_pairs.push((app, other));
                        }
                    }
                }
            }
        }
    }

    fn rom<S: Sink>(
        &mut self,
        terms: &mut Terms,
        blaster: &Blaster<S>,
        val: &impl Fn(Term) -> BvVal,
        out: &mut Vec<Lemma>,
    ) {
        for &r in &blaster.lazy_roms {
            if self.rom_grouped.contains_key(&r) {
                continue;
            }
            let Kind::RomRead { rom, bytes, endian } = terms.kind(r) else { continue };
            let addr = terms.arg(r, 0);
            let aw = terms.width(addr);
            let a = val(addr).low_u64();
            let table = terms.rom(rom).clone();
            let expected = table.read_u64(a, bytes, endian, aw);
            if val(r).low_u64() == expected {
                continue;
            }
            let count = self.rom_refinements.entry(r).or_insert(0);
            *count += 1;
            let count = *count;
            let dom = terms.raw_domain(addr);
            let eager = self.eager_groups.contains_key(&r);
            let limit = if eager { self.rom_group_domain.max(ROM_EXTENSIONALITY_LIMIT) } else { self.rom_group_domain };
            if (eager || count > self.rom_group_after)
                && let Some(addrs) = dom.values(aw, limit)
            {
                // Group the whole address domain by value: one lemma per distinct value.
                let mut groups: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
                for x in addrs {
                    groups.entry(table.read_u64(x, bytes, endian, aw)).or_default().push(x);
                }
                for (value, members) in groups {
                    let hits: Vec<Term> = members
                        .iter()
                        .map(|&x| {
                            let c = terms.bv_u64(x, aw);
                            terms.eq(addr, c)
                        })
                        .collect();
                    let premise = terms.or(&hits);
                    let v = terms.bv_u64(value, 8 * bytes);
                    let conclusion = terms.eq(r, v);
                    let lemma = terms.implies(premise, conclusion);
                    self.stats.rom_lemmas += u64::from(self.push(out, lemma, terms));
                }
                self.rom_grouped.insert(r, ());
                self.stats.rom_grouped += 1;
                continue;
            }
            // Generalise to the run of addresses around `a` that read the same value.
            const RUN: u64 = 4096;
            let (lo_bound, hi_bound) = (dom.lo, dom.hi);
            let mut lo = a;
            while lo > lo_bound && a - lo < RUN && table.read_u64(lo - 1, bytes, endian, aw) == expected {
                lo -= 1;
            }
            let mut hi = a;
            while hi < hi_bound && hi - a < RUN && table.read_u64(hi + 1, bytes, endian, aw) == expected {
                hi += 1;
            }
            let premise = if lo == hi {
                let c = terms.bv_u64(a, aw);
                terms.eq(addr, c)
            } else {
                let (l, h) = (terms.bv_u64(lo, aw), terms.bv_u64(hi, aw));
                let above = terms.bvule(l, addr);
                let below = terms.bvule(addr, h);
                terms.and2(above, below)
            };
            let v = terms.bv_u64(expected, 8 * bytes);
            let conclusion = terms.eq(r, v);
            let lemma = terms.implies(premise, conclusion);
            self.stats.rom_lemmas += u64::from(self.push(out, lemma, terms));
        }
    }

    /// The complete (eager) instantiation used for proof-producing solving: every lemma
    /// the lazy procedure could ever need, for the terms blasted so far. Repeat until
    /// no new lemma appears. Fails with [`Reason::Incomplete`] when a ROM read's address
    /// domain exceeds `rom_limit` values (no bounded eager encoding exists), with
    /// [`Reason::GateLimit`] when finding the Ackermann pairs takes more work than the
    /// gate limit (or [`PAIR_WORK_FLOOR`], if larger) allows, and with
    /// [`Reason::TermLimit`] as soon as the term store passes its limit.
    pub fn saturate<S: Sink>(
        &mut self,
        terms: &mut Terms,
        blaster: &Blaster<S>,
        rom_limit: u64,
    ) -> Result<Vec<Lemma>, Reason> {
        let over = |terms: &Terms| if terms.over_limit() { Err(Reason::TermLimit) } else { Ok(()) };
        let mut out = self.eager(terms, blaster, |_| false);
        over(terms)?;
        // Read-over-write: one case lemma per store along each read's chain.
        for &s in &blaster.selects {
            let (array, i) = (terms.arg(s, 0), terms.arg(s, 1));
            let mut stack = vec![(array, Vec::<Term>::new())];
            while let Some((cur, premises)) = stack.pop() {
                over(terms)?;
                match terms.kind(cur) {
                    Kind::Store => {
                        let (base, j, v) = (terms.arg(cur, 0), terms.arg(cur, 1), terms.arg(cur, 2));
                        let hit = terms.eq(i, j);
                        let mut p = premises.clone();
                        p.push(hit);
                        let premise = terms.and(&p);
                        let conclusion = terms.eq(s, v);
                        let lemma = terms.implies(premise, conclusion);
                        self.stats.row_lemmas += u64::from(self.push(&mut out, lemma, terms));
                        let mut q = premises;
                        q.push(terms.not(hit));
                        stack.push((base, q));
                    }
                    Kind::Ite => {
                        // Peel one Ite layer at a time; child branch reads are new selects
                        // saturated in the next round.
                        let read = select_ite_step(terms, cur, i);
                        let premise = terms.and(&premises);
                        let conclusion = terms.eq(s, read);
                        let lemma = terms.implies(premise, conclusion);
                        self.stats.row_lemmas += u64::from(self.push(&mut out, lemma, terms));
                    }
                    _ => {
                        if cur == array
                            && !matches!(
                                terms.kind(array),
                                Kind::Store | Kind::Ite | Kind::RomArray { .. } | Kind::ConstArray
                            )
                        {
                            continue;
                        }
                        let read = terms.select_unexpanded(cur, i);
                        over(terms)?;
                        let premise = terms.and(&premises);
                        let conclusion = terms.eq(s, read);
                        let lemma = terms.implies(premise, conclusion);
                        self.stats.row_lemmas += u64::from(self.push(&mut out, lemma, terms));
                    }
                }
            }
        }
        // Functional consistency of reads on each declared array, pairwise.
        let mut by_base: BTreeMap<Term, Vec<Term>> = BTreeMap::new();
        for &s in &blaster.selects {
            let base = terms.arg(s, 0);
            if terms.is_var(base) {
                by_base.entry(base).or_default().push(s);
            }
        }
        for reads in by_base.values() {
            // Distinct constant indices never meet, so constant pairs need no lemma.
            let (fixed, open): (Vec<Term>, Vec<Term>) =
                reads.iter().partition(|&&s| terms.bv_value(terms.arg(s, 1)).is_some());
            for (x, &s1) in open.iter().enumerate() {
                for &s2 in open[x + 1..].iter().chain(&fixed) {
                    over(terms)?;
                    let (i1, i2) = (terms.arg(s1, 1), terms.arg(s2, 1));
                    let same_index = terms.eq(i1, i2);
                    let same_value = terms.eq(s1, s2);
                    let lemma = terms.implies(same_index, same_value);
                    self.stats.congruence_lemmas += u64::from(self.push(&mut out, lemma, terms));
                }
            }
        }
        // Extensionality for every array equality, whatever its polarity.
        let eqs = blaster.array_eqs.clone();
        self.equalities(terms, blaster, &eqs, &mut out);
        over(terms)?;
        // Ackermann, pairwise per function. Interned constants (FP ones NaN-canonical) are
        // distinct values, so two applications with distinct constants at one argument
        // position cannot be congruent: only the other pairs get a congruence lemma.
        if blaster.applies.len() > self.paired_applies {
            let mut by_fun: FxMap<crate::term::FunId, Vec<Term>> = FxMap::default();
            for &app in &blaster.applies {
                if let Kind::Apply(f) = terms.kind(app) {
                    by_fun.entry(f).or_default().push(app);
                }
            }
            let (mut pairs, mut budget) = (Vec::new(), blaster.gate_limit.max(PAIR_WORK_FLOOR));
            for apps in by_fun.values() {
                compatible_pairs(terms, apps, &mut pairs, &mut budget)?;
            }
            for (a1, a2) in pairs {
                over(terms)?;
                let (args1, args2) = (terms.args(a1), terms.args(a2));
                let differ: Vec<(Term, Term)> =
                    args1.iter().copied().zip(args2.iter().copied()).filter(|(p, q)| p != q).collect();
                let eqs: Vec<Term> = differ.into_iter().map(|(p, q)| terms.eq_plain(p, q)).collect();
                let premise = terms.and(&eqs);
                let conclusion = terms.eq_plain(a1, a2);
                let lemma = terms.implies(premise, conclusion);
                self.stats.ackermann_lemmas += u64::from(self.push(&mut out, lemma, terms));
            }
            self.paired_applies = blaster.applies.len();
        }
        // ROM reads: the whole address domain grouped by value, or, for a larger domain,
        // the addresses whose bytes touch the table (all other addresses read zero).
        for &r in &blaster.lazy_roms {
            over(terms)?;
            if self.rom_grouped.contains_key(&r) {
                continue;
            }
            let Kind::RomRead { rom, bytes, endian } = terms.kind(r) else { continue };
            let addr = terms.arg(r, 0);
            let aw = terms.width(addr);
            let table = terms.rom(rom).clone();
            let (addrs, rest_zero) = match terms.raw_domain(addr).values(aw, rom_limit) {
                Some(addrs) => (addrs, false),
                None => {
                    let too_large =
                        || Reason::Incomplete("ROM read address domain too large for an eager encoding".into());
                    (table.touching(bytes, aw, rom_limit).ok_or_else(too_large)?, true)
                }
            };
            let mut groups: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
            for x in addrs {
                groups.entry(table.read_u64(x, bytes, endian, aw)).or_default().push(x);
            }
            if rest_zero {
                groups.remove(&0);
            }
            let mut nonzero = Vec::new();
            for (value, members) in groups {
                let mut hits = Vec::with_capacity(members.len());
                for &x in &members {
                    over(terms)?;
                    let c = terms.bv_u64(x, aw);
                    hits.push(terms.eq(addr, c));
                }
                let premise = terms.or(&hits);
                if rest_zero {
                    nonzero.push(premise);
                }
                let v = terms.bv_u64(value, 8 * bytes);
                let conclusion = terms.eq(r, v);
                let lemma = terms.implies(premise, conclusion);
                self.stats.rom_lemmas += u64::from(self.push(&mut out, lemma, terms));
            }
            if rest_zero {
                let any = terms.or(&nonzero);
                let premise = terms.not(any);
                let zero = terms.bv_u64(0, 8 * bytes);
                let conclusion = terms.eq(r, zero);
                let lemma = terms.implies(premise, conclusion);
                self.stats.rom_lemmas += u64::from(self.push(&mut out, lemma, terms));
            }
            self.rom_grouped.insert(r, ());
        }
        Ok(out)
    }

    /// The background value of each declared array: its read at the generic index of
    /// its index sort (see [`Theory::equalities`]), where one was instantiated.
    pub fn array_defaults<S: Sink>(
        &self,
        terms: &Terms,
        blaster: &Blaster<S>,
        assignment: &(impl Assignment + ?Sized),
    ) -> FxMap<Term, BvVal> {
        let mut out = FxMap::default();
        for &s in &blaster.selects {
            let (base, i) = (terms.arg(s, 0), terms.arg(s, 1));
            if terms.is_var(base) && self.generic.get(&terms.width(i)) == Some(&i) {
                out.insert(base, word_value(blaster, assignment, s));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review regression: one position order for all applications let other applications
    /// skew it, so a partition split first where its keys have many symbolic arguments
    /// and scanned candidates that its next argument rejects outright.
    #[test]
    fn compatible_pairs_order_positions_per_set() {
        let run = |n: u64| {
            let mut t = Terms::new();
            let domain = [Sort::BitVec(1), Sort::BitVec(32), Sort::Bool, Sort::Bool, Sort::BitVec(16)];
            let f = t.declare_fun("f", &domain, Sort::BitVec(1));
            let (yes, no, tag0, tag1) = (t.tt(), t.ff(), t.bv_u64(0, 1), t.bv_u64(1, 1));
            let mut fresh = 0;
            let mut var = |t: &mut Terms, sort: Sort| {
                fresh += 1;
                t.declare(&format!("v{fresh}"), sort)
            };
            let mut apps = Vec::new();
            for i in 0..n {
                let (x, id) = (t.bv_u64(i, 32), var(&mut t, Sort::BitVec(16)));
                apps.push(t.apply(f, &[tag0, x, no, no, id]));
                let (x, p, id) = (var(&mut t, Sort::BitVec(32)), var(&mut t, Sort::Bool), t.bv_u64(i, 16));
                apps.push(t.apply(f, &[tag0, x, p, yes, id]));
                let (x, q, id) = (var(&mut t, Sort::BitVec(32)), var(&mut t, Sort::Bool), t.bv_u64(n + i, 16));
                apps.push(t.apply(f, &[tag0, x, yes, q, id]));
            }
            for i in 0..2 * n + 1 {
                let x = t.bv_u64(n + i, 32);
                let (p, q, id) = (var(&mut t, Sort::Bool), var(&mut t, Sort::Bool), var(&mut t, Sort::BitVec(16)));
                apps.push(t.apply(f, &[tag1, x, p, q, id]));
            }
            let (started, mut pairs, mut budget) = (std::time::Instant::now(), Vec::new(), u64::MAX);
            compatible_pairs(&t, &apps, &mut pairs, &mut budget).expect("unbounded budget");
            assert!(pairs.is_empty(), "no two applications are compatible");
            started.elapsed()
        };
        let (small, large) = (run(2_048), run(16_384));
        assert!(large < small * 24, "{large:?} for 16,384 per family vs {small:?} for 2,048");
    }

    #[test]
    fn a_long_miss_chain_keeps_the_unexpanded_suffix_obligation() {
        use crate::blast::CnfSink;
        let mut terms = Terms::new();
        let zero = terms.bv_zero(8);
        let one = terms.bv_u64(1, 8);
        let mut array = terms.const_array(8, zero);
        let mut suffix = array;
        for i in 1..=129 {
            let index = terms.bv_u64(i, 8);
            array = terms.store(array, index, one);
            if i == 1 {
                suffix = array;
            }
        }
        let read = terms.select_unexpanded(array, zero);
        let rest = terms.select_unexpanded(suffix, zero);
        let mut b = Blaster::new(CnfSink::default(), u64::MAX, 0);
        b.blast(&terms, read).unwrap();
        let mut sat = sat_cdcl::Solver::default();
        sat.add_cnf(&b.sink.cnf);
        sat.ensure_vars(b.sink.cnf.num_vars());
        assert_eq!(sat.solve(), sat_types::Status::Sat);
        let mut theory = Theory::default();
        let mut out = Vec::new();
        theory.read_over_write(&mut terms, &b, &sat, &mut out);
        assert_eq!(out, [terms.eq(read, rest)]);
        b.blast(&terms, out[0]).unwrap();
        assert!(b.selects.contains(&rest));
    }

    #[test]
    fn direct_rom_select_is_refined_and_respects_term_limit() {
        use crate::blast::CnfSink;
        use crate::rom::RomTable;

        let mut terms = Terms::new();
        let base = terms.declare_array("base_rom", 64, 8);
        let vals = terms.add_rom(RomTable::new(0x1000, vec![0x5a]));
        let free = terms.add_rom(RomTable::new(0x1000, vec![0x00]));
        let rom = terms.rom_array(vals, 64, Some((free, base)));
        let addr = terms.bv_u64(0x1000, 64);

        terms.set_limit(Some(0));
        let raw_read = terms.select_unexpanded(rom, addr);
        assert_eq!(terms.kind(raw_read), Kind::Select);
        let zero = terms.bv_u64(0, 8);
        let eq_zero = terms.eq(raw_read, zero);

        let mut blaster = Blaster::new(CnfSink::default(), u64::MAX, 0);
        blaster.blast(&terms, eq_zero).expect("blast direct rom select");
        assert!(blaster.selects.contains(&raw_read));
        let mut sat = sat_cdcl::Solver::default();
        sat.add_cnf(&blaster.sink.cnf);
        sat.add_clause(&[blaster.lit(eq_zero)]);
        assert_eq!(sat.solve(), sat_types::Status::Sat);

        // Under term limit, both read_over_write and saturate fail closed instead of leaving raw_read free.
        let mut theory_lim = Theory::default();
        let mut out_lim = Vec::new();
        theory_lim.read_over_write(&mut terms, &blaster, &sat, &mut out_lim);
        assert!(out_lim.is_empty());
        assert_eq!(theory_lim.stats.row_lemmas, 0);
        assert!(terms.over_limit());
        let mut theory_sat_lim = Theory::default();
        assert!(matches!(theory_sat_lim.saturate(&mut terms, &blaster, 16), Err(Reason::TermLimit)));

        // Once the limit is lifted, both paths emit `raw_read == 0x5a`.
        terms.set_limit(None);
        let mut theory = Theory::default();
        let mut out = Vec::new();
        theory.read_over_write(&mut terms, &blaster, &sat, &mut out);
        let expected = terms.bv_u64(0x5a, 8);
        let want = terms.eq(raw_read, expected);
        assert_eq!(out, vec![want]);
        assert_eq!(theory.stats.row_lemmas, 1);

        let mut theory_sat = Theory::default();
        let sat_lemmas = theory_sat.saturate(&mut terms, &blaster, 16).expect("saturate direct rom select");
        assert!(sat_lemmas.contains(&want));
        assert_eq!(theory_sat.stats.row_lemmas, 1);
    }
}
