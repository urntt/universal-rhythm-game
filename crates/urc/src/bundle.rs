//! Which resources a package carries and what happens when one is missing (D201), as VISION's file packaging and
//! external resources describe it.
//!
//! When packing, each resource is either embedded, the preferred choice, so the receiver needs nothing else, or kept
//! as an external reference, so the package holds only its relative path. Resources that may not be passed on
//! ([`rights::not_distributable`](crate::rights::not_distributable)) are embedded with a warning, as VISION says
//! export only warns, or, when the charter asks to keep them out in one go, kept as references. [`plan`] works this
//! out; [`package::pack_planned`](crate::package::pack_planned) writes the package.
//!
//! When opening, a referenced path is looked for inside the package first and then next to it: in the folder that
//! holds the `.urc` file, or in the project folder. Paths never leave that folder, so a package from someone else
//! cannot read other files. A resource that is not found is skipped on its own ([`fallback`]): without music the
//! chart can still be previewed and edited along its timeline. URG does not search elsewhere or match missing files
//! by hash.
//!
//! ```
//! use std::collections::BTreeMap;
//! use urg_urc::bundle::{Fallback, Placement, fallback, plan};
//! use urg_urc::document::ResourceKind;
//! # let mut document = urg_urc::Document::new();
//! # document.resources = serde_json::from_str(r#"[{"id": "song", "kind": "music", "path": "song.ogg"},
//! #     {"id": "bg", "kind": "video", "path": "bg.mp4"}]"#).unwrap();
//!
//! // Keep the shared video as a reference for a collaborator who already has it.
//! let choices = BTreeMap::from([("bg".to_owned(), Placement::Reference)]);
//! let plan = plan(&document, &choices, false);
//! assert!(!plan.embeds("bg"));
//! assert_eq!(fallback(ResourceKind::Music), Fallback::Silent);
//! ```

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::document::{Document, ResourceKind};
use crate::rights::not_distributable;

/// How a package holds a resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// A copy of the file goes into the package, so the receiver needs nothing else.
    Embed,
    /// Only the relative path goes into the package, and the file is read from next to it when it opens.
    Reference,
}

/// Something the charter should know before packing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "id")]
pub enum Warning {
    /// The resource may not be passed on as its rights stand, and the package carries it.
    EmbedsNotDistributable(String),
    /// The resource may not be passed on, so it is kept as a reference and the receiver has to provide it.
    KeptOut(String),
    /// Another resource sharing this file is a reference, so this one must stay outside the package too.
    SharedReference(String),
    /// A choice names a resource the document does not have.
    UnknownResource(String),
}

/// How each resource goes into a package.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Plan {
    /// The placement of every resource, by ID.
    pub placements: BTreeMap<String, Placement>,
    /// What to show the charter, in order of the resources and then of the choices.
    pub warnings: Vec<Warning>,
}

impl Plan {
    /// Whether the package carries a copy of the resource `id`.
    pub fn embeds(&self, id: &str) -> bool {
        self.placements.get(id) == Some(&Placement::Embed)
    }

    pub(crate) fn reference_paths(&self, document: &Document) -> BTreeSet<String> {
        document
            .resources
            .iter()
            .filter(|resource| !self.embeds(&resource.id))
            .map(|resource| resource.path.to_lowercase())
            .collect()
    }

    /// The IDs of the resources kept as references.
    pub fn references(&self) -> Vec<&str> {
        self.placements
            .iter()
            .filter(|(_, placement)| **placement == Placement::Reference)
            .map(|(id, _)| id.as_str())
            .collect()
    }
}

/// How the resources of `document` go into a package under the charter's `choices`, by resource ID. Resources
/// without a choice are embedded; with `keep_out` those that may not be passed on are kept as references instead.
/// If any ID keeps a file outside, its other IDs also become references. Paths are compared without case, as
/// when unpacking, so this works even when the creator and the receiver use different file systems.
pub fn plan(document: &Document, choices: &BTreeMap<String, Placement>, keep_out: bool) -> Plan {
    let kept_out: BTreeSet<String> = not_distributable(document).into_iter().collect();
    let mut plan = Plan::default();
    for resource in &document.resources {
        let is_kept_out = kept_out.contains(&resource.id);
        let placement = choices
            .get(&resource.id)
            .copied()
            .unwrap_or(if is_kept_out && keep_out {
                Placement::Reference
            } else {
                Placement::Embed
            });
        plan.placements.insert(resource.id.clone(), placement);
    }
    // Resolve the choices as a group before warning, independent of which alias appeared first.
    let references = plan.reference_paths(document);
    for resource in &document.resources {
        if plan.embeds(&resource.id) && references.contains(&resource.path.to_lowercase()) {
            plan.placements.insert(resource.id.clone(), Placement::Reference);
            plan.warnings.push(Warning::SharedReference(resource.id.clone()));
        }
        if kept_out.contains(&resource.id) {
            plan.warnings.push(match plan.placements[&resource.id] {
                Placement::Embed => Warning::EmbedsNotDistributable(resource.id.clone()),
                Placement::Reference => Warning::KeptOut(resource.id.clone()),
            });
        }
    }
    for id in choices.keys().filter(|id| document.resource(id).is_none()) {
        plan.warnings.push(Warning::UnknownResource(id.clone()));
    }
    plan
}

/// Where a resource of an opened package was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Found {
    /// Inside the package.
    Inside,
    /// Next to the package, in the folder that holds it, or in the project folder.
    Beside,
    /// Nowhere, so it is skipped ([`fallback`]).
    Missing,
}

