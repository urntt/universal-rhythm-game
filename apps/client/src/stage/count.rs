//! Optional sampling of chart geometry after clipping, opacity and batch limits.

use urg_renderer::batch::{Batch, STRIDE};
use urg_urc::ObjectId;

/// Scratch space reused when sampling the number of distinct notes in a drawn frame.
///
/// Count an object if a submitted shape's rotated bounding box intersects the viewport.
/// This is a conservative view of visibility. It does not test pixel-level occlusion.
#[derive(Default)]
pub struct NoteCounter {
    ids: Vec<ObjectId>,
    pub(super) inset: [f64; 2],
}

impl NoteCounter {
    /// Number of distinct chart notes in the last sampled frame, including visible fake notes.
    pub fn count(&self) -> usize {
        self.ids.len()
    }

    pub(super) fn clear(&mut self) {
        self.ids.clear();
        self.inset = [0.0; 2];
    }

    pub(super) fn observe(&mut self, id: ObjectId, batch: &Batch, first: usize, size: [f64; 2]) {
        let (shapes, _) = batch.data().as_chunks::<STRIDE>();
        if shapes[first..].iter().any(|shape| overlaps(shape, size, self.inset)) {
            self.ids.push(id);
        }
    }

    pub(super) fn finish(&mut self) {
        // Slide heads, paths and stars can occupy different layers, including several
        // non-adjacent instances for the same ID. Never index storage by a file-supplied ID.
        self.ids.sort_unstable();
        self.ids.dedup();
    }
}

fn overlaps(shape: &[f32; STRIDE], [width, height]: [f64; 2], [left, top]: [f64; 2]) -> bool {
    let x = f64::from(shape[0]);
    let y = f64::from(shape[1]);
    let cos = f64::from(shape[2]).abs();
    let sin = f64::from(shape[3]).abs();
    let w = f64::from(shape[4]);
    let h = f64::from(shape[5]);
    let dx = cos * w + sin * h;
    let dy = sin * w + cos * h;
    shape[11] > 0.0 && x + dx > left && y + dy > top && x - dx < width - left && y - dy < height - top
}

#[cfg(test)]
mod tests {
    use urg_renderer::batch::{MAX_INSTANCES, Paint, Point};

    use super::*;

    const VIEW: [f64; 2] = [100.0, 60.0];
    const COLOR: Paint = Paint::hex(0xffffff);

    #[test]
    fn clipping_and_rotation_are_checked_on_the_instances_of_each_object() {
        let mut notes = NoteCounter::default();
        let mut batch = Batch::default();
        for (id, x, y, angle, opacity) in [
            (1, -4.0, 10.0, 0.0, 1.0),
            (2, -4.0, 10.0, 90.0, 1.0),
            (3, 25.0, 25.0, 0.0, 0.0),
            (4, 25.0, 64.0, 0.0, 1.0),
            (5, 104.0, 15.0, 45.0, 1.0),
            (6, 109.0, 25.0, 45.0, 1.0),
            (7, 50.0, 71.0, 90.0, 1.0),
            (8, 101.0, -1.0, 0.0, 0.5),
            (1, 10.0, 10.0, 0.0, 1.0),
        ] {
            let first = batch.instances();
            batch.rect(Point(x, y), [20.0, 4.0], angle, 0.0, COLOR.fade(opacity));
            notes.observe(ObjectId(id), &batch, first, VIEW);
        }
        notes.finish();
        assert_eq!(notes.ids, [ObjectId(1), ObjectId(5), ObjectId(8)]);
    }

    #[test]
    fn pillarbox_and_letterbox_margins_clip_notes_until_the_next_frame() {
        let mut notes = NoteCounter {
            inset: [20.0, 10.0],
            ..Default::default()
        };
        let mut batch = Batch::default();
        for (id, x, y) in [(1, 10.0, 25.0), (2, 50.0, 8.0), (3, 90.0, 25.0), (4, 60.0, 51.0)] {
            let first = batch.instances();
            batch.rect(Point(x, y), [20.0, 4.0], 0.0, 0.0, COLOR);
            notes.observe(ObjectId(id), &batch, first, VIEW);
        }
        assert_eq!(notes.ids, [ObjectId(4)]);
        notes.clear();
        notes.observe(ObjectId(5), &batch, 0, VIEW);
        assert_eq!(notes.ids, [ObjectId(5)]);
    }

    #[test]
    fn a_partially_drawn_note_counts_but_a_note_past_the_budget_does_not() {
        let mut notes = NoteCounter::default();
        let mut batch = Batch::default();
        for _ in 0..MAX_INSTANCES - 1 {
            batch.circle(Point(1.0, 1.0), 1.0, COLOR);
        }
        for id in [u64::MAX, 9] {
            let first = batch.instances();
            for _ in 0..2 {
                batch.circle(Point(1.0, 1.0), 1.0, COLOR);
            }
            notes.observe(ObjectId(id), &batch, first, VIEW);
        }
        notes.finish();
        assert!(batch.is_truncated());
        assert_eq!(notes.ids, [ObjectId(u64::MAX)]);
    }
}
