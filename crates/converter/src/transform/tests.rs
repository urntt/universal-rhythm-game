use std::collections::HashSet;
use std::path::Path;

use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::geometry::{self, Point};
use urg_urc::line::{EventValue, LineNote, LineNoteKind, LineSide};
use urg_urc::ring::{Key, RingNoteKind, SlideShape, TouchArea, TouchGroup};
use urg_urc::{Chart, ChartFormat, Document};

use super::{Transform, TransformError, apply};

const TRANSFORMS: [Transform; 5] = [
    Transform::MirrorLeftRight,
    Transform::MirrorUpDown,
    Transform::Rotate { steps: 1 },
    Transform::Rotate { steps: -3 },
    Transform::Rotate { steps: 12 },
];

fn sample(path: &str, format: &dyn ChartFormat) -> Document {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/samples")
        .join(path);
    let bytes = std::fs::read(file).expect("the sample exists");
    format.import(&bytes).expect("the sample imports").document
}

fn ring_chart() -> Chart {
    sample("simai/features/maidata.txt", &Simai).charts.remove(0)
}

/// Every slide shape, from several start keys, and slide code.
const SHAPES: &[u8] = b"&first=0\n&inote_5=(120){4}1-5[8:1],1^3[8:1],7^4[8:1],1<3[8:1],6>2[8:1],3>3[8:1],1v4[8:1],\
    1p5[8:1],5q2[8:1],1pp5[8:1],4qq8[8:1],1s5[8:1],2z6[8:1],1V35[8:1],8V64[8:1],1w5[8:1],3-6-1[8:1],\
    1-5[8:1]*>8[8:1],1A357K1[2:1],1B3Q05K6[2:1],D3,E6,B2h[4:1],E\n";

fn shapes_chart() -> Chart {
    let mut document = Simai.import(SHAPES).expect("the chart reads").document;
    document.charts.remove(0)
}

fn line_chart() -> Chart {
    sample("rpe/features/chart.json", &Rpe).charts.remove(0)
}

fn transformed(chart: &Chart, transform: Transform) -> Chart {
    let mut chart = chart.clone();
    apply(&mut chart, transform).expect("the transform applies");
    chart
}

/// Where `transform` sends a point of the ring.
fn moved(point: Point, transform: Transform) -> Point {
    match transform {
        Transform::MirrorLeftRight => Point {
            x: -point.x,
            y: point.y,
        },
        Transform::MirrorUpDown => Point {
            x: point.x,
            y: -point.y,
        },
        Transform::Rotate { steps } => {
            let (sin, cos) = (-45.0 * f64::from(steps)).to_radians().sin_cos();
            Point {
                x: point.x * cos - point.y * sin,
                y: point.x * sin + point.y * cos,
            }
        }
    }
}

fn assert_near(actual: Point, expected: Point, what: &str) {
    assert!(
        (actual.x - expected.x).abs() < 1e-9 && (actual.y - expected.y).abs() < 1e-9,
        "{what}: {actual:?} is not {expected:?}"
    );
}

fn key(number: u8) -> Key {
    Key::new(number).expect("a key")
}

#[test]
fn mirrors_swap_the_keys_and_areas_a_player_expects() {
    let left_right = super::RingMap::new(Transform::MirrorLeftRight);
    let up_down = super::RingMap::new(Transform::MirrorUpDown);
    let keys: Vec<_> = (1..=8).map(|number| left_right.key(key(number)).number()).collect();
    assert_eq!(keys, [8, 7, 6, 5, 4, 3, 2, 1]);
    let keys: Vec<_> = (1..=8).map(|number| up_down.key(key(number)).number()).collect();
    assert_eq!(keys, [4, 3, 2, 1, 8, 7, 6, 5]);
    let edge = |map: super::RingMap, index| map.area(TouchArea::new(TouchGroup::D, index).expect("an area")).index();
    let edges: Vec<_> = (1..=8).map(|index| edge(left_right, index)).collect();
    assert_eq!(edges, [1, 8, 7, 6, 5, 4, 3, 2]);
    let edges: Vec<_> = (1..=8).map(|index| edge(up_down, index)).collect();
    assert_eq!(edges, [5, 4, 3, 2, 1, 8, 7, 6]);
    assert_eq!(left_right.area(TouchArea::CENTER), TouchArea::CENTER);
}

#[test]
fn ring_transforms_move_every_area_and_slide_path_with_the_ring() {
    for group in [
        TouchGroup::A,
        TouchGroup::B,
        TouchGroup::C,
        TouchGroup::D,
        TouchGroup::E,
    ] {
        for index in 1..=8 {
            let area = TouchArea::new(group, index).expect("an area");
            for transform in TRANSFORMS {
                let mapped = super::RingMap::new(transform).area(area);
                let expected = moved(geometry::touch_position(area), transform);
                assert_near(
                    geometry::touch_position(mapped),
                    expected,
                    &format!("{area} under {transform:?}"),
                );
            }
        }
    }
    let mut slides = 0;
    for (chart, transform) in [ring_chart(), shapes_chart()]
        .into_iter()
        .flat_map(|chart| TRANSFORMS.map(|transform| (chart.clone(), transform)))
    {
        let ring = chart.ring.as_ref().expect("a ring chart");
        assert!(
            !ring
                .notes
                .iter()
                .any(|note| matches!(note.kind, RingNoteKind::Raw { .. }))
        );
        let turned = transformed(&chart, transform);
        let turned = turned.ring.as_ref().expect("still a ring chart");
        assert_eq!(turned.notes.len(), ring.notes.len());
        for (before, after) in ring.notes.iter().zip(&turned.notes) {
            assert_eq!(before.beat, after.beat);
            let (
                RingNoteKind::Slide { key, tracks, .. },
                RingNoteKind::Slide {
                    key: new_key,
                    tracks: new_tracks,
                    ..
                },
            ) = (&before.kind, &after.kind)
            else {
                continue;
            };
            for (track, new_track) in tracks.iter().zip(new_tracks) {
                slides += 1;
                let path = geometry::slide_path(*key, &track.segments);
                let new_path = geometry::slide_path(*new_key, &new_track.segments);
                for step in 0..=20 {
                    let fraction = f64::from(step) / 20.0;
                    assert_near(
                        new_path.point_at(fraction),
                        moved(path.point_at(fraction), transform),
                        &format!("slide {} at {fraction} under {transform:?}", before.id),
                    );
                }
            }
        }
    }
    assert!(slides > 0, "the sample has slides");
}

