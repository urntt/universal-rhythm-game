use super::*;
use urg_urc::line::ExtendedEvents;

/// Animation segments as `(milliseconds, value, easing)` keyframes.
type Segments<T> = Vec<Option<Vec<(u32, T, Tween)>>>;
type Frames = Segments<f32>;

const HOLD: Tween = Tween::Static(0);
const LINEAR: Tween = Tween::Static(2);

fn fixed(value: f32) -> Frames {
    vec![Some(vec![(0, value, HOLD)])]
}

fn empty() -> Frames {
    vec![None]
}

fn frames(keyframes: &[(u32, f32, Tween)]) -> Frames {
    vec![Some(keyframes.to_vec())]
}

/// Writes charts the way Phira does, so tests can build them byte by byte.
#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    time: u32,
}

impl Writer {
    fn byte(&mut self, byte: u8) -> &mut Self {
        self.bytes.push(byte);
        self
    }

    fn f32(&mut self, value: f32) -> &mut Self {
        self.bytes.extend(value.to_le_bytes());
        self
    }

    fn uleb(&mut self, mut value: u64) -> &mut Self {
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            if value == 0 {
                return self.byte(byte);
            }
            self.byte(byte | 0x80);
        }
    }

    fn time(&mut self, time: u32) -> &mut Self {
        let delta = time.checked_sub(self.time).expect("times only grow");
        self.time = time;
        self.uleb(u64::from(delta))
    }

    fn text(&mut self, text: &str) -> &mut Self {
        self.uleb(text.len() as u64);
        self.bytes.extend(text.as_bytes());
        self
    }

    fn tween(&mut self, tween: Tween) -> &mut Self {
        match tween {
            Tween::Static(id) => self.byte(id),
            Tween::Clamped(id, [left, right]) => self.byte(0x80 | id).f32(left).f32(right),
            Tween::Bezier(points) => {
                self.byte(0xc0);
                for point in points {
                    self.f32(point);
                }
                self
            }
        }
    }

    fn anim<T>(&mut self, segments: &Segments<T>, value: impl Fn(&mut Self, &T)) -> &mut Self {
        for segment in segments {
            match segment {
                None => {
                    self.byte(1);
                }
                Some(keyframes) => {
                    self.byte(2).uleb(keyframes.len() as u64);
                    self.time = 0;
                    for (time, frame, tween) in keyframes {
                        self.time(*time);
                        value(self, frame);
                        self.tween(*tween);
                    }
                }
            }
        }
        self.byte(0)
    }

    fn numbers(&mut self, segments: &Frames) -> &mut Self {
        self.anim(segments, |writer, value| {
            writer.f32(*value);
        })
    }

    fn object(&mut self, [alpha, scale_x, scale_y, rotation, x, y]: [Frames; 6]) -> &mut Self {
        for anim in [alpha, scale_x, scale_y, rotation, x, y] {
            self.numbers(&anim);
        }
        self
    }

    /// Writes the part of a line after its notes.
    fn line_end(&mut self, parent: u64, flags: u8, attach_ui: u8, controls: [Frames; 4], z_index: i32) -> &mut Self {
        self.uleb(parent).byte(flags).byte(attach_ui).byte(8);
        for anim in controls {
            self.numbers(&anim);
        }
        self.numbers(&empty());
        self.bytes.extend(z_index.to_le_bytes());
        self
    }

    fn settings(&mut self) -> &mut Self {
        self.byte(0).byte(0).byte(0).f32(1.0)
    }

    fn finish(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.bytes)
    }
}

fn plain_object() -> [Frames; 6] {
    [empty(), fixed(1.0), fixed(1.0), empty(), fixed(0.0), fixed(0.0)]
}

/// A chart with one plain line: the object, the notes and the height are up to the caller.
fn one_line(object: [Frames; 6], height: &Frames, notes: impl Fn(&mut Writer) -> usize) -> Vec<u8> {
    let mut writer = Writer::default();
    writer.f32(0.0).uleb(1);
    writer.time = 0;
    writer.object(object).byte(0).numbers(height);
    let mut notes_writer = Writer::default();
    let count = notes(&mut notes_writer);
    writer.uleb(count as u64);
    writer.bytes.extend(notes_writer.finish());
    writer.numbers(&empty());
    writer
        .line_end(0, 0, 0, [empty(), empty(), empty(), empty()], 0)
        .settings()
        .finish()
}

fn note(writer: &mut Writer, object: [Frames; 6], kind: NoteKind, time: u32, speed: f32, above: bool, fake: bool) {
    writer.object(object);
    match kind {
        NoteKind::Tap => writer.byte(0),
        NoteKind::Hold { end_time, end_height } => writer.byte(1).f32(end_time).f32(end_height),
        NoteKind::Flick => writer.byte(2),
        NoteKind::Drag => writer.byte(3),
    };
    writer.time(time).f32(0.0);
    if speed == 1.0 {
        writer.byte(0);
    } else {
        writer.byte(1).f32(speed);
    }
    writer.byte(u8::from(above)).byte(u8::from(fake));
}

fn imported(bytes: &[u8]) -> ImportOutput {
    let output = Pbc.import(bytes).expect("a readable chart");
    assert!(
        urg_urc::validate(&output.document)
            .iter()
            .all(|diagnostic| diagnostic.severity != urg_core::Severity::Error),
        "{:?}",
        urg_urc::validate(&output.document)
    );
    output
}

fn lines(output: &ImportOutput) -> &[JudgeLine] {
    &output.document.charts[0]
        .lines
        .as_ref()
        .expect("a line playfield")
        .lines
}

fn codes(output: &ImportOutput) -> Vec<&str> {
    output
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code.as_str())
        .collect()
}

