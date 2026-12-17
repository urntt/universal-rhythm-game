//! Local data storage for Universal Rhythm Game.
//!
//! For now this holds [`backup`]: planning VISION's offline backups, full or incremental, of the data a player
//! picks, and restoring all or part of them on this device or another; [`cache`]: which cached items to release,
//! which no longer match what they were made from, and what clearing a category removes; [`dirs`]: where each kind
//! of data goes, with the player's own directories and portable mode; [`launch`]: noticing that the last run
//! stopped unexpectedly or failed to start, and VISION's safe mode; [`removal`]: what taking a chart out of the
//! library or deleting its files removes, keeps and asks first; and [`sync`]: cloud sync targets, the categories
//! synced, when to sync, and whether each item uploads, downloads, merges or conflicts. The host reads and writes
//! the files; this crate decides what goes in them, so that every platform behaves the same way.

pub mod backup;
pub mod cache;
pub mod dirs;
pub mod launch;
pub mod removal;
pub mod sync;
