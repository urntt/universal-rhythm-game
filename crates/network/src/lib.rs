//! Network client for Universal Rhythm Game, as VISION's `crates/network` describes.
//!
//! [`accounts`] keeps, for one local profile, the servers the player connects to, the accounts saved on each, which
//! of them signs in when the app starts, the default server and where each score is uploaded (D193). Accounts on
//! different servers are never linked: each server has its own, and a self-hosted server needs no official account.
//!
//! The transport and the server's API are up to the host and are not part of this crate yet.

pub mod accounts;