fn number(value: f64) -> EventValue {
    EventValue::Number(value)
}

fn event(start: u32, end: u32, from: EventValue, to: EventValue, easing: Easing) -> Event {
    Event {
        start: seconds(start).unwrap(),
        end: seconds(end).unwrap(),
        from,
        to,
        easing,
        extensions: Extensions::new(),
    }
}

fn speed(value: f64) -> f32 {
    (value * SPEED_RATIO) as f32
}

/// A chart like the one Phira stores after reading an RPE chart with three lines.
fn sample() -> Vec<u8> {
    let mut writer = Writer::default();
    writer.f32(0.25).uleb(3);

    // A plain line with two layers.
    writer.time = 0;
    let alpha = frames(&[(0, 1.0, LINEAR), (1000, 0.5, HOLD)]);
    let x = frames(&[(0, -0.5, Tween::Clamped(4, [0.2, 0.8])), (2000, 0.5, HOLD)]);
    let y = vec![
        Some(vec![(0, 0.0, HOLD)]),
        Some(vec![(500, 0.2, Tween::Bezier([0.1, 0.2, 0.3, 0.4])), (1500, 0.0, HOLD)]),
    ];
    writer.object([alpha, fixed(1.0), fixed(1.0), fixed(0.0), x, y]).byte(0);
    // RPE speed 10 for two seconds, then 10 slowing to 5 over two seconds, as Phira integrates it.
    let fast = speed(10.0);
    let first = 2.0 * fast;
    let second = first + (fast + fast / 2.0) / 2.0 * 2.0;
    writer.numbers(&frames(&[
        (0, 0.0, LINEAR),
        (2000, first, Tween::Clamped(QUAD_OUT, [0.0, 0.5])),
        (4000, second, HOLD),
    ]));
    writer.uleb(2);
    // A tap listed before a hold that comes before it.
    let tap = [empty(), fixed(1.0), fixed(1.0), empty(), fixed(0.25), fixed(0.2)];
    note(&mut writer, tap, NoteKind::Tap, 1000, 2.0, true, false);
    let shown = frames(&[(0, 0.0, HOLD), (200, 1.0, HOLD)]);
    let hold = [shown, fixed(1.5), fixed(1.5), empty(), fixed(-0.5), fixed(0.0)];
    note(
        &mut writer,
        hold,
        NoteKind::Hold {
            end_time: 1.5,
            end_height: 0.0,
        },
        500,
        1.0,
        false,
        true,
    );
    writer.anim(
        &vec![Some(vec![
            (0, [255, 0, 0, 255], LINEAR),
            (1000, [0, 0, 255, 255], HOLD),
        ])],
        |writer, color| {
            writer.bytes.extend(color);
        },
    );
    let controls = frames(&[(0, 0.0, Tween::Static(QUAD_IN)), (450_000, 1.0, HOLD)]);
    writer.line_end(0, 1, 0, [controls, empty(), empty(), empty()], 3);

    // An image line that follows the first one.
    writer.time = 0;
    writer
        .object([empty(), empty(), empty(), empty(), empty(), empty()])
        .byte(1)
        .text("line2.png");
    writer.numbers(&empty()).uleb(0).numbers(&empty());
    writer.line_end(1, 2, 1, [empty(), empty(), empty(), empty()], -1);

    // A text line.
    writer.time = 0;
    writer.object(plain_object()).byte(2);
    writer.anim(&vec![Some(vec![(0, "Hi".to_owned(), HOLD)])], |writer, text| {
        writer.text(text);
    });
    writer.numbers(&empty()).uleb(0).numbers(&empty());
    writer.line_end(0, 0, 0, [empty(), empty(), empty(), empty()], 0);

    writer.byte(0).byte(1).byte(0).f32(1.5).finish()
}

#[test]
fn describes_itself() {
    assert_eq!(
        (Pbc.id(), Pbc.name(), Pbc.file_extensions()),
        ("pbc", "Phira binary chart (PBC)", &["pbc"][..])
    );
}

