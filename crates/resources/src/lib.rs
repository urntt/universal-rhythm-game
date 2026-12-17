//! Skins and resource packs for Universal Rhythm Game, as VISION's skins and resource packs describe them.
//!
//! - [`skin`] picks, for each component a skin can change, whether the chart's own resources, the player's preset or
//!   the built-in default is used, and which preset applies to a chart.
//! - [`colors`] checks that note colors stay apart for players with each kind of color vision, and gives
//!   color-blind-friendly palettes.
//! - [`theme`] keeps the app theme apart from the play skin: brightness, accent color (fixed or from the artwork),
//!   background, panel opacity, blur, animation speed and interface scale.
//!
//! The host loads and draws the files; this crate decides which files to use, so that every platform chooses the
//! same way.

pub mod colors;
pub mod skin;
pub mod theme;
