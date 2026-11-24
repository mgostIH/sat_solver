//! Clause arena: clauses are `[len, meta, lits..., optional search position]`.
//!
//! A [`ClauseRef`] is the word offset of a clause header. References stay valid
//! until [`ClauseDb::compact`], which returns a [`Relocation`] that every holder
//! of references (watch lists, reasons, the learnt list) must apply.

use sat_types::Lit;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[repr(transparent)]
pub(crate) struct ClauseRef(u32);

impl ClauseRef {
    /// "No clause": the reason of decisions and root-level facts.
    pub const NONE: ClauseRef = ClauseRef(u32::MAX);

    /// Largest offset; the top bit is reserved for the binary flag in watches.
    pub const MAX_OFFSET: u32 = (1 << 31) - 1;

    #[inline]
    pub fn from_raw(raw: u32) -> ClauseRef {
        ClauseRef(raw)
    }

    #[inline]
    pub fn raw(self) -> u32 {
        self.0
    }

    #[inline]
    pub fn is_none(self) -> bool {
        self == ClauseRef::NONE
    }
}

const HEADER: usize = 2;

/// Clauses shorter than this use the ordinary linear scan and no cursor word.
pub(crate) const SAVED_POSITION_MIN_LEN: usize = 16;

const LEARNT: u32 = 1 << 0;
const DELETED: u32 = 1 << 1;
const USED_SHIFT: u32 = 2;
/// Largest value of the per-clause use counter (five bits, as in kissat).
pub(crate) const MAX_USED: u32 = 31;
const USED_MASK: u32 = MAX_USED << USED_SHIFT;
const LOCKED: u32 = 1 << 7;
const VIVIFIED: u32 = 1 << 8;
const LBD_SHIFT: u32 = 9;
/// Stored LBDs saturate here; tier limits must stay below it (see `Config::validate`).
/// Widening the use counter to kissat's five bits (2026-11-24) lowered this from 2^26 - 1
/// to 2^23 - 1 = 8,388,607; LBDs beyond it need that many distinct decision levels in one
/// clause, so the change does not alter the search of any formula we run.
pub(crate) const LBD_MAX: u32 = u32::MAX >> LBD_SHIFT;

#[derive(Clone, Default)]
pub(crate) struct ClauseDb {
    words: Vec<u32>,
    /// Whether eligible clauses have an extra cursor word after their literals.
    saved_positions: bool,
    /// Words occupied by deleted clauses, reclaimed by `compact`.
    wasted: usize,
    /// Literals in live irredundant (original) clauses.
    irredundant_lits: usize,
}

/// Maps references in the pre-compaction arena to the compacted arena.
pub(crate) struct Relocation {
    /// The old arena; each live clause's `len` word holds its new offset.
    old: Vec<u32>,
}

impl Relocation {
    /// New reference of a clause that was live at compaction.
    ///
    /// # Panics
    /// If the clause had been deleted: a holder kept a stale reference.
    #[inline]
    pub fn get(&self, cref: ClauseRef) -> ClauseRef {
        let at = cref.0 as usize;
        assert!(self.old[at + 1] & DELETED == 0, "stale reference to deleted clause {}", cref.0);
        ClauseRef(self.old[at])
    }
}

impl ClauseDb {
    pub fn new(saved_positions: bool) -> Self {
        Self { saved_positions, ..Self::default() }
    }

    #[inline]
    fn clause_words(&self, len: usize) -> usize {
        HEADER + len + usize::from(self.saved_positions && len >= SAVED_POSITION_MIN_LEN)
    }

    pub fn alloc(&mut self, lits: &[Lit], learnt: bool, lbd: u32) -> ClauseRef {
        debug_assert!(lits.len() >= 2);
        let offset = self.words.len();
        assert!(
            offset + self.clause_words(lits.len()) <= ClauseRef::MAX_OFFSET as usize,
            "clause arena exceeds 2^31 words"
        );
        self.words.push(lits.len() as u32);
        let mut meta = lbd.min(LBD_MAX) << LBD_SHIFT;
        if learnt {
            meta |= LEARNT;
        }
        self.words.push(meta);
        if !learnt {
            self.irredundant_lits += lits.len();
        }
        self.words.extend(lits.iter().map(|l| l.code() as u32));
        if self.saved_positions && lits.len() >= SAVED_POSITION_MIN_LEN {
            self.words.push(2);
        }
        ClauseRef(offset as u32)
    }

