//! Move-to-front variable order. The cursor is the newest potentially unassigned entry.
const NONE: usize = usize::MAX;

#[derive(Default)]
pub(crate) struct Vmtf {
    links: Vec<Link>,
    last: Option<usize>,
    cursor: Option<usize>,
    clock: u64,
}

struct Link {
    prev: usize,
    next: usize,
    stamp: u64,
}

impl Vmtf {
    pub fn grow(&mut self, n: usize) {
        while self.links.len() < n {
            let v = self.links.len();
            self.clock += 1;
            self.links.push(Link { prev: self.last.unwrap_or(NONE), next: NONE, stamp: self.clock });
            if let Some(last) = self.last {
                self.links[last].next = v;
            }
            self.last = Some(v);
            self.cursor = Some(v);
        }
    }

    pub fn stamp(&self, v: usize) -> u64 {
        self.links[v].stamp
    }

    pub fn bump(&mut self, v: usize, unassigned: bool) {
        if self.last == Some(v) {
            return;
        }
        let prev = self.links[v].prev;
        let next = self.links[v].next;
        if self.cursor == Some(v) {
            self.cursor = if prev == NONE { Some(next) } else { Some(prev) };
        }
        if prev != NONE {
            self.links[prev].next = next;
        }
        self.links[next].prev = prev;
        let last = self.last.unwrap();
        self.links[last].next = v;
        self.clock += 1;
        self.links[v] = Link { prev: last, next: NONE, stamp: self.clock };
        self.last = Some(v);
        if unassigned {
            self.cursor = Some(v);
        }
    }

    pub fn unassign(&mut self, v: usize) {
        if self.cursor.is_none_or(|c| self.stamp(c) < self.stamp(v)) {
            self.cursor = Some(v);
        }
    }

    pub fn reset_cursor(&mut self) {
        self.cursor = self.last;
    }

    pub fn pick(&mut self, vals: &[i8], eliminated: &[bool], representatives: &[sat_types::Lit]) -> Option<usize> {
        let mut current = self.cursor;
        while let Some(v) = current {
            if vals[2 * v] == 0 && !eliminated[v] && representatives[2 * v].var().index() == v {
                self.cursor = Some(v);
                return Some(v);
            }
            current = (self.links[v].prev != NONE).then_some(self.links[v].prev);
        }
        self.cursor = None;
        None
    }
}
