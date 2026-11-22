//! Binary max-heap of variable indices keyed by an external activity array.

const ABSENT: u32 = u32::MAX;

#[derive(Default)]
pub(crate) struct VarHeap {
    heap: Vec<u32>,
    /// Position of each variable in `heap`, or `ABSENT`.
    position: Vec<u32>,
}

impl VarHeap {
    pub fn grow(&mut self, num_vars: usize) {
        self.position.resize(num_vars, ABSENT);
    }

    #[inline]
    pub fn contains(&self, var: u32) -> bool {
        self.position[var as usize] != ABSENT
    }

    pub fn len(&self) -> usize {
        self.heap.len()
    }

    /// The variable at heap slot `index` (for random selection).
    pub fn at(&self, index: usize) -> u32 {
        self.heap[index]
    }

    pub fn insert(&mut self, var: u32, activity: &[f64]) {
        debug_assert!(!self.contains(var));
        self.position[var as usize] = self.heap.len() as u32;
        self.heap.push(var);
        self.sift_up(self.heap.len() - 1, activity);
    }

    /// Restores heap order after `var`'s activity increased.
    #[inline]
    pub fn increased(&mut self, var: u32, activity: &[f64]) {
        if self.contains(var) {
            self.sift_up(self.position[var as usize] as usize, activity);
        }
    }

    pub fn pop_max(&mut self, activity: &[f64]) -> Option<u32> {
        let top = *self.heap.first()?;
        let last = self.heap.pop().expect("nonempty");
        self.position[top as usize] = ABSENT;
        if !self.heap.is_empty() {
            self.heap[0] = last;
            self.position[last as usize] = 0;
            self.sift_down(0, activity);
        }
        Some(top)
    }

    fn sift_up(&mut self, mut i: usize, activity: &[f64]) {
        let var = self.heap[i];
        let score = activity[var as usize];
        while i > 0 {
            let parent = (i - 1) / 2;
            let p = self.heap[parent];
            if activity[p as usize] >= score {
                break;
            }
            self.heap[i] = p;
            self.position[p as usize] = i as u32;
            i = parent;
        }
        self.heap[i] = var;
        self.position[var as usize] = i as u32;
    }

    fn sift_down(&mut self, mut i: usize, activity: &[f64]) {
        let var = self.heap[i];
        let score = activity[var as usize];
        let n = self.heap.len();
        loop {
            let left = 2 * i + 1;
            if left >= n {
                break;
            }
            let left_var = self.heap[left];
            let left_score = activity[left_var as usize];
            let right = left + 1;
            let (child, c, child_score) = if right < n {
                let right_var = self.heap[right];
                let right_score = activity[right_var as usize];
                if right_score > left_score { (right, right_var, right_score) } else { (left, left_var, left_score) }
            } else {
                (left, left_var, left_score)
            };
            if child_score <= score {
                break;
            }
            self.heap[i] = c;
            self.position[c as usize] = i as u32;
            i = child;
        }
        self.heap[i] = var;
        self.position[var as usize] = i as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pops_in_activity_order_after_updates() {
        let mut activity = vec![3.0, 1.0, 4.0, 1.5, 9.0, 2.6];
        let mut heap = VarHeap::default();
        heap.grow(activity.len());
        for v in 0..activity.len() as u32 {
            heap.insert(v, &activity);
        }
        activity[1] = 10.0;
        heap.increased(1, &activity);
        let mut order = Vec::new();
        while let Some(v) = heap.pop_max(&activity) {
            order.push(v);
        }
        assert_eq!(order, [1, 4, 2, 0, 5, 3]);
        assert!((0..6).all(|v| !heap.contains(v)));
    }
}
