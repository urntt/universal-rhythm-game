//! Namespaced extension data and preservation of unknown fields.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Extension data stored under one namespace, such as `simai` or `rpe`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Extension {
    /// The version of the extension's own data layout. It changes independently of the URC format version.
    pub version: u32,
    /// The extension data. Readers that do not know the namespace keep it unchanged.
    pub data: Value,
}

/// Extension data keyed by namespace.
///
/// Every format adapter, plugin and editor writes into its own namespace, so that two extensions never overwrite each
/// other's fields. Programs keep namespaces they do not understand when they save a document again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct Extensions(pub BTreeMap<String, Extension>);

impl Extensions {
    /// Creates an empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` when there is no extension data.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns the data of a namespace.
    pub fn get(&self, namespace: &str) -> Option<&Extension> {
        self.0.get(namespace)
    }

    /// Stores data under a namespace, replacing what was there.
    pub fn insert(&mut self, namespace: impl Into<String>, version: u32, data: Value) {
        self.0.insert(namespace.into(), Extension { version, data });
    }

    /// Stores a JSON object under a namespace unless it is empty.
    pub fn insert_object(&mut self, namespace: impl Into<String>, version: u32, data: serde_json::Map<String, Value>) {
        if !data.is_empty() {
            self.insert(namespace, version, Value::Object(data));
        }
    }

    /// Returns the JSON object stored under a namespace, if there is one.
    pub fn object(&self, namespace: &str) -> Option<&serde_json::Map<String, Value>> {
        self.get(namespace).and_then(|extension| extension.data.as_object())
    }
}