#[test]
fn detects_whole_charts_only() {
    let bytes = sample();
    assert!(Pbc.detect(&bytes));
    assert!(!Pbc.detect(&bytes[..bytes.len() - 1]));
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(!Pbc.detect(&longer));
    assert!(!Pbc.detect(br#"{"META":{"RPEVersion":150},"judgeLineList":[]}"#));
    assert!(!Pbc.detect(b"0\nbp 0 120\n"));
    assert!(!Pbc.detect(b""));
}

#[test]
fn reads_timing_and_settings() {
    let output = imported(&sample());
    assert_eq!(codes(&output), Vec::<&str>::new());
    let chart = &output.document.charts[0];
    assert_eq!(chart.timing.offset, Rational::new(1, 4).unwrap());
    assert_eq!(chart.timing.tempo.changes()[0].bpm, Rational::from_integer(60));
    let settings = chart.extensions.object(FORMAT_ID).unwrap();
    assert_eq!(settings.get("holdPartialCover"), Some(&Value::from(true)));
    assert_eq!(settings.len(), 1);
    assert_eq!(chart.lines.as_ref().unwrap().line_length, 1.5 * 8100.0);
    assert!(!crate::has_alpha_codes(chart));
    assert!(crate::has_partial_hold_cover(chart));
    let mut other = chart.clone();
    other.extensions = urg_urc::Extensions::new();
    assert!(!crate::has_partial_hold_cover(&other));
}

#[test]
fn marking_alpha_codes_keeps_the_other_settings_and_writes_phiras_setting() {
    let mut document = imported(&sample()).document;
    let chart = &mut document.charts[0];
    crate::mark_alpha_codes(chart);
    assert!(crate::has_alpha_codes(chart));
    let settings = chart.extensions.object(FORMAT_ID).unwrap();
    assert_eq!(settings.get("holdPartialCover"), Some(&Value::from(true)));
    assert_eq!(settings.len(), 2);
    let back = imported(&exported(&document).bytes);
    assert!(crate::has_alpha_codes(&back.document.charts[0]));
    assert_eq!(
        back.document.charts[0].lines.as_ref().unwrap().line_length,
        1.5 * 8100.0
    );
}

#[test]
fn lines_measured_against_the_screen_height_keep_their_length() {
    let mut document = imported(&sample()).document;
    let chart = &mut document.charts[0];
    let mut data = chart.extensions.object(FORMAT_ID).cloned().unwrap_or_default();
    data.insert(crate::LINE_REFERENCE_KEY.into(), Value::Bool(true));
    chart
        .extensions
        .insert_object(FORMAT_ID, crate::EXTENSION_VERSION, data);
    // Phira's official charts: 5.75 half screen heights to each side.
    chart.lines.as_mut().unwrap().line_length = 5175.0;
    let written = exported(&document);
    let decoded = decode::chart(&written.bytes).expect("decodable");
    assert!(decoded.settings.line_reference_y_axis);
    assert_eq!(decoded.settings.line_length_scale, 5.75 / 6.0);
    let back = imported(&written.bytes);
    assert_eq!(back.document.charts[0].lines.as_ref().unwrap().line_length, 5175.0);
}

#[test]
fn reads_line_animations_in_rpe_units() {
    let output = imported(&sample());
    let line = &lines(&output)[0];
    assert_eq!(line.layers.len(), 2);
    let layer = &line.layers[0];
    assert_eq!(
        layer.alpha,
        [event(0, 1000, number(255.0), number(127.5), Easing::LINEAR)]
    );
    let sine_out = Easing {
        curve: EasingCurve::SineOut,
        range: Some([0.2, 0.8]),
        bezier: None,
        expression: None,
    };
    assert_eq!(layer.move_x, [event(0, 2000, number(-337.5), number(337.5), sine_out)]);
    assert!(layer.move_y.is_empty() && layer.rotate.is_empty());
    let bezier = Easing {
        bezier: Some([0.1, 0.2, 0.3, 0.4]),
        ..Easing::LINEAR
    };
    assert_eq!(
        line.layers[1].move_y,
        [event(500, 1500, number(90.0), number(0.0), bezier)]
    );
    assert_eq!(
        layer.speed,
        [
            event(0, 2000, number(10.0), number(10.0), Easing::LINEAR),
            event(2000, 4000, number(10.0), number(5.0), Easing::LINEAR),
            event(4000, 4000, number(0.0), number(0.0), Easing::LINEAR),
        ]
    );
    assert!(line.extended.scale_x.is_empty() && line.extended.scale_y.is_empty());
    assert_eq!(
        line.extended.color,
        [event(
            0,
            1000,
            EventValue::Color([255, 0, 0]),
            EventValue::Color([0, 0, 255]),
            Easing::LINEAR
        )]
    );
    assert_eq!(
        line.controls.alpha,
        [
            ControlPoint {
                distance: 0.0,
                value: 0.0,
                curve: EasingCurve::QuadIn,
            },
            ControlPoint {
                distance: 450.0,
                value: 1.0,
                curve: EasingCurve::Linear,
            },
        ]
    );
    assert!(!line.is_cover);
    assert_eq!((line.z_order, line.parent, line.texture.as_deref()), (3, None, None));
}

#[test]
fn reads_notes_in_time_order() {
    let output = imported(&sample());
    let notes = &lines(&output)[0].notes;
    assert_eq!(notes.len(), 2);
    let hold = &notes[0];
    assert_eq!(hold.kind, LineNoteKind::Hold);
    assert_eq!(
        (hold.beat, hold.end_beat),
        (Rational::new(1, 2).unwrap(), Rational::new(3, 2).unwrap())
    );
    assert_eq!((hold.position_x, hold.size, hold.alpha), (-337.5, 1.5, 255.0));
    assert_eq!(
        (hold.visible_time, hold.side, hold.is_fake),
        (0.3, LineSide::Below, true)
    );
    let tap = &notes[1];
    assert_eq!((tap.kind, tap.beat), (LineNoteKind::Tap, Rational::ONE));
    assert_eq!((tap.position_x, tap.speed, tap.y_offset), (168.75, 2.0, 45.0));
    assert_eq!(
        (tap.visible_time, tap.side, tap.alpha),
        (ALWAYS_VISIBLE, LineSide::Above, 255.0)
    );
    let source = output.source_map.get("chart", tap.id.0);
    assert_eq!(source, Some(&Location::Path("lines[0].notes[0]".into())));
    assert!(hold.id.0 < tap.id.0 && lines(&output)[2].id.0 < hold.id.0);
}

#[test]
fn reads_image_and_text_lines() {
    let output = imported(&sample());
    let [first, image, text] = lines(&output) else {
        panic!("three lines");
    };
    assert_eq!(image.texture.as_deref(), Some("line2.png"));
    assert_eq!(
        (image.parent, image.rotate_with_parent, image.z_order),
        (Some(first.id), true, -1)
    );
    // Phira draws a line without opacity fully opaque and an image line without scale at its own size.
    assert_eq!(
        image.layers[0].alpha,
        [event(0, 0, number(255.0), number(255.0), Easing::LINEAR)]
    );
    assert_eq!(
        image.extended.scale_x,
        [event(0, 0, number(675.0), number(675.0), Easing::LINEAR)]
    );
    assert_eq!(image.attach_ui, Some(urg_urc::line::UiElement::Pause));
    let hi = EventValue::Text("Hi".into());
    assert_eq!(
        text.extended,
        ExtendedEvents {
            text: vec![event(0, 0, hi.clone(), hi, Easing::LINEAR)],
            ..ExtendedEvents::default()
        }
    );
    assert!(text.is_cover);
}

#[test]
fn converts_to_rpe() {
    let output = imported(&sample());
    let exported = urg_format_rpe::Rpe
        .export(&output.document, &ExportOptions::default())
        .expect("an RPE chart");
    let again = urg_format_rpe::Rpe
        .import(&exported.bytes)
        .expect("a readable RPE chart");
    let line = &again.document.charts[0].lines.as_ref().unwrap().lines[0];
    assert_eq!(line.notes.len(), 2);
    assert_eq!(line.layers[0].speed[1].to, number(5.0));
}

#[test]
fn damaged_files_are_unreadable() {
    let bytes = sample();
    let message = |bytes: &[u8]| match Pbc.import(bytes) {
        Err(FormatError::Unreadable { message, .. }) => message,
        other => panic!("not unreadable: {other:?}"),
    };
    assert!(message(&bytes[..bytes.len() - 1]).contains("ends too early"));
    assert!(
        message(&[
            0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f
        ])
        .contains("too large")
    );
    assert!(message(&[0, 0, 0, 0, 0x7f]).contains("more than the file can hold"));

    let mut writer = Writer::default();
    writer.f32(0.0).uleb(1).byte(0);
    assert!(message(&writer.finish()).contains("no segments"));
    writer.f32(0.0).uleb(1).byte(2).uleb(0);
    assert!(message(&writer.finish()).contains("no keyframes"));
    writer.f32(0.0).uleb(1).byte(2).uleb(1).uleb(0).f32(0.0).byte(0x40);
    assert!(message(&writer.finish()).contains("0x40 is not a valid easing"));
    writer
        .f32(0.0)
        .uleb(1)
        .byte(2)
        .uleb(2)
        .uleb(u64::from(u32::MAX))
        .f32(0.0)
        .byte(0)
        .uleb(1);
    assert!(message(&writer.finish()).contains("a time is too large"));
    writer.f32(0.0).uleb(1).object(plain_object()).byte(4);
    assert!(message(&writer.finish()).contains("4 is not a line kind"));
    writer
        .f32(0.0)
        .uleb(1)
        .object(plain_object())
        .byte(1)
        .uleb(2)
        .byte(0xff)
        .byte(0xfe);
    assert!(message(&writer.finish()).contains("UTF-8"));
    writer
        .f32(0.0)
        .uleb(1)
        .object(plain_object())
        .byte(0)
        .numbers(&empty())
        .uleb(1);
    writer.object(plain_object()).byte(9);
    assert!(message(&writer.finish()).contains("9 is not a note kind"));
    writer
        .f32(0.0)
        .uleb(1)
        .object(plain_object())
        .byte(0)
        .numbers(&empty())
        .uleb(0)
        .numbers(&empty());
    writer.uleb(0).byte(0).byte(0).byte(7);
    assert!(message(&writer.finish()).contains("do not start with 8"));
}

#[test]
fn trailing_bytes_are_ignored() {
    let mut bytes = sample();
    bytes.extend([1, 2, 3]);
    let output = imported(&bytes);
    assert_eq!(codes(&output), ["pbc.trailing_data"]);
    assert!(output.diagnostics[0].message.starts_with("3 bytes"));
}

#[test]
fn height_that_speed_cannot_follow_is_reported() {
    let height = frames(&[
        (0, 0.0, HOLD),
        (1000, 1.0, LINEAR),
        (1000, 2.0, Tween::Static(1)),
        (2000, 3.0, Tween::Static(10)),
        (3000, 4.0, Tween::Clamped(QUAD_IN, [0.0, 0.0])),
        (4000, 5.0, Tween::Static(QUAD_IN)),
        (5000, 6.0, Tween::Clamped(QUAD_IN, [0.5, 1.0])),
        (6000, 7.0, HOLD),
    ]);
    let output = imported(&one_line(plain_object(), &height, |_| 0));
    assert_eq!(codes(&output), ["pbc.height_jump", "pbc.approximate_speed"]);
    let speeds: Vec<_> = lines(&output)[0].layers[0]
        .speed
        .iter()
        .map(|event| (&event.from, &event.to))
        .collect();
    let mean = rounded(1.0 / SPEED_RATIO, SPEED_DIGITS);
    let at = |slope: f64| number(rounded(slope / SPEED_RATIO, SPEED_DIGITS));
    assert_eq!(speeds[0], (&number(0.0), &number(0.0)));
    assert_eq!(speeds[1], (&number(0.0), &number(0.0)));
    assert_eq!(speeds[2], (&number(mean), &number(mean)));
    assert_eq!(speeds[3], (&number(mean), &number(mean)));
    assert_eq!(speeds[4], (&number(0.0), &at(2.0)));
    assert_eq!(speeds[5], (&at(2.0 / 3.0), &at(4.0 / 3.0)));
    assert_eq!(speeds.len(), 7, "the notes stop after the last keyframe");
}

#[test]
fn quadratic_slowdowns_need_a_range_that_moves() {
    let height = frames(&[(0, 0.0, Tween::Clamped(QUAD_OUT, [1.0, 1.0])), (1000, 1.0, HOLD)]);
    let output = imported(&one_line(plain_object(), &height, |_| 0));
    assert_eq!(codes(&output), ["pbc.approximate_speed"]);
    let speed = &lines(&output)[0].layers[0].speed[0];
    let mean = number(rounded(1.0 / SPEED_RATIO, SPEED_DIGITS));
    assert_eq!((&speed.from, &speed.to), (&mean, &mean));
}

#[test]
fn unusual_values_are_reported() {
    let object = [
        frames(&[
            (0, f32::NAN, Tween::Static(40)),
            (1000, 1.0, Tween::Clamped(1, [0.0, 1.0])),
            (2000, 0.0, HOLD),
        ]),
        vec![Some(vec![(0, 1.0, HOLD)]), Some(vec![(0, 2.0, HOLD)])],
        fixed(1.0),
        fixed(0.0),
        fixed(0.0),
        fixed(0.0),
    ];
    let bytes = one_line(object, &empty(), |writer| {
        // A note that turns, and a hold that ends before it starts.
        let turned = [fixed(0.5), fixed(1.0), fixed(1.0), fixed(30.0), fixed(0.0), fixed(0.0)];
        note(writer, turned, NoteKind::Tap, 1000, 1.0, true, false);
        note(
            writer,
            plain_object(),
            NoteKind::Hold {
                end_time: 0.5,
                end_height: 0.0,
            },
            1000,
            f32::NAN,
            true,
            false,
        );
        2
    });
    let output = imported(&bytes);
    assert_eq!(
        codes(&output),
        [
            "pbc.invalid_number",
            "pbc.unknown_easing",
            "pbc.extra_layers",
            "pbc.note_animation",
            "pbc.invalid_number",
            "pbc.reversed_hold"
        ]
    );
    let line = &lines(&output)[0];
    assert_eq!(
        line.layers[0].alpha,
        [
            event(0, 1000, number(0.0), number(255.0), Easing::LINEAR),
            event(1000, 2000, number(0.0), number(0.0), Easing::LINEAR),
        ]
    );
    assert_eq!(line.notes[0].alpha, 127.5);
    assert_eq!((line.notes[1].speed, line.notes[1].end_beat), (0.0, Rational::ONE));
}

#[test]
fn lines_with_unknown_links_are_reported_and_painting_lines_are_kept() {
    let mut writer = Writer::default();
    writer.f32(0.0).uleb(1).object(plain_object()).byte(3).numbers(&empty());
    writer.numbers(&empty()).uleb(0).numbers(&empty());
    let curve = frames(&[(0, 1.0, Tween::Bezier([0.0; 4])), (1000, 1.0, Tween::Bezier([0.0; 4]))]);
    writer
        .line_end(5, 0, 9, [empty(), curve, empty(), empty()], 0)
        .settings();
    let output = imported(&writer.finish());
    assert_eq!(
        codes(&output),
        ["pbc.approximate_control", "pbc.invalid_parent", "pbc.unknown_ui"]
    );
    let line = &lines(&output)[0];
    assert_eq!((line.parent, line.controls.size.len()), (None, 2));
    // The painting line is read as one (D815): with no keyframes its brush is off.
    assert_eq!(line.extended.paint, Some(Vec::new()));
}

fn exported(document: &Document) -> ExportOutput {
    Pbc.export(document, &ExportOptions::default()).expect("a PBC chart")
}

fn export_codes(output: &ExportOutput) -> Vec<&str> {
    output
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code.as_str())
        .collect()
}

#[test]
fn writes_charts_that_read_back_the_same() {
    let output = imported(&sample());
    let written = exported(&output.document);
    assert_eq!(export_codes(&written), Vec::<&str>::new());
    assert!(Pbc.detect(&written.bytes));
    let again = imported(&written.bytes);
    assert_eq!(codes(&again), Vec::<&str>::new());
    let (before, after) = (&output.document.charts[0], &again.document.charts[0]);
    assert_eq!(after.lines, before.lines);
    assert_eq!(after.timing, before.timing);
    assert_eq!(after.extensions, before.extensions);
}

fn holds_document(holds: &[(u32, f32, bool)]) -> ImportOutput {
    let bytes = one_line(plain_object(), &empty(), |writer| {
        for &(start, end_time, fake) in holds {
            let kind = NoteKind::Hold {
                end_time,
                end_height: 0.0,
            };
            note(writer, plain_object(), kind, start, 1.0, !fake, fake);
        }
        holds.len()
    });
    imported(&bytes)
}

#[test]
fn hold_tails_keep_all_decimal_digits_needed_to_recover_the_stored_float() {
    let holds = [
        (10_000, 10.234_567_f32, false),
        (10_000_001, 10_000.002_f32, true),
        (12_345_678, 12_345.681_f32, false),
    ];
    let read = holds_document(&holds);
    assert!(codes(&read).is_empty(), "{:?}", codes(&read));
    let notes = &lines(&read)[0].notes;
    assert_eq!(notes.len(), holds.len());
    assert_eq!(notes[1].end_beat, seconds(10_000_002).unwrap());
    for (note, (start, end, fake)) in notes.iter().zip(holds) {
        assert_eq!(note.beat, seconds(start).unwrap());
        assert_eq!(note.end_beat, Rational::parse_decimal(&end.to_string()).unwrap());
        assert_eq!(note.kind, LineNoteKind::Hold);
        assert_eq!(note.is_fake, fake);
        assert_eq!(note.side == LineSide::Below, fake);
    }
    let written = exported(&read.document);
    let decoded = decode::chart(&written.bytes).unwrap();
    for (note, (_, end, _)) in decoded.lines[0].notes.iter().zip(holds) {
        let NoteKind::Hold { end_time, .. } = note.kind else {
            panic!("lost hold")
        };
        assert_eq!(end_time.to_bits(), end.to_bits());
    }
}

#[test]
fn hold_tails_cannot_precede_their_encoded_millisecond_heads() {
    let times = [
        ("-2", "-1", false),
        ("1.0006", "1.0008", false),
        ("1.0006", "1.0008", true),
        ("2.0004", "2.00045", false),
        ("32768.001", "32768.0011", false),
    ];
    let mut document = holds_document(&times.map(|(_, _, fake)| (0, 1.0, fake))).document;
    let notes = &mut document.charts[0].lines.as_mut().unwrap().lines[0].notes;
    for (note, (start, end, _)) in notes.iter_mut().zip(times) {
        note.beat = Rational::parse_decimal(start).unwrap();
        note.end_beat = Rational::parse_decimal(end).unwrap();
    }
    let written = exported(&document);
    assert_eq!(
        export_codes(&written),
        ["pbc.export.time_range", "pbc.export.time_rounded"]
    );
    let read = imported(&written.bytes);
    assert!(codes(&read).is_empty(), "{:?}", codes(&read));
    let notes = &lines(&read)[0].notes;
    assert_eq!(notes.len(), times.len());
    assert_eq!(notes[0].end_beat, Rational::ZERO);
    for note in &notes[1..3] {
        assert_eq!(note.beat, seconds(1001).unwrap());
        assert_eq!(note.end_beat, note.beat);
    }
    assert!(!notes[1].is_fake && notes[2].is_fake);
    assert_eq!(notes[3].end_beat, Rational::parse_decimal("2.00045").unwrap());
    assert_eq!(notes[4].end_beat, seconds(32_768_004).unwrap());
    assert_eq!(exported(&read.document).bytes, written.bytes);
}

#[test]
fn hold_height_and_last_speed_use_the_stored_end_second() {
    let mut document = holds_document(&[(1000, 2.0, false)]).document;
    let line = &mut document.charts[0].lines.as_mut().unwrap().lines[0];
    line.layers[0].speed = vec![event(0, 0, number(10.0), number(10.0), Easing::LINEAR)];
    // Just under a millisecond boundary, but stored as 10.2345 seconds in single precision.
    line.notes[0].end_beat = Rational::parse_decimal("10.23449999").unwrap();
    let written = exported(&document);
    let decoded = decode::chart(&written.bytes).unwrap();
    let line = &decoded.lines[0];
    let heights = line.height[0].as_ref().unwrap();
    assert_eq!(heights.last().unwrap().time, 11_235);
    let NoteKind::Hold { end_time, end_height } = line.notes[0].kind else {
        panic!("lost hold")
    };
    assert_eq!(end_time, 10.2345);
    assert!((f64::from(end_height) - 10.235 * 10.0 * SPEED_RATIO).abs() < 1e-5);
    let read = imported(&written.bytes);
    assert_eq!(exported(&read.document).bytes, written.bytes);
}

#[test]
fn a_tail_past_the_millisecond_limit_keeps_its_seconds_and_clamps_only_the_height_sample() {
    let mut document = holds_document(&[(1000, 5_000_000.0, false)]).document;
    let line = &mut document.charts[0].lines.as_mut().unwrap().lines[0];
    line.layers[0].speed = vec![event(0, 0, number(1.0), number(1.0), Easing::LINEAR)];
    let written = exported(&document);
    assert_eq!(export_codes(&written), ["pbc.export.time_range"]);
    let raw = decode::chart(&written.bytes).unwrap();
    let last = raw.lines[0].height[0].as_ref().unwrap().last().unwrap();
    assert_eq!(last.time, u32::MAX);
    let NoteKind::Hold { end_time, end_height } = raw.lines[0].notes[0].kind else {
        panic!("lost hold")
    };
    assert_eq!(end_time, 5_000_000.0);
    assert_eq!(end_height, last.value);
    let read = imported(&written.bytes);
    assert_eq!(lines(&read)[0].notes[0].end_beat, Rational::from_integer(5_000_000));
    let message = &written.diagnostics[0].message;
    assert!(
        message.contains("height samples") && message.contains("seconds"),
        "{message}"
    );
}

#[test]
fn a_tempo_overflow_cannot_move_a_hold_head_past_its_tail() {
    let mut document = holds_document(&[(1000, 2.0, false)]).document;
    let chart = &mut document.charts[0];
    chart.timing.tempo = TempoMap::new(vec![
        TempoChange {
            beat: Rational::ZERO,
            bpm: Rational::from_integer(120),
        },
        TempoChange {
            beat: Rational::ONE,
            bpm: Rational::from_integer(240),
        },
    ])
    .unwrap();
    let hold = &mut chart.lines.as_mut().unwrap().lines[0].notes[0];
    // About 625 to 650 ms. Using the beat as seconds on overflow moves the head to 1500 ms.
    hold.beat = Rational::new(15 * 10i128.pow(37) + 1, 10i128.pow(38)).unwrap();
    hold.end_beat = Rational::new(8, 5).unwrap();
    assert!(chart.timing.tempo.seconds_at(hold.beat).is_err());
    assert!(matches!(
        Pbc.export(&document, &ExportOptions::default()),
        Err(FormatError::Overflow(_))
    ));
}

#[test]
fn writes_rpe_charts_with_their_losses() {
    let rpe = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/samples/rpe/features/chart.json"),
    )
    .expect("the RPE sample exists");
    let source = urg_format_rpe::Rpe.import(&rpe).expect("a readable RPE chart");
    let written = exported(&source.document);
    assert_eq!(
        export_codes(&written),
        ["pbc.export.line_looks", "pbc.export.time_rounded"]
    );
    let again = imported(&written.bytes);
    let notes = |document: &Document| -> Vec<usize> {
        let lines = &document.charts[0].lines.as_ref().expect("lines").lines;
        lines.iter().map(|line| line.notes.len()).collect()
    };
    assert_eq!(notes(&again.document), notes(&source.document));
    // An RPE chart plays with RPE's line length, which is the length that needs no setting.
    let length = again.document.charts[0].lines.as_ref().expect("lines").line_length;
    assert_eq!(length, urg_urc::line::DEFAULT_LINE_LENGTH);
    let decoded = decode::chart(&written.bytes).expect("decodable");
    assert_eq!(decoded.settings.line_length_scale, write::RPE_LINE_LENGTH);
}

