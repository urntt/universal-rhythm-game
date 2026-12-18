//! Several note removals or updates in a row on one chart are planned together in one pass over the chart (D340).
//! These tests check that such a step ends as the same edits one step at a time would end, fails with the error
//! the first failing edit would give, and undoes and reads back like any other step, also in a chart that has two
//! notes with one ID.

use proptest::prelude::*;
use urg_core::Rational;
use urg_editor::{Edit, Project};
use urg_urc::line::{ExtendedEvents, JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide};
use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield};
use urg_urc::{Chart, Document, Extensions, ObjectId};

/// The most notes a list gets. Edits name IDs up to one more, which no note has.
const MAX_NOTES: u64 = 8;

fn tap(id: u64, key: u8, beat: i64) -> RingNote {
    RingNote {
        id: ObjectId(id),
        beat: Rational::from(beat),
        kind: RingNoteKind::Tap {
            key: Key::new(key).expect("keys 1 to 8"),
            style: Default::default(),
        },
        modifiers: NoteModifiers::default(),
        extensions: Extensions::new(),
    }
}

fn line_note(id: u64, beat: i64, x: f64) -> LineNote {
    LineNote {
        tint: None,
        hit_effect_tint: None,
        id: ObjectId(id),
        kind: LineNoteKind::Tap,
        beat: Rational::from(beat),
        end_beat: Rational::from(beat),
        position_x: x,
        side: LineSide::default(),
        is_fake: false,
        speed: 1.0,
        size: 1.0,
        judge_area: 1.0,
        y_offset: 0.0,
        visible_time: 999.0,
        alpha: 255.0,
        hitsound: None,
        extensions: Extensions::new(),
    }
}

fn line(id: u64, notes: Vec<LineNote>) -> JudgeLine {
    JudgeLine {
        id: ObjectId(id),
        name: String::new(),
        texture: None,
        parent: None,
        rotate_with_parent: false,
        offset_axes: Default::default(),
        attach_ui: None,
        z_order: 0,
        is_cover: true,
        bpm_factor: 1.0,
        layers: Vec::new(),
        judge_layers: None,
        extended: ExtendedEvents::default(),
        controls: Default::default(),
        notes,
        extensions: Extensions::new(),
    }
}

/// The beats of the notes of one list.
fn beats() -> impl Strategy<Value = Vec<i64>> {
    proptest::collection::vec(0i64..8, 0..=MAX_NOTES as usize)
}

/// A chart whose ring notes are numbered from 1 in beat order, and whose line notes are numbered from 1 through
/// the first line and then the second. With `twice`, the last ring note and the last line note take the ID of the
/// first, as notes can in a chart made outside URG.
fn document(ring: Vec<i64>, first: Vec<i64>, second: Vec<i64>, twice: bool) -> Document {
    let mut chart = Chart::new("master", Rational::from(120));
    let mut ring = ring;
    ring.sort_unstable();
    let mut ring: Vec<RingNote> = ring.into_iter().zip(1..).map(|(beat, id)| tap(id, 1, beat)).collect();
    if twice && ring.len() > 1 {
        let last = ring.len() - 1;
        ring[last].id = ring[0].id;
    }
    chart.ring = Some(RingPlayfield {
        notes: ring,
        ..RingPlayfield::default()
    });
    let mut next = 1..;
    let mut lines: Vec<JudgeLine> = [first, second]
        .into_iter()
        .zip(100..)
        .map(|(mut beats, id)| {
            beats.sort_unstable();
            let notes = beats
                .into_iter()
                .zip(next.by_ref())
                .map(|(beat, id)| line_note(id, beat, 0.0));
            line(id, notes.collect())
        })
        .collect();
    let first_id = lines.iter().flat_map(|line| &line.notes).map(|note| note.id).next();
    if twice
        && let Some(first_id) = first_id
        && let Some(last) = lines.iter_mut().rev().find_map(|line| line.notes.last_mut())
    {
        last.id = first_id;
    }
    chart.lines = Some(LinePlayfield {
        lines,
        ..LinePlayfield::default()
    });
    let mut document = Document::new();
    document.charts.push(chart);
    document
}

/// One edit: 0 and 1 remove and update a ring note, 2 and 3 a line note.
fn edit((kind, id, beat, key): (u8, u64, i64, u8)) -> Edit {
    let chart = "master".to_owned();
    let id = ObjectId(id);
    match kind {
        0 => Edit::RemoveRingNote { chart, id },
        1 => Edit::UpdateRingNote {
            chart,
            note: tap(id.0, key, beat),
        },
        2 => Edit::RemoveLineNote { chart, id },
        _ => Edit::UpdateLineNote {
            chart,
            note: line_note(id.0, beat, f64::from(key)),
        },
    }
}

/// Runs of edits of one kind, so that most steps have several of a kind in a row.
fn edits() -> impl Strategy<Value = Vec<Edit>> {
    let one = (1..=2 * MAX_NOTES + 1, 0i64..8, 1u8..=8);
    proptest::collection::vec((0u8..4, proptest::collection::vec(one, 1..5)), 1..4).prop_map(|runs| {
        runs.into_iter()
            .flat_map(|(kind, run)| run.into_iter().map(move |(id, beat, key)| edit((kind, id, beat, key))))
            .collect()
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn a_step_of_many_note_edits_ends_as_the_edits_one_at_a_time_do(
        ring in beats(),
        first in beats(),
        second in beats(),
        twice in proptest::bool::weighted(0.2),
        edits in edits(),
    ) {
        let start = document(ring, first, second, twice);
        let mut one_at_a_time = Project::new(start.clone());
        let mut expected = Ok(());
        for edit in edits.clone() {
            if let Err(error) = one_at_a_time.apply("one", [edit]) {
                expected = Err(error);
                break;
            }
        }
        let mut together = Project::new(start.clone());
        let result = together.apply("all", edits).map(|_| ());
        prop_assert_eq!(&result, &expected);
        if result.is_ok() {
            prop_assert_eq!(together.document(), one_at_a_time.document());
        } else {
            prop_assert_eq!(together.document(), &start);
            prop_assert!(!together.can_undo());
        }
        // The step reads back from a saved history and undoes to the start.
        let saved = together.save_history();
        let mut reopened = Project::with_history(together.document().clone(), saved).expect("the history reads back");
        reopened.undo();
        prop_assert_eq!(reopened.document(), &start);
        together.undo();
        prop_assert_eq!(together.document(), &start);
        if together.can_redo() {
            together.redo();
            prop_assert_eq!(together.document(), one_at_a_time.document());
        }
    }
}

#[test]
fn removing_every_note_of_a_long_chart_undoes() {
    // With one shift of the list per removal, this took about a quarter of a second in a release build before D340.
    let start = document((0..20_000).collect(), Vec::new(), Vec::new(), false);
    let mut project = Project::new(start.clone());
    let edits = (1..=20_000).map(|id| Edit::RemoveRingNote {
        chart: "master".into(),
        id: ObjectId(id),
    });
    project.apply("delete", edits).expect("every note is there");
    assert!(
        project.document().charts[0]
            .ring
            .as_ref()
            .is_some_and(|ring| ring.notes.is_empty())
    );
    project.undo();
    assert_eq!(project.document(), &start);
}
