//! URC format versions.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

/// A `major.minor` URC format version.
///
/// A reader accepts any minor version of the major version it implements. Newer minor versions only add optional
/// fields: this crate reads the fields it knows and keeps the rest for saving (see [`compat`](crate::compat)).
/// A different major version is rejected by validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FormatVersion {
    /// Incremented for changes that older readers cannot read correctly.
    pub major: u16,
    /// Incremented for additions that older readers can safely ignore.
    pub minor: u16,
}

/// The URC format version used for new documents. Saving an existing document retains its version.
pub const CURRENT_VERSION: FormatVersion = FormatVersion { major: 0, minor: 1 };

/// A format version that is not `major.minor`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("`{0}` is not a URC format version such as `0.1`")]
pub struct ParseVersionError(String);

impl fmt::Display for FormatVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

impl FromStr for FormatVersion {
    type Err = ParseVersionError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let error = || ParseVersionError(text.to_owned());
        let (major, minor) = text.split_once('.').ok_or_else(error)?;
        Ok(Self {
            major: major.parse().map_err(|_| error())?,
            minor: minor.parse().map_err(|_| error())?,
        })
    }
}

impl Serialize for FormatVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for FormatVersion {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

impl FormatVersion {
    /// Returns `true` when this crate can read documents of `self`.
    pub fn is_readable(self) -> bool {
        self.major == CURRENT_VERSION.major
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for FormatVersion {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "FormatVersion".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "A `major.minor` format version.",
            "type": "string",
            "pattern": "^[0-9]+\\.[0-9]+$"
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{FormatVersion, ParseVersionError};

    #[test]
    fn a_version_needs_a_major_and_a_minor_number() {
        assert_eq!(
            "0.1".parse::<FormatVersion>().map(|version| version.to_string()),
            Ok("0.1".to_owned())
        );
        for text in ["1", "a.1", "1.b"] {
            assert_eq!(text.parse::<FormatVersion>(), Err(ParseVersionError(text.to_owned())));
        }
        assert_eq!(
            ParseVersionError("1".into()).to_string(),
            "`1` is not a URC format version such as `0.1`"
        );
    }
}