#[test]
fn curves_across_a_tempo_change_keep_their_shape() {
    let mut document = imported(&sample()).document;
    let chart = &mut document.charts[0];
    chart.timing.tempo = TempoMap::new(vec![
        TempoChange {
            beat: Rational::ZERO,
            bpm: Rational::from_integer(60),
        },
        TempoChange {
            beat: Rational::ONE,
            bpm: Rational::from_integer(120),
        },
    ])
    .unwrap();
    let sine_in = Easing {
        curve: EasingCurve::SineIn,
        ..Easing::LINEAR
    };
    let line = &mut chart.lines.as_mut().unwrap().lines[0];
    line.layers.truncate(1);
    line.layers[0].move_x = vec![event(0, 2000, number(0.0), number(675.0), sine_in.clone())];
    let written = exported(&document);
    let decoded = decode::chart(&written.bytes).expect("decodable");
    let x = decoded.lines[0].object.x[0].as_ref().expect("keyframes");
    let times: Vec<_> = x.iter().map(|keyframe| keyframe.time).collect();
    assert_eq!(times, [0, 1000, 1500]);
    assert_eq!(x[0].tween, Tween::Clamped(3, [0.0, 0.5]));
    assert_eq!(x[1].tween, Tween::Clamped(3, [0.5, 1.0]));
    assert_eq!((x[1].value, x[2].value), (sine_in.apply(0.5) as f32, 1.0));
    assert_eq!(export_codes(&written), Vec::<&str>::new());
}

