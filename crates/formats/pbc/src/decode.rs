//! Decoding the binary layout into plain structures, before the values are given any meaning.
//!
//! The layout follows Phira's binary chart reader. The file has no header. Numbers are little-endian, counts and
//! lengths are unsigned LEB128, and times are millisecond deltas from a running total that restarts at every line
//! and at every animation segment with keyframes.

/// How a value moves from one keyframe to the next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Tween {
    /// One of Phira's 33 numbered curves.
    Static(u8),
    /// A numbered curve of which only the part between two inputs is used.
    Clamped(u8, [f32; 2]),
    /// A cubic Bézier curve through two control points.
    Bezier([f32; 4]),
}

/// A value at a time, with how it moves to the next keyframe.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Keyframe<T> {
    /// Milliseconds from the start, or from the start of a control curve, the distance times 1000.
    pub(crate) time: u32,
    pub(crate) value: T,
    pub(crate) tween: Tween,
}

/// The segments of a chained animation, whose values add up. `None` is an empty segment.
pub(crate) type Anim<T> = Vec<Option<Vec<Keyframe<T>>>>;

/// A position, rotation, scale and opacity that change over time.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Object {
    pub(crate) alpha: Anim<f32>,
    pub(crate) scale_x: Anim<f32>,
    pub(crate) scale_y: Anim<f32>,
    pub(crate) rotation: Anim<f32>,
    pub(crate) x: Anim<f32>,
    pub(crate) y: Anim<f32>,
}

