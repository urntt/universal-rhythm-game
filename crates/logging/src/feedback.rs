//! Feedback drafts, as VISION's built-in feedback centre describes them.
//!
//! A [`Draft`] is what the player writes before sending feedback: its [`Category`], title and text, the basic
//! environment the app fills in and the player may edit or delete, and its [`Attachment`]s. The host saves drafts
//! locally, so that feedback written offline waits until the player sends it. [`Draft::check`] says whether a draft
//! can be sent, and [`Draft::public_view`] gives what other players may read, which is also all that may be copied
//! to a public GitHub issue.
//!
//! Attachments that may hold personal information (logs, reports, screenshots and recordings) stay private even
//! when the feedback is public, until the player confirms making that one attachment public. Nothing here sends
//! anything; [`Status`] only records what the server says about feedback already sent.
//!
//! ```
//! use urg_logging::feedback::{Attachment, AttachmentKind, Category, Draft, Visibility};
//!
//! let mut draft = Draft::new(Category::Bug, 0);
//! draft.title = "Holds end early after seeking".into();
//! draft.visibility = Visibility::Public;
//! draft.attachments.push(Attachment::new("urg.log", AttachmentKind::Log, 2048));
//! draft.attachments.push(Attachment::new("chart.urc", AttachmentKind::Chart, 4096));
//! assert!(draft.check().is_ok());
//! let public = draft.public_view().expect("the feedback is public");
//! assert_eq!(public.attachments.len(), 1);
//! assert_eq!(public.attachments[0].name, "chart.urc");
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The longest title, in characters.
pub const MAX_TITLE_CHARS: usize = 120;
/// The longest text, in characters.
pub const MAX_BODY_CHARS: usize = 20_000;
/// The most attachments one piece of feedback carries.
pub const MAX_ATTACHMENTS: usize = 10;
/// The most bytes all attachments of one piece of feedback hold together.
pub const MAX_ATTACHMENT_BYTES: u64 = 200 * 1024 * 1024;

/// What the feedback is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Something does not work as it should.
    Bug,
    /// A suggestion for a feature.
    Feature,
    /// A chart, format or device that does not work with URG.
    Compatibility,
    /// A mistake in a translation.
    Translation,
    /// Anything else.
    Other,
}

/// Who may read the feedback or an attachment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// Every player.
    Public,
    /// Only the player who sent it and the maintainers handling it.
    #[default]
    Private,
}

/// What an attachment is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKind {
    /// A run log.
    Log,
    /// A crash or diagnostic report.
    Report,
    /// A screenshot.
    Screenshot,
    /// A screen recording.
    Recording,
    /// An input replay.
    Replay,
    /// A chart file.
    Chart,
}

impl AttachmentKind {
    /// Whether this kind of attachment may hold personal information, so that it starts private: logs and reports
    /// may name paths and accounts even after redaction, and screenshots and recordings may show them.
    pub fn may_hold_personal_info(self) -> bool {
        matches!(self, Self::Log | Self::Report | Self::Screenshot | Self::Recording)
    }
}

/// A file sent with the feedback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    /// The file name to show.
    pub name: String,
    /// What it is.
    pub kind: AttachmentKind,
    /// Its size.
    pub bytes: u64,
    /// Whether it may hold personal information. Starts as [`AttachmentKind::may_hold_personal_info`] says; the
    /// player may mark a file as holding personal information, but not the other way round.
    pub has_personal_info: bool,
    /// Who may read it, or `None` to follow the feedback. Starts private for an attachment with personal
    /// information.
    pub visibility: Option<Visibility>,
}

impl Attachment {
    /// An attachment as the player added it: private if its kind may hold personal information, otherwise readable
    /// by whoever may read the feedback.
    pub fn new(name: impl Into<String>, kind: AttachmentKind, bytes: u64) -> Self {
        let has_personal_info = kind.may_hold_personal_info();
        Self {
            name: name.into(),
            kind,
            bytes,
            has_personal_info,
            visibility: has_personal_info.then_some(Visibility::Private),
        }
    }
}

