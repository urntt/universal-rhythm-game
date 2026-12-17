//! Where URG keeps its files, as VISION's custom directories and portable mode describe them.
//!
//! The host passes the platform's default directories and, on desktop, the directory the program runs from. A
//! player may move each [`Kind`] of data to a directory of their own, and portable mode keeps everything URG manages
//! beside the program, so that copying that one directory moves the whole install. [`layout`] gives the directories
//! to use and [`moves`] what to move when they change. Charts kept by reference stay where they are, so the host
//! still has to reach their paths after a move.
//!
//! ```
//! use urg_storage::dirs::{Defaults, Kind, Settings, layout};
//!
//! let defaults = Defaults::new("/home/a/.local/share/urg", "/home/a/.cache/urg", "/home/a/Videos/URG", "/home/a/URG");
//! let mut settings = Settings::default();
//! settings.is_portable = true;
//! settings.directories.insert(Kind::Recordings, "/media/disk/urg".into());
//! let layout = layout(&defaults, &settings, Some("/opt/urg")).expect("the directories do not overlap");
//! assert_eq!(layout.directories[&Kind::Data], "/opt/urg/data");
//! assert_eq!(layout.directories[&Kind::Recordings], "/media/disk/urg");
//! assert_eq!(layout.outside_program, [Kind::Recordings]);
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A kind of data URG keeps in its own directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Settings, the library, scores and imported charts.
    Data,
    /// Caches that can be made again, which clearing the cache deletes.
    Cache,
    /// Recorded videos.
    Recordings,
    /// Offline backups.
    Backups,
}

impl Kind {
    /// Every kind, in a fixed order.
    pub const ALL: [Kind; 4] = [Self::Data, Self::Cache, Self::Recordings, Self::Backups];

    /// The name of its directory inside the program's directory in portable mode.
    pub fn portable_name(self) -> &'static str {
        match self {
            Self::Data => "data",
            Self::Cache => "cache",
            Self::Recordings => "recordings",
            Self::Backups => "backups",
        }
    }
}

/// The platform's default directory for each kind, as the host finds them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Defaults {
    /// The directories by kind. A kind left out uses the data directory with its portable name added.
    pub directories: BTreeMap<Kind, String>,
    /// Whether paths that differ only in letter case are the same directory, as on Windows and by default on macOS.
    #[serde(default)]
    pub is_case_insensitive: bool,
}

impl Defaults {
    /// Defaults for the four directories, on a file system where letter case matters.
    pub fn new(data: &str, cache: &str, recordings: &str, backups: &str) -> Self {
        Self {
            directories: BTreeMap::from([
                (Kind::Data, data.to_owned()),
                (Kind::Cache, cache.to_owned()),
                (Kind::Recordings, recordings.to_owned()),
                (Kind::Backups, backups.to_owned()),
            ]),
            is_case_insensitive: false,
        }
    }
}

/// The player's choices.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Settings {
    /// Whether to keep everything beside the program.
    #[serde(default)]
    pub is_portable: bool,
    /// Directories the player chose, by kind. In portable mode a relative path is inside the program's directory.
    #[serde(default)]
    pub directories: BTreeMap<Kind, String>,
}

/// The directories to use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    /// The directory for each kind.
    pub directories: BTreeMap<Kind, String>,
    /// In portable mode, the kinds the player put outside the program's directory, which do not move with it.
    pub outside_program: Vec<Kind>,
}

/// Why a layout cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize)]
#[serde(rename_all = "snake_case", tag = "problem")]
pub enum Problem {
    /// Portable mode needs the program's directory, which this platform did not give.
    #[error("portable mode is not available here")]
    NoProgramDirectory,
    /// A directory is empty, or relative outside portable mode.
    #[error("the {kind:?} directory must be a full path")]
    NotAbsolute {
        /// The kind whose directory it is.
        kind: Kind,
    },
    /// Two kinds share one directory.
    #[error("the {first:?} and {second:?} directories are the same")]
    Same {
        /// One kind.
        first: Kind,
        /// The other kind.
        second: Kind,
    },
    /// A directory is inside the cache directory, so clearing the cache would delete it.
    #[error("the {kind:?} directory is inside the cache directory")]
    InsideCache {
        /// The kind whose directory it is.
        kind: Kind,
    },
}