#[test]
fn ring_transforms_undo_and_combine_like_turns_of_the_ring() {
    for chart in [ring_chart(), shapes_chart()] {
        undo_and_combine(&chart);
    }
}

fn undo_and_combine(chart: &Chart) {
    let chart = chart.clone();
    let back = transformed(
        &transformed(&chart, Transform::MirrorLeftRight),
        Transform::MirrorLeftRight,
    );
    assert_eq!(back, chart);
    let back = transformed(&transformed(&chart, Transform::MirrorUpDown), Transform::MirrorUpDown);
    assert_eq!(back, chart);
    let back = transformed(
        &transformed(&chart, Transform::Rotate { steps: 3 }),
        Transform::Rotate { steps: -3 },
    );
    assert_eq!(back, chart);
    assert_eq!(transformed(&chart, Transform::Rotate { steps: 8 }), chart);
    let both = transformed(
        &transformed(&chart, Transform::MirrorLeftRight),
        Transform::MirrorUpDown,
    );
    assert_eq!(both, transformed(&chart, Transform::Rotate { steps: 4 }));
}

#[test]
fn transformed_ring_charts_stay_valid_and_survive_simai() {
    let shapes = Simai.import(SHAPES).expect("the chart reads").document;
    for document in [sample("simai/features/maidata.txt", &Simai), shapes] {
        survive_simai(&document);
    }
}

fn survive_simai(document: &Document) {
    let before = urg_urc::validate::validate(document).len();
    for transform in TRANSFORMS {
        let mut turned = document.clone();
        for chart in &mut turned.charts {
            apply(chart, transform).expect("the transform applies");
        }
        assert_eq!(urg_urc::validate::validate(&turned).len(), before, "{transform:?}");
        let written = Simai
            .export(&turned, &urg_urc::ExportOptions::default())
            .expect("the chart writes");
        let read = Simai.import(&written.bytes).expect("the chart reads back").document;
        let (turned_ring, read_ring) = (
            turned.charts[0].ring.as_ref().expect("a ring chart"),
            read.charts[0].ring.as_ref().expect("a ring chart"),
        );
        let kinds =
            |ring: &urg_urc::ring::RingPlayfield| ring.notes.iter().map(|note| note.kind.clone()).collect::<Vec<_>>();
        assert_eq!(kinds(read_ring), kinds(turned_ring), "{transform:?}");
    }
}

#[test]
fn line_mirrors_negate_positions_and_keep_or_flip_sides() {
    let chart = line_chart();
    let lines = chart.lines.as_ref().expect("a line chart");
    let mirrored = transformed(&chart, Transform::MirrorLeftRight);
    let mirrored_lines = mirrored.lines.as_ref().expect("still a line chart");
    let flipped = transformed(&chart, Transform::MirrorUpDown);
    let flipped_lines = flipped.lines.as_ref().expect("still a line chart");
    let mut notes = 0;
    for ((line, mirrored), flipped) in lines.lines.iter().zip(&mirrored_lines.lines).zip(&flipped_lines.lines) {
        for ((note, mirrored), flipped) in line.notes.iter().zip(&mirrored.notes).zip(&flipped.notes) {
            notes += 1;
            assert!((note.position_x + mirrored.position_x).abs() < 1e-12);
            assert_eq!(note.side, mirrored.side);
            assert!((note.position_x - flipped.position_x).abs() < 1e-12);
            assert_ne!(note.side, flipped.side);
            assert!(matches!(flipped.side, LineSide::Above | LineSide::Below));
        }
        for (layer, mirrored) in line.layers.iter().zip(&mirrored.layers) {
            assert_eq!(layer.move_y, mirrored.move_y);
            assert_eq!(layer.alpha, mirrored.alpha);
            assert_eq!(layer.move_x.len(), mirrored.move_x.len());
        }
        assert_eq!(line.extended, mirrored.extended);
    }
    assert!(notes > 0, "the sample has notes");
    let back = transformed(&mirrored, Transform::MirrorLeftRight);
    assert_eq!(back, chart);
    let both = transformed(&mirrored, Transform::MirrorUpDown);
    assert_eq!(both, transformed(&chart, Transform::Rotate { steps: 4 }));
    assert_eq!(transformed(&chart, Transform::Rotate { steps: -8 }), chart);
}

#[test]
fn line_charts_refuse_turns_other_than_half_circles() {
    let mut chart = line_chart();
    let before = chart.clone();
    assert_eq!(
        apply(&mut chart, Transform::Rotate { steps: 2 }),
        Err(TransformError::LineRotation { steps: 2 })
    );
    assert_eq!(chart, before);
    assert_eq!(
        TransformError::LineRotation { steps: 2 }.to_string(),
        "a line chart can only turn by half a circle, not by 2 eighths"
    );
}

#[test]
fn raw_ring_notes_stay_where_they_were() {
    let mut document = Simai
        .import(b"&first=0\n&inote_5=(120){4}1,?unknown?,E\n")
        .expect("the chart reads")
        .document;
    let chart = &mut document.charts[0];
    let raw = chart
        .ring
        .as_ref()
        .expect("a ring chart")
        .notes
        .iter()
        .filter(|note| matches!(note.kind, RingNoteKind::Raw { .. }))
        .count();
    assert!(raw > 0, "the chart keeps a raw note");
    let applied = apply(chart, Transform::MirrorLeftRight).expect("the transform applies");
    assert_eq!(applied.raw_notes, raw);
}

