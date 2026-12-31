//! Encoding the plain structures of [`crate::decode`] back into bytes, the exact reverse of the decoder.
//!
//! Times are written as millisecond deltas from a running total. The total restarts at every line and at every
//! animation segment with keyframes, as the decoder and Phira's reader expect, so a time that is smaller than the
//! running total cannot be written; [`chart`] reports it instead of writing a broken file.

use crate::decode::{
    Anim, CONTROLS_TAG, Chart, Controls, EMPTY_SEGMENT, END_OF_CHAIN, Keyframe, Line, LineKind, Note, NoteKind, Object,
    Settings, Tween,
};

/// Why a chart could not be encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EncodeError(pub(crate) String);

trait Value {
    fn write(&self, writer: &mut Writer);
}

impl Value for f32 {
    fn write(&self, writer: &mut Writer) {
        writer.bytes.extend(self.to_le_bytes());
    }
}

impl Value for String {
    fn write(&self, writer: &mut Writer) {
        writer.uleb(self.len() as u64);
        writer.bytes.extend(self.as_bytes());
    }
}

impl Value for [u8; 4] {
    fn write(&self, writer: &mut Writer) {
        writer.bytes.extend(self);
    }
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    /// The running time in milliseconds.
    time: u32,
}

impl Writer {
    fn byte(&mut self, byte: u8) {
        self.bytes.push(byte);
    }

    fn flag(&mut self, flag: bool) {
        self.byte(u8::from(flag));
    }

    fn uleb(&mut self, mut value: u64) {
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            if value == 0 {
                self.byte(byte);
                return;
            }
            self.byte(byte | 0x80);
        }
    }

    fn time(&mut self, time: u32) -> Result<(), EncodeError> {
        let delta = time.checked_sub(self.time).ok_or_else(|| {
            EncodeError(format!(
                "a time of {time} ms comes after {} ms, which the format cannot hold",
                self.time
            ))
        })?;
        self.time = time;
        self.uleb(u64::from(delta));
        Ok(())
    }

    fn tween(&mut self, tween: Tween) {
        match tween {
            Tween::Static(id) => self.byte(id & 0x3f),
            Tween::Clamped(id, [left, right]) => {
                self.byte(0x80 | (id & 0x3f));
                left.write(self);
                right.write(self);
            }
            Tween::Bezier(points) => {
                self.byte(0xc0);
                for point in points {
                    point.write(self);
                }
            }
        }
    }

    fn anim<T: Value>(&mut self, anim: &Anim<T>) -> Result<(), EncodeError> {
        if anim.is_empty() {
            return Err(EncodeError("an animation has no segments".into()));
        }
        for segment in anim {
            match segment {
                None => self.byte(EMPTY_SEGMENT),
                Some(keyframes) if keyframes.is_empty() => {
                    return Err(EncodeError("an animation segment has no keyframes".into()));
                }
                Some(keyframes) => {
                    self.byte(2);
                    self.uleb(keyframes.len() as u64);
                    self.time = 0;
                    for Keyframe { time, value, tween } in keyframes {
                        self.time(*time)?;
                        value.write(self);
                        self.tween(*tween);
                    }
                }
            }
        }
        self.byte(END_OF_CHAIN);
        Ok(())
    }

    fn object(&mut self, object: &Object) -> Result<(), EncodeError> {
        for anim in [
            &object.alpha,
            &object.scale_x,
            &object.scale_y,
            &object.rotation,
            &object.x,
            &object.y,
        ] {
            self.anim(anim)?;
        }
        Ok(())
    }

    fn note(&mut self, note: &Note) -> Result<(), EncodeError> {
        self.object(&note.object)?;
        match note.kind {
            NoteKind::Tap => self.byte(0),
            NoteKind::Hold { end_time, end_height } => {
                self.byte(1);
                end_time.write(self);
                end_height.write(self);
            }
            NoteKind::Flick => self.byte(2),
            NoteKind::Drag => self.byte(3),
        }
        self.time(note.time)?;
        note.height.write(self);
        // Phira writes the speed only when it is not 1.
        #[expect(clippy::float_cmp, reason = "Phira compares the speed exactly")]
        if note.speed == 1.0 {
            self.flag(false);
        } else {
            self.flag(true);
            note.speed.write(self);
        }
        self.flag(note.above);
        self.flag(note.fake);
        Ok(())
    }

    fn controls(&mut self, controls: &Controls) -> Result<(), EncodeError> {
        self.byte(CONTROLS_TAG);
        for anim in [&controls.alpha, &controls.size, &controls.position, &controls.y] {
            self.anim(anim)?;
        }
        Ok(())
    }

    fn line(&mut self, line: &Line) -> Result<(), EncodeError> {
        self.time = 0;
        self.object(&line.object)?;
        match &line.kind {
            LineKind::Normal => self.byte(0),
            LineKind::Texture(path) => {
                self.byte(1);
                path.write(self);
            }
            LineKind::Text(text) => {
                self.byte(2);
                self.anim(text)?;
            }
            LineKind::Paint(size) => {
                self.byte(3);
                self.anim(size)?;
            }
        }
        self.anim(&line.height)?;
        self.uleb(line.notes.len() as u64);
        for note in &line.notes {
            self.note(note)?;
        }
        self.anim(&line.color)?;
        self.uleb(line.parent.map_or(0, |parent| parent + 1));
        self.byte(u8::from(line.show_below) | (u8::from(line.rotate_with_parent) << 1));
        self.byte(line.attach_ui);
        self.controls(&line.controls)?;
        self.anim(&line.incline)?;
        self.bytes.extend(line.z_index.to_le_bytes());
        Ok(())
    }

    fn settings(&mut self, settings: &Settings) {
        self.flag(settings.pe_alpha_extension);
        self.flag(settings.hold_partial_cover);
        self.flag(settings.line_reference_y_axis);
        settings.line_length_scale.write(self);
    }
}

/// Encodes a whole chart. [`Chart::trailing`] is ignored.
pub(crate) fn chart(chart: &Chart) -> Result<Vec<u8>, EncodeError> {
    let mut writer = Writer::default();
    chart.offset.write(&mut writer);
    writer.uleb(chart.lines.len() as u64);
    for line in &chart.lines {
        writer.line(line)?;
    }
    writer.settings(&chart.settings);
    Ok(writer.bytes)
}
