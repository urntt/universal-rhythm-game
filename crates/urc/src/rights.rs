//! Who made a work and on what terms it may be shared (D179), as VISION's work licences and attribution describe.
//!
//! [`Rights`] can be set on the document's [`Metadata`] as the project default and on each [`Resource`]. A new
//! project has none: the creator picks a licence when they first publish. The default covers the chart data and the
//! resources that have no rights of their own; a resource's own rights always win, so the default never overrides
//! the terms of third-party material.
//!
//! - [`credits`] lists every item with its authors, licence, source and changes, for the attribution list written
//!   into a package and shown on a share page; [`credits_text`] writes it as plain text.
//! - [`check`] lists possible licensing problems for a [`Use`]: rights that are unknown, a song or picture that only
//!   has the project default, a no-derivatives work that was changed, a non-commercial work in a commercial use,
//!   something that may not be passed on, and custom terms to read. The results are only hints. A
//!   [`Rights::permission`] note, for permission obtained separately, silences the problems it answers.
//! - [`not_distributable`] lists the resources to leave out of a package, so that players supply them themselves.
//!
//! ```
//! use urg_urc::rights::{check, Concern, License, Rights, Use};
//! use urg_urc::{Document, Resource, ResourceKind};
//!
//! let mut document = Document::new();
//! document.metadata.rights = Some(Rights::new(License::Cc0));
//! document.resources.push(Resource {
//!     id: "music".into(),
//!     kind: ResourceKind::Music,
//!     path: "track.ogg".into(),
//!     rights: Some(Rights::new(License::AllRightsReserved)),
//!     extensions: Default::default(),
//! });
//! let concerns = check(&document, Use { commercial: false, redistribute: true });
//! assert_eq!(concerns, [Concern::NotDistributable { resource: "music".into() }]);
//! ```

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::{Document, Metadata, Resource, ResourceKind};

/// The licence of a work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum License {
    /// CC0: no rights reserved.
    Cc0,
    /// Creative Commons Attribution.
    CcBy,
    /// Creative Commons Attribution-ShareAlike.
    CcBySa,
    /// Creative Commons Attribution-NonCommercial.
    CcByNc,
    /// Creative Commons Attribution-NonCommercial-ShareAlike.
    CcByNcSa,
    /// Creative Commons Attribution-NoDerivatives.
    CcByNd,
    /// Creative Commons Attribution-NonCommercial-NoDerivatives.
    CcByNcNd,
    /// All rights reserved: nothing may be passed on without permission.
    AllRightsReserved,
    /// Terms of their own, named in [`Rights::terms`].
    Custom,
}

impl License {
    /// The short name, such as `CC BY-SA`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Cc0 => "CC0",
            Self::CcBy => "CC BY",
            Self::CcBySa => "CC BY-SA",
            Self::CcByNc => "CC BY-NC",
            Self::CcByNcSa => "CC BY-NC-SA",
            Self::CcByNd => "CC BY-ND",
            Self::CcByNcNd => "CC BY-NC-ND",
            Self::AllRightsReserved => "All rights reserved",
            Self::Custom => "Custom",
        }
    }

    /// Whether the work may be used commercially.
    pub fn allows_commercial_use(self) -> bool {
        !matches!(
            self,
            Self::CcByNc | Self::CcByNcSa | Self::CcByNcNd | Self::AllRightsReserved
        )
    }

    /// Whether changed versions of the work may be shared.
    pub fn allows_changes(self) -> bool {
        !matches!(self, Self::CcByNd | Self::CcByNcNd | Self::AllRightsReserved)
    }

    /// Whether changed versions must be shared under the same licence.
    pub fn is_share_alike(self) -> bool {
        matches!(self, Self::CcBySa | Self::CcByNcSa)
    }

    /// Whether the work may be passed on at all, changed or not.
    pub fn allows_redistribution(self) -> bool {
        !matches!(self, Self::AllRightsReserved)
    }

    /// The page of the licence for a Creative Commons `version` such as `4.0`, or `None` for a licence that has
    /// none. CC0 is always version 1.0.
    pub fn url(self, version: &str) -> Option<String> {
        let path = match self {
            Self::Cc0 => return Some("https://creativecommons.org/publicdomain/zero/1.0/".to_owned()),
            Self::CcBy => "by",
            Self::CcBySa => "by-sa",
            Self::CcByNc => "by-nc",
            Self::CcByNcSa => "by-nc-sa",
            Self::CcByNd => "by-nd",
            Self::CcByNcNd => "by-nc-nd",
            Self::AllRightsReserved | Self::Custom => return None,
        };
        Some(format!("https://creativecommons.org/licenses/{path}/{version}/"))
    }
}