fn ring_kinds(chart: &Chart) -> Vec<RingNoteKind> {
    let ring = chart.ring.as_ref().expect("a ring chart");
    ring.notes.iter().map(|note| note.kind.clone()).collect()
}

#[test]
fn all_break_and_all_ex_flag_every_note_but_mines() {
    let mut document = Simai
        .import(b"&first=0\n&inote_5=(120){4}1,2h[4:1],3-7[8:1],A4,C1h[4:1],5m,E\n")
        .expect("the chart reads")
        .document;
    let chart = &mut document.charts[0];
    let before = ring_kinds(chart);
    let applied = super::change_notes(chart, super::NoteChange::AllBreak).expect("changes");
    assert_eq!(applied, super::Applied::default());
    super::change_notes(chart, super::NoteChange::AllEx).expect("changes");
    assert_eq!(ring_kinds(chart).len(), before.len());
    let ring = chart.ring.as_ref().expect("a ring chart");
    for note in &ring.notes {
        let flagged = !note.modifiers.is_mine;
        assert_eq!(note.modifiers.is_break, flagged, "note {}", note.id);
        assert_eq!(note.modifiers.is_ex, flagged, "note {}", note.id);
        if let RingNoteKind::Slide { tracks, .. } = &note.kind {
            assert!(
                tracks
                    .iter()
                    .all(|track| track.modifiers.is_break && !track.modifiers.is_ex)
            );
        }
    }
    let lines = line_chart();
    let mut changed = lines.clone();
    super::change_notes(&mut changed, super::NoteChange::AllBreak).expect("changes");
    assert_eq!(changed, lines, "line notes have no breaks");
}

#[test]
fn exhausted_ids_leave_the_whole_note_change_untouched() {
    let mut document = Simai
        .import(b"&inote_5=(120){4}1,2-6[8:1],3-7[8:1],E")
        .expect("simai")
        .document;
    let chart = &mut document.charts[0];
    chart.ring.as_mut().expect("ring").notes[0].id.0 = u64::MAX - 1;
    let before = chart.clone();
    assert!(matches!(
        super::change_notes(chart, super::NoteChange::AllTouch),
        Err(super::TransformError::IdsExhausted(_))
    ));
    assert_eq!(chart, &before);
    super::change_notes(chart, super::NoteChange::NoSlideHeads).expect("no new IDs");
    chart.ring.as_mut().expect("ring").notes[0].id.0 = u64::MAX;
    let applied = super::change_notes(chart, super::NoteChange::AllTouch).expect("hidden heads");
    assert!(applied.added.is_empty());
}

#[test]
fn all_touch_puts_every_button_note_on_its_a_area() {
    let mut document = Simai
        .import(b"&first=0\n&inote_5=(120){4}1b,2h[4:1],3-7[8:1],4?-8[8:1],D2,5m,E\n")
        .expect("the chart reads")
        .document;
    let chart = &mut document.charts[0];
    let last = chart.max_object_id();
    let applied = super::change_notes(chart, super::NoteChange::AllTouch).expect("changes");
    assert_eq!(applied.added.len(), 1, "one slide had a head");
    assert!(applied.added.iter().all(|id| Some(*id) > last));
    let ring = chart.ring.as_ref().expect("a ring chart");
    let area = |name: &str| name.parse::<TouchArea>().expect("an area");
    assert!(matches!(&ring.notes[0].kind, RingNoteKind::Touch { area: a, .. } if *a == area("A1")));
    assert!(ring.notes[0].modifiers.is_break, "the touch keeps the break");
    assert!(matches!(&ring.notes[1].kind, RingNoteKind::TouchHold { area: a, .. } if *a == area("A2")));
    assert!(matches!(
        &ring.notes[2].kind,
        RingNoteKind::Slide {
            head: urg_urc::ring::SlideHead::Hidden { fade_in: true },
            ..
        }
    ));
    assert_eq!(ring.notes[3].id, applied.added[0]);
    assert_eq!(ring.notes[3].beat, ring.notes[2].beat);
    assert!(matches!(&ring.notes[3].kind, RingNoteKind::Touch { area: a, .. } if *a == area("A3")));
    assert!(
        matches!(
            &ring.notes[4].kind,
            RingNoteKind::Slide {
                head: urg_urc::ring::SlideHead::Hidden { .. },
                ..
            }
        ),
        "a hidden head stays hidden"
    );
    assert!(matches!(&ring.notes[5].kind, RingNoteKind::Touch { area: a, .. } if *a == area("D2")));
    assert!(
        matches!(&ring.notes[6].kind, RingNoteKind::Tap { .. }),
        "mines are not hit"
    );
    assert!(urg_urc::validate::validate(&document).is_empty());
    let written = Simai
        .export(&document, &urg_urc::ExportOptions::default())
        .expect("the chart writes");
    let read = Simai.import(&written.bytes).expect("the chart reads back").document;
    assert_eq!(ring_kinds(&read.charts[0]).len(), 7);
}

#[test]
fn no_slide_heads_hides_every_slide_head() {
    let mut document = Simai
        .import(b"&first=0\n&inote_5=(120){4}1,3-7[8:1],4@-8[8:1],5m-1[8:1],E\n")
        .expect("the chart reads")
        .document;
    let chart = &mut document.charts[0];
    let applied = super::change_notes(chart, super::NoteChange::NoSlideHeads).expect("changes");
    assert_eq!(applied, super::Applied::default());
    let heads: Vec<_> = chart
        .ring
        .as_ref()
        .expect("a ring chart")
        .notes
        .iter()
        .filter_map(|note| match &note.kind {
            RingNoteKind::Slide { head, .. } => Some(*head),
            _ => None,
        })
        .collect();
    use urg_urc::ring::SlideHead;
    assert_eq!(
        heads,
        [
            SlideHead::Hidden { fade_in: true },
            SlideHead::Hidden { fade_in: true },
            SlideHead::Star
        ],
        "the mine slide keeps its head"
    );
    assert!(urg_urc::validate::validate(&document).is_empty());
}