/// Where the feedback goes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "to", content = "server")]
pub enum Destination {
    /// URG's own feedback centre.
    #[default]
    Official,
    /// A self-hosted server's feedback centre, by its address.
    Server(String),
}

/// Feedback the player is writing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    /// What it is about.
    pub category: Category,
    /// A one-line summary.
    pub title: String,
    /// What happened, or what the player suggests.
    #[serde(default)]
    pub body: String,
    /// Who may read it. Private until the player chooses public.
    #[serde(default)]
    pub visibility: Visibility,
    /// Where it goes.
    #[serde(default)]
    pub destination: Destination,
    /// Version, operating system and other basic facts, filled in by the app; the player may edit or delete any.
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    /// The files sent with it.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// When it was last saved, in milliseconds since the Unix epoch.
    pub saved_at: i64,
}

/// Why a draft cannot be sent, or an attachment cannot be made public.
#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize)]
#[serde(rename_all = "snake_case", tag = "problem")]
pub enum Problem {
    /// The title is empty or only spaces.
    #[error("the feedback needs a title")]
    EmptyTitle,
    /// The title is longer than [`MAX_TITLE_CHARS`].
    #[error("the title is longer than {MAX_TITLE_CHARS} characters")]
    TitleTooLong,
    /// The text is longer than [`MAX_BODY_CHARS`].
    #[error("the text is longer than {MAX_BODY_CHARS} characters")]
    BodyTooLong,
    /// More than [`MAX_ATTACHMENTS`] attachments.
    #[error("feedback carries at most {MAX_ATTACHMENTS} attachments")]
    TooManyAttachments,
    /// The attachments hold more than [`MAX_ATTACHMENT_BYTES`] together.
    #[error("the attachments are larger than {} MB together", MAX_ATTACHMENT_BYTES / 1024 / 1024)]
    AttachmentsTooLarge,
    /// There is no attachment at that index.
    #[error("there is no attachment {index}")]
    NoSuchAttachment {
        /// The index asked for.
        index: usize,
    },
    /// An attachment with personal information is public without the player confirming it.
    #[error("{name} may hold personal information, so making it public needs the player to confirm it")]
    NotConfirmed {
        /// The attachment's name.
        name: String,
    },
}

impl Draft {
    /// An empty private draft for URG's own feedback centre, saved at `now`.
    pub fn new(category: Category, now: i64) -> Self {
        Self {
            category,
            title: String::new(),
            body: String::new(),
            visibility: Visibility::Private,
            destination: Destination::Official,
            environment: BTreeMap::new(),
            attachments: Vec::new(),
            saved_at: now,
        }
    }

    /// Fills in the basic facts the app knows, keeping any the player already has; a fact the player deleted is
    /// filled in again only if the host passes it again.
    pub fn fill_environment(&mut self, facts: impl IntoIterator<Item = (String, String)>) {
        for (key, value) in facts {
            self.environment.entry(key).or_insert(value);
        }
    }

    /// Who may read the attachment at `index`, or `None` if there is none.
    pub fn attachment_visibility(&self, index: usize) -> Option<Visibility> {
        let attachment = self.attachments.get(index)?;
        Some(match (self.visibility, attachment.visibility) {
            (Visibility::Private, _) => Visibility::Private,
            (Visibility::Public, chosen) => chosen.unwrap_or(Visibility::Public),
        })
    }