    #[inline]
    pub fn len(&self, cref: ClauseRef) -> usize {
        self.words[cref.0 as usize] as usize
    }

    #[inline]
    pub fn lit(&self, cref: ClauseRef, index: usize) -> Lit {
        Lit::from_code(self.words[cref.0 as usize + HEADER + index])
    }

    #[inline]
    pub fn lits(&self, cref: ClauseRef) -> &[Lit] {
        let start = cref.0 as usize + HEADER;
        let words = &self.words[start..start + self.len(cref)];
        // SAFETY: `Lit` is `#[repr(transparent)]` over `u32` (documented layout
        // contract in sat-types), so the slices have identical layout and validity.
        unsafe { &*(words as *const [u32] as *const [Lit]) }
    }

    #[inline]
    pub fn lits_mut(&mut self, cref: ClauseRef) -> &mut [Lit] {
        let start = cref.0 as usize + HEADER;
        let end = start + self.len(cref);
        let words = &mut self.words[start..end];
        // SAFETY: as in `lits`; every `u32` is a valid `Lit` bit pattern.
        unsafe { &mut *(words as *mut [u32] as *mut [Lit]) }
    }

    /// The cursor is an index in `2..len`; swaps of watches never change clause length.
    #[inline]
    pub fn saved_position(&self, cref: ClauseRef) -> usize {
        debug_assert!(self.saved_positions && self.len(cref) >= SAVED_POSITION_MIN_LEN);
        self.words[cref.raw() as usize + HEADER + self.len(cref)] as usize
    }

    #[inline]
    pub fn set_saved_position(&mut self, cref: ClauseRef, position: usize) {
        let len = self.len(cref);
        debug_assert!(self.saved_positions && len >= SAVED_POSITION_MIN_LEN && (2..len).contains(&position));
        self.words[cref.raw() as usize + HEADER + len] = position as u32;
    }

    #[inline]
    fn meta(&self, cref: ClauseRef) -> u32 {
        self.words[cref.0 as usize + 1]
    }

    #[inline]
    fn meta_mut(&mut self, cref: ClauseRef) -> &mut u32 {
        &mut self.words[cref.0 as usize + 1]
    }

    #[inline]
    pub fn is_learnt(&self, cref: ClauseRef) -> bool {
        self.meta(cref) & LEARNT != 0
    }

    #[inline]
    pub fn is_deleted(&self, cref: ClauseRef) -> bool {
        self.meta(cref) & DELETED != 0
    }

    #[inline]
    pub fn is_vivified(&self, cref: ClauseRef) -> bool {
        self.meta(cref) & VIVIFIED != 0
    }

    #[inline]
    pub fn set_vivified(&mut self, cref: ClauseRef) {
        *self.meta_mut(cref) |= VIVIFIED;
    }

    #[inline]
    pub fn lbd(&self, cref: ClauseRef) -> u32 {
        self.meta(cref) >> LBD_SHIFT
    }

    #[inline]
    pub fn set_lbd(&mut self, cref: ClauseRef, lbd: u32) {
        let meta = self.meta_mut(cref);
        *meta = (*meta & ((1 << LBD_SHIFT) - 1)) | (lbd.min(LBD_MAX) << LBD_SHIFT);
    }

    #[inline]
    pub fn used(&self, cref: ClauseRef) -> u32 {
        (self.meta(cref) & USED_MASK) >> USED_SHIFT
    }

    #[inline]
    pub fn set_used(&mut self, cref: ClauseRef, used: u32) {
        debug_assert!(used <= MAX_USED);
        let meta = self.meta_mut(cref);
        *meta = (*meta & !USED_MASK) | (used << USED_SHIFT);
    }

    #[inline]
    pub fn is_locked(&self, cref: ClauseRef) -> bool {
        self.meta(cref) & LOCKED != 0
    }

    /// Temporary mark for clauses that are reasons on the trail (set and cleared by reduction).
    #[inline]
    pub fn set_locked(&mut self, cref: ClauseRef, locked: bool) {
        let meta = self.meta_mut(cref);
        if locked { *meta |= LOCKED } else { *meta &= !LOCKED }
    }

    pub fn delete(&mut self, cref: ClauseRef) {
        debug_assert!(!self.is_deleted(cref));
        *self.meta_mut(cref) |= DELETED;
        self.wasted += self.clause_words(self.len(cref));
        if !self.is_learnt(cref) {
            self.irredundant_lits -= self.len(cref);
        }
    }

