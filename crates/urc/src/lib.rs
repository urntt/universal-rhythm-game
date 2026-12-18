//! The Universal Rhythm Chart (URC) data model.
//!
//! A [`Document`] holds one song: its metadata, the resource files charts refer to, and one or more [`Chart`]s.
//! Each chart has a timing map and up to two gameplay layers, a [`ring::RingPlayfield`] for ring-style play and a
//! [`line::LinePlayfield`] for judgment line play. Data that has no field yet travels in namespaced
//! [`Extensions`], so tools keep what they do not understand.
//!
//! The model is the URC 0.1 draft. Its JSON form is described in `docs/specifications/urc/`.
//!
//! # Examples
//!
//! Read a document, see what reading it left out, and check it:
//!
//! ```
//! use urg_urc::package;
//!
//! let json = br#"{
//!     "format": "urc",
//!     "version": "0.1",
//!     "metadata": {"title": "Example", "subtitel": "a typo"},
//!     "charts": [{"id": "master", "timing": {"tempo": [{"beat": "0", "bpm": "120"}]},
//!                 "ring": {"notes": [{"id": 1, "beat": "0", "type": "tap", "key": 1}]}}]
//! }"#;
//! let parsed = package::parse_document_with_diagnostics(json)?;
//! assert_eq!(parsed.diagnostics[0].code, "urc.unknown_field");
//! assert!(urg_urc::validate(&parsed.document).is_empty());
//!
//! // Save it as a folder holding `urc.json`, and read it back.
//! let folder = tempfile::tempdir()?;
//! package::write_folder(&parsed.document, folder.path())?;
//! assert_eq!(package::read_document(folder.path())?, parsed.document);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod adapter;
pub mod animation;
pub mod bundle;
pub mod compat;
pub mod content;
pub mod document;
pub mod expression;
pub mod extension;
pub mod geometry;
pub mod id;
pub mod line;
pub mod matching;
pub mod media;
pub mod meter;
pub mod package;
pub mod rights;
pub mod ring;
pub mod scroll;
pub mod source;
pub mod summary;
pub mod text;
pub mod validate;
pub mod version;

pub use adapter::{ChartFormat, ExportOptions, ExportOutput, FormatError, ImportOutput, SourceMap};
pub use document::{Chart, Document, Metadata, Resource, ResourceKind, Timing};
pub use extension::{Extension, Extensions};
pub use id::{IdAllocator, ObjectId};
pub use validate::validate;
pub use version::{CURRENT_VERSION, FormatVersion};
