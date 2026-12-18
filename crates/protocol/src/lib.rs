//! Message types that Universal Rhythm Game shares with other programs, as VISION's `crates/protocol` describes.
//!
//! [`catalog`] is a search of an online chart library (D200): text, filters, order and page as the query of a web
//! address, and which filters a server runs.
//!
//! [`disputes`] says what each action does about a possible licensing conflict, and follows a report against a
//! listed chart through review, the decision and one appeal (D203).
//!
//! [`host`] is the one syntax for a server's host name, with a port where needed, that share links, accounts and
//! sync targets all check (D347).
//!
//! [`preview`] is the live preview link with external chart editors (D157): an editor connects, both sides agree on
//! a protocol version and the features to use, and the editor then pushes unsaved changes and controls playback
//! within the scopes the player granted it. The transport, a WebSocket on the local machine, is up to the host.
//!
//! [`share`] writes and reads share links (D191): a song, a chart, a way to play it, a practice stretch, a replay, a
//! score, a playlist or a resource on a server, as a web address a browser opens and as an `urg://` address that
//! opens the client.
//!
//! [`visibility`] decides who can open a chart on a server (D194): public, link-only, chosen users or private, and
//! when the server reviews a chart before others can open it.

pub mod catalog;
pub mod disputes;
pub mod host;
pub mod preview;
pub mod share;
pub mod visibility;
