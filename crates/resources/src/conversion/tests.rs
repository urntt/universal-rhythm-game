use super::*;

fn parts(list: &[Part]) -> BTreeSet<Part> {
    list.iter().copied().collect()
}

#[test]
fn matching_parts_convert_and_missing_ones_use_the_default() {
    let source = parts(&[Part::Tap, Part::Hold, Part::Drag, Part::HitEffect, Part::TapSound]);
    let report = convert(&source, Playfield::Ring, &BTreeMap::new());
    assert_eq!(
        report.converted,
        parts(&[Part::Tap, Part::Hold, Part::HitEffect, Part::TapSound])
    );
    assert_eq!(report.filled[&Part::Slide], Fill::Default);
    assert_eq!(report.filled[&Part::Touch], Fill::Default);
    assert_eq!(report.unused, parts(&[Part::Drag]));
    assert!(report.problems.is_empty());
    assert!(!report.is_complete());
}

#[test]
fn choices_take_other_parts_or_leave_a_gap() {
    let source = parts(&[Part::Tap, Part::Hold, Part::Drag, Part::TapSound]);
    let choices = BTreeMap::from([
        (Part::Touch, Fill::From(Part::Drag)),
        (Part::Hold, Fill::Default),
        (Part::Ring, Fill::Leave),
    ]);
    let report = convert(&source, Playfield::Ring, &choices);
    assert_eq!(report.filled[&Part::Touch], Fill::From(Part::Drag));
    assert_eq!(report.filled[&Part::Hold], Fill::Default);
    assert_eq!(report.filled[&Part::Ring], Fill::Leave);
    assert!(!report.converted.contains(&Part::Hold));
    // The Hold image was chosen away, so it is left over; the Drag image is used for Touch.
    assert_eq!(report.unused, parts(&[Part::Hold]));
}

#[test]
fn unusable_choices_are_reported_and_set_aside() {
    let source = parts(&[Part::Tap, Part::TapSound]);
    let choices = BTreeMap::from([
        (Part::Drag, Fill::Default),
        (Part::Touch, Fill::From(Part::Flick)),
        (Part::Slide, Fill::From(Part::TapSound)),
        (Part::TapSound, Fill::From(Part::Tap)),
    ]);
    let report = convert(&source, Playfield::Ring, &choices);
    // Problems come in the order of the parts chosen for.
    assert_eq!(
        report.problems,
        [
            Problem::WrongKind {
                part: Part::Slide,
                from: Part::TapSound
            },
            Problem::NotInSource {
                part: Part::Touch,
                from: Part::Flick
            },
            Problem::NotNeeded { part: Part::Drag },
            Problem::WrongKind {
                part: Part::TapSound,
                from: Part::Tap
            },
        ]
    );
    assert_eq!(report.filled[&Part::Touch], Fill::Default);
    assert_eq!(report.filled[&Part::Slide], Fill::Default);
    assert!(report.converted.contains(&Part::TapSound));
}

#[test]
fn a_full_skin_for_its_own_playfield_is_complete() {
    let source: BTreeSet<Part> = Playfield::Falling.needs().iter().copied().collect();
    let report = convert(&source, Playfield::Falling, &BTreeMap::new());
    assert!(report.is_complete() && report.filled.is_empty() && report.unused.is_empty());
    let ring = convert(&source, Playfield::Ring, &BTreeMap::new());
    assert_eq!(
        ring.filled.keys().copied().collect::<Vec<_>>(),
        [
            Part::Slide,
            Part::SlidePath,
            Part::Touch,
            Part::Break,
            Part::Ring,
            Part::JudgementText
        ]
    );
    assert_eq!(
        ring.unused,
        [
            Part::Drag,
            Part::Flick,
            Part::JudgementLine,
            Part::DragSound,
            Part::FlickSound
        ]
        .into()
    );
}

#[test]
fn every_part_belongs_to_a_component() {
    assert_eq!(Part::SlidePath.component(), Component::Tracks);
    assert_eq!(Part::Simultaneous.component(), Component::SpecialNotes);
    assert_eq!(Part::FlickSound.component(), Component::HitSounds);
    assert!(Part::DragSound.is_sound() && !Part::HitEffect.is_sound());
}

#[test]
fn sheets_pack_frames_as_squarely_as_the_width_allows() {
    let sheet = Sheet::pack(16, (64, 64), 4096).unwrap();
    assert_eq!((sheet.columns, sheet.rows, sheet.size()), (4, 4, (256, 256)));
    let narrow = Sheet::pack(16, (64, 64), 128).unwrap();
    assert_eq!((narrow.columns, narrow.rows), (2, 8));
    let wide = Sheet::pack(5, (100, 50), 4096).unwrap();
    assert_eq!((wide.columns, wide.rows), (2, 3));
    assert_eq!(Sheet::pack(1, (10, 10), 10).unwrap().size(), (10, 10));
    assert_eq!(Sheet::pack(0, (10, 10), 100), None);
    assert_eq!(Sheet::pack(4, (200, 10), 100), None);
    assert_eq!(Sheet::pack(MAX_FRAMES + 1, (1, 1), 4096), None);
}

#[test]
fn huge_frames_pack_without_wrapping_around() {
    let wide = Sheet::pack(MAX_FRAMES, (u32::MAX / 2, 1), u32::MAX).unwrap();
    assert_eq!((wide.columns, wide.rows), (1, MAX_FRAMES));
    let tall = Sheet::pack(4, (1 << 20, 1 << 20), u32::MAX).unwrap();
    assert_eq!((tall.columns, tall.rows), (2, 2));
    assert_eq!(Sheet::pack(2, (1, u32::MAX), 1), None);
}

#[test]
fn sheets_cut_images_and_find_frames() {
    let sheet = Sheet::cut((500, 200), 5, 2).unwrap();
    assert_eq!(sheet.frame, (100, 100));
    assert_eq!(
        sheet.cell(6),
        Some(Cell {
            x: 100,
            y: 100,
            width: 100,
            height: 100
        })
    );
    assert_eq!(sheet.cell(10), None);
    assert_eq!(Sheet::cut((500, 200), 3, 2), None);
    assert_eq!(Sheet::cut((500, 200), 0, 2), None);
}

#[test]
fn choices_read_from_json() {
    let choices: BTreeMap<Part, Fill> =
        serde_json::from_str(r#"{"touch": {"kind": "from", "part": "tap"}, "ring": {"kind": "default"}}"#).unwrap();
    assert_eq!(choices[&Part::Touch], Fill::From(Part::Tap));
    assert_eq!(choices[&Part::Ring], Fill::Default);
}
