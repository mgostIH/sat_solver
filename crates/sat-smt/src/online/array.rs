//! One watch per demanded select, not a cross product of stores and reads.
//! Select congruence uses the ordinary EUF use lists. Branch reads created
//! here are *not* recursively registered as new demands.

use super::euf::Euf;
use super::{Charge, Explanation, FreshWitness, Node, Plan, Rule, Stop, value};
use crate::blast::{Blaster, GateLimit, Sink};
use crate::term::FxMap;
use crate::theory::Theory;
use crate::{Kind, Sort, Term, Terms};
use sat_types::{Lit, Var};

const MAX_WATCHES: usize = 256;
const MAX_WITNESSES: usize = 64;

enum Guard {
    Indices(Node, Node),
    Branch(Lit),
}

struct Watch {
    guard: Guard,
    yes: Lit,
    no: Lit,
}

#[derive(Clone, Copy)]
struct Pair {
    equality: Term,
    atom: Lit,
    width: u32,
}

#[derive(Default)]
pub(super) struct Arrays {
    reads: Vec<Watch>,
    pairs: Vec<Pair>,
    pub deferred: FxMap<Term, ()>,
    requested: Option<Pair>,
    expanded: Vec<(Term, FreshWitness)>,
}

impl Arrays {
    pub fn register(ts: &mut Terms, plan: &mut Plan, meter: &mut impl Charge) -> Result<Self, Stop> {
        let mut arrays = Self::default();
        let initial = plan.nodes.len();
        meter.spend(initial)?;
        for id in 0..initial {
            let t = plan.nodes[id];
            match ts.kind(t) {
                Kind::Eq if arrays.pairs.len() < MAX_WITNESSES => {
                    if let Sort::Array { index, .. } = ts.sort(ts.arg(t, 0)) {
                        arrays.pairs.push(Pair { equality: t, atom: plan.slots[&t], width: index });
                        arrays.deferred.insert(t, ());
                    }
                }
                Kind::Select if arrays.reads.len() < MAX_WATCHES => {
                    let (array, j) = (ts.arg(t, 0), ts.arg(t, 1));
                    meter.spend(8)?;
                    let mut read = |ts: &mut Terms, base| {
                        ts.select_unexpanded_with(base, j, |_| meter.spend(1).ok()).ok_or(Stop::Limit)
                    };
                    let (guard, hit, miss) = match ts.kind(array) {
                        Kind::Store => {
                            let (base, i, v) = (ts.arg(array, 0), ts.arg(array, 1), ts.arg(array, 2));
                            let miss = read(ts, base)?;
                            // Register index equality even when it occurs only
                            // implicitly at this read. EUF may decide it sooner.
                            let eq = ts.eq_plain(i, j);
                            plan.add(ts, eq, meter)?;
                            (Guard::Indices(plan.ids[&i], plan.ids[&j]), v, miss)
                        }
                        Kind::Ite => {
                            let (cond, a, b) = (ts.arg(array, 0), ts.arg(array, 1), ts.arg(array, 2));
                            (Guard::Branch(plan.atom(cond)?), read(ts, a)?, read(ts, b)?)
                        }
                        _ => continue,
                    };
                    let (yes, no) = (ts.eq_plain(t, hit), ts.eq_plain(t, miss));
                    plan.add(ts, yes, meter)?;
                    plan.add(ts, no, meter)?;
                    arrays.reads.push(Watch { guard, yes: plan.atom(yes)?, no: plan.atom(no)? });
                }
                _ => {}
            }
        }
        Ok(arrays)
    }

    pub fn implication(&self, values: &[i8], euf: &Euf, meter: &mut impl Charge) -> Result<Option<Explanation>, Stop> {
        for watch in &self.reads {
            meter.spend(3)?;
            if value(values, watch.yes) == 1 && value(values, watch.no) == 1 {
                continue;
            }
            let (yes, mut why) = match watch.guard {
                Guard::Indices(i, j) => {
                    let Some((equal, mut why)) = euf.relation(i, j, meter)? else { continue };
                    why.rule = if equal { Rule::ReadHit } else { Rule::ReadMiss };
                    (equal, why)
                }
                Guard::Branch(cond) => {
                    let polarity = value(values, cond);
                    if polarity == 0 {
                        continue;
                    }
                    let mut why = Explanation::new(Rule::ArrayIte);
                    why.premises.push(if polarity == 1 { cond } else { !cond });
                    (polarity == 1, why)
                }
            };
            let q = if yes { watch.yes } else { watch.no };
            match value(values, q) {
                1 => continue,
                -1 => why.premises.push(!q),
                _ => why.conclusion = Some(q),
            }
            return Ok(Some(why));
        }
        Ok(None)
    }

    pub fn demand(&mut self, values: &[i8], meter: &mut impl Charge) -> Result<bool, Stop> {
        meter.spend(self.pairs.len())?;
        if let Some(i) = self.pairs.iter().position(|p| value(values, p.atom) == -1) {
            self.requested = Some(self.pairs.swap_remove(i));
            return Ok(true);
        }
        Ok(false)
    }

    /// At root allocate k and the atom q = (a[k] = b[k]); install E or
    /// !q. Its exact bit definition is deferred like other lazy atoms. Even
    /// if that relaxation is UNSAT, no source model was lost: for unequal
    /// arrays choose a differing k. Never accept SAT before `link` below.
    pub fn expand(&mut self, next: u32, meter: &mut impl Charge) -> Option<(Lit, FreshWitness)> {
        let pair = self.requested.take()?;
        meter.spend(8 + pair.width as usize).ok()?;
        let q = next.checked_add(pair.width).filter(|&v| v <= Var::MAX_INDEX)?;
        let fresh =
            FreshWitness { first: Var::from_index(next), width: pair.width, read_equal: Var::from_index(q).positive() };
        self.expanded.push((pair.equality, fresh));
        Some((pair.atom, fresh))
    }

    pub fn expanded(&self, pos: usize) -> Option<(Term, FreshWitness)> {
        self.expanded.get(pos).copied()
    }
}

/// The CDCL call has returned and released its observations. Define every
/// pending witness atom, then re-solve; the old candidate is no longer live.
pub(crate) fn link<S: Sink>(
    ts: &mut Terms,
    blaster: &mut Blaster<S>,
    theory: &mut Theory,
    eq: Term,
    fresh: FreshWitness,
) -> Result<(), GateLimit> {
    let k = ts.online_witness(eq, fresh.width);
    let bits: Vec<_> = (0..fresh.width).map(|i| Var::from_index(fresh.first.index() as u32 + i).positive()).collect();
    blaster.bind_auxiliary(ts, k, &bits);
    let same = theory.witness(ts, eq, k);
    blaster.blast(ts, same)?;
    let q = blaster.lit(same);
    blaster.add_batch_clause([!fresh.read_equal, q], 2)?;
    blaster.add_batch_clause([fresh.read_equal, !q], 1)?;
    theory.stats.extensionality_lemmas += 1;
    Ok(())
}
