//! The Universal Rhythm Chart (URC) data model.
//!
//! A [`Document`] holds one song: its metadata, the resource files charts refer to, and one or more [`Chart`]s.
//! Each chart has a timing map and up to two gameplay layers, a [`ring::RingPlayfield`] for ring-style play and a
//! [`line::LinePlayfield`] for judgment line play. Data that has no field yet travels in namespaced
//! [`Extensions`], so tools keep what they do not understand.
//!
//! The model is a draft for milestone M1. Its JSON form is described in `docs/specifications/urc/`.

pub mod adapter;
pub mod animation;
pub mod compat;
pub mod document;
pub mod extension;
pub mod geometry;
pub mod id;
pub mod line;
pub mod package;
pub mod ring;
pub mod validate;
pub mod version;

pub use adapter::{ChartFormat, ExportOptions, ExportOutput, FormatError, ImportOutput, SourceMap};
pub use document::{Chart, Document, Metadata, Resource, ResourceKind, Timing};
pub use extension::{Extension, Extensions};
pub use id::{IdAllocator, ObjectId};
pub use validate::validate;
pub use version::{CURRENT_VERSION, FormatVersion};
