//! Media Foundation's source reader, which picks the demuxer by the file's extension and converts and scales the
//! pictures to 32-bit RGB itself.

use std::path::Path;

use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFAttributes, IMFMediaType, IMFSample, IMFSourceReader, MF_E_INVALIDMEDIATYPE,
    MF_E_TOPO_CODEC_NOT_FOUND, MF_E_TRANSFORM_NOT_POSSIBLE_FOR_CURRENT_OUTPUT_MEDIATYPE,
    MF_E_UNSUPPORTED_BYTESTREAM_TYPE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SOURCE_READER_ALL_STREAMS,
    MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READER_MEDIASOURCE, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READERF_ERROR, MF_VERSION, MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL,
    MFMediaType_Video, MFSTARTUP_FULL, MFShutdown, MFStartup, MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Variant::{VT_I8, VT_UI8};
use windows::core::{GUID, HSTRING, Interface};

use crate::{Error, Picture, fit};

// Media Foundation counts time in 100-nanosecond units.
const UNITS: f64 = 10_000_000.0;
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// COM and Media Foundation for this thread, released after the reader.
struct Session {
    com: bool,
}

impl Session {
    fn start() -> Result<Self, Error> {
        // SAFETY: plain initialization calls, balanced in drop. A thread already in another apartment keeps it.
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            if MFStartup(MF_VERSION, MFSTARTUP_FULL).is_err() {
                if com {
                    CoUninitialize();
                }
                // Windows N editions ship without Media Foundation.
                return Err(Error::Missing);
            }
            Ok(Self { com })
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: each call balances one in start.
        unsafe {
            let _ = MFShutdown();
            if self.com {
                CoUninitialize();
            }
        }
    }
}

pub(crate) struct Decoder {
    // Released before Media Foundation shuts down.
    reader: IMFSourceReader,
    size: (u32, u32),
    duration: Option<f64>,
    // Media Foundation can expose H.264 composition timestamps before applying the MP4 edit list. Keep the
    // first presentation stamp in 100 ns ticks across seeks. A container's explicit delay belongs to the player.
    origin: Option<i64>,
    _session: Session,
}

/// A 64-bit signed integer in a PROPVARIANT, as a seek position takes it.
fn position(units: i64) -> PROPVARIANT {
    let mut value = PROPVARIANT::default();
    // SAFETY: the zeroed variant is filled in as the VT_I8 member it is tagged with, which owns nothing to release.
    unsafe {
        let inner = &mut *value.Anonymous.Anonymous;
        inner.vt = VT_I8;
        inner.Anonymous.hVal = units;
    }
    value
}

/// The unsigned 64-bit value of a PROPVARIANT tagged VT_UI8, as the duration is given.
fn unsigned(value: &PROPVARIANT) -> Option<u64> {
    // SAFETY: the tag is read first, and the member only when the tag says it is the one in use.
    unsafe {
        let inner = &value.Anonymous.Anonymous;
        (inner.vt == VT_UI8).then(|| inner.Anonymous.uhVal)
    }
}

fn packed(size: u64) -> (u32, u32) {
    ((size >> 32) as u32, size as u32)
}

fn codec(error: windows::core::Error) -> Error {
    let code = error.code();
    // A VP9 decoder may accept SetCurrentMediaType but refuse RGB conversion on the first ReadSample.
    if code == MF_E_TOPO_CODEC_NOT_FOUND
        || code == MF_E_INVALIDMEDIATYPE
        || code == MF_E_UNSUPPORTED_BYTESTREAM_TYPE
        || code == MF_E_TRANSFORM_NOT_POSSIBLE_FOR_CURRENT_OUTPUT_MEDIATYPE
    {
        Error::Codec
    } else {
        Error::Decode
    }
}

