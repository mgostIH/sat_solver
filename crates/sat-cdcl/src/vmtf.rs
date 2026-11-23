//! Move-to-front variable order. The cursor is the newest potentially unassigned entry.
//!
//! Variables that can never be decided again (eliminated, substituted, fixed at the root)
//! are unlinked, so a search for the next decision only walks over variables that are
//! assigned right now. Kissat does the same when it deactivates a variable.
const NONE: u32 = u32::MAX;

/// Stamp of a variable that is not in the queue. Live stamps start at 1.
const UNLINKED: u64 = 0;

pub(crate) struct Vmtf {
    links: Vec<Link>,
    last: u32,
    cursor: u32,
    clock: u64,
}

impl Default for Vmtf {
    fn default() -> Vmtf {
        Vmtf { links: Vec::new(), last: NONE, cursor: NONE, clock: 0 }
    }
}

struct Link {
    prev: u32,
    next: u32,
    stamp: u64,
}

impl Vmtf {
    pub fn grow(&mut self, n: usize) {
        while self.links.len() < n {
            let v = self.links.len() as u32;
            self.links.push(Link { prev: NONE, next: NONE, stamp: UNLINKED });
            self.push_back(v);
            self.cursor = v;
        }
    }

    pub fn stamp(&self, v: usize) -> u64 {
        self.links[v].stamp
    }

    fn is_linked(&self, v: u32) -> bool {
        self.links[v as usize].stamp != UNLINKED
    }

    /// Appends an unlinked variable as the newest entry.
    fn push_back(&mut self, v: u32) {
        debug_assert!(!self.is_linked(v));
        self.clock += 1;
        self.links[v as usize] = Link { prev: self.last, next: NONE, stamp: self.clock };
        if self.last != NONE {
            self.links[self.last as usize].next = v;
        }
        self.last = v;
    }

    /// Takes a variable out of the queue. The cursor moves to an older entry, which keeps
    /// "everything newer than the cursor is assigned or gone" true.
    pub fn unlink(&mut self, v: usize) {
        let v = v as u32;
        if !self.is_linked(v) {
            return;
        }
        let Link { prev, next, .. } = self.links[v as usize];
        if prev != NONE {
            self.links[prev as usize].next = next;
        }
        if next != NONE {
            self.links[next as usize].prev = prev;
        } else {
            self.last = prev;
        }
        if self.cursor == v {
            self.cursor = prev;
        }
        self.links[v as usize] = Link { prev: NONE, next: NONE, stamp: UNLINKED };
    }

    /// Puts a variable that became decidable again (a restored eliminated variable) back
    /// as the newest entry.
    pub fn relink(&mut self, v: usize, unassigned: bool) {
        let v = v as u32;
        if !self.is_linked(v) {
            self.push_back(v);
        }
        if unassigned {
            self.unassign(v as usize);
        }
    }

    pub fn bump(&mut self, v: usize, unassigned: bool) {
        let v = v as u32;
        if !self.is_linked(v) {
            return;
        }
        if self.last != v {
            let cursor_was_here = self.cursor == v;
            let older = self.links[v as usize].prev;
            let newer = self.links[v as usize].next;
            self.unlink(v as usize);
            if cursor_was_here && older == NONE {
                // No older entry: every entry newer than `v` is assigned, and `v` is about
                // to become the newest, so the oldest remaining entry is a valid cursor.
                self.cursor = newer;
            }
            self.push_back(v);
        }
        if unassigned {
            self.cursor = v;
        }
    }

    pub fn unassign(&mut self, v: usize) {
        if !self.is_linked(v as u32) {
            return;
        }
        if self.cursor == NONE || self.stamp(self.cursor as usize) < self.stamp(v) {
            self.cursor = v as u32;
        }
    }

    pub fn reset_cursor(&mut self) {
        self.cursor = self.last;
    }