#[test]
fn what_pbc_cannot_hold_is_reported() {
    let mut document = imported(&sample()).document;
    let line = &mut document.charts[0].lines.as_mut().unwrap().lines[0];
    line.name = "named".into();
    line.notes[0].judge_area = 2.0;
    // Part of a Bézier curve has no PBC tween, and speeds can only change linearly.
    let part = Easing {
        range: Some([0.25, 1.0]),
        bezier: Some([0.1, 0.2, 0.3, 0.4]),
        ..Easing::LINEAR
    };
    let quad_in = Easing {
        curve: EasingCurve::QuadIn,
        ..Easing::LINEAR
    };
    line.layers[0].move_y = vec![event(0, 1000, number(0.0), number(10.0), part)];
    line.layers[0].speed = vec![event(0, 1000, number(1.0), number(9.0), quad_in)];
    let written = exported(&document);
    assert_eq!(
        export_codes(&written),
        [
            "pbc.export.easing",
            "pbc.export.line_looks",
            "pbc.export.note_looks",
            "pbc.export.speed_curve",
            // The speed is cut into 16 straight pieces of 62.5 milliseconds.
            "pbc.export.time_rounded"
        ]
    );
    imported(&written.bytes);
}

#[test]
fn speeds_through_zero_colors_and_early_times_are_written() {
    let mut document = imported(&sample()).document;
    let lines = &mut document.charts[0].lines.as_mut().unwrap().lines;
    // A speed that turns around: Phira's quadratic curves cannot cross zero, so it is cut where it stops.
    lines[0].layers.truncate(1);
    lines[0].layers[0].speed = vec![event(0, 1000, number(2.0), number(-2.0), Easing::LINEAR)];
    // A color that starts late holds its first value before it.
    lines[0].extended.color = vec![event(
        1000,
        2000,
        EventValue::Color([255, 0, 0]),
        EventValue::Color([0, 0, 255]),
        Easing::LINEAR,
    )];
    lines[0].controls.skew = vec![ControlPoint {
        distance: 0.0,
        value: 1.0,
        curve: EasingCurve::Linear,
    }];
    // An event before the chart starts is moved to 0 seconds.
    lines[0].layers[0].move_x.insert(
        0,
        Event {
            start: Rational::new(-1, 2).unwrap(),
            ..event(0, 0, number(0.0), number(0.0), Easing::LINEAR)
        },
    );
    // An image line has no room for text.
    let hi = EventValue::Text("Hi".into());
    lines[1].extended.text = vec![event(0, 0, hi.clone(), hi, Easing::LINEAR)];
    let written = exported(&document);
    assert_eq!(
        export_codes(&written),
        ["pbc.export.skew", "pbc.export.text", "pbc.export.time_range"]
    );
    let decoded = decode::chart(&written.bytes).expect("decodable");
    let color = decoded.lines[0].color[0].as_ref().expect("keyframes");
    assert_eq!((color[0].time, color[0].value), (0, [255, 0, 0, 255]));
    let heights = decoded.lines[0].height[0].as_ref().expect("keyframes");
    let times: Vec<_> = heights.iter().map(|keyframe| keyframe.time).collect();
    // The last speed goes on until a second after the last note or motion.
    assert_eq!(times, [0, 500, 1000, 3000]);
    assert_eq!(decoded.lines[1].kind, LineKind::Texture("line2.png".into()));

    let again = imported(&written.bytes);
    let line = &again.document.charts[0].lines.as_ref().unwrap().lines[0];
    let speed_at = |ms: i64| {
        urg_urc::animation::number_at(&line.layers[0].speed, Rational::new(ms.into(), 1000).unwrap()).unwrap()
    };
    for (ms, expected) in [(250, 1.0), (500, 0.0), (750, -1.0)] {
        assert!(
            (speed_at(ms) - expected).abs() < 1e-3,
            "speed at {ms} ms: {}",
            speed_at(ms)
        );
    }
}