#[test]
fn touch_to_tap_moves_touches_onto_free_keys() {
    let mut document = Simai
        .import(b"&first=0\n&inote_5=(120){4}1/A1,B2b,Ch[4:1],D4/E4,3-7[8:1]/A3,E5h[4:1],E\n")
        .expect("the chart reads")
        .document;
    let chart = &mut document.charts[0];
    let ids: Vec<_> = chart
        .ring
        .as_ref()
        .expect("a ring chart")
        .notes
        .iter()
        .map(|note| note.id)
        .collect();
    let applied = super::change_notes(chart, super::NoteChange::TouchToTap).expect("changes");
    let ring = chart.ring.as_ref().expect("a ring chart");
    // A1, E4 and A3 land on keys that a tap, a turned touch and a slide head take.
    assert_eq!(applied.removed, [ids[1], ids[5], ids[7]]);
    assert_eq!(applied.skipped, 1, "the C touch hold has no key");
    let kinds = ring_kinds(chart);
    assert_eq!(kinds.len(), 6);
    let key = |number| Key::new(number).expect("a key");
    assert!(matches!(&ring.notes[1].kind, RingNoteKind::Tap { key: k, .. } if *k == key(2)));
    assert!(ring.notes[1].modifiers.is_break, "the tap keeps the break");
    assert!(matches!(&ring.notes[2].kind, RingNoteKind::TouchHold { .. }));
    assert!(matches!(&ring.notes[3].kind, RingNoteKind::Tap { key: k, .. } if *k == key(4)));
    assert!(matches!(&ring.notes[5].kind, RingNoteKind::Hold { key: k, .. } if *k == key(5)));
    assert!(urg_urc::validate::validate(&document).is_empty());
}

#[test]
fn random_picks_every_symmetry_but_the_chart_itself() {
    let ring = sample("simai/features/maidata.txt", &Simai);
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..2000 {
        let transforms = super::random(&ring.charts[0], seed);
        assert_eq!(
            transforms,
            super::random(&ring.charts[0], seed),
            "the same seed gives the same transforms"
        );
        assert!(!transforms.is_empty());
        let mut chart = ring.charts[0].clone();
        for transform in &transforms {
            apply(&mut chart, *transform).expect("ring charts take every transform");
        }
        seen.insert(format!("{transforms:?}"));
    }
    assert_eq!(seen.len(), 15);

    let lines = sample("rpe/features/chart.json", &Rpe);
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..200 {
        let transforms = super::random(&lines.charts[0], seed);
        let mut chart = lines.charts[0].clone();
        for transform in &transforms {
            apply(&mut chart, *transform).expect("line charts take the picked transforms");
        }
        seen.insert(format!("{transforms:?}"));
    }
    assert_eq!(seen.len(), 3);
}