/// Where to read the resource at `path` from, given whether the package holds it and whether a file is next to
/// the package. The package's own copy comes first.
pub const fn locate(is_inside: bool, is_beside: bool) -> Found {
    if is_inside {
        Found::Inside
    } else if is_beside {
        Found::Beside
    } else {
        Found::Missing
    }
}

/// What URG does without a resource of some kind, so the rest still opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fallback {
    /// No music: the chart can still be previewed and edited along its timeline, without sound.
    Silent,
    /// No cover or background image is shown.
    NoImage,
    /// No video is played.
    NoVideo,
    /// The skin's hit sound plays instead.
    SkinSound,
    /// The skin's image is drawn instead.
    SkinImage,
    /// The resource is left out.
    Skip,
}

/// What URG does without a resource of `kind`.
pub const fn fallback(kind: ResourceKind) -> Fallback {
    match kind {
        ResourceKind::Music => Fallback::Silent,
        ResourceKind::Illustration => Fallback::NoImage,
        ResourceKind::Video => Fallback::NoVideo,
        ResourceKind::Hitsound => Fallback::SkinSound,
        ResourceKind::Texture => Fallback::SkinImage,
        ResourceKind::Other => Fallback::Skip,
    }
}

/// A resource that was not found and what URG does without it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missing {
    /// The resource's ID.
    pub id: String,
    /// Its path.
    pub path: String,
    /// What URG does without it.
    pub fallback: Fallback,
}

/// The resources of `document` that `is_available` does not find by path, each with what URG does without it, so
/// the host can say what is missing and open the rest.
pub fn missing(document: &Document, mut is_available: impl FnMut(&str) -> bool) -> Vec<Missing> {
    document
        .resources
        .iter()
        .filter(|resource| !is_available(&resource.path))
        .map(|resource| Missing {
            id: resource.id.clone(),
            path: resource.path.clone(),
            fallback: fallback(resource.kind),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rights::{License, Rights};

    fn document() -> Document {
        let mut document = Document::new();
        document.resources = serde_json::from_str(
            r#"[{"id": "song", "kind": "music", "path": "song.ogg"},
                {"id": "cover", "kind": "illustration", "path": "cover.png"},
                {"id": "bg", "kind": "video", "path": "shared/bg.mp4"}]"#,
        )
        .unwrap();
        let free = Rights::new(License::Cc0);
        // The cover and the video are free to pass on; the song's rights are unknown.
        document.resources[1].rights = Some(free.clone());
        document.resources[2].rights = Some(free);
        document
    }

    #[test]
    fn resources_are_embedded_with_a_warning_or_kept_out_in_one_go() {
        let embedded = plan(&document(), &BTreeMap::new(), false);
        assert!(embedded.embeds("song") && embedded.references().is_empty());
        assert_eq!(embedded.warnings, [Warning::EmbedsNotDistributable("song".into())]);
        let plan = plan(&document(), &BTreeMap::new(), true);
        assert!(plan.embeds("cover") && plan.embeds("bg"));
        assert!(!plan.embeds("song"));
        assert_eq!(plan.references(), ["song"]);
        assert_eq!(plan.warnings, [Warning::KeptOut("song".into())]);
    }

    #[test]
    fn keeping_a_file_out_also_applies_to_other_ids_using_its_path() {
        let mut source = document();
        source.resources[1].path = "Song.OGG".into();
        for _ in 0..2 {
            let bundle = plan(&source, &BTreeMap::new(), true);
            assert_eq!(bundle.references(), ["cover", "song"]);
            assert!(bundle.embeds("bg"));
            source.resources.reverse();
        }
        let both = BTreeMap::from([("song".to_owned(), Placement::Embed)]);
        assert!(plan(&source, &both, true).references().is_empty());
    }

    #[test]
    fn choices_win_with_a_warning_for_what_may_not_be_passed_on() {
        let choices = BTreeMap::from([
            ("song".to_owned(), Placement::Embed),
            ("bg".to_owned(), Placement::Reference),
            ("intro".to_owned(), Placement::Embed),
        ]);
        let plan = plan(&document(), &choices, true);
        assert!(plan.embeds("song") && !plan.embeds("bg"));
        assert_eq!(
            plan.warnings,
            [
                Warning::EmbedsNotDistributable("song".into()),
                Warning::UnknownResource("intro".into())
            ]
        );
    }

    #[test]
    fn missing_resources_are_skipped_one_by_one() {
        let missing = missing(&document(), |path| path == "cover.png");
        assert_eq!(
            missing
                .iter()
                .map(|item| (item.id.as_str(), item.fallback))
                .collect::<Vec<_>>(),
            [("song", Fallback::Silent), ("bg", Fallback::NoVideo)]
        );
        assert_eq!(fallback(ResourceKind::Hitsound), Fallback::SkinSound);
        assert_eq!(fallback(ResourceKind::Texture), Fallback::SkinImage);
        assert_eq!(fallback(ResourceKind::Other), Fallback::Skip);
        assert_eq!(locate(true, true), Found::Inside);
        assert_eq!(locate(false, true), Found::Beside);
        assert_eq!(locate(false, false), Found::Missing);
    }

    #[test]
    fn plans_read_and_write_json() {
        let json = serde_json::to_value(plan(&document(), &BTreeMap::new(), true)).unwrap();
        assert_eq!(json["placements"]["song"], "reference");
        assert_eq!(
            json["warnings"][0],
            serde_json::json!({"kind": "kept_out", "id": "song"})
        );
        let choices: BTreeMap<String, Placement> = serde_json::from_str(r#"{"bg": "reference"}"#).unwrap();
        assert_eq!(choices["bg"], Placement::Reference);
    }
}
