//! Local data storage for Universal Rhythm Game.
//!
//! For now this holds [`backup`]: planning VISION's offline backups, full or incremental, of the data a player
//! picks, and restoring all or part of them on this device or another. The host reads and writes the files; this
//! crate decides which ones, so that every platform backs up and restores the same way.

pub mod backup;
