//! The live preview link with external chart editors (D157), as VISION's external editor link describes it.
//!
//! An editor opens a connection and sends a [`Hello`] with the protocol versions it speaks, the [`Feature`]s it
//! wants and the [`Scope`]s it asks for. [`negotiate`] picks the newest common version and the features both sides
//! have, or refuses. The player then decides which scopes the editor gets; [`authorize`] checks each [`Request`]
//! against the agreed features and the granted scopes before the host acts on it. Every message is JSON with a
//! `type` field, and an [`Envelope`] adds the ID that ties a reply to its request.
//!
//! ```
//! use std::collections::BTreeSet;
//! use urg_protocol::preview::{Envelope, Feature, Hello, Request, Scope, authorize, negotiate};
//!
//! let hello: Hello = serde_json::from_str(
//!     r#"{"versions": [1], "client": "My Editor", "features": ["push", "control"], "scopes": ["read", "control"]}"#,
//! )
//! .expect("a hello");
//! let welcome = negotiate(&hello, &Feature::ALL.into()).expect("a common version");
//! let granted = BTreeSet::from([Scope::Read, Scope::Control]);
//!
//! let seek: Envelope<Request> = serde_json::from_str(r#"{"id": 7, "type": "seek", "to": 12.5}"#).expect("a request");
//! assert!(authorize(&seek.body, &welcome, &granted).is_ok());
//! let push = Request::Push { chart: "{}".into(), from: None };
//! assert!(authorize(&push, &welcome, &granted).is_err()); // Editing was not granted.
//! ```

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// The preview protocol versions this crate speaks. The protocol keeps its own version apart from URG's, as VISION's
/// version management says for network protocols.
pub const VERSIONS: RangeInclusive<u32> = 1..=1;

/// The port URG listens on by default, on the local machine only.
pub const DEFAULT_PORT: u16 = 47_620;

/// Something an editor may use the link for, agreed when it connects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    /// Open and reload chart files, and push unsaved changes.
    Push,
    /// Play, pause, seek, change speed, and switch play style and skin preset.
    Control,
    /// Receive the playback state as it changes.
    State,
    /// Receive each judgement during play.
    Judgements,
    /// Ask for chart analysis.
    Analysis,
    /// Ask for a screenshot of a given moment.
    Screenshot,
}

impl Feature {
    /// Every feature.
    pub const ALL: [Self; 6] = [
        Self::Push,
        Self::Control,
        Self::State,
        Self::Judgements,
        Self::Analysis,
        Self::Screenshot,
    ];
}

/// What the player lets an editor do. Each request needs one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Read the playback state, judgements, analysis and screenshots.
    Read,
    /// Control playback, play style and skin preset.
    Control,
    /// Open files and replace the chart being previewed.
    Edit,
}

/// The first message from an editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// The protocol versions it speaks.
    pub versions: Vec<u32>,
    /// Its name, shown to the player when they decide what to grant.
    pub client: String,
    /// The features it wants.
    #[serde(default)]
    pub features: BTreeSet<Feature>,
    /// The scopes it asks for.
    #[serde(default)]
    pub scopes: BTreeSet<Scope>,
}

/// URG's answer to a [`Hello`] it accepts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    /// The protocol version both sides use.
    pub version: u32,
    /// The features both sides have and the editor wanted.
    pub features: BTreeSet<Feature>,
}

/// Why URG refuses a [`Hello`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "refusal")]
pub enum Refusal {
    /// The editor speaks no version URG speaks.
    NoCommonVersion {
        /// The oldest version URG speaks.
        oldest: u32,
        /// The newest version URG speaks.
        newest: u32,
    },
}

/// The newest protocol version both sides speak and the features both have, given the features this host
/// `offers`.
///
/// # Errors
///
/// [`Refusal::NoCommonVersion`] when the editor speaks none of [`VERSIONS`].
pub fn negotiate(hello: &Hello, offers: &BTreeSet<Feature>) -> Result<Welcome, Refusal> {
    let version = hello
        .versions
        .iter()
        .copied()
        .filter(|version| VERSIONS.contains(version))
        .max()
        .ok_or(Refusal::NoCommonVersion {
            oldest: *VERSIONS.start(),
            newest: *VERSIONS.end(),
        })?;
    Ok(Welcome {
        version,
        features: hello.features.intersection(offers).copied().collect(),
    })
}

