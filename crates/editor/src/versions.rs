//! Autosave, automatic backups and named snapshots of a project, as VISION's undo, autosave and version history
//! describe them.
//!
//! The host writes the project files and keeps a list of the saved [`Version`]s. This module decides when the next
//! autosave is due ([`Autosave::is_due`]), whether a backup would only repeat the newest one
//! ([`is_repeat`]), which automatic backups to delete once there are more than [`Policy::keep_auto`] of them
//! ([`cleanup`]), and which version to offer after the app stopped unexpectedly ([`recovery`]). Named snapshots
//! are never deleted by rotation. Comparing two versions is `urg_converter::diff`.
//!
//! ```
//! use urg_editor::versions::{cleanup, Kind, Policy, Version};
//!
//! let auto = |id: &str, at| Version { id: id.into(), saved_at: at, kind: Kind::Auto, ..Version::default() };
//! let mut versions: Vec<Version> = (0..4).map(|at| auto(&format!("a{at}"), at)).collect();
//! let snapshot = Version { id: "v1".into(), saved_at: 1, kind: Kind::Snapshot, ..Version::default() };
//! versions.push(snapshot);
//! assert_eq!(cleanup(&versions, &Policy { keep_auto: 2, ..Policy::default() }), ["a0", "a1"]);
//! ```

use serde::{Deserialize, Serialize};

/// How often to autosave by default: every two minutes, in milliseconds.
pub const DEFAULT_INTERVAL: i64 = 2 * 60 * 1000;

/// How many automatic backups to keep by default.
pub const DEFAULT_KEEP_AUTO: usize = 20;

/// How a version was saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// By autosave, as an automatic backup.
    #[default]
    Auto,
    /// By the charter saving the project.
    Manual,
    /// As a named snapshot, which is kept until the charter deletes it.
    Snapshot,
}

/// One saved version.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Version {
    /// The host's name for it.
    pub id: String,
    /// When it was saved, in milliseconds since the Unix epoch.
    pub saved_at: i64,
    /// How it was saved.
    pub kind: Kind,
    /// The snapshot's name, empty for other versions.
    pub name: String,
    /// The project's content hash, to tell whether two versions are the same.
    pub content_hash: String,
}

/// The charter's autosave and backup settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    /// How long after the last save to autosave, in milliseconds, or `None` to turn autosave off.
    pub interval: Option<i64>,
    /// How many automatic backups to keep.
    pub keep_auto: usize,
}

impl Default for Policy {
    fn default() -> Self {
        Policy {
            interval: Some(DEFAULT_INTERVAL),
            keep_auto: DEFAULT_KEEP_AUTO,
        }
    }
}

/// What autosave needs to know about the open project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Autosave {
    /// When the project was last saved, by hand or by autosave, or `None` if never.
    pub last_saved_at: Option<i64>,
    /// When the first edit since then was made, or `None` when nothing changed since the last save.
    pub first_unsaved_edit_at: Option<i64>,
}

impl Autosave {
    /// Notes an edit at `now`.
    pub fn edited(&mut self, now: i64) {
        self.first_unsaved_edit_at.get_or_insert(now);
    }

    /// Notes a save at `now`.
    pub fn saved(&mut self, now: i64) {
        self.last_saved_at = Some(now);
        self.first_unsaved_edit_at = None;
    }

    /// Whether to autosave at `now`: there are unsaved edits, and `interval` has passed since the last save, or
    /// since the first edit when the project was never saved. A clock set back counts as the interval passing, so
    /// that work is not left unsaved.
    pub fn is_due(&self, now: i64, policy: &Policy) -> bool {
        let (Some(interval), Some(first_edit)) = (policy.interval, self.first_unsaved_edit_at) else {
            return false;
        };
        let since = self.last_saved_at.unwrap_or(first_edit);
        now < since || now.saturating_sub(since) >= interval
    }
}

/// Whether saving `content_hash` would only repeat the newest version, so that an automatic backup can be skipped.
pub fn is_repeat(versions: &[Version], content_hash: &str) -> bool {
    newest(versions.iter()).is_some_and(|version| version.content_hash == content_hash)
}

fn newest<'a>(versions: impl Iterator<Item = &'a Version>) -> Option<&'a Version> {
    versions.max_by(|a, b| a.saved_at.cmp(&b.saved_at).then_with(|| a.id.cmp(&b.id)))
}

