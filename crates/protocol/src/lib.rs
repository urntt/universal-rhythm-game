//! Message types that Universal Rhythm Game shares with other programs, as VISION's `crates/protocol` describes.
//!
//! [`preview`] is the live preview link with external chart editors (D157): an editor connects, both sides agree on
//! a protocol version and the features to use, and the editor then pushes unsaved changes and controls playback
//! within the scopes the player granted it. The transport, a WebSocket on the local machine, is up to the host.

pub mod preview;