/// A message from an editor after the [`Hello`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Request {
    /// Open a chart file or package by its path on this machine.
    Open {
        /// The path.
        path: String,
    },
    /// Read the opened file again.
    Reload,
    /// Replace the chart being previewed with an unsaved one, as URC JSON, and play from `from` seconds if given.
    Push {
        /// The chart as URC JSON.
        chart: String,
        /// Where to start playing, in song seconds.
        #[serde(default)]
        from: Option<f64>,
    },
    /// Play, from `from` seconds if given.
    Play {
        /// Where to start, in song seconds.
        #[serde(default)]
        from: Option<f64>,
    },
    /// Pause.
    Pause,
    /// Move to `to` song seconds.
    Seek {
        /// Where to go, in song seconds.
        to: f64,
    },
    /// Change the playback rate.
    Rate {
        /// The rate, 1 for normal speed.
        rate: f64,
    },
    /// Switch the play style, such as `ring` or `falling`, converting the chart if needed.
    Gameplay {
        /// The play style.
        gameplay: String,
    },
    /// Switch the skin preset by its name.
    Preset {
        /// The preset's name.
        preset: String,
    },
    /// Ask for the playback state once.
    State,
    /// Start or stop sending each judgement.
    Judgements {
        /// Whether to send them.
        is_on: bool,
    },
    /// Ask for the chart analysis.
    Analyze,
    /// Ask for a screenshot at `at` song seconds, or of the current frame.
    Screenshot {
        /// The moment, in song seconds.
        #[serde(default)]
        at: Option<f64>,
    },
}

impl Request {
    /// The scope the player has to grant for it.
    pub fn scope(&self) -> Scope {
        match self {
            Self::Open { .. } | Self::Reload | Self::Push { .. } => Scope::Edit,
            Self::Play { .. } | Self::Pause | Self::Seek { .. } | Self::Rate { .. } => Scope::Control,
            Self::Gameplay { .. } | Self::Preset { .. } => Scope::Control,
            Self::State | Self::Judgements { .. } | Self::Analyze | Self::Screenshot { .. } => Scope::Read,
        }
    }

    /// The feature both sides have to have agreed on for it.
    pub fn feature(&self) -> Feature {
        match self {
            Self::Open { .. } | Self::Reload | Self::Push { .. } => Feature::Push,
            Self::Play { .. } | Self::Pause | Self::Seek { .. } | Self::Rate { .. } => Feature::Control,
            Self::Gameplay { .. } | Self::Preset { .. } => Feature::Control,
            Self::State => Feature::State,
            Self::Judgements { .. } => Feature::Judgements,
            Self::Analyze => Feature::Analysis,
            Self::Screenshot { .. } => Feature::Screenshot,
        }
    }
}

/// Why URG does not act on a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "problem")]
pub enum Denied {
    /// The feature was not agreed when the editor connected.
    Feature {
        /// The feature.
        feature: Feature,
    },
    /// The player did not grant the scope.
    Scope {
        /// The scope.
        scope: Scope,
    },
}

/// Whether URG may act on `request` from an editor that connected with `welcome` and was granted `granted`.
///
/// # Errors
///
/// [`Denied::Feature`] for a feature not agreed, then [`Denied::Scope`] for a scope not granted.
pub fn authorize(request: &Request, welcome: &Welcome, granted: &BTreeSet<Scope>) -> Result<(), Denied> {
    let feature = request.feature();
    if !welcome.features.contains(&feature) {
        return Err(Denied::Feature { feature });
    }
    let scope = request.scope();
    if !granted.contains(&scope) {
        return Err(Denied::Scope { scope });
    }
    Ok(())
}

/// A message from URG to an editor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Event {
    /// The connection is accepted.
    Welcome(Welcome),
    /// The connection is refused, and URG closes it.
    Refused(Refusal),
    /// The player decided what the editor may do. It can come again when the player changes their mind.
    Granted {
        /// The scopes granted.
        scopes: BTreeSet<Scope>,
    },
    /// The request with the envelope's ID was done.
    Done,
    /// The request with the envelope's ID was not done.
    Failed {
        /// Why, in the player's interface language.
        message: String,
        /// The reason, when URG did not act on it at all.
        #[serde(default)]
        denied: Option<Denied>,
    },
    /// The playback state, on request and, with [`Feature::State`], whenever it changes.
    State {
        /// The song time in seconds.
        position: f64,
        /// Whether it is playing.
        is_playing: bool,
        /// The playback rate.
        rate: f64,
        /// The play style shown.
        gameplay: String,
    },
    /// A judgement during play, with [`Feature::Judgements`] turned on.
    Judgement {
        /// The note's object ID in the pushed chart.
        note: String,
        /// The grade's name, such as `perfect`.
        grade: String,
        /// How early (negative) or late the hit was, in seconds.
        offset: f64,
    },
    /// The chart analysis as `urg analyze` writes it in JSON.
    Analysis {
        /// The analysis.
        analysis: serde_json::Value,
    },
    /// A screenshot as PNG, in base64.
    Screenshot {
        /// The song time it shows.
        at: f64,
        /// The PNG data in base64.
        png: String,
    },
}

