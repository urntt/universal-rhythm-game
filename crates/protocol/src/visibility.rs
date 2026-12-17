//! Who can open a chart on a server (D194), as VISION's share links and chart visibility describe it.
//!
//! A charter picks one of four [`Visibility`] levels. Public charts are listed in the public library and open for
//! everyone. Link-only charts are not listed, but anyone with the link, signed in or not, can open them. Charts for
//! chosen users open only for the charter and the users granted access; forwarding the link grants nothing. Private
//! charts open only for the charter. [`Access::can_open`] applies these rules; a share link never carries
//! permissions, so the server checks them when the link is opened.
//!
//! Review is the server's rule. The official server reviews a chart only when it is listed publicly, so a charter
//! can invite friends by link first; [`Review::OnPublic`] is that rule and the default. A self-hosted server can
//! review nothing or every chart others can open.
//!
//! ```
//! use urg_protocol::visibility::{Access, Review, Viewer, Visibility};
//!
//! let mut access = Access::new("rin", Visibility::Unlisted);
//! assert!(access.can_open(Viewer::Guest, true));
//! assert!(!access.can_open(Viewer::Guest, false));
//! assert!(!access.is_listed());
//!
//! access.visibility = Visibility::Users;
//! access.granted.insert("len".into());
//! assert!(access.can_open(Viewer::User("len"), true));
//! assert!(!access.can_open(Viewer::User("miku"), true));
//!
//! assert!(Review::OnPublic.needs_review(Visibility::Users, Visibility::Public, false));
//! assert!(!Review::OnPublic.needs_review(Visibility::Private, Visibility::Unlisted, false));
//! ```

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Who can find and open a chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// Everyone can search for it in the public library, open it and share it.
    Public,
    /// Not listed; anyone with the link can open it.
    Unlisted,
    /// Only the charter and the users granted access; a forwarded link grants nothing.
    Users,
    /// Only the charter.
    Private,
}

impl Visibility {
    /// Every level, from the widest to the narrowest.
    pub const ALL: [Self; 4] = [Self::Public, Self::Unlisted, Self::Users, Self::Private];

    /// Whether people other than the charter and granted users can open it.
    pub const fn is_open_to_others(self) -> bool {
        matches!(self, Self::Public | Self::Unlisted)
    }
}

/// Who is asking to open a chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Viewer<'a> {
    /// Someone not signed in.
    Guest,
    /// A signed-in user, by account name on this server.
    User(&'a str),
}

/// A chart's visibility, its charter and the users granted access, on one server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Access {
    /// The charter's account on this server.
    pub owner: String,
    /// Who can find and open it.
    pub visibility: Visibility,
    /// The users granted access, used while the visibility is [`Visibility::Users`]. Kept when the visibility
    /// changes, so switching back restores the same list.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub granted: BTreeSet<String>,
}

impl Access {
    /// A chart by `owner` with no users granted access.
    pub fn new(owner: impl Into<String>, visibility: Visibility) -> Self {
        Self {
            owner: owner.into(),
            visibility,
            granted: BTreeSet::new(),
        }
    }

    /// Whether `viewer` can open the chart, `via_link` when they came from a share link rather than by browsing or
    /// searching. The charter can always open it.
    pub fn can_open(&self, viewer: Viewer<'_>, via_link: bool) -> bool {
        if let Viewer::User(name) = viewer
            && name == self.owner
        {
            return true;
        }
        match self.visibility {
            Visibility::Public => true,
            Visibility::Unlisted => via_link,
            Visibility::Users => matches!(viewer, Viewer::User(name) if self.granted.contains(name)),
            Visibility::Private => false,
        }
    }

    /// Whether the chart appears when others browse or search the public library.
    pub fn is_listed(&self) -> bool {
        self.visibility == Visibility::Public
    }
}

/// When a server reviews a chart before others can open it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Review {
    /// Only before it is listed publicly, as the official server does.
    #[default]
    OnPublic,
    /// Before anyone other than the charter and granted users can open it, by link or by listing.
    OnOpen,
    /// Never.
    Never,
}

impl Review {
    /// Whether changing a chart's visibility from `from` to `to` waits for review, given whether it already
    /// `passed` review for being listed. Narrowing never waits, and neither does going back to public after a
    /// review that already passed.
    pub fn needs_review(self, from: Visibility, to: Visibility, passed: bool) -> bool {
        if passed || from == to {
            return false;
        }
        match self {
            Self::OnPublic => to == Visibility::Public,
            Self::OnOpen => to.is_open_to_others() && !from.is_open_to_others(),
            Self::Never => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_level_opens_for_its_charter() {
        for visibility in Visibility::ALL {
            let access = Access::new("rin", visibility);
            assert!(access.can_open(Viewer::User("rin"), false), "{visibility:?}");
        }
    }

    #[test]
    fn levels_open_for_the_documented_viewers() {
        // Rows: level; columns: guest by link, guest browsing, granted user by link, other user by link.
        let expected = [
            (Visibility::Public, [true, true, true, true]),
            (Visibility::Unlisted, [true, false, true, true]),
            (Visibility::Users, [false, false, true, false]),
            (Visibility::Private, [false, false, false, false]),
        ];
        for (visibility, row) in expected {
            let mut access = Access::new("rin", visibility);
            access.granted.insert("len".into());
            let actual = [
                access.can_open(Viewer::Guest, true),
                access.can_open(Viewer::Guest, false),
                access.can_open(Viewer::User("len"), true),
                access.can_open(Viewer::User("miku"), true),
            ];
            assert_eq!(actual, row, "{visibility:?}");
            assert_eq!(access.is_listed(), visibility == Visibility::Public);
        }
    }

    #[test]
    fn granted_users_also_open_charts_they_browse_to() {
        let mut access = Access::new("rin", Visibility::Users);
        access.granted.insert("len".into());
        assert!(access.can_open(Viewer::User("len"), false));
    }

    #[test]
    fn review_follows_the_server_rule() {
        use Visibility::*;
        assert!(Review::OnPublic.needs_review(Private, Public, false));
        assert!(Review::OnPublic.needs_review(Unlisted, Public, false));
        assert!(!Review::OnPublic.needs_review(Unlisted, Public, true));
        assert!(!Review::OnPublic.needs_review(Public, Private, false));
        assert!(!Review::OnPublic.needs_review(Public, Public, false));
        assert!(Review::OnOpen.needs_review(Users, Unlisted, false));
        assert!(Review::OnOpen.needs_review(Private, Public, false));
        assert!(!Review::OnOpen.needs_review(Unlisted, Public, false));
        assert!(!Review::OnOpen.needs_review(Private, Users, false));
        for from in Visibility::ALL {
            for to in Visibility::ALL {
                assert!(!Review::Never.needs_review(from, to, false));
            }
        }
        assert_eq!(Review::default(), Review::OnPublic);
    }

    #[test]
    fn access_round_trips_through_json() {
        let mut access = Access::new("rin", Visibility::Users);
        access.granted.insert("len".into());
        let json = serde_json::to_value(&access).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"owner": "rin", "visibility": "users", "granted": ["len"]})
        );
        assert_eq!(serde_json::from_value::<Access>(json).unwrap(), access);
        let bare: Access = serde_json::from_str(r#"{"owner": "a", "visibility": "unlisted"}"#).unwrap();
        assert!(bare.granted.is_empty());
    }
}