#[test]
fn encoding_refuses_what_the_format_cannot_hold() {
    let decoded = decode::chart(&sample()).expect("decodable");
    assert_eq!(encode::chart(&decoded).expect("encodable"), sample());
    // A painting line's brush size is written back as it was read (D815).
    let mut painted = decoded.clone();
    painted.lines[0].kind = LineKind::Paint(decoded.lines[0].height.clone());
    let bytes = encode::chart(&painted).expect("a painting line");
    assert_eq!(decode::chart(&bytes).expect("decodable"), painted);
    let mut empty = decoded.clone();
    empty.lines[0].object.alpha.clear();
    assert!(encode::chart(&empty).is_err());
    let mut backwards = decoded;
    backwards.lines[0].height = vec![Some(vec![
        Keyframe {
            time: 1000,
            value: 0.0,
            tween: HOLD,
        },
        Keyframe {
            time: 0,
            value: 0.0,
            tween: HOLD,
        },
    ])];
    assert!(encode::chart(&backwards).is_err());
}

#[test]
fn writing_needs_a_line_chart() {
    let mut document = imported(&sample()).document;
    let options = ExportOptions {
        chart: Some("missing".into()),
    };
    assert!(matches!(
        Pbc.export(&document, &options),
        Err(FormatError::UnknownChart(_))
    ));
    document.charts[0].lines = None;
    let error = Pbc.export(&document, &ExportOptions::default()).unwrap_err();
    assert!(matches!(error, FormatError::NothingToExport(_)));
}

