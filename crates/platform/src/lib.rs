//! Platform adaptation for Universal Rhythm Game.
//!
//! The host reports what happened on the device; these modules decide what URG does about it, so that every platform
//! behaves the same way.
//!
//! - [`fallback`] is VISION's compatibility mode and automatic fallbacks: [`fallback::plan`] says what to use for
//!   what the device can do and what the player chose, and lists every compatibility measure in effect, for the
//!   settings page and the device compatibility report.
//! - [`background`] is what to do when the player leaves the app or a call interrupts it: pause, save the project,
//!   keep the practice range, render slower or not at all, and resynchronise before going on.
//! - [`graphics`] is the quality presets, the frame rate caps per screen and the present mode for each vertical
//!   sync choice.
//! - [`network`] is whether a request may go out under offline mode and the switch for optional network features.
//! - [`accessibility`] is the "reduce visual stimulation" switch with its per-effect choices, the visual aids and
//!   the vibration settings.
//! - [`locale`] is the interface language from the player's choice and the system's languages, and where missing
//!   translations come from.
//! - [`start`] is the page URG opens on: the player's choice, the last page, or the welcome page of an empty library.
//! - [`updates`] is the update channels, whether a newer release is offered, and the versions the player can go back
//!   to.

pub mod accessibility;
pub mod background;
pub mod fallback;
pub mod graphics;
pub mod locale;
pub mod network;
pub mod start;
pub mod updates;
