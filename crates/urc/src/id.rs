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

/// Hands out increasing object IDs.
#[derive(Debug, Clone, Default)]
pub struct IdAllocator {
    next: u64,
}

impl IdAllocator {
    /// Creates an allocator whose first ID is 1.
    pub fn new() -> Self {
        Self { next: 1 }
    }

    /// Creates an allocator that continues after `last`.
    pub fn after(last: Option<ObjectId>) -> Self {
        Self {
            next: last.map_or(1, |id| id.0 + 1),
        }
    }

    /// Returns a new ID.
    pub fn allocate(&mut self) -> ObjectId {
        let id = ObjectId(self.next.max(1));
        self.next = id.0 + 1;
        id
    }
}
