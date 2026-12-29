use crate::ClauseId;
use sat_types::Lit;
use std::collections::{BTreeSet, HashMap};

/// Sparse even for large extension-variable numbers. Only ordered ID sets
/// are iterated; table iteration order never affects a proof.
#[derive(Default)]
pub(crate) struct Occurrences {
    lists: HashMap<Lit, BTreeSet<ClauseId>>,
    pub roots: BTreeSet<ClauseId>,
}

impl Occurrences {
    pub fn ids(&self, lit: Lit) -> &BTreeSet<ClauseId> {
        static EMPTY: BTreeSet<ClauseId> = BTreeSet::new();
        self.lists.get(&lit).unwrap_or(&EMPTY)
    }

    pub fn insert(&mut self, id: ClauseId, clause: &[Lit]) {
        if clause.len() <= 1 {
            self.roots.insert(id);
        }
        for &lit in clause {
            self.lists.entry(lit).or_default().insert(id);
        }
    }

    pub fn remove(&mut self, id: ClauseId, clause: &[Lit]) {
        if clause.len() <= 1 {
            self.roots.remove(&id);
        }
        for lit in clause {
            if let Some(ids) = self.lists.get_mut(lit) {
                ids.remove(&id);
                if ids.is_empty() {
                    self.lists.remove(lit);
                }
            }
        }
    }
}
