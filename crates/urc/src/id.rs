//! Stable identifiers for objects inside a chart.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The identifier of a note, judgment line or other object inside one chart.
///
/// IDs are unique within a chart and stay the same when the chart is edited and saved again, so that conversion
/// reports, undo history and editor selections can refer to an object across sessions. They are not reused after an
/// object is deleted within the same editing session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct ObjectId(pub u64);

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// A chart already used its last possible object ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("no unused object ID remains above the chart's highest ID")]
pub struct IdExhausted;

/// Hands out increasing object IDs. Keep the highest ID, not its successor, so the final ID remains usable.
#[derive(Debug, Clone, Default)]
pub struct IdAllocator {
    last: u64,
}

impl IdAllocator {
    /// Creates an allocator whose first ID is 1.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an allocator that continues after `last`. The allocator can be exhausted at construction.
    pub fn after(last: Option<ObjectId>) -> Self {
        Self {
            last: last.map_or(0, |id| id.0),
        }
    }

    /// Returns the next unused ID.
    ///
    /// # Errors
    ///
    /// Returns [`IdExhausted`] after [`u64::MAX`]. An exhausted allocator stays exhausted.
    pub fn allocate(&mut self) -> Result<ObjectId, IdExhausted> {
        self.last = self.last.checked_add(1).ok_or(IdExhausted)?;
        Ok(ObjectId(self.last))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocation_starts_at_one_even_with_a_default_or_zero_seed() {
        for mut ids in [
            IdAllocator::new(),
            IdAllocator::default(),
            IdAllocator::after(None),
            IdAllocator::after(Some(ObjectId(0))),
        ] {
            assert_eq!(ids.allocate(), Ok(ObjectId(1)));
            assert_eq!(ids.allocate(), Ok(ObjectId(2)));
        }
    }

    #[test]
    fn the_last_id_is_usable_exactly_once() {
        let mut ids = IdAllocator::after(Some(ObjectId(u64::MAX - 1)));
        assert_eq!(ids.allocate(), Ok(ObjectId(u64::MAX)));
        assert_eq!(ids.allocate(), Err(IdExhausted));
        assert_eq!(ids.allocate(), Err(IdExhausted));
        assert_eq!(
            IdAllocator::after(Some(ObjectId(u64::MAX))).allocate(),
            Err(IdExhausted)
        );
    }
}