/// A message with the ID that ties a reply to its request. Events that answer no request, such as state changes and
/// judgements, have no ID.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope<T> {
    /// The ID the editor gave the request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    /// The message.
    #[serde(flatten)]
    pub body: T,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello(versions: &[u32], features: &[Feature]) -> Hello {
        Hello {
            versions: versions.to_vec(),
            client: "editor".into(),
            features: features.iter().copied().collect(),
            scopes: BTreeSet::new(),
        }
    }

    #[test]
    fn connections_agree_on_the_newest_common_version() {
        let offers = BTreeSet::from([Feature::Push, Feature::State]);
        let welcome = negotiate(&hello(&[0, 1, 9], &[Feature::Push, Feature::Control]), &offers).unwrap();
        assert_eq!(welcome.version, 1);
        assert_eq!(welcome.features, BTreeSet::from([Feature::Push]));
        assert_eq!(
            negotiate(&hello(&[2], &[]), &offers),
            Err(Refusal::NoCommonVersion { oldest: 1, newest: 1 })
        );
    }

    #[test]
    fn requests_need_their_feature_then_their_scope() {
        let welcome = negotiate(&hello(&[1], &[Feature::Control, Feature::State]), &Feature::ALL.into()).unwrap();
        let read = BTreeSet::from([Scope::Read]);
        assert_eq!(authorize(&Request::State, &welcome, &read), Ok(()));
        assert_eq!(
            authorize(&Request::Pause, &welcome, &read),
            Err(Denied::Scope { scope: Scope::Control })
        );
        assert_eq!(
            authorize(&Request::Analyze, &welcome, &read),
            Err(Denied::Feature {
                feature: Feature::Analysis
            })
        );
        let all = BTreeSet::from([Scope::Read, Scope::Control, Scope::Edit]);
        assert_eq!(
            authorize(&Request::Reload, &welcome, &all),
            Err(Denied::Feature { feature: Feature::Push })
        );
        assert_eq!(
            Request::Gameplay {
                gameplay: "ring".into()
            }
            .scope(),
            Scope::Control
        );
    }

    #[test]
    fn messages_read_and_write_as_json() {
        let request: Envelope<Request> =
            serde_json::from_str(r#"{"id": 3, "type": "push", "chart": "{}", "from": 4.5}"#).unwrap();
        assert_eq!(request.id, Some(3));
        assert_eq!(
            request.body,
            Request::Push {
                chart: "{}".into(),
                from: Some(4.5)
            }
        );
        let play: Envelope<Request> = serde_json::from_str(r#"{"type": "play"}"#).unwrap();
        assert_eq!((play.id, play.body), (None, Request::Play { from: None }));
        assert!(serde_json::from_str::<Envelope<Request>>(r#"{"type": "format_disk"}"#).is_err());

        let done = Envelope {
            id: Some(3),
            body: Event::Done,
        };
        assert_eq!(serde_json::to_string(&done).unwrap(), r#"{"id":3,"type":"done"}"#);
        let refused = Envelope {
            id: None,
            body: Event::Refused(Refusal::NoCommonVersion { oldest: 1, newest: 1 }),
        };
        assert_eq!(
            serde_json::to_string(&refused).unwrap(),
            r#"{"type":"refused","refusal":"no_common_version","oldest":1,"newest":1}"#
        );
        let welcome = Event::Welcome(Welcome {
            version: 1,
            features: BTreeSet::from([Feature::State]),
        });
        let text = serde_json::to_string(&welcome).unwrap();
        assert_eq!(text, r#"{"type":"welcome","version":1,"features":["state"]}"#);
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), welcome);
    }
}