    /// Sets who may read the attachment at `index`. Making an attachment with personal information public needs
    /// `is_confirmed`, which the host passes only after the player confirmed it for that attachment.
    ///
    /// # Errors
    ///
    /// [`Problem::NoSuchAttachment`] for an index past the end, and [`Problem::NotConfirmed`] for an attachment
    /// with personal information made public without confirmation.
    pub fn set_attachment_visibility(
        &mut self,
        index: usize,
        visibility: Visibility,
        is_confirmed: bool,
    ) -> Result<(), Problem> {
        let attachment = self
            .attachments
            .get_mut(index)
            .ok_or(Problem::NoSuchAttachment { index })?;
        if visibility == Visibility::Public && attachment.has_personal_info && !is_confirmed {
            return Err(Problem::NotConfirmed {
                name: attachment.name.clone(),
            });
        }
        attachment.visibility = Some(visibility);
        Ok(())
    }

    /// Whether the draft can be sent.
    ///
    /// # Errors
    ///
    /// The first [`Problem`] found, checking the title, the text, and the attachments' number and size.
    pub fn check(&self) -> Result<(), Problem> {
        if self.title.trim().is_empty() {
            return Err(Problem::EmptyTitle);
        }
        if self.title.chars().count() > MAX_TITLE_CHARS {
            return Err(Problem::TitleTooLong);
        }
        if self.body.chars().count() > MAX_BODY_CHARS {
            return Err(Problem::BodyTooLong);
        }
        if self.attachments.len() > MAX_ATTACHMENTS {
            return Err(Problem::TooManyAttachments);
        }
        let bytes = self
            .attachments
            .iter()
            .fold(0_u64, |total, attachment| total.saturating_add(attachment.bytes));
        if bytes > MAX_ATTACHMENT_BYTES {
            return Err(Problem::AttachmentsTooLarge);
        }
        Ok(())
    }

    /// What other players may read: `None` for private feedback, otherwise the feedback without its private
    /// attachments. This is also all that a maintainer may copy to a public GitHub issue.
    pub fn public_view(&self) -> Option<Draft> {
        if self.visibility == Visibility::Private {
            return None;
        }
        let mut view = self.clone();
        view.attachments = (0..self.attachments.len())
            .filter(|&index| self.attachment_visibility(index) == Some(Visibility::Public))
            .map(|index| self.attachments[index].clone())
            .collect();
        Some(view)
    }
}

/// Where feedback that was sent stands, as the server reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Waiting for a maintainer.
    Pending,
    /// A maintainer confirmed it.
    Confirmed,
    /// Being worked on.
    InProgress,
    /// Fixed or done.
    Resolved,
    /// Closed without a fix, for example as a duplicate.
    Closed,
}

impl Status {
    /// Whether the player who sent it may reopen it.
    pub fn can_reopen(self) -> bool {
        matches!(self, Self::Resolved | Self::Closed)
    }

    /// The status after the player reopens it, or `None` if it is still open.
    pub fn reopened(self) -> Option<Self> {
        self.can_reopen().then_some(Self::Pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Draft {
        let mut draft = Draft::new(Category::Bug, 5);
        draft.title = "Holds end early".into();
        draft
            .attachments
            .push(Attachment::new("urg.log", AttachmentKind::Log, 10));
        draft
            .attachments
            .push(Attachment::new("shot.png", AttachmentKind::Screenshot, 10));
        draft
            .attachments
            .push(Attachment::new("play.replay", AttachmentKind::Replay, 10));
        draft
    }

    #[test]
    fn a_new_draft_is_private_and_goes_to_the_official_server() {
        let draft = Draft::new(Category::Feature, 5);
        assert_eq!(draft.visibility, Visibility::Private);
        assert_eq!(draft.destination, Destination::Official);
        assert_eq!(draft.saved_at, 5);
        assert_eq!(draft.check(), Err(Problem::EmptyTitle));
    }

    #[test]
    fn private_feedback_keeps_every_attachment_private() {
        let draft = draft();
        assert_eq!(draft.attachment_visibility(2), Some(Visibility::Private));
        assert_eq!(draft.attachment_visibility(3), None);
        assert_eq!(draft.public_view(), None);
    }

    #[test]
    fn attachments_with_personal_information_stay_private_in_public_feedback() {
        let mut draft = draft();
        draft.visibility = Visibility::Public;
        assert_eq!(draft.attachment_visibility(0), Some(Visibility::Private));
        assert_eq!(draft.attachment_visibility(1), Some(Visibility::Private));
        assert_eq!(draft.attachment_visibility(2), Some(Visibility::Public));
        let names: Vec<_> = draft.public_view().map(|view| view.attachments).unwrap_or_default();
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].name, "play.replay");
    }