#[test]
fn reads_every_note_kind_and_full_curves() {
    let height = frames(&[(0, 0.0, Tween::Static(QUAD_OUT)), (1000, 1.0, HOLD)]);
    let x = frames(&[(0, 0.0, Tween::Clamped(3, [0.0, 1.0])), (1000, 1.0, HOLD)]);
    let object = [empty(), fixed(1.0), fixed(1.0), empty(), x, fixed(0.0)];
    let bytes = one_line(object, &height, |writer| {
        note(writer, plain_object(), NoteKind::Flick, 0, 1.0, true, false);
        note(writer, plain_object(), NoteKind::Drag, 0, 1.0, true, false);
        // Opacity that changes more than once is kept at its last value.
        let fading = frames(&[(0, 1.0, LINEAR), (100, 0.0, LINEAR), (200, 0.2, HOLD)]);
        note(
            writer,
            [fading, fixed(1.0), fixed(1.0), empty(), fixed(0.0), fixed(0.0)],
            NoteKind::Tap,
            300,
            1.0,
            true,
            false,
        );
        3
    });
    let output = imported(&bytes);
    assert_eq!(codes(&output), ["pbc.note_animation"]);
    let line = &lines(&output)[0];
    let kinds: Vec<_> = line.notes.iter().map(|note| note.kind).collect();
    assert_eq!(kinds, [LineNoteKind::Flick, LineNoteKind::Drag, LineNoteKind::Tap]);
    assert_eq!(line.notes[2].alpha, 51.0);
    let sine_in = Easing {
        curve: EasingCurve::SineIn,
        ..Easing::LINEAR
    };
    assert_eq!(
        line.layers[0].move_x,
        [event(0, 1000, number(0.0), number(675.0), sine_in)]
    );
    let quick = rounded(2.0 / SPEED_RATIO, SPEED_DIGITS);
    assert_eq!(
        line.layers[0].speed[0],
        event(0, 1000, number(quick), number(0.0), Easing::LINEAR)
    );
    assert_eq!(line.layers[0].speed.len(), 1, "the notes have already stopped");
}

