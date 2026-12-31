//! The frames of an animated GIF line texture as PNG images (D329), so a picture can show the frame a moment needs.
//!
//! The frames are put together as Phira's image decoder does: each frame is drawn over what the ones before left on
//! a canvas of the image's size, which starts clear, and then cleared or restored as its disposal says. A frame's
//! time is its delay in milliseconds.
//!
//! An image with no pixels, or whose frames hold more than [`MAX_PIXELS`] pixels in all, is not split, so that a
//! chart's texture can't make a picture without end; the picture then holds the GIF itself.

use gif::{ColorOutput, DecodeOptions, DisposalMethod};

/// One frame of an animated image: how long it shows, and the whole picture at that frame as a PNG image.
pub(super) struct DecodedFrame {
    /// How many milliseconds it shows.
    pub delay: u32,
    /// The picture as a PNG image.
    pub png: Vec<u8>,
}

/// The most pixels the frames of one GIF hold in all when they are split: 32 frames of 1024 × 1024.
pub(super) const MAX_PIXELS: usize = 1 << 25;

/// The frames of the GIF image `bytes`, or `None` when it can't be read, has no pixels or its frames hold more than
/// [`MAX_PIXELS`] pixels in all.
pub(super) fn frames(bytes: &[u8]) -> Option<Vec<DecodedFrame>> {
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::RGBA);
    let mut decoder = options.read_info(bytes).ok()?;
    let (width, height) = (usize::from(decoder.width()), usize::from(decoder.height()));
    let size = width * height;
    if size == 0 || size > MAX_PIXELS {
        return None;
    }
    let mut canvas = vec![0u8; size * 4];
    let mut frames = Vec::new();
    while let Some(frame) = decoder.read_next_frame().ok()? {
        if (frames.len() + 1) * size > MAX_PIXELS {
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
        frames.push(DecodedFrame {
            delay: u32::from(frame.delay) * 10,
            png: png(width, height, &canvas)?,
        });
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

/// `rgba`, `width` × `height` pixels of 8-bit red, green, blue and alpha, as a PNG image, or `None` for an image
/// too large for the format.
fn png(width: usize, height: usize, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut raw = Vec::with_capacity(rgba.len() + height);
    for row in rgba.chunks(width * 4).take(height) {
        // Each row starts with its filter, none.
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&u32::try_from(width).ok()?.to_be_bytes());
    header.extend_from_slice(&u32::try_from(height).ok()?.to_be_bytes());
    // 8 bits a channel, red, green, blue and alpha, the usual compression and filters, not interlaced.
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut png, b"IHDR", &header)?;
    chunk(&mut png, b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6))?;
    chunk(&mut png, b"IEND", &[])?;
    Some(png)
}

/// Adds a PNG chunk of `kind` holding `data` to `png`.
fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) -> Option<()> {
    png.extend_from_slice(&u32::try_from(data.len()).ok()?.to_be_bytes());
    let start = png.len();
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    let crc = crc32fast::hash(&png[start..]);
    png.extend_from_slice(&crc.to_be_bytes());
    Some(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A 2 × 1 GIF of three frames: red on the left, then green on the right over it, then blue on the left after
    /// the green frame is cleared.
    pub(crate) fn three_frames() -> Vec<u8> {
        gif_of(&[
            (0, 0, DisposalMethod::Keep),
            (1, 1, DisposalMethod::Background),
            (0, 2, DisposalMethod::Keep),
        ])
    }

    /// A 2 × 1 GIF of one-pixel frames, each at its left edge, in its palette color (red, green, blue), and with
    /// its disposal; the delays are 10, 20, 30 and so on hundredths of a second.
    fn gif_of(frames: &[(u16, u8, DisposalMethod)]) -> Vec<u8> {
        let mut gif = Vec::new();
        {
            let palette = [255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0];
            let mut encoder = gif::Encoder::new(&mut gif, 2, 1, &palette).expect("a GIF");
            let frame = |left, index, delay, dispose| gif::Frame {
                left,
                width: 1,
                height: 1,
                delay,
                dispose,
                buffer: std::borrow::Cow::Owned(vec![index]),
                ..gif::Frame::default()
            };
            for (delay, &(left, index, dispose)) in (10..).step_by(10).zip(frames) {
                encoder
                    .write_frame(&frame(left, index, delay, dispose))
                    .expect("a frame");
            }
        }
        gif
    }

    /// The RGBA rows of `png`, each after its filter byte.
    fn pixels(png: &[u8]) -> Vec<u8> {
        let length = u32::from_be_bytes(png[33..37].try_into().expect("four bytes")) as usize;
        assert_eq!(&png[37..41], b"IDAT");
        miniz_oxide::inflate::decompress_to_vec_zlib(&png[41..41 + length]).expect("the pixels")
    }

    #[test]
    fn a_frame_to_be_restored_leaves_what_was_below_it() {
        // Red on the left; green over it, to be taken away again; then blue on the right.
        let gif = gif_of(&[
            (0, 0, DisposalMethod::Keep),
            (0, 1, DisposalMethod::Previous),
            (1, 2, DisposalMethod::Keep),
        ]);
        let frames = frames(&gif).expect("the frames");
        assert_eq!(pixels(&frames[1].png), [0, 0, 255, 0, 255, 0, 0, 0, 0]);
        assert_eq!(pixels(&frames[2].png), [0, 255, 0, 0, 255, 0, 0, 255, 255]);
    }

    #[test]
    fn frames_are_put_together_as_their_disposal_says() {
        let frames = frames(&three_frames()).expect("the frames");
        assert_eq!(
            frames.iter().map(|frame| frame.delay).collect::<Vec<_>>(),
            [100, 200, 300]
        );
        assert!(frames.iter().all(|frame| frame.png.starts_with(b"\x89PNG\r\n\x1a\n")));
        assert_eq!(&frames[0].png[12..16], b"IHDR");
        assert_eq!(pixels(&frames[0].png), [0, 255, 0, 0, 255, 0, 0, 0, 0]);
        assert_eq!(pixels(&frames[1].png), [0, 255, 0, 0, 255, 0, 255, 0, 255]);
        // The green frame was cleared before the blue one was drawn.
        assert_eq!(pixels(&frames[2].png), [0, 0, 0, 255, 255, 0, 0, 0, 0]);
        assert!(super::frames(b"GIF89a").is_none());
    }

    #[test]
    fn a_gif_with_no_pixels_or_too_many_is_not_split() {
        let mut empty = Vec::new();
        {
            let mut encoder = gif::Encoder::new(&mut empty, 0, 0, &[0, 0, 0]).expect("a GIF");
            let frame = gif::Frame::default();
            encoder.write_frame(&frame).expect("a frame");
            encoder.write_frame(&frame).expect("a frame");
        }
        assert!(frames(&empty).is_none());
        let mut long = Vec::new();
        {
            let mut encoder = gif::Encoder::new(&mut long, 1024, 1024, &[0, 0, 0, 255, 255, 255]).expect("a GIF");
            let mut frame = gif::Frame {
                width: 1,
                height: 1,
                buffer: std::borrow::Cow::Owned(vec![1]),
                ..gif::Frame::default()
            };
            for delay in 1..=33 {
                frame.delay = delay;
                encoder.write_frame(&frame).expect("a frame");
            }
        }
        assert!(frames(&long).is_none());
        let texture = crate::svg::Texture::embedded(&long).expect("the GIF itself");
        assert!(texture.frames.is_empty());
        assert!(texture.href.starts_with("data:image/gif;base64,"));
    }
}
