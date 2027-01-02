//! Bounded random-access ZIP transport for dedicated workers. The JS host retains the selected files and
//! the output pages. A whole backup chain need not fit in the 32-bit WebAssembly address space.

use std::io::BufReader;

use serde::Deserialize;
use serde_json::json;
use urg_library::local::Entry;
use urg_storage::backup::Manifest;
use wasm_bindgen::prelude::*;

use super::error;
use super::transport::{BackupSource, FileSink, MAX_SAFE, Stream};
use crate::backup::{
    Chain, Export, MAX_CHAIN, Original, Preferences, Selection, Writer, companion_files, merge_with_companions,
};

pub(super) fn timestamp(value: f64) -> Result<i64, JsError> {
    if !value.is_finite() || value.fract() != 0.0 || value.abs() > MAX_SAFE as f64 {
        return Err(JsError::new("invalid timestamp"));
    }
    Ok(value as i64)
}

type Reader = BufReader<Stream<BackupSource>>;

/// Local file references, collected in picker order and checked together.
#[wasm_bindgen]
#[derive(Default)]
pub struct WebBackupFiles {
    readers: Vec<Reader>,
}

#[wasm_bindgen]
impl WebBackupFiles {
    /// Begin collecting one chain.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add one archive without loading its contents.
    pub fn add(&mut self, file: BackupSource, size: f64) -> Result<(), JsError> {
        if self.readers.len() >= MAX_CHAIN {
            return Err(error(crate::backup::Error::Limit));
        }
        let length = u64::try_from(timestamp(size)?).map_err(error)?;
        self.readers.push(BufReader::new(Stream::new(file, length)));
        Ok(())
    }

    /// Validate and sort the full archive and its increments.
    pub fn inspect(self) -> Result<WebBackup, JsError> {
        Ok(WebBackup {
            chain: Chain::open(self.readers).map_err(error)?,
        })
    }
}

/// Validated archive chain. No raw destination paths are accepted from an archive.
#[wasm_bindgen]
pub struct WebBackup {
    chain: Chain<Reader>,
}

#[wasm_bindgen]
impl WebBackup {
    /// Ordered manifest identities and validated metadata, without the original bytes.
    pub fn describe(&mut self) -> Result<String, JsError> {
        let available = self.chain.available();
        let snapshot = self.chain.snapshot(available).map_err(error)?;
        let ids: Vec<_> = self.chain.manifests().iter().map(|manifest| &manifest.id).collect();
        Ok(json!({ "ids": ids, "available": available, "snapshot": snapshot }).to_string())
    }

    /// Read and check one retained original.
    pub fn original(&mut self, hash: &str) -> Result<Vec<u8>, JsError> {
        self.chain.original(hash).map_err(error)
    }

    /// Read one retained play-skin archive and verify its digest before installation.
    pub fn pack(&mut self, hash: &str) -> Result<Vec<u8>, JsError> {
        self.chain.pack(hash).map_err(error)
    }

    /// Verify all files that could be inherited, then start the next increment.
    pub fn increment(&mut self, sink: FileSink, request: &str) -> Result<WebBackupWriter, JsError> {
        self.chain.verify().map_err(error)?;
        start(sink, request, self.chain.manifests())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    now: f64,
    selected: Selection,
    preferences: Option<Preferences>,
    entries: Vec<Entry>,
    #[serde(default)]
    skins: crate::backup::PlaySkins,
}

fn start(sink: FileSink, request: &str, base: &[Manifest]) -> Result<WebBackupWriter, JsError> {
    let input: Request = serde_json::from_str(request).map_err(error)?;
    let plan = Export::plan_with_skins(
        timestamp(input.now)?,
        input.selected,
        input.preferences.as_ref(),
        &input.entries,
        base,
        &input.skins,
    )
    .map_err(error)?;
    let output = Stream::new(sink, 0);
    Ok(WebBackupWriter {
        writer: plan.begin(output).map_err(error)?,
    })
}

/// A full or incremental export. Write only the requested originals, one at a time.
#[wasm_bindgen]
pub struct WebBackupWriter {
    writer: Writer<Stream<FileSink>>,
}

#[wasm_bindgen]
impl WebBackupWriter {
    /// Begin a full export.
    #[wasm_bindgen(constructor)]
    pub fn new(sink: FileSink, request: &str) -> Result<Self, JsError> {
        start(sink, request, &[])
    }

    /// Return the next required hash and size, or undefined when the archive can be closed.
    pub fn next_file(&self) -> Result<Option<String>, JsError> {
        if let Some(file) = self.writer.next_pack() {
            return Ok(Some(
                json!({ "hash": file.hash, "bytes": file.bytes, "skin": true }).to_string(),
            ));
        }
        self.writer
            .next_original()
            .map(serde_json::to_string)
            .transpose()
            .map_err(error)
    }

    /// Verify the next file and write it to the archive.
    pub fn append(&mut self, bytes: &[u8]) -> Result<(), JsError> {
        self.writer.append(bytes).map_err(error)
    }

    /// Close the archive and report its final size. Only now can the host publish its buffer.
    pub fn finish(self) -> Result<f64, JsError> {
        Ok(self.writer.finish().map_err(error)?.length() as f64)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inputs {
    local: Vec<Entry>,
    incoming: Vec<Entry>,
    originals: Vec<Original>,
    #[serde(default)]
    companions: Vec<Original>,
}

/// Return the additional local media to verify for a partial restore of loose files.
#[wasm_bindgen(js_name = backupCompanions)]
pub fn backup_companions(local: &str, originals: &str) -> Result<String, JsError> {
    let local: Vec<Entry> = serde_json::from_str(local).map_err(error)?;
    let originals: Vec<Original> = serde_json::from_str(originals).map_err(error)?;
    let files = companion_files(&local, &originals).map_err(error)?;
    serde_json::to_string(&files).map_err(error)
}

/// Check and merge portable records using the desktop conflict rules. No files are modified.
#[wasm_bindgen(js_name = mergeLibrary)]
pub fn merge_library(request: &str) -> Result<String, JsError> {
    let input: Inputs = serde_json::from_str(request).map_err(error)?;
    let result =
        merge_with_companions(&input.local, &input.incoming, &input.originals, &input.companions).map_err(error)?;
    serde_json::to_string(&result).map_err(error)
}
