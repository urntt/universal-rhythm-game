//! Taking a chart out of the library or deleting its files (D167), as VISION's removing from the library and
//! deleting files describes it.
//!
//! [`plan`] says what removing an [`Entry`] does: which index entry goes, which files are deleted and which stay,
//! and which confirmations the player has to give first. Taking a chart out of the library keeps every file.
//! Deleting a managed chart deletes URG's copy and keeps the original it was imported from; deleting a referenced
//! chart deletes the original in the player's own folder, so it needs a second, stronger confirmation. Either way
//! the play history and replays stay, and there is no recycle bin in the app: the host may move files to the
//! system's trash where it has one.
//!
//! ```
//! use urg_storage::removal::{plan, Action, Confirmation, Entry, Mode};
//!
//! let entry = Entry {
//!     id: "pack".to_owned(),
//!     mode: Mode::Referenced,
//!     path: "/songs/pack".to_owned(),
//!     original: None,
//! };
//! let unlist = plan(&entry, Action::Unlist);
//! assert!(unlist.delete.is_empty() && unlist.keep == ["/songs/pack"] && unlist.exclude_from_scans);
//! let delete = plan(&entry, Action::Delete);
//! assert_eq!(delete.delete, ["/songs/pack"]);
//! assert_eq!(delete.confirmations, [Confirmation::DeleteFiles, Confirmation::DeleteOutsideUrg]);
//! ```

use serde::{Deserialize, Serialize};

/// How a chart came into the library, as VISION's desktop library management describes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Copied into the folder URG manages, and read from that copy.
    Managed,
    /// Indexed where it is, in a folder the player added.
    Referenced,
}

/// A chart or chart pack in the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Its library ID.
    pub id: String,
    /// How it came in.
    pub mode: Mode,
    /// Where it is read from: URG's copy for a managed chart, the player's own file or folder for a referenced one.
    pub path: String,
    /// For a managed chart, the file or folder it was imported from, if URG knows it and it was not moved in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
}

/// What the player asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Take it out of the library and keep its files.
    Unlist,
    /// Delete its files as well.
    Delete,
}

/// A question the player has to answer yes to before the host goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confirmation {
    /// The files will be deleted, which the app cannot undo.
    DeleteFiles,
    /// The files are the player's own, outside the folders URG manages, so other programs may use them too.
    DeleteOutsideUrg,
}

/// What removing an entry does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// The library entry to remove, always the entry's ID.
    pub unlist: String,
    /// The files or folders to delete, once every confirmation is given.
    pub delete: Vec<String>,
    /// The files or folders that stay.
    pub keep: Vec<String>,
    /// The confirmations to ask for, in order. Empty when nothing is deleted.
    pub confirmations: Vec<Confirmation>,
    /// Whether a scan of the player's folders should skip the path from now on, so that the next refresh does not
    /// bring a referenced chart back.
    pub exclude_from_scans: bool,
}

/// What removing `entry` by `action` does. The play history, personal bests and replays always stay, as VISION
/// says, so that the chart's scores come back if it is imported again.
pub fn plan(entry: &Entry, action: Action) -> Plan {
    let mut keep = Vec::new();
    let mut delete = Vec::new();
    let mut confirmations = Vec::new();
    match action {
        Action::Unlist => keep.push(entry.path.clone()),
        Action::Delete => {
            delete.push(entry.path.clone());
            confirmations.push(Confirmation::DeleteFiles);
            if entry.mode == Mode::Referenced {
                confirmations.push(Confirmation::DeleteOutsideUrg);
            }
        }
    }
    if entry.mode == Mode::Managed
        && let Some(original) = &entry.original
        && original != &entry.path
    {
        keep.push(original.clone());
    }
    Plan {
        unlist: entry.id.clone(),
        delete,
        keep,
        confirmations,
        exclude_from_scans: entry.mode == Mode::Referenced && action == Action::Unlist,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn managed(original: Option<&str>) -> Entry {
        Entry {
            id: "pack".to_owned(),
            mode: Mode::Managed,
            path: "/urg/charts/pack".to_owned(),
            original: original.map(str::to_owned),
        }
    }

    #[test]
    fn unlisting_keeps_every_file() {
        let plan = plan(&managed(Some("/downloads/pack.zip")), Action::Unlist);
        assert_eq!(plan.unlist, "pack");
        assert!(plan.delete.is_empty() && plan.confirmations.is_empty() && !plan.exclude_from_scans);
        assert_eq!(plan.keep, ["/urg/charts/pack", "/downloads/pack.zip"]);
    }

    #[test]
    fn deleting_a_managed_chart_keeps_the_original() {
        let plan = plan(&managed(Some("/downloads/pack.zip")), Action::Delete);
        assert_eq!(plan.delete, ["/urg/charts/pack"]);
        assert_eq!(plan.keep, ["/downloads/pack.zip"]);
        assert_eq!(plan.confirmations, [Confirmation::DeleteFiles]);
        assert!(!plan.exclude_from_scans);
        let moved = super::plan(&managed(Some("/urg/charts/pack")), Action::Delete);
        assert!(moved.keep.is_empty());
        assert!(super::plan(&managed(None), Action::Delete).keep.is_empty());
    }

    #[test]
    fn plans_read_and_write_json() {
        let entry: Entry = serde_json::from_str(r#"{"id": "a", "mode": "referenced", "path": "/a"}"#).unwrap();
        assert_eq!(entry.mode, Mode::Referenced);
        let json = serde_json::to_value(plan(&entry, Action::Delete)).unwrap();
        assert_eq!(
            json["confirmations"],
            serde_json::json!(["delete_files", "delete_outside_urg"])
        );
    }
}