fn key_numbers_at(chart: &Chart) -> Vec<(urg_core::Rational, u8)> {
    let ring = chart.ring.as_ref().expect("a ring chart");
    ring.notes
        .iter()
        .filter_map(|note| match &note.kind {
            RingNoteKind::Tap { key, .. } | RingNoteKind::Hold { key, .. } | RingNoteKind::Slide { key, .. } => {
                Some((note.beat, key.number()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn shuffle_moves_notes_on_their_own_without_sharing_a_key() {
    let original = ring_chart();
    let mut moved_any = false;
    for seed in 0..50 {
        let mut chart = original.clone();
        let applied = super::shuffle(&mut chart, seed);
        let mut again = original.clone();
        super::shuffle(&mut again, seed);
        assert_eq!(chart, again, "the same seed gives the same chart");
        assert_eq!(applied.skipped, 0);
        let keys = key_numbers_at(&chart);
        let distinct: std::collections::BTreeSet<_> = keys.iter().collect();
        assert_eq!(
            distinct.len(),
            keys.len(),
            "two notes share a key at one beat with seed {seed}"
        );
        moved_any |= keys != key_numbers_at(&original);
        let document = Document {
            charts: vec![chart],
            ..sample("simai/features/maidata.txt", &Simai)
        };
        assert!(urg_urc::validate::validate(&document).is_empty());
    }
    assert!(moved_any);
}

#[test]
fn shuffle_keeps_slide_shapes_valid() {
    for seed in 0..20 {
        let mut document = Simai.import(SHAPES).expect("the chart reads").document;
        super::shuffle(&mut document.charts[0], seed);
        assert!(urg_urc::validate::validate(&document).is_empty(), "seed {seed}");
    }
}

#[test]
fn shuffle_leaves_a_note_where_it_is_when_every_key_is_held() {
    let source = b"&inote_5=(120){4}1h[1:1]/2h[1:1]/3h[1:1]/4h[1:1]/5h[1:1]/6h[1:1]/7h[1:1]/8h[1:1],3,E\n";
    let mut document = Simai.import(source).expect("the chart reads").document;
    let applied = super::shuffle(&mut document.charts[0], 3);
    assert_eq!(applied.skipped, 1);
    let ring = document.charts[0].ring.as_ref().expect("a ring chart");
    let holds: std::collections::BTreeSet<u8> = ring
        .notes
        .iter()
        .filter_map(|note| match &note.kind {
            RingNoteKind::Hold { key, .. } => Some(key.number()),
            _ => None,
        })
        .collect();
    assert_eq!(holds.len(), 8);
    assert!(
        ring.notes
            .iter()
            .any(|note| matches!(&note.kind, RingNoteKind::Tap { key: k, .. } if *k == key(3)))
    );
}

#[test]
fn shuffle_symmetries_are_the_mirrors_and_rotations() {
    for steps in 0..8 {
        let mut plain = ring_chart();
        let mut turned = plain.clone();
        apply(&mut turned, Transform::MirrorLeftRight).unwrap();
        apply(&mut turned, Transform::Rotate { steps }).unwrap();
        let map = super::symmetry(8 + u64::try_from(steps).unwrap());
        super::apply_ring(plain.ring.as_mut().unwrap(), map);
        assert_eq!(plain, turned);
    }
}

#[test]
fn shuffle_leaves_line_charts_as_they_are() {
    let mut chart = sample("rpe/features/chart.json", &Rpe).charts.remove(0);
    let before = chart.clone();
    assert_eq!(super::shuffle(&mut chart, 1), super::Applied::default());
    assert_eq!(chart, before);
}

#[test]
fn random_types_change_kinds_but_not_times_or_places() {
    let mut original = ring_chart();
    // Mines keep their modifiers: a break or EX mine means something else.
    original.ring.as_mut().unwrap().notes[0].modifiers.is_mine = true;
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..20 {
        let mut chart = original.clone();
        super::random_types(&mut chart, seed);
        let (before, after) = (original.ring.as_ref().unwrap(), chart.ring.as_ref().unwrap());
        for (old, new) in before.notes.iter().zip(&after.notes) {
            assert_eq!((old.id, old.beat, &old.kind), (new.id, new.beat, &new.kind));
            assert_eq!(old.modifiers.is_mine, new.modifiers.is_mine);
            if new.modifiers.is_mine {
                assert_eq!(old.modifiers, new.modifiers, "seed {seed}");
            } else {
                seen.insert((new.modifiers.is_break, new.modifiers.is_ex));
            }
        }
        let document = Document {
            charts: vec![chart],
            ..sample("simai/features/maidata.txt", &Simai)
        };
        assert!(urg_urc::validate::validate(&document).is_empty(), "seed {seed}");
    }
    assert_eq!(seen.len(), 4, "every mix of break and EX comes up");
}

#[test]
fn random_types_keep_line_holds_and_fake_notes() {
    use urg_urc::line::LineNoteKind;
    let original = sample("rpe/features/chart.json", &Rpe).charts.remove(0);
    let mut chart = original.clone();
    super::random_types(&mut chart, 11);
    let notes = |chart: &Chart| -> Vec<_> {
        chart
            .lines
            .as_ref()
            .unwrap()
            .lines
            .iter()
            .flat_map(|line| line.notes.clone())
            .collect()
    };
    let mut changed = false;
    for (old, new) in notes(&original).iter().zip(notes(&chart)) {
        assert_eq!((old.id, old.beat, old.position_x), (new.id, new.beat, new.position_x));
        if old.kind == LineNoteKind::Hold || old.is_fake {
            assert_eq!(old.kind, new.kind);
        } else {
            assert_ne!(new.kind, LineNoteKind::Hold);
            changed |= old.kind != new.kind;
        }
    }
    assert!(changed);
}

/// The keys of the tap, hold and slide notes in beat order.
fn ordered_keys(chart: &Chart) -> Vec<u8> {
    let mut keys = key_numbers_at(chart);
    keys.sort_by_key(|&(beat, _)| beat);
    keys.into_iter().map(|(_, key)| key).collect()
}

/// The symmetries that send the keys `from` to the keys `to`.
fn symmetries_between(from: &[u8], to: &[u8]) -> Vec<u64> {
    (0..16)
        .filter(|&index| {
            let map = super::symmetry(index);
            from.iter()
                .zip(to)
                .all(|(&from, &to)| map.key(key(from)).number() == to)
        })
        .collect()
}

#[test]
fn phrase_shuffle_turns_each_phrase_as_a_whole() {
    // Three phrases a second apart: a run, a chord and a hold with a tap during it, and another run.
    let source = b"&inote_5=(120){8}1,2,3,4,{1},,{8}5/7,6h[4:1],8,{1},,{8}7,8,1,2,E\n";
    let original = Simai.import(source).expect("the chart reads").document;
    let before = ordered_keys(&original.charts[0]);
    let phrases = [0..4, 4..8, 8..12];
    let mut turned = std::collections::BTreeSet::new();
    for seed in 0..40 {
        let mut document = original.clone();
        let applied = super::phrase_shuffle(&mut document.charts[0], seed, super::DEFAULT_PHRASE_GAP);
        assert_eq!(applied, super::Applied::default());
        let mut again = original.clone();
        super::phrase_shuffle(&mut again.charts[0], seed, super::DEFAULT_PHRASE_GAP);
        assert_eq!(document, again, "the same seed gives the same chart");
        assert!(urg_urc::validate::validate(&document).is_empty(), "seed {seed}");
        let after = ordered_keys(&document.charts[0]);
        for phrase in phrases.clone() {
            let maps = symmetries_between(&before[phrase.clone()], &after[phrase.clone()]);
            assert!(!maps.is_empty(), "seed {seed} breaks the phrase {phrase:?}");
            turned.insert((phrase.start, maps[0]));
        }
    }
    // The phrases are turned many ways, not all the same.
    assert!(turned.len() > 12);
}

#[test]
fn phrase_shuffle_keeps_a_phrase_going_while_a_hold_lasts() {
    // The tap comes a second after the hold starts but while it is held, and the last tap a second after it ends.
    let source = b"&inote_5=(60){4}1h[2:1],{4}2,,{1},3,E\n";
    let original = Simai.import(source).expect("the chart reads").document;
    let before = ordered_keys(&original.charts[0]);
    let mut apart = false;
    for seed in 0..40 {
        let mut document = original.clone();
        super::phrase_shuffle(&mut document.charts[0], seed, super::DEFAULT_PHRASE_GAP);
        let after = ordered_keys(&document.charts[0]);
        assert!(!symmetries_between(&before[..2], &after[..2]).is_empty(), "seed {seed}");
        apart |= symmetries_between(&before, &after).is_empty();
    }
    assert!(apart, "the last tap is turned on its own");
}

#[test]
fn phrase_shuffle_never_splits_a_chord() {
    let source = b"&inote_5=(120){4}1/5,2/6,3/7,E\n";
    let original = Simai.import(source).expect("the chart reads").document;
    let before = ordered_keys(&original.charts[0]);
    for seed in 0..20 {
        let mut document = original.clone();
        super::phrase_shuffle(&mut document.charts[0], seed, urg_core::Rational::ZERO);
        let after = ordered_keys(&document.charts[0]);
        for chord in before.chunks(2).zip(after.chunks(2)) {
            assert!(!symmetries_between(chord.0, chord.1).is_empty(), "seed {seed}");
        }
    }
}

#[test]
fn phrase_shuffle_mirrors_each_phrase_of_every_line_together() {
    let mut chart = line_chart();
    let lines = &mut chart.lines.as_mut().expect("a line chart").lines;
    assert!(lines.len() >= 2, "the sample has two lines");
    let template = lines
        .iter()
        .flat_map(|line| &line.notes)
        .next()
        .expect("a note")
        .clone();
    let note = |beat: i64, end: i64, x: f64, kind: LineNoteKind, is_fake: bool| LineNote {
        kind,
        beat: urg_core::Rational::from(beat),
        end_beat: urg_core::Rational::from(end),
        position_x: x,
        is_fake,
        ..template.clone()
    };
    // The first phrase: a tap on each line, then a hold on the first line with a tap on the second during it. The
    // second phrase comes after a long rest. The fake note is decoration.
    lines[0].notes = vec![
        note(0, 0, 100.0, LineNoteKind::Tap, false),
        note(1, 6, 200.0, LineNoteKind::Hold, false),
        note(0, 0, 300.0, LineNoteKind::Tap, true),
        note(40, 40, 150.0, LineNoteKind::Flick, false),
    ];
    lines[1].notes = vec![
        note(0, 0, -50.0, LineNoteKind::Tap, false),
        note(5, 5, 30.0, LineNoteKind::Drag, false),
        note(40, 40, -120.0, LineNoteKind::Tap, false),
    ];
    let phrases: [&[(usize, usize)]; 2] = [&[(0, 0), (0, 1), (1, 0), (1, 1)], &[(0, 3), (1, 2)]];
    let x = |chart: &Chart, (line, index): (usize, usize)| {
        chart.lines.as_ref().expect("lines").lines[line].notes[index].position_x
    };
    let mut outcomes = HashSet::new();
    for seed in 0..32 {
        let mut shuffled = chart.clone();
        let applied = super::phrase_shuffle(&mut shuffled, seed, super::DEFAULT_PHRASE_GAP);
        assert_eq!(applied, super::Applied::default());
        assert_eq!(x(&shuffled, (0, 2)), 300.0, "the fake note stays");
        let mut mirrored = Vec::new();
        for phrase in phrases {
            let flips: Vec<bool> = phrase.iter().map(|&at| x(&shuffled, at) == -x(&chart, at)).collect();
            assert!(phrase.iter().all(|&at| x(&shuffled, at).abs() == x(&chart, at).abs()));
            assert!(
                flips.iter().all(|&flip| flip == flips[0]),
                "seed {seed} splits a phrase"
            );
            mirrored.push(flips[0]);
        }
        outcomes.insert(mirrored);
    }
    // Each phrase is mirrored for some seeds and not for others, on its own.
    assert_eq!(outcomes.len(), 4);
}

#[test]
fn sway_lines_adds_one_shared_gliding_layer_to_every_top_line() {
    let mut original = line_chart();
    // A line judged apart from how it is drawn sways in both.
    let top = original
        .lines
        .as_mut()
        .unwrap()
        .lines
        .iter_mut()
        .find(|line| line.parent.is_none());
    let top = top.expect("a top line");
    top.judge_layers = Some(top.layers.clone());
    let mut chart = original.clone();
    let applied = super::sway_lines(&mut chart, 11);
    assert_eq!(applied, super::Applied::default());
    let mut again = original.clone();
    super::sway_lines(&mut again, 11);
    assert_eq!(chart, again, "the same seed sways the same way");
    let before = original.lines.as_ref().expect("lines");
    let after = chart.lines.as_ref().expect("lines");
    let last = before
        .lines
        .iter()
        .flat_map(|line| &line.notes)
        .map(|note| note.end_beat.max(note.beat))
        .max();
    let mut sways = Vec::new();
    let mut judged_apart = 0;
    for (old, new) in before.lines.iter().zip(&after.lines) {
        assert_eq!(old.notes, new.notes);
        if old.parent.is_some() {
            assert_eq!(old.layers, new.layers, "a child line follows its parent");
            continue;
        }
        assert_eq!(new.layers[..old.layers.len()], old.layers[..]);
        assert_eq!(new.layers.len(), old.layers.len() + 1);
        let sway = new.layers.last().expect("the sway");
        if let Some(judge) = &new.judge_layers {
            assert_eq!(judge.last(), Some(sway));
            judged_apart += 1;
        }
        for (events, reach) in [
            (&sway.move_x, before.canvas_width * super::SWAY_SHARE),
            (&sway.move_y, before.canvas_height * super::SWAY_SHARE),
            (&sway.rotate, super::SWAY_DEGREES),
        ] {
            assert_eq!(events[0].start, urg_core::Rational::ZERO);
            assert_eq!(events[0].from, EventValue::Number(0.0));
            assert_eq!(events.last().expect("an event").to, EventValue::Number(0.0));
            assert!(
                Some(events.last().expect("an event").end) > last,
                "the sway outlasts the notes"
            );
            for pair in events.windows(2) {
                assert_eq!((pair[0].end, &pair[0].to), (pair[1].start, &pair[1].from));
            }
            assert!(
                events
                    .iter()
                    .all(|event| matches!(event.to, EventValue::Number(value) if value.abs() <= reach))
            );
        }
        sways.push(sway.clone());
    }
    assert!(!sways.is_empty());
    assert_eq!(judged_apart, 1);
    assert!(
        sways.windows(2).all(|pair| pair[0] == pair[1]),
        "every line sways together"
    );
    let mut other = original.clone();
    super::sway_lines(&mut other, 12);
    assert_ne!(other, chart, "another seed sways another way");
    let mut ring = ring_chart();
    let unchanged = ring.clone();
    super::sway_lines(&mut ring, 11);
    assert_eq!(ring, unchanged);
}

#[test]
fn dynamic_speed_multiplies_the_written_speed_bar_by_bar() {
    use urg_urc::ring::{SpeedChange, SpeedTarget};
    let source = b"&inote_5=(120){4}1,2,<HS*2>3,4,5,6,7,8,1,2,E\n";
    let original = Simai.import(source).expect("the chart reads").document.charts.remove(0);
    let multiplier_at = |changes: &[SpeedChange], beat: urg_core::Rational| {
        changes
            .iter()
            .filter(|change| change.target == SpeedTarget::Notes && change.beat <= beat)
            .max_by_key(|change| change.beat)
            .map_or(urg_core::Rational::ONE, |change| change.multiplier)
    };
    let written = original.ring.as_ref().expect("a ring").speed_changes.clone();
    let mut factors = HashSet::new();
    for seed in 0..8 {
        let mut chart = original.clone();
        assert_eq!(super::dynamic_speed(&mut chart, seed), super::Applied::default());
        let mut again = original.clone();
        super::dynamic_speed(&mut again, seed);
        assert_eq!(chart, again);
        let changes = &chart.ring.as_ref().expect("a ring").speed_changes;
        assert!(changes.windows(2).all(|pair| pair[0].beat <= pair[1].beat));
        for beat in 0..12 {
            let beat = urg_core::Rational::from(beat);
            let factor = multiplier_at(changes, beat).to_f64() / multiplier_at(&written, beat).to_f64();
            if beat >= urg_core::Rational::from(12) {
                assert_eq!(factor, 1.0);
            }
            assert!((0.7..=1.45).contains(&factor), "seed {seed} beat {beat}: {factor}");
            factors.insert(factor.to_bits());
        }
        // After the last bar the written speed comes back.
        assert_eq!(
            multiplier_at(changes, urg_core::Rational::from(20)),
            urg_core::Rational::from(2)
        );
    }
    assert!(factors.len() > 3, "the speeds vary");
}

#[test]
fn dynamic_speed_adds_the_difference_to_each_line_with_notes() {
    use urg_urc::animation::Track;
    let original = line_chart();
    let mut chart = original.clone();
    super::dynamic_speed(&mut chart, 5);
    let sum = |line: &urg_urc::line::JudgeLine, beat: urg_core::Rational| -> f64 {
        line.layers
            .iter()
            .map(|layer| Track::new(&layer.speed).value(beat, false).unwrap_or(0.0))
            .sum()
    };
    let before = &original.lines.as_ref().expect("lines").lines;
    let after = &chart.lines.as_ref().expect("lines").lines;
    let mut changed = 0;
    for (old, new) in before.iter().zip(after) {
        assert_eq!(old.notes, new.notes);
        if new.layers.len() == old.layers.len() {
            assert_eq!(old, new);
            continue;
        }
        changed += 1;
        let added = new.layers.last().expect("the added layer");
        assert!(added.move_x.is_empty() && added.rotate.is_empty());
        for event in &added.speed {
            let middle = event
                .start
                .checked_add(event.end)
                .unwrap()
                .checked_div(urg_core::Rational::from(2))
                .unwrap();
            let ratio = sum(new, middle) / sum(old, middle);
            assert!((0.7..=1.45).contains(&ratio), "{ratio}");
        }
        let after_last = added.speed.last().expect("an event").end;
        assert!((sum(new, after_last) - sum(old, after_last)).abs() < 1e-9);
    }
    assert!(changed > 0);
}

#[test]
fn simplify_keeps_one_straight_path_per_slide() {
    let mut document = Simai
        .import(b"&first=0\n&inote_5=(120){4}1-5[4:1]*-3[4:1]*>7[4:1],2w6[4:1],4,E\n")
        .expect("the chart reads")
        .document;
    let chart = &mut document.charts[0];
    let applied = super::change_notes(chart, super::NoteChange::Simplify).expect("changes");
    assert_eq!(applied.tracks_removed, 2);
    let slides: Vec<Vec<SlideShape>> = chart
        .ring
        .as_ref()
        .expect("a ring chart")
        .notes
        .iter()
        .filter_map(|note| match &note.kind {
            RingNoteKind::Slide { tracks, .. } => Some(
                tracks
                    .iter()
                    .flat_map(|track| track.segments.iter().map(|segment| segment.shape.clone()))
                    .collect(),
            ),
            _ => None,
        })
        .collect();
    assert_eq!(slides, [vec![SlideShape::Straight], vec![SlideShape::Straight]]);
    assert!(urg_urc::validate::validate(&document).is_empty());
}

#[test]
fn every_change_counts_the_notes_it_cannot_read_and_leaves_them() {
    // The last note is not Simai the reader understands, so it is kept as written.
    let chart = || {
        Simai
            .import(b"&first=0\n&inote_5=(120){4}1,2-6[4:1],B1,9z9,E\n")
            .expect("the chart reads")
            .document
            .charts
            .remove(0)
    };
    let raw = |chart: &Chart| {
        chart
            .ring
            .as_ref()
            .expect("a ring")
            .notes
            .iter()
            .find(|note| matches!(note.kind, RingNoteKind::Raw { .. }))
            .cloned()
            .expect("the raw note stays")
    };
    let before = raw(&chart());
    let changes: [fn(&mut Chart) -> super::Applied; 6] = [
        |chart| super::shuffle(chart, 7),
        |chart| super::phrase_shuffle(chart, 7, urg_core::Rational::ONE),
        |chart| super::random_types(chart, 7),
        |chart| super::change_notes(chart, super::NoteChange::AllBreak).expect("changes"),
        |chart| super::change_notes(chart, super::NoteChange::TouchToTap).expect("changes"),
        |chart| apply(chart, Transform::Rotate { steps: 2 }).expect("turns"),
    ];
    for (index, change) in changes.into_iter().enumerate() {
        let mut changed = chart();
        assert_eq!(change(&mut changed).raw_notes, 1, "change {index}");
        assert_eq!(raw(&changed), before, "change {index}");
    }
}

/// Random chords of taps and holds on a quarter grid at 120 BPM, each hold lasting its number of quarters. An empty
/// chord is a rest of half a second.
fn chords() -> impl proptest::strategy::Strategy<Value = Vec<std::collections::BTreeMap<u8, Option<u8>>>> {
    proptest::collection::vec(
        proptest::collection::btree_map(1u8..9, proptest::option::of(1u8..5), 0..4),
        1..12,
    )
}

/// The Simai text of [`chords`].
fn chords_text(chords: &[std::collections::BTreeMap<u8, Option<u8>>]) -> String {
    let notes: Vec<String> = chords
        .iter()
        .map(|chord| {
            let parts: Vec<String> = chord
                .iter()
                .map(|(key, hold)| hold.map_or(key.to_string(), |quarters| format!("{key}h[4:{quarters}]")))
                .collect();
            parts.join("/")
        })
        .collect();
    format!("&inote_5=(120){{4}}{},E\n", notes.join(","))
}

proptest::proptest! {
    /// However the taps and holds of a ring chart fall, S-Random keeps every note at its beat and, unless it has to
    /// leave a note where it is, never puts two notes on one key at a beat or a note on a key that a hold keeps down.
    #[test]
    fn shuffle_never_lands_a_note_on_a_taken_key(slots in chords(), seed in proptest::prelude::any::<u64>()) {
        let source = chords_text(&slots);
        let mut document = Simai.import(source.as_bytes()).expect("the chart reads").document;
        let chart = &mut document.charts[0];
        let beats = |chart: &Chart| -> Vec<_> {
            let mut beats: Vec<_> = chart.ring.as_ref().expect("a ring").notes.iter().map(|note| note.beat).collect();
            beats.sort();
            beats
        };
        let before = beats(chart);
        let applied = super::shuffle(chart, seed);
        proptest::prop_assert_eq!(beats(chart), before);
        if applied.skipped > 0 {
            return Ok(());
        }
        let tempo = chart.timing.tempo.clone();
        let ring = chart.ring.as_ref().expect("a ring");
        let pressed: Vec<(urg_core::Rational, u8, urg_core::Rational)> = ring
            .notes
            .iter()
            .filter_map(|note| match &note.kind {
                RingNoteKind::Tap { key, .. } => Some((note.beat, key.number(), note.beat)),
                RingNoteKind::Hold { key, duration } => {
                    Some((note.beat, key.number(), duration.end_beat(note.beat, &tempo).expect("an end")))
                }
                _ => None,
            })
            .collect();
        for (index, &(beat, key, _)) in pressed.iter().enumerate() {
            for (other, &(from, held, to)) in pressed.iter().enumerate() {
                proptest::prop_assert!(
                    index == other || held != key || beat < from || beat > to,
                    "{source}: a note at {beat} on key {key} meets another from {from} to {to}",
                );
            }
        }
    }
}

proptest::proptest! {
    /// Notes hit together, or while another is still held, are in one phrase, so a phrase shuffle turns them the
    /// same way and keeps their shape.
    #[test]
    fn phrase_shuffle_turns_notes_that_overlap_together(
        slots in chords(),
        seed in proptest::prelude::any::<u64>(),
        is_tight in proptest::prelude::any::<bool>(),
    ) {
        let source = chords_text(&slots);
        let original = Simai.import(source.as_bytes()).expect("the chart reads").document;
        let mut document = original.clone();
        let gap = if is_tight { urg_core::Rational::ZERO } else { super::DEFAULT_PHRASE_GAP };
        super::phrase_shuffle(&mut document.charts[0], seed, gap);
        let tempo = &original.charts[0].timing.tempo;
        let spans: Vec<(urg_core::Rational, urg_core::Rational, u8, u8)> = original.charts[0]
            .ring
            .as_ref()
            .expect("a ring")
            .notes
            .iter()
            .zip(&document.charts[0].ring.as_ref().expect("a ring").notes)
            .filter_map(|(before, after)| match (&before.kind, &after.kind) {
                (RingNoteKind::Tap { key: from, .. }, RingNoteKind::Tap { key: to, .. }) => {
                    Some((before.beat, before.beat, from.number(), to.number()))
                }
                (RingNoteKind::Hold { key: from, duration }, RingNoteKind::Hold { key: to, .. }) => {
                    let end = duration.end_beat(before.beat, tempo).expect("an end");
                    Some((before.beat, end, from.number(), to.number()))
                }
                _ => None,
            })
            .collect();
        for &(start, end, from, to) in &spans {
            for &(other, _, other_from, other_to) in &spans {
                if start <= other && other <= end {
                    proptest::prop_assert!(
                        !symmetries_between(&[from, other_from], &[to, other_to]).is_empty(),
                        "{source}: the notes at {start} and {other} are turned apart",
                    );
                }
            }
        }
    }
}

#[test]
fn sways_and_speed_changes_stop_at_a_bar_limit_for_a_note_at_an_absurd_beat() {
    let far = urg_core::Rational::from(1_000_000_000_000_i64);
    let mut lines = line_chart();
    let note = lines
        .lines
        .as_mut()
        .and_then(|playfield| playfield.lines[0].notes.first_mut());
    let note = note.expect("the sample has a line note");
    (note.beat, note.end_beat) = (far, far);
    super::sway_lines(&mut lines, 5);
    let line = &lines.lines.as_ref().expect("a line chart").lines[0];
    assert_eq!(line.layers.last().expect("the sway").move_x.len(), super::MAX_BARS);
    let mut ring = ring_chart();
    ring.ring.as_mut().expect("a ring chart").notes[0].beat = far;
    super::dynamic_speed(&mut ring, 5);
    let changes = &ring.ring.as_ref().expect("a ring chart").speed_changes;
    assert!(!changes.is_empty() && changes.len() <= super::MAX_BARS + 1);
}
