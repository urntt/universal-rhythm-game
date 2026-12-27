//! Bookmarks on the progress bar.

use crate::PlaybackError;

/// How close two positions may be, in seconds, and still be the same bookmark: about a sixteenth of a frame at 60
/// frames a second, so a second press on the same spot names that bookmark again rather than adding another.
pub const SAME_BOOKMARK: f64 = 0.001;

/// A named position in a song.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Bookmark {
    /// The song position in seconds.
    pub position: f64,
    /// The name the player gave it. It may be empty.
    pub label: String,
}

/// The bookmarks of one chart, in order of position, for marking spots on the progress bar and jumping between
/// them, as VISION's progress bar and practice records need. Saving them with the rest of a practice record is the
/// host's: [`Bookmarks::list`] and [`Bookmarks::from_list`] give and take them in order.
///
/// ```
/// use urg_playback::Bookmarks;
///
/// let mut bookmarks = Bookmarks::new();
/// bookmarks.add(30.0, "chorus").unwrap();
/// bookmarks.add(12.5, "verse").unwrap();
/// // A second press on the same spot renames it.
/// assert!(!bookmarks.add(30.0004, "drop").unwrap());
/// assert_eq!(bookmarks.list().len(), 2);
/// assert_eq!(bookmarks.next_after(12.5).unwrap().label, "drop");
/// assert_eq!(bookmarks.previous_before(20.0).unwrap().position, 12.5);
/// ```
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bookmarks {
    marks: Vec<Bookmark>,
}

impl Bookmarks {
    /// No bookmarks.
    pub const fn new() -> Self {
        Self { marks: Vec::new() }
    }

    /// Bookmarks read back from a saved list, in any order. Positions within [`SAME_BOOKMARK`] of one another are
    /// kept once, with the label that comes last.
    ///
    /// # Errors
    ///
    /// [`PlaybackError::NotFinite`] when a position is not a finite number.
    pub fn from_list(list: impl IntoIterator<Item = Bookmark>) -> Result<Self, PlaybackError> {
        let mut bookmarks = Self::new();
        for mark in list {
            bookmarks.add(mark.position, mark.label)?;
        }
        Ok(bookmarks)
    }

    /// The bookmarks in order of position.
    pub fn list(&self) -> &[Bookmark] {
        &self.marks
    }

    /// Adds a bookmark at `position`, or renames the one already within [`SAME_BOOKMARK`] of it. Gives whether a new
    /// bookmark was added.
    ///
    /// # Errors
    ///
    /// [`PlaybackError::NotFinite`] when `position` is not a finite number.
    pub fn add(&mut self, position: f64, label: impl Into<String>) -> Result<bool, PlaybackError> {
        if !position.is_finite() {
            return Err(PlaybackError::NotFinite(position));
        }
        let label = label.into();
        if let Some(index) = self.nearest(position, SAME_BOOKMARK) {
            self.marks[index].label = label;
            return Ok(false);
        }
        let index = self.marks.partition_point(|mark| mark.position < position);
        self.marks.insert(index, Bookmark { position, label });
        Ok(true)
    }

    /// The closest bookmark within `tolerance` seconds, preferring the earlier bookmark on ties.
    /// Use its position to identify the selected item across edits to a saved list.
    pub fn get_near(&self, position: f64, tolerance: f64) -> Option<&Bookmark> {
        self.nearest(position, tolerance).map(|index| &self.marks[index])
    }

    /// Removes and gives the bookmark nearest `position`, if one is within `tolerance` seconds of it, so that a tap
    /// on the progress bar can remove the mark under the finger.
    pub fn remove_near(&mut self, position: f64, tolerance: f64) -> Option<Bookmark> {
        self.nearest(position, tolerance).map(|index| self.marks.remove(index))
    }

    /// The first bookmark after `position`, past one at `position` itself, for jumping to the next mark.
    pub fn next_after(&self, position: f64) -> Option<&Bookmark> {
        let index = self
            .marks
            .partition_point(|mark| mark.position <= position + SAME_BOOKMARK);
        self.marks.get(index)
    }

    /// The last bookmark before `position`, past one at `position` itself, for jumping to the previous mark.
    pub fn previous_before(&self, position: f64) -> Option<&Bookmark> {
        let index = self
            .marks
            .partition_point(|mark| mark.position < position - SAME_BOOKMARK);
        index.checked_sub(1).map(|index| &self.marks[index])
    }

    /// The bookmarks from `start` up to but not including `end`, such as the ones in view on a zoomed timeline.
    pub fn in_range(&self, start: f64, end: f64) -> &[Bookmark] {
        let first = self.marks.partition_point(|mark| mark.position < start);
        let last = self.marks.partition_point(|mark| mark.position < end).max(first);
        &self.marks[first..last]
    }

