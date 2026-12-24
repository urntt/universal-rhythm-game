//! Bounded random-access ZIP transport for dedicated workers. The JS host retains the selected files and
//! the output pages. A whole backup chain need not fit in the 32-bit WebAssembly address space.

use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};

use serde::Deserialize;
use serde_json::json;
use urg_library::local::Entry;
use urg_storage::backup::Manifest;
use wasm_bindgen::prelude::*;

use super::error;
use crate::backup::{Chain, Export, MAX_CHAIN, Original, Preferences, Selection, Writer, merge};

const MAX_SAFE: u64 = (1 << 53) - 1;
const BLOCK: usize = 1024 * 1024;

pub(super) fn timestamp(value: f64) -> Result<i64, JsError> {
    if !value.is_finite() || value.fract() != 0.0 || value.abs() > MAX_SAFE as f64 {
        return Err(JsError::new("invalid timestamp"));
    }
    Ok(value as i64)
}

#[wasm_bindgen]
extern "C" {
    /// A local File with a synchronous range reader owned by the calling worker.
    #[wasm_bindgen(typescript_type = "{ readAt(offset: number, size: number): Uint8Array }")]
    pub type BackupSource;

    #[wasm_bindgen(method, structural, catch, js_name = readAt)]
    fn read_at(this: &BackupSource, offset: f64, size: usize) -> Result<Vec<u8>, JsValue>;

    /// A fresh in-memory paged buffer. The callback must copy the bytes before returning.
    #[wasm_bindgen(typescript_type = "{ writeAt(offset: number, bytes: Uint8Array): void }")]
    pub type BackupSink;

    #[wasm_bindgen(method, structural, catch, js_name = writeAt)]
    fn write_at(this: &BackupSink, offset: f64, bytes: &[u8]) -> Result<(), JsValue>;
}

struct Stream<T> {
    inner: T,
    length: u64,
    position: u64,
}

impl<T> Seek for Stream<T> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let next = match from {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
            SeekFrom::End(delta) => self.length.checked_add_signed(delta),
        };
        self.position = next
            .filter(|&at| at <= MAX_SAFE)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid file offset"))?;
        Ok(self.position)
    }
}

impl Read for Stream<BackupSource> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let remain = self.length.saturating_sub(self.position);
        let count = remain.min(bytes.len().min(BLOCK) as u64) as usize;
        if count == 0 {
            return Ok(0);
        }
        let got = self
            .inner
            .read_at(self.position as f64, count)
            .map_err(|_| io::Error::other("cannot read local backup"))?;
        if got.len() != count {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "short backup range"));
        }
        bytes[..count].copy_from_slice(&got);
        self.position += count as u64;
        Ok(count)
    }
}

impl Write for Stream<BackupSink> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = bytes.len().min(BLOCK);
        let next = self.position + count as u64;
        if next > MAX_SAFE {
            return Err(io::Error::other("backup too large"));
        }
        self.inner
            .write_at(self.position as f64, &bytes[..count])
            .map_err(|_| io::Error::other("cannot buffer backup"))?;
        self.position = next;
        self.length = self.length.max(next);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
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
        self.readers.push(BufReader::new(Stream {
            inner: file,
            length,
            position: 0,
        }));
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

    /// Verify all files that could be inherited, then start the next increment.
    pub fn increment(&mut self, sink: BackupSink, request: &str) -> Result<WebBackupWriter, JsError> {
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
}

fn start(sink: BackupSink, request: &str, base: &[Manifest]) -> Result<WebBackupWriter, JsError> {
    let input: Request = serde_json::from_str(request).map_err(error)?;
    let plan = Export::plan(
        timestamp(input.now)?,
        input.selected,
        input.preferences.as_ref(),
        &input.entries,
        base,
    )
    .map_err(error)?;
    let output = Stream {
        inner: sink,
        length: 0,
        position: 0,
    };
    Ok(WebBackupWriter {
        writer: plan.begin(output).map_err(error)?,
    })
}

/// A full or incremental export. Write only the requested originals, one at a time.
#[wasm_bindgen]
pub struct WebBackupWriter {
    writer: Writer<Stream<BackupSink>>,
}

#[wasm_bindgen]
impl WebBackupWriter {
    /// Begin a full export.
    #[wasm_bindgen(constructor)]
    pub fn new(sink: BackupSink, request: &str) -> Result<Self, JsError> {
        start(sink, request, &[])
    }

    /// Return the next required hash and size, or undefined when the archive can be closed.
    pub fn next_file(&self) -> Result<Option<String>, JsError> {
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
        Ok(self.writer.finish().map_err(error)?.length as f64)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inputs {
    local: Vec<Entry>,
    incoming: Vec<Entry>,
    originals: Vec<Original>,
}

/// Check and merge portable records using the desktop conflict rules. No files are modified.
#[wasm_bindgen(js_name = mergeLibrary)]
pub fn merge_library(request: &str) -> Result<String, JsError> {
    let input: Inputs = serde_json::from_str(request).map_err(error)?;
    let result = merge(&input.local, &input.incoming, &input.originals).map_err(error)?;
    serde_json::to_string(&result).map_err(error)
}
