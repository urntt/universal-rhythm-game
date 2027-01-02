//! Shared animation timing and GIF composition for exported pictures and live judgment lines.

use gif::{ColorOutput, DecodeOptions, DisposalMethod};

/// Bound metadata even for animations made of one-pixel frames.
pub const MAX_FRAMES: usize = 4096;

/// Maximum accumulated pixels for one animation, including all its frames.
pub const MAX_PIXELS: usize = 1 << 25;

/// Compose a GIF using its disposal rules. Each call to `emit` receives the canvas dimensions,
/// frame delay in milliseconds and the unpremultiplied RGBA canvas before disposal. The canvas
/// is reused between frames. No more than `limit` pixels are emitted across all frames.
///
/// Returns `None` if the image is empty, malformed, over budget or rejected by `emit`.
/// Discard the entire sequence in that case, including any earlier frames.
pub fn decode_gif<T>(
    bytes: &[u8],
    limit: usize,
    mut emit: impl FnMut(usize, usize, u32, &[u8]) -> Option<T>,
) -> Option<Vec<T>> {
    let limit = limit.min(MAX_PIXELS);
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::RGBA);
    let mut decoder = options.read_info(bytes).ok()?;
    let (width, height) = (usize::from(decoder.width()), usize::from(decoder.height()));
    let size = width * height;
    if size == 0 || size > limit || size > usize::MAX / 4 {
        return None;
    }
    let mut canvas = vec![0u8; size * 4];
    let mut frames = Vec::new();
    while let Some(frame) = decoder.read_next_frame().ok()? {
        if frames.len() >= (limit / size).min(MAX_FRAMES) {
            return None;
        }
        let before = (frame.dispose == DisposalMethod::Previous).then(|| canvas.clone());
        let (left, top) = (usize::from(frame.left), usize::from(frame.top));
        let (frame_width, frame_height) = (usize::from(frame.width), usize::from(frame.height));
        for row in 0..frame_height {
            for column in 0..frame_width {
                let (x, y) = (left + column, top + row);
                let from = (row * frame_width + column) * 4;
                let Some(pixel) = frame.buffer.get(from..from + 4) else {
                    continue;
                };
                // A clear pixel of the frame leaves what is below it.
                if x < width && y < height && pixel[3] != 0 {
                    let to = (y * width + x) * 4;
                    canvas[to..to + 4].copy_from_slice(pixel);
                }
            }
        }
        frames.push(emit(width, height, u32::from(frame.delay) * 10, &canvas)?);
        match frame.dispose {
            DisposalMethod::Background => {
                for y in top..(top + frame_height).min(height) {
                    let start = (y * width + left.min(width)) * 4;
                    let end = (y * width + (left + frame_width).min(width)) * 4;
                    canvas[start..end].fill(0);
                }
            }
            DisposalMethod::Previous => {
                if let Some(before) = before {
                    canvas = before;
                }
            }
            DisposalMethod::Any | DisposalMethod::Keep => {}
        }
    }
    (!frames.is_empty()).then_some(frames)
}

/// Phira truncates the elapsed milliseconds, saturating negative progress at zero, and wraps
/// the end back to the first frame. An animation with no positive delays remains at zero.
pub fn wrapped_millis(progress: f64, duration: u64) -> u64 {
    if duration == 0 {
        0
    } else {
        (progress * duration as f64) as u64 % duration
    }
}