impl Decoder {
    pub(crate) fn open(path: &Path, limit: (u32, u32), hardware: bool) -> Result<Self, Error> {
        let session = Session::start()?;
        let path = HSTRING::from(path.to_str().ok_or(Error::Path)?);
        // SAFETY: COM is initialized on this thread, and every interface is used through its own methods.
        unsafe {
            let mut attributes: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attributes, 2).map_err(|_| Error::Decode)?;
            let attributes = attributes.ok_or(Error::Decode)?;
            // Lets the reader convert to RGB and scale on its own.
            attributes
                .SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)
                .map_err(|_| Error::Decode)?;
            attributes
                .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, u32::from(hardware))
                .map_err(|_| Error::Decode)?;
            let reader = MFCreateSourceReaderFromURL(&path, &attributes).map_err(codec)?;
            reader
                .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
                .map_err(|_| Error::Decode)?;
            reader.SetStreamSelection(VIDEO, true).map_err(|_| Error::Codec)?;
            let native = reader.GetNativeMediaType(VIDEO, 0).map_err(|_| Error::Codec)?;
            let natural = packed(native.GetUINT64(&MF_MT_FRAME_SIZE).map_err(|_| Error::Codec)?);
            let size = fit(natural, limit);
            let output: IMFMediaType = MFCreateMediaType().map_err(|_| Error::Decode)?;
            output
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|_| Error::Decode)?;
            output
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(|_| Error::Decode)?;
            output
                .SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(size.0) << 32) | u64::from(size.1))
                .map_err(|_| Error::Decode)?;
            reader.SetCurrentMediaType(VIDEO, None, &output).map_err(codec)?;
            let duration = reader
                .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
                .ok()
                .and_then(|value| unsigned(&value))
                .map(|units| units as f64 / UNITS);
            let mut decoder = Self {
                reader,
                size,
                duration,
                origin: None,
                _session: session,
            };
            decoder.refresh_size();
            Ok(decoder)
        }
    }

    fn refresh_size(&mut self) {
        // SAFETY: the reader is alive, and the media type is only read.
        let current = unsafe { self.reader.GetCurrentMediaType(VIDEO) };
        // SAFETY: as above.
        if let Ok(size) = current.and_then(|kind| unsafe { kind.GetUINT64(&MF_MT_FRAME_SIZE) }) {
            self.size = packed(size);
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        self.size
    }

    pub(crate) fn duration(&self) -> Option<f64> {
        self.duration
    }

    pub(crate) fn seek(&mut self, seconds: f64) -> Result<(), Error> {
        // A seek can be the very first request. Measure the initial composition offset before leaving the start.
        if seconds > 0.0 && self.origin.is_none() {
            self.next_picture()?.ok_or(Error::Decode)?;
        }
        let position = position((seconds.max(0.0) * UNITS) as i64);
        // SAFETY: the reader is alive. A seek lands on the keyframe at or before the position.
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &position) }.map_err(|_| Error::Decode)
    }

    pub(crate) fn next_picture(&mut self) -> Result<Option<Picture>, Error> {
        loop {
            let (mut flags, mut timestamp) = (0u32, 0i64);
            let mut sample: Option<IMFSample> = None;
            // SAFETY: the reader is alive, and every out parameter points to a local.
            unsafe {
                self.reader.ReadSample(
                    VIDEO,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut timestamp),
                    Some(&mut sample),
                )
            }
            .map_err(codec)?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err(Error::Decode);
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                self.refresh_size();
            }
            if let Some(sample) = sample {
                let origin = *self.origin.get_or_insert(timestamp);
                return self
                    .copy(&sample, timestamp.checked_sub(origin).ok_or(Error::Decode)?)
                    .map(Some);
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
        }
    }

    fn copy(&self, sample: &IMFSample, timestamp: i64) -> Result<Picture, Error> {
        let (width, height) = self.size;
        if width == 0 || height == 0 {
            return Err(Error::Decode);
        }
        let row = usize::try_from(width).map_err(|_| Error::Decode)? * 4;
        let mut rgba = vec![0; row * usize::try_from(height).map_err(|_| Error::Decode)?];
        // SAFETY: the buffer is locked while its rows are read, each row lies within the locked picture, as its
        // pitch says, and it is unlocked before returning.
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer().map_err(|_| Error::Decode)?;
            let picture: IMF2DBuffer = buffer.cast().map_err(|_| Error::Decode)?;
            let (mut scan, mut pitch) = (std::ptr::null_mut(), 0i32);
            picture.Lock2D(&mut scan, &mut pitch).map_err(|_| Error::Decode)?;
            let valid = !scan.is_null() && pitch.unsigned_abs() as usize >= row;
            if valid {
                for (y, target) in rgba.chunks_exact_mut(row).enumerate() {
                    let source = std::slice::from_raw_parts(scan.offset(y as isize * pitch as isize), row);
                    // 32-bit RGB is blue, green, red and an unused byte.
                    for (to, from) in target.as_chunks_mut::<4>().0.iter_mut().zip(source.as_chunks::<4>().0) {
                        *to = [from[2], from[1], from[0], 255];
                    }
                }
            }
            let _ = picture.Unlock2D();
            if !valid {
                return Err(Error::Decode);
            }
        }
        Ok(Picture {
            time: timestamp as f64 / UNITS,
            width,
            height,
            rgba,
        })
    }
}