/// The sample in `tests/samples/pbc/features/` is this test's chart. Run the test with `URG_WRITE_SAMPLES` set to
/// write it again after changing `sample`.
#[test]
fn sample_file_is_the_chart_built_here() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/samples/pbc/features/chart.pbc");
    if std::env::var_os("URG_WRITE_SAMPLES").is_some() {
        std::fs::write(&path, sample()).expect("the sample is written");
    }
    assert_eq!(std::fs::read(&path).expect("the sample exists"), sample());
}

#[test]
fn speeds_are_rounded_to_what_the_heights_can_tell_apart() {
    // Heights near 70 are a few millionths apart in single precision, so over three seconds the speed can be off by
    // about a hundred-thousandth: 8.99999 is 9.
    let error = (f32_error(65.4) + f32_error(73.2)) / 3.25 / SPEED_RATIO;
    assert_eq!(speed_rounded(8.999_99, error), 9.0);
    // Heights near 0 tell speeds apart to the usual six digits.
    assert_eq!(speed_rounded(1.234_567_8, f32_error(0.5)), 1.234_57);
    assert_eq!(speed_rounded(1.234_567_8, 0.0), 1.234_57);
    assert_eq!(speed_rounded(0.0, 1.0), 0.0);
    assert_eq!(f32_error(f32::INFINITY), 0.0);
}

#[test]
fn empty_layers_between_animated_ones_are_left_out() {
    // A line that moves on its first layer and on one far behind a long run of empty segments.
    let mut x: Frames = vec![Some(vec![(0, 0.5, HOLD)])];
    x.extend(std::iter::repeat_n(None, 100_000));
    x.push(Some(vec![(0, 0.25, HOLD)]));
    let [alpha, scale_x, scale_y, rotation, _, y] = plain_object();
    let output = imported(&one_line([alpha, scale_x, scale_y, rotation, x, y], &fixed(1.0), |_| 0));
    let line = &lines(&output)[0];
    assert_eq!(line.layers.len(), 2);
    assert_eq!(
        line.layers[0].move_x,
        [event(0, 0, number(337.5), number(337.5), Easing::LINEAR)]
    );
    assert_eq!(
        line.layers[1].move_x,
        [event(0, 0, number(168.75), number(168.75), Easing::LINEAR)]
    );
}