/// The ids of the automatic backups to delete, oldest first, so that at most [`Policy::keep_auto`] remain. Manual
/// saves and named snapshots are never deleted.
pub fn cleanup(versions: &[Version], policy: &Policy) -> Vec<String> {
    let mut auto: Vec<&Version> = versions.iter().filter(|version| version.kind == Kind::Auto).collect();
    auto.sort_by(|a, b| a.saved_at.cmp(&b.saved_at).then_with(|| a.id.cmp(&b.id)));
    let excess = auto.len().saturating_sub(policy.keep_auto);
    auto.into_iter()
        .take(excess)
        .map(|version| version.id.clone())
        .collect()
}

/// The version to offer when the app stopped unexpectedly: the newest automatic backup saved after the newest
/// manual save or snapshot, and different from it. `None` when the charter's own save is the newest work.
pub fn recovery(versions: &[Version]) -> Option<&Version> {
    let saved = newest(versions.iter().filter(|version| version.kind != Kind::Auto));
    let auto = newest(versions.iter().filter(|version| version.kind == Kind::Auto))?;
    match saved {
        Some(saved) if saved.saved_at >= auto.saved_at || saved.content_hash == auto.content_hash => None,
        _ => Some(auto),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(id: &str, saved_at: i64, kind: Kind, hash: &str) -> Version {
        Version {
            id: id.into(),
            saved_at,
            kind,
            content_hash: hash.into(),
            ..Version::default()
        }
    }

    #[test]
    fn autosave_waits_for_edits_and_the_interval() {
        let policy = Policy::default();
        let mut autosave = Autosave::default();
        assert!(!autosave.is_due(DEFAULT_INTERVAL * 5, &policy));
        autosave.edited(1000);
        autosave.edited(5000);
        assert_eq!(autosave.first_unsaved_edit_at, Some(1000));
        assert!(!autosave.is_due(1000 + DEFAULT_INTERVAL - 1, &policy));
        assert!(autosave.is_due(1000 + DEFAULT_INTERVAL, &policy));
        autosave.saved(200_000);
        assert!(!autosave.is_due(900_000, &policy));
        autosave.edited(300_000);
        assert!(autosave.is_due(200_000 + DEFAULT_INTERVAL, &policy));
        assert!(autosave.is_due(100_000, &policy));
        assert!(!autosave.is_due(
            900_000,
            &Policy {
                interval: None,
                ..policy
            }
        ));
    }

    #[test]
    fn rotation_deletes_only_the_oldest_automatic_backups() {
        let versions = [
            version("a3", 30, Kind::Auto, "3"),
            version("a1", 10, Kind::Auto, "1"),
            version("s", 5, Kind::Snapshot, "0"),
            version("m", 15, Kind::Manual, "1"),
            version("a2", 20, Kind::Auto, "2"),
        ];
        assert_eq!(
            cleanup(
                &versions,
                &Policy {
                    keep_auto: 1,
                    ..Policy::default()
                }
            ),
            ["a1", "a2"]
        );
        assert_eq!(
            cleanup(
                &versions,
                &Policy {
                    keep_auto: 0,
                    ..Policy::default()
                }
            ),
            ["a1", "a2", "a3"]
        );
        assert!(cleanup(&versions, &Policy::default()).is_empty());
    }

    #[test]
    fn a_backup_that_repeats_the_newest_version_can_be_skipped() {
        let versions = [version("a", 10, Kind::Auto, "x"), version("m", 20, Kind::Manual, "y")];
        assert!(is_repeat(&versions, "y"));
        assert!(!is_repeat(&versions, "x"));
        assert!(!is_repeat(&[], "x"));
    }

    #[test]
    fn recovery_offers_work_newer_than_the_last_save() {
        let saved = version("m", 10, Kind::Manual, "1");
        assert_eq!(
            recovery(&[saved.clone(), version("a", 20, Kind::Auto, "2")]).map(|v| v.id.as_str()),
            Some("a")
        );
        assert!(recovery(&[saved.clone(), version("a", 5, Kind::Auto, "0")]).is_none());
        assert!(recovery(&[saved.clone(), version("a", 20, Kind::Auto, "1")]).is_none());
        assert!(recovery(std::slice::from_ref(&saved)).is_none());
        assert_eq!(
            recovery(&[version("a", 1, Kind::Auto, "1")]).map(|v| v.id.as_str()),
            Some("a")
        );
    }

    #[test]
    fn versions_use_plain_json() {
        let version: Version = serde_json::from_str(r#"{"id": "v", "kind": "snapshot", "name": "demo"}"#).unwrap();
        assert_eq!((version.kind, version.name.as_str()), (Kind::Snapshot, "demo"));
        let policy: Policy = serde_json::from_str(r#"{"interval": null}"#).unwrap();
        assert_eq!(
            policy,
            Policy {
                interval: None,
                keep_auto: DEFAULT_KEEP_AUTO
            }
        );
    }
}
