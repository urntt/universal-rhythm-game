//! AVFoundation's asset reader. A reader can't seek, so each seek starts a new one at the time asked for; it
//! decodes from the keyframe before that time and scales the pictures to 32-bit BGRA as it reads.

use std::path::Path;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_av_foundation::{
    AVAssetReader, AVAssetReaderStatus, AVAssetReaderTrackOutput, AVAssetTrack, AVMediaTypeVideo, AVURLAsset,
};
use objc2_core_foundation::CFString;
use objc2_core_media::{CMSampleBuffer, CMTime, CMTimeRange, kCMTimePositiveInfinity};
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetWidth,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelBufferHeightKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, kCVPixelFormatType_32BGRA, kCVReturnSuccess,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

use crate::{Error, Picture, fit};

// Time scale for seek positions: 600 divides the common frame rates.
const TIMESCALE: i32 = 600;
// A reader started at a time may leave out the picture that covers it, so it starts this much earlier.
const LEAD: f64 = 0.25;
// AVFoundation's errors for a file it can't open and a codec it has no decoder for.
const UNREADABLE: [isize; 3] = [-11828, -11829, -11833];

pub(crate) struct Decoder {
    track: Retained<AVAssetTrack>,
    asset: Retained<AVURLAsset>,
    reader: Option<(Retained<AVAssetReader>, Retained<AVAssetReaderTrackOutput>)>,
    size: (u32, u32),
    duration: Option<f64>,
}

/// A Core Foundation string key, which AVFoundation takes as the NSString it is bridged to.
fn key(key: &CFString) -> &NSString {
    // SAFETY: CFString and NSString are toll-free bridged, so the same object is both.
    unsafe { &*std::ptr::from_ref(key).cast::<NSString>() }
}

fn failure(reader: &AVAssetReader) -> Error {
    // SAFETY: the reader is alive, and its error is only read.
    let code = unsafe { reader.error() }.map(|error| error.code());
    if code.is_some_and(|code| UNREADABLE.contains(&code)) {
        Error::Codec
    } else {
        Error::Decode
    }
}

impl Decoder {
    pub(crate) fn open(path: &Path, limit: (u32, u32), _hardware: bool) -> Result<Self, Error> {
        let path = NSString::from_str(path.to_str().ok_or(Error::Path)?);
        autoreleasepool(|_| {
            // SAFETY: each call gets live objects of the types it declares. The deprecated synchronous track list
            // is the one that needs no run loop, and blocks only this decoder's thread.
            unsafe {
                let url = NSURL::fileURLWithPath(&path);
                let asset = AVURLAsset::URLAssetWithURL_options(&url, None);
                let video = AVMediaTypeVideo.ok_or(Error::Missing)?;
                #[allow(deprecated)]
                let track = asset.tracksWithMediaType(video).firstObject().ok_or(Error::Codec)?;
                let natural = track.naturalSize();
                let natural = (natural.width.abs().round() as u32, natural.height.abs().round() as u32);
                let duration = asset.duration().seconds();
                Ok(Self {
                    track,
                    asset,
                    reader: None,
                    size: fit(natural, limit),
                    duration: duration.is_finite().then_some(duration),
                })
            }
        })
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        self.size
    }

    pub(crate) fn duration(&self) -> Option<f64> {
        self.duration
    }

    pub(crate) fn seek(&mut self, seconds: f64) -> Result<(), Error> {
        self.reader = None;
        let (width, height) = self.size;
        autoreleasepool(|_| {
            // SAFETY: the asset and track are alive, the settings hold the types AVFoundation documents for these
            // keys, and the reader starts before any sample is read.
            unsafe {
                let reader = AVAssetReader::assetReaderWithAsset_error(&self.asset).map_err(|_| Error::Decode)?;
                let start = CMTime::with_seconds((seconds - LEAD).max(0.0), TIMESCALE);
                reader.setTimeRange(CMTimeRange {
                    start,
                    duration: kCMTimePositiveInfinity,
                });
                let format = NSNumber::new_u32(kCVPixelFormatType_32BGRA);
                let wide = NSNumber::new_u32(width);
                let high = NSNumber::new_u32(height);
                let keys = [
                    key(kCVPixelBufferPixelFormatTypeKey),
                    key(kCVPixelBufferWidthKey),
                    key(kCVPixelBufferHeightKey),
                ];
                let values: [&AnyObject; 3] = [format.as_ref(), wide.as_ref(), high.as_ref()];
                let settings = NSDictionary::from_slices(&keys, &values);
                let output = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(
                    &self.track,
                    Some(&settings),
                );
                output.setAlwaysCopiesSampleData(false);
                if !reader.canAddOutput(&output) {
                    return Err(Error::Codec);
                }
                reader.addOutput(&output);
                if !reader.startReading() {
                    return Err(failure(&reader));
                }
                self.reader = Some((reader, output));
                Ok(())
            }
        })
    }

    pub(crate) fn next_picture(&mut self) -> Result<Option<Picture>, Error> {
        if self.reader.is_none() {
            self.seek(0.0)?;
        }
        let (reader, output) = self.reader.as_ref().ok_or(Error::Decode)?;
        autoreleasepool(|_| {
            // SAFETY: the reader is reading, and the output belongs to it.
            let Some(sample) = (unsafe { output.copyNextSampleBuffer() }) else {
                // SAFETY: as above.
                return match unsafe { reader.status() } {
                    AVAssetReaderStatus::Completed => Ok(None),
                    _ => Err(failure(reader)),
                };
            };
            copy(&sample).map(Some)
        })
    }
}

fn copy(sample: &CMSampleBuffer) -> Result<Picture, Error> {
    // SAFETY: the sample is alive; its image buffer is locked for reading while its rows are copied, each row lies
    // inside the locked buffer as its bytes per row say, and it is unlocked before returning.
    unsafe {
        let time = sample.presentation_time_stamp().seconds();
        let image = sample.image_buffer().ok_or(Error::Decode)?;
        if CVPixelBufferLockBaseAddress(&image, CVPixelBufferLockFlags::ReadOnly) != kCVReturnSuccess {
            return Err(Error::Decode);
        }
        let (width, height) = (CVPixelBufferGetWidth(&image), CVPixelBufferGetHeight(&image));
        let (base, stride) = (
            CVPixelBufferGetBaseAddress(&image).cast::<u8>(),
            CVPixelBufferGetBytesPerRow(&image),
        );
        let row = width.saturating_mul(4);
        let length = row.checked_mul(height);
        let valid = !base.is_null() && stride >= row && width > 0 && height > 0 && length.is_some();
        let mut rgba = vec![0; if valid { length.unwrap_or(0) } else { 0 }];
        if valid {
            for (y, target) in rgba.chunks_exact_mut(row).enumerate() {
                let source = std::slice::from_raw_parts(base.add(y * stride), row);
                // 32BGRA is blue, green, red and alpha.
                for (to, from) in target.as_chunks_mut::<4>().0.iter_mut().zip(source.as_chunks::<4>().0) {
                    *to = [from[2], from[1], from[0], 255];
                }
            }
        }
        CVPixelBufferUnlockBaseAddress(&image, CVPixelBufferLockFlags::ReadOnly);
        if !valid || !time.is_finite() {
            return Err(Error::Decode);
        }
        Ok(Picture {
            time,
            width: u32::try_from(width).map_err(|_| Error::Decode)?,
            height: u32::try_from(height).map_err(|_| Error::Decode)?,
            rgba,
        })
    }
}
