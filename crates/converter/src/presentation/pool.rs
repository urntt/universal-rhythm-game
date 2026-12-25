//! First-fit reuse of helper lines while preserving their allocation order in the output.

/// Helper lines indexed by their next available time.
pub(super) struct Pool<T> {
    entries: Vec<T>,
    // One leaf per helper in allocation order. Each internal node holds its earliest release.
    // Index zero is unused. Empty slots never satisfy a finite request.
    ready: Vec<f64>,
}

impl<T> Pool<T> {
    /// Start with one unoccupied leaf.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            ready: vec![f64::INFINITY; 2],
        }
    }

    /// Reserve the lowest numbered available helper for [start, end), preserving IDs and draw order.
    /// Long Touch Holds can release later than subsequent notes, so a FIFO alone would miss reusable lines.
    pub fn take(&mut self, start: f64, end: f64, make: impl FnOnce(usize) -> T) -> &mut T {
        let capacity = self.ready.len() / 2;
        let index = if self.ready[1] <= start {
            // Prefer the earlier half whenever possible, even if a later line became free first.
            let mut node = 1;
            while node < capacity {
                node *= 2;
                if self.ready[node] > start {
                    node += 1;
                }
            }
            node - capacity
        } else {
            let index = self.entries.len();
            if index == capacity {
                // Move the leaves down one level and rebuild the minima only when doubling.
                self.ready.resize(4 * capacity, f64::INFINITY);
                self.ready.copy_within(capacity..2 * capacity, 2 * capacity);
                for node in (1..2 * capacity).rev() {
                    self.refresh(node);
                }
            }
            self.entries.push(make(index));
            index
        };

        let mut node = self.ready.len() / 2 + index;
        self.ready[node] = end;
        while node > 1 {
            node /= 2;
            self.refresh(node);
        }
        &mut self.entries[index]
    }

    /// Consume the helpers in allocation order.
    pub fn into_entries(self) -> impl Iterator<Item = T> {
        self.entries.into_iter()
    }

    fn refresh(&mut self, node: usize) {
        self.ready[node] = self.ready[node * 2].min(self.ready[node * 2 + 1]);
    }
}

#[cfg(test)]
mod tests {
    use super::Pool;
    use proptest::prelude::*;

    #[test]
    fn handles_simultaneous_starts_and_reuses_the_first_free_id_at_release() {
        let mut pool = Pool::new();
        for index in 0..1025 {
            let release = if index % 2 == 0 { 4.0 } else { 2.0 };
            assert_eq!(*pool.take(-0.125, release, |i| i), index);
        }
        for index in (1..1025).step_by(2) {
            assert_eq!(*pool.take(2.0, 3.0, |i| i), index);
        }
        for index in 0..1025 {
            assert_eq!(*pool.take(4.0, 5.0, |i| i), index);
        }
        assert_eq!(pool.entries, (0..1025).collect::<Vec<_>>());
    }

    proptest! {
        #[test]
        fn matches_linear_first_fit(times in prop::collection::vec((-16_i16..64, 0_i16..32), 1..256)) {
            let mut pool = Pool::new();
            let mut releases = Vec::new();
            for (at, length) in times {
                let mut first = releases.len();
                if let Some(index) = releases.iter().position(|&ready| ready <= at) {
                    first = index;
                    releases[first] = at + length;
                } else {
                    releases.push(at + length);
                }
                let actual = *pool.take(f64::from(at), f64::from(at + length), |i| i);
                prop_assert_eq!(actual, first);
                prop_assert_eq!(pool.entries.len(), releases.len());
            }
        }
    }
}