    /// The index of the bookmark nearest `position` within `tolerance`, the earlier of two at the same distance.
    fn nearest(&self, position: f64, tolerance: f64) -> Option<usize> {
        if !position.is_finite() || tolerance.is_nan() || tolerance < 0.0 {
            return None;
        }
        let after = self.marks.partition_point(|mark| mark.position < position);
        [after.checked_sub(1), Some(after)]
            .into_iter()
            .flatten()
            .filter(|&index| index < self.marks.len())
            .map(|index| (index, (self.marks[index].position - position).abs()))
            .filter(|&(_, distance)| distance <= tolerance)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn marks(positions: &[f64]) -> Bookmarks {
        let mut bookmarks = Bookmarks::new();
        for &position in positions {
            bookmarks.add(position, format!("{position}")).unwrap();
        }
        bookmarks
    }

    #[test]
    fn add_keeps_order_and_merges_the_same_spot() {
        let mut bookmarks = marks(&[5.0, 1.0, 3.0]);
        assert_eq!(
            bookmarks.list().iter().map(|mark| mark.position).collect::<Vec<_>>(),
            [1.0, 3.0, 5.0]
        );
        assert!(!bookmarks.add(2.9995, "again").unwrap());
        assert_eq!(bookmarks.list()[1].label, "again");
        assert_eq!(bookmarks.list()[1].position, 3.0);
        assert!(matches!(bookmarks.add(f64::NAN, ""), Err(PlaybackError::NotFinite(_))));
    }

    #[test]
    fn next_and_previous_skip_the_mark_underfoot() {
        let bookmarks = marks(&[1.0, 3.0, 5.0]);
        assert_eq!(bookmarks.next_after(3.0).unwrap().position, 5.0);
        assert_eq!(bookmarks.next_after(2.0).unwrap().position, 3.0);
        assert!(bookmarks.next_after(5.0).is_none());
        assert_eq!(bookmarks.previous_before(3.0).unwrap().position, 1.0);
        assert_eq!(bookmarks.previous_before(3.5).unwrap().position, 3.0);
        assert!(bookmarks.previous_before(1.0).is_none());
    }

    #[test]
    fn selecting_a_bookmark_preserves_the_list_and_breaks_ties_like_removal() {
        let step = 1.0 / 2048.0;
        let mut saved = marks(&[1.0, 1.0 + 4.0 * step]);
        assert_eq!(saved.get_near(1.0 + 2.0 * step, SAME_BOOKMARK), saved.list().first());
        let position = 1.0 + 3.0 * step;
        let selected = saved.get_near(position, SAME_BOOKMARK).cloned();
        assert_eq!(selected.as_ref(), saved.list().last());
        assert!(saved.get_near(position, 0.0).is_none());
        assert!(saved.get_near(f64::NAN, SAME_BOOKMARK).is_none());
        assert_eq!(saved.remove_near(position, SAME_BOOKMARK), selected);
    }

    #[test]
    fn remove_near_takes_the_closest_within_reach() {
        let mut bookmarks = marks(&[1.0, 3.0, 5.0]);
        assert!(bookmarks.remove_near(4.0, 0.5).is_none());
        assert_eq!(bookmarks.remove_near(4.2, 1.0).unwrap().position, 5.0);
        assert_eq!(bookmarks.remove_near(2.0, 1.0).unwrap().position, 1.0);
        assert!(bookmarks.remove_near(3.0, f64::NAN).is_none());
        assert_eq!(bookmarks.list().len(), 1);
    }

    #[test]
    fn in_range_and_from_list() {
        let bookmarks = marks(&[1.0, 3.0, 5.0]);
        assert_eq!(bookmarks.in_range(1.0, 5.0).len(), 2);
        assert!(bookmarks.in_range(5.0, 1.0).is_empty());
        let saved = bookmarks.list().iter().rev().cloned();
        assert_eq!(Bookmarks::from_list(saved).unwrap(), bookmarks);
        let bad = [Bookmark {
            position: f64::INFINITY,
            label: String::new(),
        }];
        assert!(Bookmarks::from_list(bad).is_err());
    }

    proptest! {
        #[test]
        fn bookmarks_stay_sorted_and_apart(positions in proptest::collection::vec(-100.0..100.0f64, 0..40)) {
            let bookmarks = marks(&positions);
            for pair in bookmarks.list().windows(2) {
                prop_assert!(pair[1].position - pair[0].position > SAME_BOOKMARK);
            }
        }
    }
}