/// Curves over a note's distance from the line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Controls {
    pub(crate) alpha: Anim<f32>,
    pub(crate) size: Anim<f32>,
    pub(crate) position: Anim<f32>,
    pub(crate) y: Anim<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum NoteKind {
    Tap,
    /// The end is in seconds, not a millisecond delta.
    Hold {
        end_time: f32,
        /// The line's height when the hold ends, which follows from its speed.
        end_height: f32,
    },
    Flick,
    Drag,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Note {
    pub(crate) object: Object,
    pub(crate) kind: NoteKind,
    pub(crate) time: u32,
    /// The line's height when the note arrives, which follows from its speed.
    pub(crate) height: f32,
    pub(crate) speed: f32,
    pub(crate) above: bool,
    pub(crate) fake: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LineKind {
    Normal,
    Texture(String),
    Text(Anim<String>),
    /// A line that paints with a brush of this size (D815).
    Paint(Anim<f32>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    pub(crate) object: Object,
    pub(crate) kind: LineKind,
    /// How far notes have travelled towards the line, the integral of its speed.
    pub(crate) height: Anim<f32>,
    pub(crate) notes: Vec<Note>,
    pub(crate) color: Anim<[u8; 4]>,
    /// The index of the parent line.
    pub(crate) parent: Option<u64>,
    pub(crate) show_below: bool,
    pub(crate) rotate_with_parent: bool,
    pub(crate) attach_ui: u8,
    pub(crate) controls: Controls,
    pub(crate) incline: Anim<f32>,
    pub(crate) z_index: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Settings {
    pub(crate) pe_alpha_extension: bool,
    pub(crate) hold_partial_cover: bool,
    pub(crate) line_reference_y_axis: bool,
    pub(crate) line_length_scale: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Chart {
    /// Seconds.
    pub(crate) offset: f32,
    pub(crate) lines: Vec<Line>,
    pub(crate) settings: Settings,
    /// Bytes after the end of the chart.
    pub(crate) trailing: usize,
}

/// Why the bytes are not a chart, and the byte offset where reading stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodeError {
    pub(crate) offset: usize,
    pub(crate) message: String,
}

/// The tag that ends an animation chain.
pub(crate) const END_OF_CHAIN: u8 = 0;
/// The tag of a segment without keyframes.
pub(crate) const EMPTY_SEGMENT: u8 = 1;
/// The byte that starts every control object.
pub(crate) const CONTROLS_TAG: u8 = 8;

struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
    /// The running time in milliseconds.
    time: u32,
}

trait Value: Sized {
    fn read(reader: &mut Reader<'_>) -> Result<Self, DecodeError>;
}

impl Value for f32 {
    fn read(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let bytes = reader.take(4)?;
        Ok(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}

impl Value for String {
    fn read(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let start = reader.position;
        let length = reader.count()?;
        let bytes = reader.take(length)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| DecodeError {
            offset: start,
            message: "a text is not valid UTF-8".into(),
        })
    }
}

impl Value for [u8; 4] {
    fn read(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let bytes = reader.take(4)?;
        Ok([bytes[0], bytes[1], bytes[2], bytes[3]])
    }
}

impl<'a> Reader<'a> {
    fn error(&self, message: impl Into<String>) -> DecodeError {
        DecodeError {
            offset: self.position,
            message: message.into(),
        }
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8], DecodeError> {
        let end = self
            .position
            .checked_add(length)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| self.error("the file ends too early"))?;
        let bytes = &self.bytes[self.position..end];
        self.position = end;
        Ok(bytes)
    }

    fn byte(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take(1)?[0])
    }

    fn flag(&mut self) -> Result<bool, DecodeError> {
        Ok(self.byte()? == 1)
    }

    fn i32(&mut self) -> Result<i32, DecodeError> {
        let bytes = self.take(4)?;
        Ok(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn uleb(&mut self) -> Result<u64, DecodeError> {
        let start = self.position;
        let mut result = 0u64;
        let mut shift = 0;
        loop {
            let byte = self.byte()?;
            let bits = u64::from(byte & 0x7f);
            if shift >= 64 || (shift > 0 && bits >> (64 - shift) != 0) {
                return Err(DecodeError {
                    offset: start,
                    message: "a number is too large".into(),
                });
            }
            result |= bits << shift;
            if byte & 0x80 == 0 {
                return Ok(result);
            }
            shift += 7;
        }
    }

    /// Reads a count of items that take at least one byte each, so it cannot exceed what is left of the file.
    fn count(&mut self) -> Result<usize, DecodeError> {
        let start = self.position;
        let count = self.uleb()?;
        usize::try_from(count)
            .ok()
            .filter(|count| *count <= self.bytes.len() - self.position)
            .ok_or(DecodeError {
                offset: start,
                message: format!("a count of {count} is more than the file can hold"),
            })
    }

    fn time(&mut self) -> Result<u32, DecodeError> {
        let start = self.position;
        let delta = self.uleb()?;
        let time = u32::try_from(delta)
            .ok()
            .and_then(|delta| self.time.checked_add(delta))
            .ok_or(DecodeError {
                offset: start,
                message: "a time is too large".into(),
            })?;
        self.time = time;
        Ok(time)
    }

    fn tween(&mut self) -> Result<Tween, DecodeError> {
        let start = self.position;
        let byte = self.byte()?;
        Ok(match byte & 0xc0 {
            0x00 => Tween::Static(byte),
            0x80 => Tween::Clamped(byte & 0x7f, [f32::read(self)?, f32::read(self)?]),
            0xc0 => Tween::Bezier([f32::read(self)?, f32::read(self)?, f32::read(self)?, f32::read(self)?]),
            _ => {
                return Err(DecodeError {
                    offset: start,
                    message: format!("{byte:#04x} is not a valid easing"),
                });
            }
        })
    }

    fn anim<T: Value>(&mut self) -> Result<Anim<T>, DecodeError> {
        let mut segments = Vec::new();
        loop {
            let start = self.position;
            match self.byte()? {
                END_OF_CHAIN if segments.is_empty() => {
                    return Err(DecodeError {
                        offset: start,
                        message: "an animation has no segments".into(),
                    });
                }
                END_OF_CHAIN => return Ok(segments),
                EMPTY_SEGMENT => segments.push(None),
                _ => {
                    self.time = 0;
                    let count = self.count()?;
                    if count == 0 {
                        return Err(DecodeError {
                            offset: start,
                            message: "an animation segment has no keyframes".into(),
                        });
                    }
                    let mut keyframes = Vec::new();
                    for _ in 0..count {
                        keyframes.push(Keyframe {
                            time: self.time()?,
                            value: T::read(self)?,
                            tween: self.tween()?,
                        });
                    }
                    segments.push(Some(keyframes));
                }
            }
        }
    }

    fn object(&mut self) -> Result<Object, DecodeError> {
        Ok(Object {
            alpha: self.anim()?,
            scale_x: self.anim()?,
            scale_y: self.anim()?,
            rotation: self.anim()?,
            x: self.anim()?,
            y: self.anim()?,
        })
    }

    fn note(&mut self) -> Result<Note, DecodeError> {
        let object = self.object()?;
        let start = self.position;
        let kind = match self.byte()? {
            0 => NoteKind::Tap,
            1 => {
                let end_time = f32::read(self)?;
                let end_height = f32::read(self)?;
                NoteKind::Hold { end_time, end_height }
            }
            2 => NoteKind::Flick,
            3 => NoteKind::Drag,
            kind => {
                return Err(DecodeError {
                    offset: start,
                    message: format!("{kind} is not a note kind"),
                });
            }
        };
        let time = self.time()?;
        let height = f32::read(self)?;
        let speed = if self.flag()? { f32::read(self)? } else { 1.0 };
        Ok(Note {
            object,
            kind,
            time,
            height,
            speed,
            above: self.flag()?,
            fake: self.flag()?,
        })
    }

    fn line(&mut self) -> Result<Line, DecodeError> {
        self.time = 0;
        let object = self.object()?;
        let start = self.position;
        let kind = match self.byte()? {
            0 => LineKind::Normal,
            1 => LineKind::Texture(String::read(self)?),
            2 => LineKind::Text(self.anim()?),
            3 => LineKind::Paint(self.anim()?),
            kind => {
                return Err(DecodeError {
                    offset: start,
                    message: format!("{kind} is not a line kind that can be read"),
                });
            }
        };
        let height = self.anim()?;
        let mut notes = Vec::new();
        for _ in 0..self.count()? {
            notes.push(self.note()?);
        }
        let color = self.anim()?;
        let parent = self.uleb()?.checked_sub(1);
        let flags = self.byte()?;
        let attach_ui = self.byte()?;
        let start = self.position;
        if self.byte()? != CONTROLS_TAG {
            return Err(DecodeError {
                offset: start,
                message: "the line's note controls do not start with 8".into(),
            });
        }
        let controls = Controls {
            alpha: self.anim()?,
            size: self.anim()?,
            position: self.anim()?,
            y: self.anim()?,
        };
        Ok(Line {
            object,
            kind,
            height,
            notes,
            color,
            parent,
            show_below: flags & 1 != 0,
            rotate_with_parent: flags & 2 != 0,
            attach_ui,
            controls,
            incline: self.anim()?,
            z_index: self.i32()?,
        })
    }
}

/// Decodes a whole chart.
pub(crate) fn chart(bytes: &[u8]) -> Result<Chart, DecodeError> {
    let mut reader = Reader {
        bytes,
        position: 0,
        time: 0,
    };
    let offset = f32::read(&mut reader)?;
    let mut lines = Vec::new();
    for _ in 0..reader.count()? {
        lines.push(reader.line()?);
    }
    let settings = Settings {
        pe_alpha_extension: reader.flag()?,
        hold_partial_cover: reader.flag()?,
        line_reference_y_axis: reader.flag()?,
        line_length_scale: f32::read(&mut reader)?,
    };
    Ok(Chart {
        offset,
        lines,
        settings,
        trailing: bytes.len() - reader.position,
    })
}
