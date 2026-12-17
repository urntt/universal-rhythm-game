//! What URG does about a possible licensing conflict, and how a dispute on a server goes (D203), as VISION's
//! licensing checks and disputes describe.
//!
//! The rights check (`urg_urc::rights::check`) only finds concerns. [`handling`] says what each [`Action`] does with
//! them: local work, private sync and backups go on as usual, an export names the resources and lets the charter go
//! on, a share by link asks the publisher to confirm, and a submission to the official public library passes the
//! concerns to the reviewers with the charter's [`Declaration`]. A self-hosted server follows its own rules.
//!
//! After a chart is listed, anyone can report a resource of it. A [`Case`] follows the report through review, a
//! request for more material, the decision and one appeal against it. The chart stays listed until the reviewers
//! take it down, because the official library takes the charter's word first and checks after a dispute.
//!
//! ```
//! use urg_protocol::disputes::{Action, Case, Decision, Event, Handling, State, handling};
//!
//! assert_eq!(handling(Action::Export), Handling::Warn);
//! let mut case = Case::new(vec!["song".to_owned()]);
//! case.apply(Event::Review).unwrap();
//! case.apply(Event::Decide(Decision::TakeDown)).unwrap();
//! assert!(!case.is_listed());
//! case.apply(Event::Appeal).unwrap();
//! case.apply(Event::Decide(Decision::Keep)).unwrap();
//! assert_eq!(case.state, State::Closed(Decision::Keep));
//! assert!(case.is_listed() && !case.can_appeal());
//! ```

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Something a charter does with a chart that may have a licensing conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Import, edit, preview, play or save on this device.
    Local,
    /// Sync to a private cloud or make a backup.
    PrivateSync,
    /// Export the chart or a resource pack.
    Export,
    /// Share the chart only by link.
    ShareByLink,
    /// Submit the chart to the official public library.
    SubmitOfficial,
    /// Publish the chart on a self-hosted server.
    PublishSelfHosted,
}

/// What URG does about the concerns the rights check found for an [`Action`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Handling {
    /// Go on as usual, without showing the concerns.
    Proceed,
    /// Name each resource and why, and let the charter go on.
    Warn,
    /// Show the concerns and go on once the publisher confirms.
    Confirm,
    /// Go on, and pass the concerns to the reviewers with the charter's declaration.
    Review,
    /// Follow the rules the server's owner set.
    ServerRules,
}

/// What `action` does about possible licensing conflicts. None of them blocks the action by itself.
pub const fn handling(action: Action) -> Handling {
    match action {
        Action::Local | Action::PrivateSync => Handling::Proceed,
        Action::Export => Handling::Warn,
        Action::ShareByLink => Handling::Confirm,
        Action::SubmitOfficial => Handling::Review,
        Action::PublishSelfHosted => Handling::ServerRules,
    }
}

/// The charter's statement on submitting a chart to the official public library. Proofs of permission are not
/// asked for by default; the charter can add them for resources the check flagged.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Declaration {
    /// The charter states that they may publish the chart and every resource the package carries.
    pub may_publish: bool,
    /// Resource IDs with a permission the charter obtained separately, as notes for the reviewers.
    pub proofs: Vec<Proof>,
}

/// A permission the charter obtained for one resource.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    /// The resource the permission is for.
    pub resource: String,
    /// What the permission is, such as where the author granted it.
    pub note: String,
}

impl Declaration {
    /// Whether the submission can go to the reviewers: the charter made the statement. Concerns the check found do
    /// not stop it; the reviewers read them.
    pub fn is_complete(&self) -> bool {
        self.may_publish
    }
}

/// What the reviewers decided about a reported chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// The report did not hold, and the chart stays listed.
    Keep,
    /// The reported resources may not be published, and the chart is taken down.
    TakeDown,
}

/// Where a dispute stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "decision")]
pub enum State {
    /// Reported and waiting for a reviewer.
    Reported,
    /// A reviewer is checking the declaration and the permissions.
    InReview,
    /// The reviewer asked the charter for more material.
    WaitingForMaterial,
    /// Decided; the charter can still appeal once.
    Decided(Decision),
    /// Decided for good after an appeal, or the appeal time ran out.
    Closed(Decision),
}

/// A step in a dispute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "decision")]
pub enum Event {
    /// A reviewer starts checking.
    Review,
    /// The reviewer asks the charter for more material.
    AskForMaterial,
    /// The charter sends the material, and the review goes on.
    AddMaterial,
    /// The reviewers decide.
    Decide(Decision),
    /// The charter appeals against the decision, and the case is reviewed again.
    Appeal,
    /// The time to appeal ran out.
    Close,
}

/// A step that does not fit where the dispute stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("cannot {event:?} a dispute that is {state:?}")]
pub struct DisputeError {
    /// Where the dispute stood.
    pub state: State,
    /// The step that was refused.
    pub event: Event,
}

