use crate::budget::Budget;
use crate::occurrence::Occurrences;
use crate::{ClauseId, ElaborationError, Result};
use sat_types::{Cnf, Lit};
use std::collections::{BTreeSet, HashMap, hash_map::Entry};
use std::sync::Arc;

/// The wire image retains literal order, but clause lookup and propagation
/// operate on sets. DRAT deletes the newest active copy (LIFO). LRAT deletes
/// by ID, never by content. Slots are never reused.
#[derive(Default)]
pub(crate) struct ClauseDb {
    slots: Vec<Option<Arc<[Lit]>>>,
    by_content: HashMap<Arc<[Lit]>, BTreeSet<ClauseId>>,
    index_occurrences: bool,
    pub occurrences: Occurrences,
}

fn key(clause: &[Lit], budget: &mut Budget) -> Result<Vec<Lit>> {
    budget.visit(clause.len())?;
    let mut sorted = clause.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    charge_lookup(&sorted, budget)?;
    Ok(sorted)
}

// Charge one hash and one full equality scan per by_content operation,
// even on a miss. Internal collision probes and rehashing are not logical
// lookups; the charge does not depend on the table's random seed.
fn charge_lookup(key: &[Lit], budget: &mut Budget) -> Result<()> {
    budget.visit(2 * key.len())
}

impl ClauseDb {
    pub fn load(cnf: &Cnf, budget: &mut Budget, index_occurrences: bool) -> Result<Self> {
        budget.variables(cnf.num_vars() as usize)?;
        let mut db = Self { index_occurrences, ..Self::default() };
        for clause in cnf.clauses() {
            db.insert(clause, budget)?;
        }
        Ok(db)
    }

    pub fn get(&self, id: ClauseId) -> Result<&[Lit]> {
        let slot = usize::try_from(id).ok().and_then(|i| i.checked_sub(1));
        slot.and_then(|i| self.slots.get(i)).and_then(Option::as_deref).ok_or(ElaborationError::InactiveClause(id))
    }

    pub fn insert(&mut self, clause: &[Lit], budget: &mut Budget) -> Result<ClauseId> {
        let id = budget.clauses(1)?;
        let sorted = key(clause, budget)?;
        budget.insert(sorted.len())?;
        if self.index_occurrences {
            self.occurrences.insert(id, &sorted);
        }
        let data: Arc<[Lit]> = sorted.into();
        self.by_content.entry(data.clone()).or_default().insert(id);
        self.slots.push(Some(data));
        Ok(id)
    }

    pub fn delete_content(&mut self, clause: &[Lit], budget: &mut Budget) -> Result<ClauseId> {
        let sorted = key(clause, budget)?;
        let &id =
            self.by_content.get(sorted.as_slice()).and_then(BTreeSet::last).ok_or(ElaborationError::UnknownDeletion)?;
        self.delete(id, budget)?;
        Ok(id)
    }

    pub fn delete(&mut self, id: ClauseId, budget: &mut Budget) -> Result<()> {
        let slot = usize::try_from(id).ok().and_then(|i| i.checked_sub(1));
        let data = slot
            .and_then(|i| self.slots.get_mut(i))
            .and_then(Option::take)
            .ok_or(ElaborationError::InactiveClause(id))?;
        budget.remove(data.len())?;
        if self.index_occurrences {
            self.occurrences.remove(id, &data);
        }
        charge_lookup(&data, budget)?;
        if let Entry::Occupied(mut entry) = self.by_content.entry(data) {
            entry.get_mut().remove(&id);
            if entry.get().is_empty() {
                entry.remove();
            }
        }
        Ok(())
    }
}
