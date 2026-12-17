//! Plugin packages for Universal Rhythm Game, as VISION's plugin and script system describes them.
//!
//! A [`Manifest`] is what a `.urp` package declares about itself: its ID, version, the plugin API versions it
//! works with, the [`Permission`]s it asks for and the plugins it depends on. [`Installed`] adds what the player
//! decided: whether it is enabled, whether its version is locked, and the permissions granted. [`check`] lists what
//! keeps plugins from loading, and [`load_order`] gives the order to load the rest, each after its dependencies.
//! [`versions`] checks for updates and keeps earlier versions to roll back to, and [`package`] reads a `.urp`
//! package or an unpacked plugin folder and picks the entry points to load on each platform.
//!
//! Which runtimes plugins use and how they are isolated are still under discussion; this crate only reads what a
//! package declares and what the player chose, so that the plugin manager and the loader agree.
//!
//! ```
//! use urg_plugin::{API_VERSION, Installed, Manifest, Permission, Version, load_order};
//!
//! let base = Installed::enabled(Manifest::new("notes", Version::new(1, 2, 0)));
//! let mut extra = Manifest::new("notes-extra", Version::new(0, 3, 0));
//! extra.dependencies.insert("notes".into(), "^1.1".parse().expect("a valid requirement"));
//! extra.permissions.insert(Permission::Network);
//! let mut extra = Installed::enabled(extra);
//!
//! let order = load_order(&[base.clone(), extra.clone()], &API_VERSION);
//! assert_eq!(order.load, ["notes"]); // Network access is not granted yet.
//! extra.grants.insert(Permission::Network);
//! assert_eq!(load_order(&[base, extra], &API_VERSION).load, ["notes", "notes-extra"]);
//! ```

pub mod package;
pub mod versions;

use std::collections::{BTreeMap, BTreeSet};

pub use semver::{Error as VersionError, Version, VersionReq};

/// The version of the plugin API this crate describes. Plugins declare the API versions they work with, and the API
/// keeps its own version apart from URG's, as VISION's version management says.
pub const API_VERSION: Version = Version::new(0, 1, 0);
use serde::{Deserialize, Serialize};

/// What a plugin may do, as VISION's extension permissions list them.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Read the current chart.
    ChartRead,
    /// Change the project open in the editor.
    ChartWrite,
    /// Draw shapes and effects.
    Rendering,
    /// Play and process sound.
    Audio,
    /// Receive play input.
    Input,
    /// Keep its own settings and data.
    Storage,
    /// Open files the player picks.
    Files,
    /// Connect to other services.
    Network,
    /// Talk to a given device.
    Devices,
}

impl Permission {
    /// Whether the player has to grant it on its own. The others come with enabling the plugin, because they
    /// reach nothing outside the game: reading the chart, drawing, sound, input and the plugin's own storage.
    pub fn needs_grant(self) -> bool {
        matches!(self, Self::ChartWrite | Self::Files | Self::Network | Self::Devices)
    }
}

/// What a plugin package declares.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// A name that stays the same across versions, such as `notes-extra`.
    pub id: String,
    /// The name to show.
    #[serde(default)]
    pub name: String,
    /// Its version.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub version: Version,
    /// The plugin API versions it works with, or `None` for any.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub api: Option<VersionReq>,
    /// The permissions it asks for.
    #[serde(default)]
    pub permissions: BTreeSet<Permission>,
    /// The plugins it needs, by ID, with the versions it works with.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "BTreeMap<String, String>"))]
    pub dependencies: BTreeMap<String, VersionReq>,
}

impl Manifest {
    /// A manifest with no requirements, permissions or dependencies.
    pub fn new(id: &str, version: Version) -> Self {
        Self {
            id: id.to_owned(),
            name: id.to_owned(),
            version,
            api: None,
            permissions: BTreeSet::new(),
            dependencies: BTreeMap::new(),
        }
    }

