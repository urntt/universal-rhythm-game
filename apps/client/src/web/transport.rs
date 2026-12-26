//! Bounded reads and writes between the player worker and WebAssembly. Offsets must round-trip through JS.

use std::io::{self, Read, Seek, SeekFrom, Write};

use wasm_bindgen::prelude::*;

pub(super) const MAX_SAFE: u64 = (1 << 53) - 1;
pub(super) const BLOCK: usize = 1024 * 1024;

#[wasm_bindgen]
extern "C" {
    /// A local File with a synchronous range reader owned by the calling worker.
    #[wasm_bindgen(typescript_type = "{ readAt(offset: number, size: number): Uint8Array }")]
    pub type BackupSource;

    #[wasm_bindgen(method, structural, catch, js_name = readAt)]
    fn read_at(this: &BackupSource, offset: f64, size: usize) -> Result<Vec<u8>, JsValue>;

    /// A fresh in-memory paged buffer. The callback must copy the bytes before returning.
    #[wasm_bindgen(typescript_type = "{ writeAt(offset: number, bytes: Uint8Array): void }")]
    pub type FileSink;

    #[wasm_bindgen(method, structural, catch, js_name = writeAt)]
    fn write_at(this: &FileSink, offset: f64, bytes: &[u8]) -> Result<(), JsValue>;
}

pub(super) struct Stream<T> {
    inner: T,
    length: u64,
    position: u64,
}

impl<T> Stream<T> {
    pub(super) fn new(inner: T, length: u64) -> Self {
        Self {
            inner,
            length,
            position: 0,
        }
    }

    pub(super) fn length(&self) -> u64 {
        self.length
    }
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

impl Write for Stream<FileSink> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = bytes.len().min(BLOCK);
        let next = self.position + count as u64;
        if next > MAX_SAFE {
            return Err(io::Error::other("file too large"));
        }
        self.inner
            .write_at(self.position as f64, &bytes[..count])
            .map_err(|_| io::Error::other("cannot buffer file"))?;
        self.position = next;
        self.length = self.length.max(next);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