/// The Creative Commons version assumed when [`Rights::version`] is not given.
pub const DEFAULT_CC_VERSION: &str = "4.0";

/// Who made a work, on what terms it may be shared, and where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Rights {
    /// The licence.
    pub license: License,
    /// The licence version, such as `3.0`, for Creative Commons licences. [`DEFAULT_CC_VERSION`] when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The name or text of custom terms.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub terms: String,
    /// The authors to credit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    /// Where the work came from, such as an album or a site.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// A link to the original.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link: String,
    /// What was changed, such as `cropped and recoloured`. Empty for an unchanged work.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub changes: String,
    /// A note on permission obtained apart from the licence, such as the composer's written consent.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub permission: String,
}

impl Rights {
    /// Rights under `license` with nothing else filled in.
    pub fn new(license: License) -> Self {
        Self {
            license,
            version: None,
            terms: String::new(),
            authors: Vec::new(),
            source: String::new(),
            link: String::new(),
            changes: String::new(),
            permission: String::new(),
        }
    }

    /// The page of the licence, as [`License::url`] gives it.
    pub fn license_url(&self) -> Option<String> {
        self.license.url(self.version.as_deref().unwrap_or(DEFAULT_CC_VERSION))
    }

    fn has_permission(&self) -> bool {
        !self.permission.trim().is_empty()
    }

    fn is_changed(&self) -> bool {
        !self.changes.trim().is_empty()
    }
}

/// What an attribution or a concern is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "item", rename_all = "snake_case")]
pub enum Item {
    /// The chart data the creator made.
    Charts,
    /// A resource, by ID.
    Resource {
        /// The resource ID.
        id: String,
    },
}

/// Where the rights of an item come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Set on the item itself.
    Own,
    /// The project default.
    Default,
    /// Nothing is known.
    Unknown,
}

/// One entry of the attribution list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credit {
    /// The item.
    #[serde(flatten)]
    pub item: Item,
    /// The resource kind, or `None` for the chart data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ResourceKind>,
    /// Where the rights come from.
    pub origin: Origin,
    /// The rights, or `None` when they are unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rights: Option<Rights>,
    /// The page of the licence, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_url: Option<String>,
}

/// The rights that apply to `resource`: its own, or else the project default.
pub fn effective<'a>(metadata: &'a Metadata, resource: &'a Resource) -> (Origin, Option<&'a Rights>) {
    match (&resource.rights, &metadata.rights) {
        (Some(rights), _) => (Origin::Own, Some(rights)),
        (None, Some(rights)) => (Origin::Default, Some(rights)),
        (None, None) => (Origin::Unknown, None),
    }
}

/// The attribution list: the chart data first, then each resource in document order.
pub fn credits(document: &Document) -> Vec<Credit> {
    let credit = |item, kind, origin, rights: Option<&Rights>| Credit {
        item,
        kind,
        origin,
        license_url: rights.and_then(Rights::license_url),
        rights: rights.cloned(),
    };
    let charts = match &document.metadata.rights {
        Some(rights) => credit(Item::Charts, None, Origin::Own, Some(rights)),
        None => credit(Item::Charts, None, Origin::Unknown, None),
    };
    let resources = document.resources.iter().map(|resource| {
        let (origin, rights) = effective(&document.metadata, resource);
        let item = Item::Resource {
            id: resource.id.clone(),
        };
        credit(item, Some(resource.kind), origin, rights)
    });
    std::iter::once(charts).chain(resources).collect()
}