/// A directory to move when the layout changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    /// What is in it.
    pub kind: Kind,
    /// Where it is now.
    pub from: String,
    /// Where it goes.
    pub to: String,
}

/// Whether `path` is a full path: starting with `/` or `\`, or with a drive letter and a colon.
fn is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with(['/', '\\']) || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

/// The separator a path uses: `\` when it has one and no `/`.
fn separator(path: &str) -> char {
    if path.contains('\\') && !path.contains('/') {
        '\\'
    } else {
        '/'
    }
}

fn join(base: &str, relative: &str) -> String {
    let sep = separator(base);
    let relative = relative.trim_start_matches(['/', '\\']);
    if relative.is_empty() {
        return base.to_owned();
    }
    let relative: String = relative
        .chars()
        .map(|c| if c == '/' || c == '\\' { sep } else { c })
        .collect();
    format!("{}{sep}{relative}", base.trim_end_matches(['/', '\\']))
}

/// The path's parts, without empty parts or `.`, so that `/a//b/` and `/a/./b` compare equal.
fn parts(path: &str, is_case_insensitive: bool) -> Vec<String> {
    path.split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .map(|part| {
            if is_case_insensitive {
                part.to_lowercase()
            } else {
                part.to_owned()
            }
        })
        .collect()
}

/// The directories for `settings`, from the platform's `defaults` and, for portable mode, the directory the
/// program runs from.
///
/// # Errors
///
/// [`Problem::NoProgramDirectory`] for portable mode without a program directory, [`Problem::NotAbsolute`] for an
/// empty directory or a relative one outside portable mode, [`Problem::Same`] when two kinds share a directory, and
/// [`Problem::InsideCache`] when a directory is inside the cache directory.
pub fn layout(defaults: &Defaults, settings: &Settings, program: Option<&str>) -> Result<Layout, Problem> {
    let program = match (settings.is_portable, program) {
        (true, None) => return Err(Problem::NoProgramDirectory),
        (true, Some(program)) => Some(program),
        (false, _) => None,
    };
    let mut directories = BTreeMap::new();
    let mut outside_program = Vec::new();
    for kind in Kind::ALL {
        let chosen = settings.directories.get(&kind).map(String::as_str);
        let path = match (program, chosen) {
            (Some(program), Some(path)) if !is_absolute(path) && !path.trim().is_empty() => join(program, path),
            (Some(program), None) => join(program, kind.portable_name()),
            (_, Some(path)) => path.to_owned(),
            (None, None) => match defaults.directories.get(&kind) {
                Some(path) => path.clone(),
                None => {
                    let data = defaults
                        .directories
                        .get(&Kind::Data)
                        .ok_or(Problem::NotAbsolute { kind })?;
                    join(data, kind.portable_name())
                }
            },
        };
        if path.trim().is_empty() || !is_absolute(&path) {
            return Err(Problem::NotAbsolute { kind });
        }
        if let Some(program) = program {
            let base = parts(program, defaults.is_case_insensitive);
            if !parts(&path, defaults.is_case_insensitive).starts_with(&base) {
                outside_program.push(kind);
            }
        }
        directories.insert(kind, path);
    }
    let split: BTreeMap<Kind, Vec<String>> = directories
        .iter()
        .map(|(&kind, path)| (kind, parts(path, defaults.is_case_insensitive)))
        .collect();
    for (index, first) in Kind::ALL.into_iter().enumerate() {
        for second in Kind::ALL.into_iter().skip(index + 1) {
            if split[&first] == split[&second] {
                return Err(Problem::Same { first, second });
            }
        }
    }
    let cache = &split[&Kind::Cache];
    if let Some(kind) = Kind::ALL
        .into_iter()
        .find(|&kind| kind != Kind::Cache && split[&kind].starts_with(cache))
    {
        return Err(Problem::InsideCache { kind });
    }
    Ok(Layout {
        directories,
        outside_program,
    })
}