    /// The newest unassigned decidable variable. Entries found to be eliminated or
    /// substituted are unlinked on the way.
    pub fn pick(&mut self, vals: &[i8], eliminated: &[bool], representatives: &[sat_types::Lit]) -> Option<usize> {
        let mut current = self.cursor;
        while current != NONE {
            let v = current as usize;
            let older = self.links[v].prev;
            if vals[2 * v] == 0 {
                if !eliminated[v] && representatives[2 * v].var().index() == v {
                    self.cursor = current;
                    return Some(v);
                }
                self.unlink(v);
            }
            current = older;
        }
        self.cursor = NONE;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::Vmtf;
    use sat_types::Lit;

    fn identity(n: usize) -> Vec<Lit> {
        (0..2 * n).map(|code| Lit::from_code(code as u32)).collect()
    }

    /// Queue order from newest to oldest, by following the links.
    fn order(q: &Vmtf) -> Vec<u32> {
        let mut out = Vec::new();
        let mut v = q.last;
        while v != super::NONE {
            out.push(v);
            v = q.links[v as usize].prev;
        }
        out
    }

    #[test]
    fn pick_unlinks_dead_entries_and_restore_relinks() {
        let n = 5;
        let mut q = Vmtf::default();
        q.grow(n);
        let vals = vec![0i8; 2 * n];
        let mut eliminated = vec![false; n];
        let reps = identity(n);
        eliminated[4] = true;
        eliminated[3] = true;
        assert_eq!(q.pick(&vals, &eliminated, &reps), Some(2));
        assert_eq!(order(&q), vec![2, 1, 0]);
        eliminated[3] = false;
        q.relink(3, true);
        assert_eq!(order(&q), vec![3, 2, 1, 0]);
        assert_eq!(q.pick(&vals, &eliminated, &reps), Some(3));
        // An unlinked variable ignores bumps and unassignments.
        q.bump(4, true);
        q.unassign(4);
        assert_eq!(order(&q), vec![3, 2, 1, 0]);
    }

    #[test]
    fn bumping_the_cursor_keeps_older_unassigned_entries_reachable() {
        let n = 4;
        let mut q = Vmtf::default();
        q.grow(n);
        let mut vals = vec![0i8; 2 * n];
        let eliminated = vec![false; n];
        let reps = identity(n);
        // 3 and 2 assigned; the cursor walks down to 1.
        for v in [3, 2] {
            vals[2 * v] = 1;
            vals[2 * v + 1] = -1;
        }
        assert_eq!(q.pick(&vals, &eliminated, &reps), Some(1));
        // 1 is assigned and bumped while assigned: 0 must stay reachable.
        vals[2] = 1;
        vals[3] = -1;
        q.bump(1, false);
        assert_eq!(order(&q), vec![1, 3, 2, 0]);
        assert_eq!(q.pick(&vals, &eliminated, &reps), Some(0));
        // Bumping the oldest entry while it holds the cursor.
        vals[0] = 1;
        vals[1] = -1;
        q.bump(0, false);
        assert_eq!(q.pick(&vals, &eliminated, &reps), None);
        q.unassign(2);
        vals[4] = 0;
        vals[5] = 0;
        assert_eq!(q.pick(&vals, &eliminated, &reps), Some(2));
    }

    #[test]
    fn unlinking_the_newest_entry_updates_the_tail() {
        let mut q = Vmtf::default();
        q.grow(3);
        q.unlink(2);
        assert_eq!(order(&q), vec![1, 0]);
        q.grow(4);
        assert_eq!(order(&q), vec![3, 1, 0]);
        q.unlink(0);
        q.unlink(1);
        q.unlink(3);
        assert_eq!(order(&q), Vec::<u32>::new());
        let vals = vec![0i8; 8];
        assert_eq!(q.pick(&vals, &[false; 4], &identity(4)), None);
        q.relink(1, true);
        assert_eq!(q.pick(&vals, &[false; 4], &identity(4)), Some(1));
    }
}
