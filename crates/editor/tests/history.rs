//! Random sequences of edits: undoing every step brings back each earlier document in turn, redoing them brings
//! back each later one, and a step that fails changes nothing.

use proptest::prelude::*;
use urg_core::Rational;
use urg_editor::{ChartInfo, Edit, Project};
use urg_urc::line::{ExtendedEvents, JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide};
use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, SpeedChange, SpeedTarget};
use urg_urc::{Chart, Document, Extensions, ObjectId, Resource, ResourceKind};

/// One edit, described by numbers that pick its target among the objects present when it runs.
#[derive(Debug, Clone)]
enum Action {
    AddTap { key: u8, beat: i64 },
    MoveRingNote { pick: usize, beat: i64 },
    RemoveRingNote { pick: usize },
    AddLine { parent: Option<usize>, notes: u8 },
    UpdateLine { pick: usize, parent: Option<usize> },
    RemoveLine { pick: usize },
    AddLineNote { pick: usize, beat: i64 },
    MoveLineNote { pick: usize, beat: i64 },
    RemoveLineNote { pick: usize },
    SetSpeed { beats: Vec<i64> },
    SetResource { music: bool, path: u8 },
    RemoveResource,
    LinkMusic { link: bool },
    Missing,
}

fn action() -> impl Strategy<Value = Action> {
    let beat = 0i64..16;
    prop_oneof![
        (1u8..=8, beat.clone()).prop_map(|(key, beat)| Action::AddTap { key, beat }),
        (any::<usize>(), beat.clone()).prop_map(|(pick, beat)| Action::MoveRingNote { pick, beat }),
        any::<usize>().prop_map(|pick| Action::RemoveRingNote { pick }),
        (proptest::option::of(any::<usize>()), 0u8..3).prop_map(|(parent, notes)| Action::AddLine { parent, notes }),
        (any::<usize>(), proptest::option::of(any::<usize>()))
            .prop_map(|(pick, parent)| Action::UpdateLine { pick, parent }),
        any::<usize>().prop_map(|pick| Action::RemoveLine { pick }),
        (any::<usize>(), beat.clone()).prop_map(|(pick, beat)| Action::AddLineNote { pick, beat }),
        (any::<usize>(), beat).prop_map(|(pick, beat)| Action::MoveLineNote { pick, beat }),
        any::<usize>().prop_map(|pick| Action::RemoveLineNote { pick }),
        proptest::collection::vec(0i64..16, 0..4).prop_map(|beats| Action::SetSpeed { beats }),
        (any::<bool>(), 0u8..3).prop_map(|(music, path)| Action::SetResource { music, path }),
        Just(Action::RemoveResource),
        any::<bool>().prop_map(|link| Action::LinkMusic { link }),
        Just(Action::Missing),
    ]
}

fn tap(key: u8, beat: i64) -> RingNote {
    RingNote {
        id: ObjectId(0),
        beat: Rational::from(beat),
        kind: RingNoteKind::Tap {
            key: Key::new(key).expect("keys 1 to 8"),
            style: Default::default(),
        },
        modifiers: NoteModifiers::default(),
        extensions: Extensions::new(),
    }
}

