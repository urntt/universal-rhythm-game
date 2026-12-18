//! What to do with a song package that is already in the library, and the batch import's "apply this to every
//! conflict of the same kind" (D181), as VISION's duplicate imports and versions describe them.
//!
//! [`conflict`] turns what the host found, whether the file is byte for byte the same and how the charts compare
//! ([`urg_urc::matching::compare`]), into a [`Conflict`] to ask about, or none when the package simply imports on its
//! own. Each conflict offers its [`Choice`]s in the order to show them, the recommended one first:
//!
//! | Conflict | Offered, recommended first |
//! | --- | --- |
//! | [`Conflict::SameFile`]: the same file, or the same charts, metadata and resources | skip, keep both |
//! | [`Conflict::SameCharts`]: the same charts with other metadata or resources | update, keep both, skip |
//! | [`Conflict::PartlyChanged`]: some levels changed, were added or were removed | update, keep both, skip |
//! | [`Conflict::SameTitle`]: no chart in common, the same title | keep both, update, skip |
//!
//! Updating keeps the scores of the levels whose content did not change, because scores follow the content hash.
//! A package with the same title and other charts is kept apart unless the player says it is a new version, so a
//! different song of the same name never replaces another. The same charts from another source come up as
//! [`Conflict::SameCharts`]; whichever the player picks, scores are shared by level and each package keeps its
//! source.
//!
//! A [`Batch`] remembers the answers the player gave for all conflicts of a kind, so the rest of the batch asks no
//! more.
//!
//! ```
//! use urg_library::imports::{Batch, Choice, Conflict};
//!
//! let mut batch = Batch::default();
//! assert_eq!(batch.remembered(Conflict::SameFile), None);
//! batch.answer(Conflict::SameFile, Choice::Skip, true)?;
//! assert_eq!(batch.remembered(Conflict::SameFile), Some(Choice::Skip));
//! assert_eq!(batch.remembered(Conflict::SameTitle), None);
//! # Ok::<(), urg_library::imports::ImportError>(())
//! ```

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use urg_urc::matching::{ImportCase, ImportMatch};

/// A kind of duplicate that needs the player's choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Conflict {
    /// The file is byte for byte one already in the library, or its charts, metadata and resources all are.
    SameFile,
    /// Every chart is one already in the library, but the metadata or the resources differ.
    SameCharts,
    /// Some levels are the same and others changed, were added or were removed.
    PartlyChanged,
    /// No chart is the same, but the title is.
    SameTitle,
}

/// What to do with the incoming package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// Leave the library as it is.
    Skip,
    /// Replace the package in the library with the incoming one, keeping the scores of unchanged levels.
    Update,
    /// Import the incoming package as a package of its own next to the old one.
    KeepBoth,
}

/// A choice that the conflict does not offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportError {
    /// The conflict.
    pub conflict: Conflict,
    /// The choice it does not offer.
    pub choice: Choice,
}

impl fmt::Display for ImportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?} is not offered for {:?}", self.choice, self.conflict)
    }
}

impl std::error::Error for ImportError {}

impl Conflict {
    /// The choices offered, the recommended one first.
    pub fn choices(self) -> &'static [Choice] {
        match self {
            Self::SameFile => &[Choice::Skip, Choice::KeepBoth],
            Self::SameCharts | Self::PartlyChanged => &[Choice::Update, Choice::KeepBoth, Choice::Skip],
            Self::SameTitle => &[Choice::KeepBoth, Choice::Update, Choice::Skip],
        }
    }

    /// The recommended choice.
    pub fn recommended(self) -> Choice {
        self.choices()[0]
    }
}

/// The conflict to ask about for a package whose file is byte for byte one in the library (`is_same_file`) and whose
/// charts compare to the closest package in the library as `found`, or none when it imports on its own.
pub fn conflict(is_same_file: bool, found: Option<&ImportMatch>) -> Option<Conflict> {
    if is_same_file {
        return Some(Conflict::SameFile);
    }
    let found = found?;
    match found.case {
        ImportCase::SameContent if !found.metadata_differs && !found.resources_differ => Some(Conflict::SameFile),
        ImportCase::SameContent => Some(Conflict::SameCharts),
        ImportCase::PartlyChanged => Some(Conflict::PartlyChanged),
        ImportCase::SameTitle => Some(Conflict::SameTitle),
        ImportCase::Different => None,
    }
}

/// The answers given for whole kinds of conflict in one batch import.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Batch(BTreeMap<Conflict, Choice>);

impl Batch {
    /// The choice given for every conflict of this kind, so the player is not asked again. A saved batch read back
    /// with a choice that the conflict does not offer remembers nothing for it, and the player is asked (D356).
    pub fn remembered(&self, conflict: Conflict) -> Option<Choice> {
        self.0
            .get(&conflict)
            .copied()
            .filter(|choice| conflict.choices().contains(choice))
    }

    /// Takes the player's `choice` for one conflict, and for the rest of the batch too when `for_all` is set.
    ///
    /// # Errors
    ///
    /// [`ImportError`] for a choice that the conflict does not offer, which changes nothing.
    pub fn answer(&mut self, conflict: Conflict, choice: Choice, for_all: bool) -> Result<Choice, ImportError> {
        if !conflict.choices().contains(&choice) {
            return Err(ImportError { conflict, choice });
        }
        if for_all {
            self.0.insert(conflict, choice);
        }
        Ok(choice)
    }

    /// Forgets the answer for a kind of conflict, to ask again.
    pub fn forget(&mut self, conflict: Conflict) {
        self.0.remove(&conflict);
    }
}
