//! Skins and resource packs for Universal Rhythm Game, as VISION's skins and resource packs describe them.
//!
//! - [`mix`] keeps individual asset selections, conflict decisions and per-occurrence fallbacks.
//! - [`pack`] reads local play assets from selected archives or folders without extracting them.
//! - [`skin`] picks, for each component a skin can change, whether the chart's own resources, the player's preset or
//!   the built-in default is used, and which preset applies to a chart.
//! - [`colors`] checks that note colors stay apart for players with each kind of color vision, and gives
//!   color-blind-friendly palettes.
//! - [`theme`] keeps the app theme apart from the play skin: brightness, accent color (fixed or from the artwork),
//!   background, panel opacity, blur, animation speed and interface scale.
//! - [`phira`] reads Phira resource packs: their `info.yml`, which components their files provide, and how to cut
//!   their hold and hit effect images.
//! - [`conversion`] converts a skin for another playfield: which parts carry over, which the default skin fills in
//!   and which are left over, and how frames are laid out as sprite sheets.
//! - [`urs`] reads and writes `.urs` resource packs: who made them and under what licence, how each skin part looks
//!   or sounds, where the play screen's widgets go, and the app theme they bring.
//! - [`skin_edit`] makes the skin editor's edits to a `.urs` pack, with undo and redo, and places dragged widgets.
//!
//! The host loads and draws the files; this crate decides which files to use, so that every platform chooses the
//! same way.

mod bundle;
pub mod colors;
pub mod conversion;
pub mod mix;
pub mod pack;
pub mod phira;
pub mod skin;
pub mod skin_edit;
pub mod theme;
pub mod urs;