/// The directories to move from the `old` layout to the `new` one, in [`Kind::ALL`] order. The cache is left out,
/// because it can be made again; the host deletes the old one instead.
pub fn moves(old: &Layout, new: &Layout) -> Vec<Move> {
    Kind::ALL
        .into_iter()
        .filter(|&kind| kind != Kind::Cache)
        .filter_map(|kind| {
            let from = old.directories.get(&kind)?;
            let to = new.directories.get(&kind)?;
            (from != to).then(|| Move {
                kind,
                from: from.clone(),
                to: to.clone(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> Defaults {
        Defaults::new(
            "/home/a/.local/share/urg",
            "/home/a/.cache/urg",
            "/home/a/Videos/URG",
            "/home/a/URG",
        )
    }

    #[test]
    fn without_choices_the_platform_defaults_apply() {
        let layout = layout(&defaults(), &Settings::default(), Some("/opt/urg")).unwrap();
        assert_eq!(layout.directories, defaults().directories);
        assert!(layout.outside_program.is_empty());
        let mut sparse = defaults();
        sparse.directories.remove(&Kind::Backups);
        let layout = super::layout(&sparse, &Settings::default(), None).unwrap();
        assert_eq!(layout.directories[&Kind::Backups], "/home/a/.local/share/urg/backups");
    }

    #[test]
    fn portable_mode_keeps_everything_beside_the_program() {
        let settings = Settings {
            is_portable: true,
            directories: BTreeMap::from([(Kind::Backups, "saves".into())]),
        };
        let layout = layout(&defaults(), &settings, Some(r"D:\Games\URG\")).unwrap();
        assert_eq!(layout.directories[&Kind::Data], r"D:\Games\URG\data");
        assert_eq!(layout.directories[&Kind::Backups], r"D:\Games\URG\saves");
        assert!(layout.outside_program.is_empty());
        assert_eq!(
            super::layout(&defaults(), &settings, None),
            Err(Problem::NoProgramDirectory)
        );
    }

    #[test]
    fn chosen_directories_must_be_full_paths_outside_portable_mode() {
        let settings = Settings {
            is_portable: false,
            directories: BTreeMap::from([(Kind::Data, "urg".into())]),
        };
        assert_eq!(
            layout(&defaults(), &settings, None),
            Err(Problem::NotAbsolute { kind: Kind::Data })
        );
        let settings = Settings {
            is_portable: true,
            directories: BTreeMap::from([(Kind::Cache, " ".into())]),
        };
        assert_eq!(
            layout(&defaults(), &settings, Some("/opt/urg")),
            Err(Problem::NotAbsolute { kind: Kind::Cache })
        );
    }

    #[test]
    fn directories_may_not_share_a_path_or_sit_in_the_cache() {
        let mut settings = Settings::default();
        settings
            .directories
            .insert(Kind::Backups, "/home/a/.local/share/urg/./".into());
        assert_eq!(
            layout(&defaults(), &settings, None),
            Err(Problem::Same {
                first: Kind::Data,
                second: Kind::Backups
            })
        );
        settings
            .directories
            .insert(Kind::Backups, "/home/a/.cache/urg/backups".into());
        assert_eq!(
            layout(&defaults(), &settings, None),
            Err(Problem::InsideCache { kind: Kind::Backups })
        );
        settings
            .directories
            .insert(Kind::Backups, "/home/a/.local/share/urg/backups".into());
        assert!(layout(&defaults(), &settings, None).is_ok());
    }

    #[test]
    fn letter_case_counts_only_where_the_file_system_says_so() {
        let mut defaults = defaults();
        let mut settings = Settings::default();
        settings.directories.insert(Kind::Recordings, "/HOME/a/URG".into());
        assert!(layout(&defaults, &settings, None).is_ok());
        defaults.is_case_insensitive = true;
        assert_eq!(
            layout(&defaults, &settings, None),
            Err(Problem::Same {
                first: Kind::Recordings,
                second: Kind::Backups
            })
        );
    }

    #[test]
    fn changing_directories_moves_everything_but_the_cache() {
        let old = layout(&defaults(), &Settings::default(), None).unwrap();
        let portable = Settings {
            is_portable: true,
            ..Settings::default()
        };
        let new = layout(&defaults(), &portable, Some("/opt/urg")).unwrap();
        let moves = moves(&old, &new);
        assert_eq!(
            moves.iter().map(|m| m.kind).collect::<Vec<_>>(),
            [Kind::Data, Kind::Recordings, Kind::Backups]
        );
        assert_eq!(moves[0].to, "/opt/urg/data");
        assert!(super::moves(&old, &old).is_empty());
    }
}
