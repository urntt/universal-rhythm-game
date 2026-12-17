//! Platform adaptation for Universal Rhythm Game.
//!
//! For now this holds [`fallback`]: VISION's compatibility mode and automatic fallbacks. The host reports what the
//! device can do and what the player chose; [`fallback::plan`] says what to use, and lists every compatibility
//! measure in effect, for the settings page and the device compatibility report.

pub mod fallback;