    /// Literals in live irredundant clauses.
    pub fn irredundant_literals(&self) -> usize {
        self.irredundant_lits
    }

    /// Arena words scanned by database maintenance, including deleted clauses.
    pub fn arena_words(&self) -> usize {
        self.words.len()
    }

    /// Offset immediately after this clause, even if it has been deleted.
    pub fn next_offset(&self, cref: ClauseRef) -> usize {
        cref.raw() as usize + self.clause_words(self.len(cref))
    }

    /// All clause references in arena order, including deleted ones.
    pub fn refs(&self) -> impl Iterator<Item = ClauseRef> + '_ {
        let mut at = 0usize;
        std::iter::from_fn(move || {
            (at < self.words.len()).then(|| {
                let cref = ClauseRef(at as u32);
                at += self.clause_words(self.words[at] as usize);
                cref
            })
        })
    }

    pub fn wasted_fraction(&self) -> f64 {
        if self.words.is_empty() { 0.0 } else { self.wasted as f64 / self.words.len() as f64 }
    }

    /// Removes deleted clauses, preserving the order of live ones.
    pub fn compact(&mut self) -> Relocation {
        let mut new = Vec::with_capacity(self.words.len() - self.wasted);
        let mut old = std::mem::take(&mut self.words);
        let mut at = 0usize;
        while at < old.len() {
            let len = old[at] as usize;
            let size = self.clause_words(len);
            if old[at + 1] & DELETED == 0 {
                let new_at = new.len() as u32;
                new.extend_from_slice(&old[at..at + size]);
                old[at] = new_at;
            }
            at += size;
        }
        self.words = new;
        self.wasted = 0;
        Relocation { old }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lits(ns: &[i32]) -> Vec<Lit> {
        ns.iter().map(|&n| Lit::from_dimacs(n).unwrap()).collect()
    }

    #[test]
    fn compaction_relocates_live_clauses_in_order() {
        let mut db = ClauseDb::default();
        let a = db.alloc(&lits(&[1, 2, 3]), false, 0);
        let b = db.alloc(&lits(&[-1, 4]), true, 2);
        let c = db.alloc(&lits(&[5, -6, 7, 8]), true, 3);
        db.set_used(c, 2);
        db.delete(b);
        assert_eq!(db.refs().count(), 3);
        let reloc = db.compact();
        let (a2, c2) = (reloc.get(a), reloc.get(c));
        assert_eq!(db.lits(a2), lits(&[1, 2, 3]).as_slice());
        assert_eq!(db.lits(c2), lits(&[5, -6, 7, 8]).as_slice());
        assert!(db.is_learnt(c2) && db.used(c2) == 2 && db.lbd(c2) == 3);
        assert_eq!(db.refs().collect::<Vec<_>>(), [a2, c2]);
        assert_eq!(db.wasted_fraction(), 0.0);
    }

    #[test]
    fn cursor_layout_and_compaction_preserve_positions() {
        let mut db = ClauseDb::new(true);
        let short = db.alloc(&lits(&[1, 2]), false, 0);
        let long_lits = lits(&(1..=SAVED_POSITION_MIN_LEN as i32).collect::<Vec<_>>());
        let long = db.alloc(&long_lits, true, 2);
        let other = db.alloc(&lits(&[3, 4, 5]), true, 3);
        assert_eq!(long.raw() as usize, HEADER + 2);
        assert_eq!(other.raw() as usize, long.raw() as usize + HEADER + long_lits.len() + 1);
        db.set_saved_position(long, 9);
        db.delete(short);
        assert_eq!(db.refs().collect::<Vec<_>>(), [short, long, other]);
        let reloc = db.compact();
        let moved = reloc.get(long);
        assert_eq!(db.saved_position(moved), 9);
        assert_eq!(db.lits(moved), long_lits);
        assert_eq!(db.refs().collect::<Vec<_>>(), [moved, reloc.get(other)]);
    }

    #[test]
    #[should_panic(expected = "stale reference")]
    fn relocating_a_deleted_clause_panics() {
        let mut db = ClauseDb::default();
        let a = db.alloc(&lits(&[1, 2]), true, 2);
        db.delete(a);
        db.compact().get(a);
    }
}