/// A report against resources of a listed chart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Case {
    /// The reported resource IDs; an empty list reports the chart data itself.
    pub resources: Vec<String>,
    /// Where the dispute stands.
    pub state: State,
    /// The decision the charter appealed against, while the appeal is reviewed and after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appealed: Option<Decision>,
}

impl Case {
    /// A new report against `resources`.
    pub fn new(resources: Vec<String>) -> Self {
        Self {
            resources,
            state: State::Reported,
            appealed: None,
        }
    }

    /// Takes the step `event`, or leaves the case as it was and says why the step does not fit.
    ///
    /// # Errors
    ///
    /// Returns [`DisputeError`] for a step that does not fit where the dispute stands, such as a second appeal.
    pub fn apply(&mut self, event: Event) -> Result<(), DisputeError> {
        self.state = match (self.state, event) {
            (State::Reported, Event::Review) => State::InReview,
            (State::InReview, Event::AskForMaterial) => State::WaitingForMaterial,
            (State::WaitingForMaterial, Event::AddMaterial) => State::InReview,
            (State::InReview | State::WaitingForMaterial, Event::Decide(decision)) => {
                if self.appealed.is_some() {
                    State::Closed(decision)
                } else {
                    State::Decided(decision)
                }
            }
            (State::Decided(decision), Event::Appeal) => {
                self.appealed = Some(decision);
                State::InReview
            }
            (State::Decided(decision), Event::Close) => State::Closed(decision),
            (state, event) => return Err(DisputeError { state, event }),
        };
        Ok(())
    }

    /// Whether the chart is listed while the case stands: it stays listed until a decision takes it down, and comes
    /// back when an appeal keeps it. During an appeal, the decision appealed against holds.
    pub fn is_listed(&self) -> bool {
        match self.state {
            State::Decided(decision) | State::Closed(decision) => decision == Decision::Keep,
            State::Reported | State::InReview | State::WaitingForMaterial => self.appealed != Some(Decision::TakeDown),
        }
    }

    /// Whether the charter can still appeal.
    pub fn can_appeal(&self) -> bool {
        matches!(self.state, State::Decided(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sharing_and_publishing_bring_the_concerns_forward() {
        assert_eq!(handling(Action::Local), Handling::Proceed);
        assert_eq!(handling(Action::PrivateSync), Handling::Proceed);
        assert_eq!(handling(Action::Export), Handling::Warn);
        assert_eq!(handling(Action::ShareByLink), Handling::Confirm);
        assert_eq!(handling(Action::SubmitOfficial), Handling::Review);
        assert_eq!(handling(Action::PublishSelfHosted), Handling::ServerRules);
        assert!(!Declaration::default().is_complete());
        let declaration: Declaration = serde_json::from_str(r#"{"may_publish": true}"#).unwrap();
        assert!(declaration.is_complete() && declaration.proofs.is_empty());
    }

    #[test]
    fn a_report_can_ask_for_material_and_keep_the_chart() {
        let mut case = Case::new(vec!["song".to_owned()]);
        assert!(
            case.apply(Event::Decide(Decision::Keep)).is_err(),
            "decided before review"
        );
        case.apply(Event::Review).unwrap();
        case.apply(Event::AskForMaterial).unwrap();
        assert!(case.is_listed(), "the chart stays listed while it is checked");
        case.apply(Event::AddMaterial).unwrap();
        case.apply(Event::Decide(Decision::Keep)).unwrap();
        assert!(case.can_appeal() && case.is_listed());
        case.apply(Event::Close).unwrap();
        assert_eq!(case.state, State::Closed(Decision::Keep));
        assert!(case.apply(Event::Appeal).is_err(), "too late to appeal");
    }

    #[test]
    fn a_take_down_holds_through_its_one_appeal() {
        let mut case = Case::new(Vec::new());
        case.apply(Event::Review).unwrap();
        case.apply(Event::Decide(Decision::TakeDown)).unwrap();
        assert!(!case.is_listed());
        case.apply(Event::Appeal).unwrap();
        assert_eq!(case.state, State::InReview);
        assert!(!case.is_listed(), "the take-down holds during the appeal");
        case.apply(Event::AskForMaterial).unwrap();
        case.apply(Event::AddMaterial).unwrap();
        case.apply(Event::Decide(Decision::TakeDown)).unwrap();
        assert_eq!(case.state, State::Closed(Decision::TakeDown));
        let error = case.apply(Event::Appeal).unwrap_err();
        assert_eq!(error.event, Event::Appeal);
        assert!(!case.is_listed() && !case.can_appeal());
    }

    #[test]
    fn cases_read_back_from_json() {
        let mut case = Case::new(vec!["bg".to_owned()]);
        case.apply(Event::Review).unwrap();
        case.apply(Event::Decide(Decision::TakeDown)).unwrap();
        let json = serde_json::to_value(&case).unwrap();
        assert_eq!(
            json["state"],
            serde_json::json!({"kind": "decided", "decision": "take_down"})
        );
        assert_eq!(serde_json::from_value::<Case>(json).unwrap(), case);
    }
}