fn line_note(beat: i64) -> LineNote {
    LineNote {
        tint: None,
        hit_effect_tint: None,
        id: ObjectId(0),
        kind: LineNoteKind::Tap,
        beat: Rational::from(beat),
        end_beat: Rational::from(beat),
        position_x: 0.0,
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

fn line(parent: Option<ObjectId>, notes: u8) -> JudgeLine {
    JudgeLine {
        id: ObjectId(0),
        name: String::new(),
        texture: None,
        parent,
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
        notes: (0..notes).map(|beat| line_note(i64::from(beat))).collect(),
        extensions: Extensions::new(),
    }
}

fn resource(music: bool, path: u8) -> Resource {
    Resource {
        rights: None,
        id: if music { "music" } else { "cover" }.into(),
        kind: if music {
            ResourceKind::Music
        } else {
            ResourceKind::Illustration
        },
        path: format!("file{path}"),
        extensions: Extensions::new(),
    }
}

fn start() -> Document {
    let mut document = Document::new();
    document.charts.push(Chart::new("ring", Rational::from(120)));
    let mut lines = Chart::new("lines", Rational::from(120));
    lines.lines = Some(LinePlayfield::default());
    document.charts.push(lines);
    document
}

fn pick<T: Clone>(items: &[T], pick: usize) -> Option<T> {
    (!items.is_empty()).then(|| items[pick % items.len()].clone())
}

/// Turns an action into an edit against the current document. `None` when there is nothing for it to act on.
fn edit(document: &Document, action: &Action) -> Option<Edit> {
    let ring: Vec<RingNote> = document.charts[0]
        .ring
        .as_ref()
        .map(|ring| ring.notes.clone())
        .unwrap_or_default();
    let lines = &document.charts[1]
        .lines
        .as_ref()
        .expect("the line chart keeps its playfield")
        .lines;
    let line_ids: Vec<ObjectId> = lines.iter().map(|line| line.id).collect();
    let line_notes: Vec<LineNote> = lines.iter().flat_map(|line| line.notes.clone()).collect();
    let chart = |id: &str| id.to_owned();
    Some(match action.clone() {
        Action::AddTap { key, beat } => Edit::AddRingNote {
            chart: chart("ring"),
            note: tap(key, beat),
        },
        Action::MoveRingNote { pick: index, beat } => {
            let mut note = pick(&ring, index)?;
            note.beat = Rational::from(beat);
            Edit::UpdateRingNote {
                chart: chart("ring"),
                note,
            }
        }
        Action::RemoveRingNote { pick: index } => Edit::RemoveRingNote {
            chart: chart("ring"),
            id: pick(&ring, index)?.id,
        },
        Action::AddLine { parent, notes } => Edit::AddLine {
            chart: chart("lines"),
            line: line(parent.and_then(|index| pick(&line_ids, index)), notes),
        },
        Action::UpdateLine { pick: index, parent } => {
            let mut changed = pick(lines, index)?;
            // A parent that would make a loop is rejected, which the test checks leaves nothing behind.
            changed.parent = parent.and_then(|index| pick(&line_ids, index));
            changed.z_order += 1;
            Edit::UpdateLine {
                chart: chart("lines"),
                line: changed,
            }
        }
        Action::RemoveLine { pick: index } => Edit::RemoveLine {
            chart: chart("lines"),
            id: pick(&line_ids, index)?,
        },
        Action::AddLineNote { pick: index, beat } => Edit::AddLineNote {
            chart: chart("lines"),
            line: pick(&line_ids, index)?,
            note: line_note(beat),
        },
        Action::MoveLineNote { pick: index, beat } => {
            let mut note = pick(&line_notes, index)?;
            note.beat = Rational::from(beat);
            note.end_beat = note.beat;
            Edit::UpdateLineNote {
                chart: chart("lines"),
                note,
            }
        }
        Action::RemoveLineNote { pick: index } => Edit::RemoveLineNote {
            chart: chart("lines"),
            id: pick(&line_notes, index)?.id,
        },
        Action::SetSpeed { beats } => Edit::SetSpeedChanges {
            chart: chart("ring"),
            speed_changes: beats
                .into_iter()
                .map(|beat| SpeedChange {
                    beat: Rational::from(beat),
                    target: SpeedTarget::Notes,
                    multiplier: Rational::from(2),
                })
                .collect(),
        },
        Action::SetResource { music, path } => Edit::SetResource(resource(music, path)),
        Action::RemoveResource => Edit::RemoveResource { id: "music".into() },
        Action::LinkMusic { link } => Edit::SetChartInfo {
            chart: chart("ring"),
            info: ChartInfo {
                name: "Master".into(),
                music: link.then(|| "music".into()),
                ..ChartInfo::default()
            },
        },
        Action::Missing => Edit::RemoveRingNote {
            chart: chart("ring"),
            id: ObjectId(u64::MAX),
        },
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn undo_and_redo_walk_back_through_every_state(steps in proptest::collection::vec(
        proptest::collection::vec(action(), 1..4),
        1..24,
    )) {
        let mut project = Project::new(start());
        let mut states = vec![project.document().clone()];
        for (number, actions) in steps.iter().enumerate() {
            // Each step is planned against the document before it, so later edits in a step may miss.
            let before = project.document().clone();
            let edits: Vec<Edit> = actions.iter().filter_map(|action| edit(&before, action)).collect();
            if edits.is_empty() {
                continue;
            }
            let undoable = project.history().count();
            match project.apply(format!("step {number}"), edits) {
                Ok(_) => {
                    if project.history().count() > undoable {
                        states.push(project.document().clone());
                    } else {
                        prop_assert_eq!(project.document(), &before);
                    }
                }
                Err(_) => {
                    prop_assert_eq!(project.document(), &before, "a failed step left changes");
                    prop_assert_eq!(project.history().count(), undoable);
                }
            }
            // Notes stay in beat order whatever happened.
            if let Some(ring) = &project.document().charts[0].ring {
                prop_assert!(ring.notes.is_sorted_by_key(|note| note.beat));
                prop_assert!(ring.speed_changes.is_sorted_by_key(|change| change.beat));
            }
            for line in &project.document().charts[1].lines.as_ref().unwrap().lines {
                prop_assert!(line.notes.is_sorted_by_key(|note| note.beat));
            }
        }
        for state in states.iter().rev().skip(1) {
            prop_assert!(project.undo().is_some());
            prop_assert_eq!(project.document(), state);
        }
        prop_assert!(project.undo().is_none());
        for state in states.iter().skip(1) {
            prop_assert!(project.redo().is_some());
            prop_assert_eq!(project.document(), state);
        }
        prop_assert!(project.redo().is_none());
    }
}