    /// The permissions it asks for that `granted` does not hold and the player has to grant. Use it after an update
    /// to ask for only what the new version adds.
    pub fn ungranted(&self, granted: &BTreeSet<Permission>) -> BTreeSet<Permission> {
        self.permissions
            .iter()
            .copied()
            .filter(|permission| permission.needs_grant() && !granted.contains(permission))
            .collect()
    }
}

/// An installed plugin with the player's choices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    /// What its package declares.
    pub manifest: Manifest,
    /// Whether the player enabled it.
    #[serde(default)]
    pub is_enabled: bool,
    /// Whether the player locked this version, so that updates are not offered.
    #[serde(default)]
    pub is_locked: bool,
    /// The permissions the player granted.
    #[serde(default)]
    pub grants: BTreeSet<Permission>,
}

impl Installed {
    /// A plugin the player enabled without granting anything.
    pub fn enabled(manifest: Manifest) -> Self {
        Self {
            manifest,
            is_enabled: true,
            is_locked: false,
            grants: BTreeSet::new(),
        }
    }
}

/// Something that keeps a plugin from loading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "issue")]
pub enum Issue {
    /// Two installed plugins have the same ID.
    Duplicate {
        /// The ID.
        plugin: String,
    },
    /// It does not work with this version of the plugin API.
    Api {
        /// The plugin's ID.
        plugin: String,
        /// The versions it works with.
        requirement: VersionReq,
    },
    /// A permission it needs is not granted.
    Ungranted {
        /// The plugin's ID.
        plugin: String,
        /// The permissions missing.
        permissions: BTreeSet<Permission>,
    },
    /// A plugin it needs is not installed.
    Missing {
        /// The plugin's ID.
        plugin: String,
        /// The plugin it needs.
        dependency: String,
        /// The versions it works with.
        requirement: VersionReq,
    },
    /// A plugin it needs is installed in a version it does not work with.
    Conflict {
        /// The plugin's ID.
        plugin: String,
        /// The plugin it needs.
        dependency: String,
        /// The versions it works with.
        requirement: VersionReq,
        /// The version installed.
        installed: Version,
    },
    /// A plugin it needs is disabled, or cannot load itself.
    Unavailable {
        /// The plugin's ID.
        plugin: String,
        /// The plugin it needs.
        dependency: String,
    },
    /// It depends on itself through these plugins.
    Cycle {
        /// The plugins in the cycle, in ID order.
        plugins: Vec<String>,
    },
}

impl Issue {
    /// The plugin the issue keeps from loading; for a cycle, the first in it.
    pub fn plugin(&self) -> &str {
        match self {
            Self::Duplicate { plugin }
            | Self::Api { plugin, .. }
            | Self::Ungranted { plugin, .. }
            | Self::Missing { plugin, .. }
            | Self::Conflict { plugin, .. }
            | Self::Unavailable { plugin, .. } => plugin,
            Self::Cycle { plugins } => plugins.first().map_or("", String::as_str),
        }
    }
}

/// What to load and why the rest stays unloaded.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LoadOrder {
    /// The enabled plugins to load, each after its dependencies, by ID; ties in ID order.
    pub load: Vec<String>,
    /// Why each enabled plugin left out stays unloaded.
    pub issues: Vec<Issue>,
}

/// Everything that keeps enabled plugins from loading with plugin API version `api`. Disabled plugins are not
/// checked, but an enabled plugin that needs one gets [`Issue::Unavailable`].
pub fn check(installed: &[Installed], api: &Version) -> Vec<Issue> {
    load_order(installed, api).issues
}