/// The attribution list as plain text, one block per item, as packages carry it.
pub fn credits_text(document: &Document) -> String {
    let mut text = String::new();
    for credit in credits(document) {
        let name = match &credit.item {
            Item::Charts => "Charts".to_owned(),
            Item::Resource { id } => {
                let path = document
                    .resources
                    .iter()
                    .find(|resource| &resource.id == id)
                    .map(|resource| &resource.path);
                path.map_or_else(|| id.clone(), |path| format!("{id} ({path})"))
            }
        };
        let _ = writeln!(text, "{name}");
        match &credit.rights {
            None => text.push_str("  License: unknown\n"),
            Some(rights) => {
                let mut license = rights.license.name().to_owned();
                if let Some(url) = &credit.license_url {
                    let _ = write!(license, " {url}");
                }
                if !rights.terms.is_empty() {
                    let _ = write!(license, ": {}", rights.terms);
                }
                let lines = [
                    ("Authors", rights.authors.join(", ")),
                    ("License", license),
                    ("Source", rights.source.clone()),
                    ("Link", rights.link.clone()),
                    ("Changes", rights.changes.clone()),
                    ("Permission", rights.permission.clone()),
                ];
                for (label, value) in lines {
                    if !value.is_empty() {
                        let _ = writeln!(text, "  {label}: {value}");
                    }
                }
            }
        }
        text.push('\n');
    }
    text
}

/// How a work is about to be used, for [`check`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Use {
    /// The use earns money, such as a paid pack.
    pub commercial: bool,
    /// The files are passed on to others, as an exported package or an upload does.
    pub redistribute: bool,
}

/// A possible licensing problem. Only a hint: the creator decides, and a reviewer checks.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "concern", rename_all = "snake_case")]
pub enum Concern {
    /// The chart data has no licence yet.
    ChartsUnlicensed,
    /// Nothing is known about the resource's rights.
    Unknown {
        /// The resource ID.
        resource: String,
    },
    /// A song, picture or video only has the project default, which is rarely right for third-party material.
    OnlyDefault {
        /// The resource ID.
        resource: String,
    },
    /// The resource is under a no-derivatives licence and was changed.
    ChangedNoDerivatives {
        /// The resource ID.
        resource: String,
    },
    /// The resource was changed and its licence asks for changed versions to keep the same licence, which the
    /// project default does not.
    ShareAlike {
        /// The resource ID.
        resource: String,
    },
    /// The item may not be used commercially.
    NonCommercial {
        /// The item.
        #[serde(flatten)]
        item: Item,
    },
    /// The resource may not be passed on.
    NotDistributable {
        /// The resource ID.
        resource: String,
    },
    /// The resource has custom terms to read.
    CustomTerms {
        /// The resource ID.
        resource: String,
    },
}

/// The possible licensing problems for `use_`, in item order, as the [module](self) describes.
pub fn check(document: &Document, use_: Use) -> Vec<Concern> {
    let metadata = &document.metadata;
    let mut concerns = Vec::new();
    match &metadata.rights {
        None => concerns.push(Concern::ChartsUnlicensed),
        Some(rights) if use_.commercial && !rights.license.allows_commercial_use() && !rights.has_permission() => {
            concerns.push(Concern::NonCommercial { item: Item::Charts });
        }
        Some(_) => {}
    }
    for resource in &document.resources {
        let id = || resource.id.clone();
        let (origin, rights) = effective(metadata, resource);
        let Some(rights) = rights else {
            concerns.push(Concern::Unknown { resource: id() });
            continue;
        };
        let third_party = matches!(
            resource.kind,
            ResourceKind::Music | ResourceKind::Illustration | ResourceKind::Video
        );
        if origin == Origin::Default && third_party {
            concerns.push(Concern::OnlyDefault { resource: id() });
        }
        if origin == Origin::Default {
            continue;
        }
        let license = rights.license;
        let allowed = rights.has_permission();
        if rights.is_changed() && !license.allows_changes() && !allowed {
            concerns.push(Concern::ChangedNoDerivatives { resource: id() });
        }
        let same = metadata
            .rights
            .as_ref()
            .is_some_and(|project| project.license == license);
        if rights.is_changed() && license.is_share_alike() && !same && !allowed {
            concerns.push(Concern::ShareAlike { resource: id() });
        }
        if use_.commercial && !license.allows_commercial_use() && !allowed {
            concerns.push(Concern::NonCommercial {
                item: Item::Resource { id: id() },
            });
        }
        if use_.redistribute && !license.allows_redistribution() && !allowed {
            concerns.push(Concern::NotDistributable { resource: id() });
        }
        if license == License::Custom && !allowed {
            concerns.push(Concern::CustomTerms { resource: id() });
        }
    }
    concerns
}