    #[test]
    fn making_a_personal_attachment_public_needs_confirmation() {
        let mut draft = draft();
        draft.visibility = Visibility::Public;
        assert_eq!(
            draft.set_attachment_visibility(1, Visibility::Public, false),
            Err(Problem::NotConfirmed {
                name: "shot.png".into()
            })
        );
        assert_eq!(
            draft.set_attachment_visibility(9, Visibility::Private, true),
            Err(Problem::NoSuchAttachment { index: 9 })
        );
        assert_eq!(draft.set_attachment_visibility(1, Visibility::Public, true), Ok(()));
        assert_eq!(draft.set_attachment_visibility(2, Visibility::Private, false), Ok(()));
        let view = draft.public_view().unwrap_or_else(|| Draft::new(Category::Other, 0));
        assert_eq!(
            view.attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            ["shot.png"]
        );
    }

    #[test]
    fn the_app_fills_the_environment_without_overwriting_the_player() {
        let mut draft = draft();
        draft.environment.insert("os".into(), "my laptop".into());
        draft.fill_environment([("os".into(), "Linux".into()), ("version".into(), "0.1.0".into())]);
        assert_eq!(draft.environment["os"], "my laptop");
        assert_eq!(draft.environment["version"], "0.1.0");
    }

    #[test]
    fn checks_limit_title_text_and_attachments() {
        let mut draft = draft();
        assert_eq!(draft.check(), Ok(()));
        draft.title = "   ".into();
        assert_eq!(draft.check(), Err(Problem::EmptyTitle));
        draft.title = "字".repeat(MAX_TITLE_CHARS);
        assert_eq!(draft.check(), Ok(()));
        draft.title.push('字');
        assert_eq!(draft.check(), Err(Problem::TitleTooLong));
        draft.title = "ok".into();
        draft.body = "x".repeat(MAX_BODY_CHARS + 1);
        assert_eq!(draft.check(), Err(Problem::BodyTooLong));
        draft.body.clear();
        draft.attachments = vec![Attachment::new("a", AttachmentKind::Chart, 1); MAX_ATTACHMENTS + 1];
        assert_eq!(draft.check(), Err(Problem::TooManyAttachments));
        draft.attachments = vec![Attachment::new("a", AttachmentKind::Chart, u64::MAX); 2];
        assert_eq!(draft.check(), Err(Problem::AttachmentsTooLarge));
    }

    #[test]
    fn only_finished_feedback_reopens() {
        assert_eq!(Status::Resolved.reopened(), Some(Status::Pending));
        assert_eq!(Status::Closed.reopened(), Some(Status::Pending));
        assert_eq!(Status::InProgress.reopened(), None);
        assert!(!Status::Pending.can_reopen());
    }

    #[test]
    fn drafts_read_back_from_json() {
        let mut draft = draft();
        draft.destination = Destination::Server("https://urg.example".into());
        let text = serde_json::to_string(&draft).unwrap_or_default();
        assert!(text.contains(r#""destination":{"to":"server","server":"https://urg.example"}"#));
        let back: Draft = serde_json::from_str(&text).unwrap_or_else(|_| Draft::new(Category::Other, 0));
        assert_eq!(back, draft);
        let minimal: Draft =
            serde_json::from_str(r#"{"category":"translation","title":"t","saved_at":1}"#).unwrap_or(draft);
        assert_eq!(minimal.visibility, Visibility::Private);
        assert!(minimal.attachments.is_empty());
    }
}