/// The enabled plugins to load with plugin API version `api`, dependencies first, and the issues that keep the
/// others back. A plugin is left out when it has an issue of its own or needs a plugin that is left out.
pub fn load_order(installed: &[Installed], api: &Version) -> LoadOrder {
    let mut issues = Vec::new();
    let mut by_id: BTreeMap<&str, &Installed> = BTreeMap::new();
    let mut duplicates = BTreeSet::new();
    for plugin in installed {
        if by_id.insert(&plugin.manifest.id, plugin).is_some() {
            duplicates.insert(plugin.manifest.id.as_str());
        }
    }
    for &id in &duplicates {
        issues.push(Issue::Duplicate { plugin: id.to_owned() });
    }
    let enabled: BTreeMap<&str, &Installed> = by_id
        .iter()
        .filter(|(id, plugin)| plugin.is_enabled && !duplicates.contains(*id))
        .map(|(&id, &plugin)| (id, plugin))
        .collect();

    // Issues of a plugin's own, and of the versions it finds installed.
    let mut blocked: BTreeSet<&str> = BTreeSet::new();
    for (&id, plugin) in &enabled {
        let manifest = &plugin.manifest;
        let before = issues.len();
        if let Some(requirement) = manifest.api.as_ref().filter(|requirement| !requirement.matches(api)) {
            issues.push(Issue::Api {
                plugin: id.to_owned(),
                requirement: requirement.clone(),
            });
        }
        let ungranted = manifest.ungranted(&plugin.grants);
        if !ungranted.is_empty() {
            issues.push(Issue::Ungranted {
                plugin: id.to_owned(),
                permissions: ungranted,
            });
        }
        for (dependency, requirement) in &manifest.dependencies {
            match by_id.get(dependency.as_str()) {
                None => issues.push(Issue::Missing {
                    plugin: id.to_owned(),
                    dependency: dependency.clone(),
                    requirement: requirement.clone(),
                }),
                Some(found) if !requirement.matches(&found.manifest.version) => issues.push(Issue::Conflict {
                    plugin: id.to_owned(),
                    dependency: dependency.clone(),
                    requirement: requirement.clone(),
                    installed: found.manifest.version.clone(),
                }),
                Some(_) => {}
            }
        }
        if issues.len() > before {
            blocked.insert(id);
        }
    }

    // Load in dependency order, leaving out what needs a plugin that cannot load.
    let mut load: Vec<String> = Vec::new();
    let mut loaded: BTreeSet<&str> = BTreeSet::new();
    let mut waiting: BTreeSet<&str> = enabled.keys().copied().filter(|id| !blocked.contains(id)).collect();
    loop {
        let mut progressed = false;
        for &id in &waiting.clone() {
            let dependencies = &enabled[id].manifest.dependencies;
            if let Some(dependency) = dependencies.keys().find(|dependency| {
                let dependency = dependency.as_str();
                !enabled.contains_key(dependency) || blocked.contains(dependency)
            }) {
                issues.push(Issue::Unavailable {
                    plugin: id.to_owned(),
                    dependency: dependency.clone(),
                });
                blocked.insert(id);
                waiting.remove(id);
                progressed = true;
            } else if dependencies
                .keys()
                .all(|dependency| loaded.contains(dependency.as_str()))
            {
                load.push(id.to_owned());
                loaded.insert(id);
                waiting.remove(id);
                progressed = true;
            }
        }
        if waiting.is_empty() {
            break;
        }
        if !progressed {
            // What is still waiting waits on itself: each plugin in a cycle, and those needing them.
            issues.push(Issue::Cycle {
                plugins: waiting.iter().map(|&id| id.to_owned()).collect(),
            });
            break;
        }
    }
    LoadOrder { load, issues }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api() -> Version {
        Version::new(0, 2, 0)
    }

    fn needing(id: &str, dependency: &str, requirement: &str) -> Installed {
        let mut manifest = Manifest::new(id, Version::new(1, 0, 0));
        manifest
            .dependencies
            .insert(dependency.into(), requirement.parse().unwrap());
        Installed::enabled(manifest)
    }

    #[test]
    fn dependencies_load_first() {
        let plugins = [
            needing("c", "b", "1"),
            needing("b", "a", "^1.0"),
            Installed::enabled(Manifest::new("a", Version::new(1, 4, 0))),
        ];
        let order = load_order(&plugins, &api());
        assert_eq!(order.load, ["a", "b", "c"]);
        assert!(order.issues.is_empty());
    }

    #[test]
    fn missing_and_conflicting_dependencies_hold_plugins_back() {
        let plugins = [
            needing("b", "a", "^2"),
            Installed::enabled(Manifest::new("a", Version::new(1, 4, 0))),
            needing("c", "z", "*"),
        ];
        let order = load_order(&plugins, &api());
        assert_eq!(order.load, ["a"]);
        let conflict = &order.issues[0];
        assert!(matches!(conflict, Issue::Conflict { installed, .. } if installed.major == 1));
        assert_eq!(conflict.plugin(), "b");
        assert!(
            matches!(&order.issues[1], Issue::Missing { plugin, dependency, .. } if plugin == "c" && dependency == "z")
        );
    }

    #[test]
    fn plugins_needing_a_disabled_or_held_back_plugin_wait() {
        let mut disabled = Installed::enabled(Manifest::new("a", Version::new(1, 0, 0)));
        disabled.is_enabled = false;
        let mut old = Manifest::new("x", Version::new(1, 0, 0));
        old.api = Some("^0.1".parse().unwrap());
        let plugins = [
            disabled,
            needing("b", "a", "*"),
            Installed::enabled(old),
            needing("y", "x", "*"),
        ];
        let order = load_order(&plugins, &api());
        assert!(order.load.is_empty());
        assert_eq!(
            order.issues.iter().map(Issue::plugin).collect::<Vec<_>>(),
            ["x", "b", "y"]
        );
        assert!(matches!(&order.issues[1], Issue::Unavailable { dependency, .. } if dependency == "a"));
        assert_eq!(check(&plugins, &Version::new(0, 1, 5)).len(), 1);
    }

    #[test]
    fn sensitive_permissions_need_a_grant() {
        let mut manifest = Manifest::new("net", Version::new(1, 0, 0));
        manifest
            .permissions
            .extend([Permission::Rendering, Permission::Network, Permission::Files]);
        let mut plugin = Installed::enabled(manifest);
        let order = load_order(std::slice::from_ref(&plugin), &api());
        assert_eq!(
            order.issues,
            [Issue::Ungranted {
                plugin: "net".into(),
                permissions: BTreeSet::from([Permission::Files, Permission::Network])
            }]
        );
        plugin.grants.extend([Permission::Files, Permission::Network]);
        assert_eq!(load_order(std::slice::from_ref(&plugin), &api()).load, ["net"]);
        let mut update = plugin.manifest.clone();
        update.permissions.insert(Permission::Devices);
        assert_eq!(update.ungranted(&plugin.grants), BTreeSet::from([Permission::Devices]));
    }

    #[test]
    fn cycles_and_duplicates_are_reported() {
        let plugins = [
            needing("a", "b", "*"),
            needing("b", "a", "*"),
            needing("c", "a", "*"),
            Installed::enabled(Manifest::new("d", Version::new(1, 0, 0))),
        ];
        let order = load_order(&plugins, &api());
        assert_eq!(order.load, ["d"]);
        assert_eq!(
            order.issues,
            [Issue::Cycle {
                plugins: vec!["a".into(), "b".into(), "c".into()]
            }]
        );
        let twice = [
            Installed::enabled(Manifest::new("d", Version::new(1, 0, 0))),
            Installed::enabled(Manifest::new("d", Version::new(2, 0, 0))),
        ];
        let order = load_order(&twice, &api());
        assert!(order.load.is_empty());
        assert_eq!(order.issues, [Issue::Duplicate { plugin: "d".into() }]);
    }

    #[test]
    fn manifests_read_as_json() {
        let plugin: Installed = serde_json::from_str(
            r#"{"manifest": {"id": "a", "version": "1.0.0", "api": ">=0.1", "permissions": ["audio"],
                "dependencies": {"b": "^2"}}, "is_enabled": true}"#,
        )
        .unwrap();
        assert!(plugin.manifest.permissions.contains(&Permission::Audio));
        assert!(plugin.grants.is_empty());
        let issue = serde_json::to_string(&Issue::Missing {
            plugin: "a".into(),
            dependency: "b".into(),
            requirement: "^2".parse().unwrap(),
        })
        .unwrap();
        assert_eq!(
            issue,
            r#"{"issue":"missing","plugin":"a","dependency":"b","requirement":"^2"}"#
        );
    }
}