/// The IDs of the resources that should stay out of a package passed on to others: those whose rights are unknown
/// and those that may not be passed on without a permission note. Charts can keep referring to them by path, for
/// players to supply.
pub fn not_distributable(document: &Document) -> Vec<String> {
    document
        .resources
        .iter()
        .filter(|resource| match effective(&document.metadata, resource).1 {
            None => true,
            Some(rights) => !rights.license.allows_redistribution() && !rights.has_permission(),
        })
        .map(|resource| resource.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resource(id: &str, kind: ResourceKind, rights: Option<Rights>) -> Resource {
        Resource {
            id: id.into(),
            kind,
            path: format!("{id}.bin"),
            rights,
            extensions: Default::default(),
        }
    }

    fn document() -> Document {
        let mut document = Document::new();
        let mut own = Rights::new(License::CcBySa);
        own.authors = vec!["Mapper".into()];
        document.metadata.rights = Some(own);
        let mut cover = Rights::new(License::CcBy);
        cover.authors = vec!["Painter".into()];
        cover.link = "https://example.org/cover".into();
        cover.changes = "cropped".into();
        document.resources = vec![
            resource(
                "music",
                ResourceKind::Music,
                Some(Rights::new(License::AllRightsReserved)),
            ),
            resource("cover", ResourceKind::Illustration, Some(cover)),
            resource("hit", ResourceKind::Hitsound, None),
        ];
        document
    }

    #[test]
    fn every_licence_has_a_name_permissions_and_a_page_where_it_has_one() {
        use License::{AllRightsReserved, Cc0, CcBy, CcByNc, CcByNcNd, CcByNcSa, CcByNd, CcBySa, Custom};
        // Name, commercial use, changes, share-alike, passing on, and the 4.0 page's path.
        let table = [
            (Cc0, "CC0", true, true, false, true, Some("publicdomain/zero/1.0")),
            (CcBy, "CC BY", true, true, false, true, Some("licenses/by/4.0")),
            (CcBySa, "CC BY-SA", true, true, true, true, Some("licenses/by-sa/4.0")),
            (CcByNc, "CC BY-NC", false, true, false, true, Some("licenses/by-nc/4.0")),
            (
                CcByNcSa,
                "CC BY-NC-SA",
                false,
                true,
                true,
                true,
                Some("licenses/by-nc-sa/4.0"),
            ),
            (CcByNd, "CC BY-ND", true, false, false, true, Some("licenses/by-nd/4.0")),
            (
                CcByNcNd,
                "CC BY-NC-ND",
                false,
                false,
                false,
                true,
                Some("licenses/by-nc-nd/4.0"),
            ),
            (
                AllRightsReserved,
                "All rights reserved",
                false,
                false,
                false,
                false,
                None,
            ),
            (Custom, "Custom", true, true, false, true, None),
        ];
        for (licence, name, commercial, changes, share_alike, redistribution, page) in table {
            assert_eq!(licence.name(), name);
            assert_eq!(
                (
                    licence.allows_commercial_use(),
                    licence.allows_changes(),
                    licence.is_share_alike(),
                    licence.allows_redistribution()
                ),
                (commercial, changes, share_alike, redistribution),
                "{name}"
            );
            let expected = page.map(|path| format!("https://creativecommons.org/{path}/"));
            assert_eq!(licence.url(DEFAULT_CC_VERSION), expected, "{name}");
        }
        // CC0 has one version; the others take the one given.
        assert_eq!(Cc0.url("3.0"), Cc0.url("4.0"));
        assert_eq!(
            CcBy.url("3.0").as_deref(),
            Some("https://creativecommons.org/licenses/by/3.0/")
        );
    }

    #[test]
    fn the_default_covers_what_has_no_rights() {
        let credits = credits(&document());
        assert_eq!(credits.len(), 4);
        assert_eq!(credits[0].item, Item::Charts);
        assert_eq!(
            credits[0].license_url.as_deref(),
            Some("https://creativecommons.org/licenses/by-sa/4.0/")
        );
        assert_eq!(credits[1].origin, Origin::Own);
        assert_eq!(credits[1].license_url, None);
        assert_eq!(credits[3].origin, Origin::Default);
        let text = credits_text(&document());
        assert!(text.starts_with("Charts\n  Authors: Mapper\n  License: CC BY-SA https://creativecommons.org/"));
        assert!(text.contains("cover (cover.bin)\n  Authors: Painter\n"));
        assert!(text.contains("  Changes: cropped\n"));
        let json = serde_json::to_value(&credits[1]).unwrap();
        assert_eq!(json["item"], "resource");
        assert_eq!(json["id"], "music");
    }

    #[test]
    fn checks_follow_the_licence_and_the_use() {
        let mut document = document();
        assert_eq!(
            check(&document, Use::default()),
            [],
            "CC BY asks nothing of changed versions"
        );
        document.resources[1].rights.as_mut().unwrap().license = License::CcByNcNd;
        let all = Use {
            commercial: true,
            redistribute: true,
        };
        let music = || Item::Resource { id: "music".into() };
        let cover = || Item::Resource { id: "cover".into() };
        assert_eq!(
            check(&document, all),
            [
                Concern::NonCommercial { item: music() },
                Concern::NotDistributable {
                    resource: "music".into()
                },
                Concern::ChangedNoDerivatives {
                    resource: "cover".into()
                },
                Concern::NonCommercial { item: cover() },
            ]
        );
        document.resources[1].rights.as_mut().unwrap().permission = "Written consent, 2026-12-01".into();
        document.resources[0].rights.as_mut().unwrap().permission = "Licensed from the label".into();
        assert_eq!(check(&document, all), []);
        assert_eq!(not_distributable(&document), Vec::<String>::new());
    }

    #[test]
    fn share_alike_defaults_and_unknown_rights() {
        let mut document = document();
        document.resources[1].rights.as_mut().unwrap().license = License::CcBySa;
        assert_eq!(
            check(&document, Use::default()),
            [],
            "the charts share the same licence"
        );
        document.metadata.rights.as_mut().unwrap().license = License::CcBy;
        assert_eq!(
            check(&document, Use::default()),
            [Concern::ShareAlike {
                resource: "cover".into()
            }]
        );
        document.resources[2].kind = ResourceKind::Video;
        document.resources[1].rights.as_mut().unwrap().license = License::Custom;
        assert_eq!(
            check(&document, Use::default()),
            [
                Concern::CustomTerms {
                    resource: "cover".into()
                },
                Concern::OnlyDefault { resource: "hit".into() },
            ]
        );
        document.metadata.rights = None;
        assert_eq!(
            check(&document, Use::default()),
            [
                Concern::ChartsUnlicensed,
                Concern::CustomTerms {
                    resource: "cover".into()
                },
                Concern::Unknown { resource: "hit".into() },
            ]
        );
        assert_eq!(not_distributable(&document), ["music", "hit"]);
        assert_eq!(credits(&document)[0].origin, Origin::Unknown);
        assert!(credits_text(&document).starts_with("Charts\n  License: unknown\n"));
        assert!(License::CcByNc.url("3.0").unwrap().ends_with("/by-nc/3.0/"));
        assert_eq!(License::Cc0.name(), "CC0");
    }
}
