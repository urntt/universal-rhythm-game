use urg_core::Rational;
use urg_urc::line::{ExtendedEvents, JudgeLine, LineNote, LineNoteKind, LinePlayfield, LineSide};
use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, SpeedChange, SpeedTarget};
use urg_urc::{Chart, Document, Extensions, ObjectId, Resource, ResourceKind};

use crate::{ChartInfo, Edit, EditError, HistoryError, Project, SavedHistory};

fn tap(key: u8, beat: i64) -> RingNote {
    RingNote {
        id: ObjectId(0),
        beat: Rational::from(beat),
        kind: RingNoteKind::Tap {
            key: Key::new(key).expect("a key"),
            style: Default::default(),
        },
        modifiers: NoteModifiers::default(),
        extensions: Extensions::new(),
    }
}

fn line(parent: Option<ObjectId>, notes: Vec<LineNote>) -> JudgeLine {
    JudgeLine {
        attach_ui: None,
        id: ObjectId(0),
        name: String::new(),
        texture: None,
        parent,
        rotate_with_parent: false,
        offset_axes: Default::default(),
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

fn line_note(beat: i64, x: f64) -> LineNote {
    LineNote {
        tint: None,
        hit_effect_tint: None,
        id: ObjectId(0),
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

fn add_tap(chart: &str, key: u8, beat: i64) -> Edit {
    Edit::AddRingNote {
        chart: chart.into(),
        note: tap(key, beat),
    }
}

/// A project with an empty `ring` chart and an empty `lines` chart.
fn project() -> Project {
    let mut document = Document::new();
    document.charts.push(Chart::new("ring", Rational::from(120)));
    let mut lines = Chart::new("lines", Rational::from(120));
    lines.lines = Some(LinePlayfield::default());
    document.charts.push(lines);
    Project::new(document)
}

fn ring_beats(project: &Project) -> Vec<(u64, Rational)> {
    project.document().charts[0]
        .ring
        .as_ref()
        .map(|ring| ring.notes.iter().map(|note| (note.id.0, note.beat)).collect())
        .unwrap_or_default()
}

#[test]
fn undo_and_redo_bring_back_the_same_note() {
    let mut project = project();
    let before = project.document().clone();
    let ids = project.apply("Add", [add_tap("ring", 1, 4)]).expect("applies");
    let after = project.document().clone();

    assert_eq!(project.undo().as_deref(), Some("Add"));
    assert_eq!(project.document(), &before, "the playfield made for the note goes too");
    assert_eq!(project.redo().as_deref(), Some("Add"));
    assert_eq!(project.document(), &after);
    assert!(project.ring_note("ring", ids[0]).is_some());
    assert_eq!(project.undo(), Some("Add".into()));
    assert_eq!(project.undo(), None);
}

#[test]
fn ids_are_not_reused_after_undo() {
    let mut project = project();
    let first = project.apply("Add", [add_tap("ring", 1, 4)]).expect("applies");
    project.undo();
    let second = project.apply("Add again", [add_tap("ring", 2, 4)]).expect("applies");
    assert_ne!(first, second);
    assert!(!project.can_redo(), "a new step clears the redo history");
}

fn imported_project() -> Project {
    let mut document = Document::new();
    let mut chart = Chart::new("ring", Rational::from(120));
    let mut first = tap(1, 0);
    first.id = ObjectId(7);
    let mut last = tap(2, 1);
    last.id = ObjectId(8);
    chart.ring = Some(urg_urc::ring::RingPlayfield {
        notes: vec![first, last],
        speed_changes: Vec::new(),
    });
    document.charts.push(chart);
    Project::new(document)
}

fn remove_tap(id: u64) -> Edit {
    Edit::RemoveRingNote {
        chart: "ring".into(),
        id: ObjectId(id),
    }
}

#[test]
fn imported_ids_survive_removal_before_the_first_allocation() {
    for remove in [
        vec![remove_tap(8)],
        vec![remove_tap(7), remove_tap(8)],
        vec![Edit::ReplaceChart(Box::new(Chart::new("ring", Rational::from(120))))],
        vec![
            Edit::RemoveChart { chart: "ring".into() },
            Edit::AddChart(Box::new(Chart::new("ring", Rational::from(120)))),
        ],
    ] {
        let mut project = imported_project();
        project.apply("Remove", remove).expect("removed");
        assert_eq!(project.apply("Add", [add_tap("ring", 4, 3)]), Ok(vec![ObjectId(9)]));
    }
}

#[test]
fn imported_ids_are_recovered_even_from_older_histories() {
    for remove in [
        vec![remove_tap(8)],
        vec![remove_tap(7), remove_tap(8)],
        vec![Edit::ReplaceChart(Box::new(Chart::new("ring", Rational::from(120))))],
    ] {
        let mut project = imported_project();
        project.apply("Remove", remove).expect("removed");
        let mut saved = project.save_history();
        // Older projects only started recording IDs on the first insertion.
        saved.last_ids.clear();
        let mut restored = Project::with_history(project.document().clone(), saved).expect("restored");
        assert_eq!(restored.apply("Add", [add_tap("ring", 4, 3)]), Ok(vec![ObjectId(9)]));
    }
}

#[test]
fn imported_ids_include_deleted_lines_and_line_notes_in_both_history_formats() {
    let mut source = imported_project().document().clone();
    let mut first = line(None, vec![line_note(1, 1.0), line_note(2, 2.0)]);
    first.id = ObjectId(30);
    first.notes[0].id = ObjectId(40);
    first.notes[1].id = ObjectId(50);
    source.charts[0].lines = Some(LinePlayfield {
        lines: vec![first],
        ..LinePlayfield::default()
    });
    let remove = |id| Edit::RemoveLineNote {
        chart: "ring".into(),
        id: ObjectId(id),
    };
    for edits in [
        vec![remove(50)],
        vec![remove(40), remove(50)],
        vec![Edit::RemoveLine {
            chart: "ring".into(),
            id: ObjectId(30),
        }],
    ] {
        let mut project = Project::new(source.clone());
        assert_eq!(project.last_object_id("ring"), Some(ObjectId(50)));
        assert_eq!(project.last_object_id("missing"), None);
        let first_version = if edits.len() == 1 { 1 } else { 2 };
        project.apply("Remove", edits).expect("removed");
        let mut saved = project.save_history();
        saved.last_ids.insert("ring".into(), 10);
        for version in first_version..=crate::HISTORY_VERSION {
            saved.version = version;
            let mut restored = Project::with_history(project.document().clone(), saved.clone()).expect("reads");
            assert_eq!(restored.last_object_id("ring"), Some(ObjectId(50)));
            assert_eq!(restored.apply("Tap", [add_tap("ring", 1, 4)]), Ok(vec![ObjectId(51)]));
        }
    }
}

#[test]
fn imported_ids_survive_trimmed_history_and_keep_charts_independent() {
    let mut project = imported_project();
    project.set_history_limit(Some(0));
    project.apply("Remove", [remove_tap(8)]).expect("removed");
    assert!(!project.can_undo());
    let mut restored = Project::with_history(project.document().clone(), project.save_history()).expect("reopens");
    restored
        .apply(
            "Second",
            [Edit::AddChart(Box::new(Chart::new("second", Rational::from(100))))],
        )
        .expect("adds empty chart");
    let added = restored.apply("Both", [add_tap("second", 2, 2), add_tap("ring", 3, 2)]);
    assert_eq!(added, Ok(vec![ObjectId(1), ObjectId(9)]));
}

#[test]
fn imported_ids_in_a_redo_are_not_reused_on_a_new_branch() {
    let mut project = project();
    let replacement = imported_project().document().charts[0].clone();
    project
        .apply("Replace", [Edit::ReplaceChart(Box::new(replacement))])
        .expect("replaced");
    project.undo();
    let mut saved = project.save_history();
    saved.last_ids.clear();
    let mut restored = Project::with_history(project.document().clone(), saved).expect("restored");
    assert_eq!(restored.apply("Add", [add_tap("ring", 1, 1)]), Ok(vec![ObjectId(9)]));
}

#[test]
fn exhausted_ids_roll_back_the_whole_edit_and_the_counter() {
    let mut document = Document::new();
    let mut chart = Chart::new("ring", Rational::from(120));
    let mut existing = tap(1, 0);
    existing.id = ObjectId(u64::MAX - 1);
    chart.ring = Some(urg_urc::ring::RingPlayfield {
        notes: vec![existing],
        speed_changes: Vec::new(),
    });
    document.charts.push(chart);
    let mut project = Project::new(document.clone());
    let result = project.apply("Two", [add_tap("ring", 2, 1), add_tap("ring", 3, 2)]);
    assert!(result.is_err());
    assert_eq!(project.document(), &document);
    assert!(!project.can_undo());
    assert_eq!(
        project.apply("One", [add_tap("ring", 2, 1)]),
        Ok(vec![ObjectId(u64::MAX)])
    );
    assert_eq!(project.undo().as_deref(), Some("One"));
    assert!(project.apply("Reuse", [add_tap("ring", 3, 2)]).is_err());
    assert!(project.can_redo());
    assert_eq!(project.redo().as_deref(), Some("One"));
    assert!(project.ring_note("ring", ObjectId(u64::MAX)).is_some());
}

#[test]
fn ids_continue_after_the_largest_one_in_the_chart() {
    let mut document = Document::new();
    let mut chart = Chart::new("ring", Rational::from(120));
    let mut existing = tap(1, 0);
    existing.id = ObjectId(41);
    chart.ring = Some(urg_urc::ring::RingPlayfield {
        notes: vec![existing],
        speed_changes: Vec::new(),
    });
    document.charts.push(chart);
    let mut project = Project::new(document);
    assert_eq!(project.apply("Add", [add_tap("ring", 2, 1)]), Ok(vec![ObjectId(42)]));
}

#[test]
fn moving_a_note_keeps_beat_order_and_undo_puts_it_back() {
    let mut project = project();
    let ids = project
        .apply(
            "Add",
            [
                add_tap("ring", 1, 1),
                add_tap("ring", 2, 2),
                add_tap("ring", 3, 2),
                add_tap("ring", 4, 3),
            ],
        )
        .expect("applies");
    let before = ring_beats(&project);

    let mut moved = project.ring_note("ring", ids[0]).expect("the note").clone();
    moved.beat = Rational::from(5);
    project
        .apply(
            "Move",
            [Edit::UpdateRingNote {
                chart: "ring".into(),
                note: moved,
            }],
        )
        .expect("applies");
    let beats: Vec<_> = ring_beats(&project).into_iter().map(|(_, beat)| beat).collect();
    assert!(beats.is_sorted(), "{beats:?}");
    assert_eq!(ring_beats(&project).last().map(|(id, _)| *id), Some(ids[0].0));

    project.undo();
    assert_eq!(
        ring_beats(&project),
        before,
        "the note goes back to its place in the list"
    );
}

#[test]
fn editing_a_note_on_the_same_beat_keeps_its_place_among_same_beat_notes() {
    let mut project = project();
    let ids = project
        .apply("Add", [add_tap("ring", 2, 2), add_tap("ring", 3, 2)])
        .expect("applies");
    let mut changed = project.ring_note("ring", ids[0]).expect("the note").clone();
    changed.modifiers.is_break = true;
    project
        .apply(
            "Break",
            [Edit::UpdateRingNote {
                chart: "ring".into(),
                note: changed,
            }],
        )
        .expect("applies");
    let order: Vec<_> = ring_beats(&project).into_iter().map(|(id, _)| id).collect();
    assert_eq!(order, vec![ids[0].0, ids[1].0]);
}

#[test]
fn a_failing_edit_leaves_the_project_as_it_was() {
    let mut project = project();
    project.apply("First", [add_tap("ring", 1, 1)]).expect("applies");
    let before = project.document().clone();

    let error = project
        .apply(
            "Broken",
            [
                add_tap("ring", 2, 2),
                Edit::RemoveRingNote {
                    chart: "ring".into(),
                    id: ObjectId(999),
                },
            ],
        )
        .expect_err("the second edit fails");
    assert_eq!(
        error,
        EditError::RingNoteNotFound {
            chart: "ring".into(),
            id: ObjectId(999)
        }
    );
    assert_eq!(project.document(), &before);
    assert_eq!(project.history().collect::<Vec<_>>(), vec!["First"]);
    // The failed step's ID is handed out again, since nothing saw it.
    assert_eq!(project.apply("Second", [add_tap("ring", 2, 2)]), Ok(vec![ObjectId(2)]));
}

#[test]
fn one_history_covers_every_chart_in_the_order_of_editing() {
    let mut project = project();
    project.apply("Ring tap", [add_tap("ring", 1, 1)]).expect("applies");
    project
        .apply(
            "Line",
            [Edit::AddLine {
                chart: "lines".into(),
                line: line(None, Vec::new()),
            }],
        )
        .expect("applies");
    let mut metadata = project.document().metadata.clone();
    metadata.title = "New title".into();
    project.apply("Title", [Edit::SetMetadata(metadata)]).expect("applies");

    assert_eq!(project.undo().as_deref(), Some("Title"));
    assert_eq!(project.document().metadata.title, "");
    assert_eq!(project.undo().as_deref(), Some("Line"));
    assert_eq!(project.redo_history().collect::<Vec<_>>(), vec!["Line", "Title"]);
    assert_eq!(project.history().collect::<Vec<_>>(), vec!["Ring tap"]);
}

#[test]
fn the_history_limit_drops_the_oldest_steps() {
    let mut project = project();
    for beat in 0..5 {
        project
            .apply(format!("Tap {beat}"), [add_tap("ring", 1, beat)])
            .expect("applies");
    }
    project.set_history_limit(Some(2));
    assert_eq!(project.history().collect::<Vec<_>>(), vec!["Tap 3", "Tap 4"]);
    project.apply("Tap 5", [add_tap("ring", 1, 5)]).expect("applies");
    assert_eq!(project.history().collect::<Vec<_>>(), vec!["Tap 4", "Tap 5"]);
    while project.undo().is_some() {}
    assert_eq!(ring_beats(&project).len(), 4, "the dropped steps stay applied");
}

#[test]
fn go_to_jumps_through_the_history() {
    let mut project = project();
    let start = project.document().clone();
    for beat in 0..4 {
        project
            .apply(format!("Tap {beat}"), [add_tap("ring", 1, beat)])
            .expect("applies");
    }
    let end = project.document().clone();
    assert_eq!(project.position(), 4);
    assert_eq!(project.go_to(1), 1);
    assert_eq!(ring_beats(&project).len(), 1);
    assert_eq!(project.redo_history().count(), 3);
    assert_eq!(project.go_to(0), 0);
    assert_eq!(project.document(), &start);
    assert_eq!(project.go_to(10), 4, "a position past the end goes to the newest state");
    assert_eq!(project.document(), &end);
}

#[test]
fn the_size_limit_keeps_the_latest_step() {
    let mut project = project();
    for beat in 0..5 {
        project
            .apply(format!("Tap {beat}"), [add_tap("ring", 1, beat)])
            .expect("applies");
    }
    let one = project.history_size() / 5;
    project.set_history_size_limit(Some(one * 2 + one / 2));
    assert_eq!(project.history().collect::<Vec<_>>(), vec!["Tap 3", "Tap 4"]);
    project.set_history_size_limit(Some(0));
    assert_eq!(project.history().collect::<Vec<_>>(), vec!["Tap 4"]);
    assert!(project.history_size() > 0);
}

#[test]
fn a_saved_history_undoes_after_reopening() {
    let mut project = project();
    let start = project.document().clone();
    let ids = project
        .apply(
            "Line",
            [Edit::AddLine {
                chart: "lines".into(),
                line: line(None, vec![line_note(1, 0.0)]),
            }],
        )
        .expect("applies");
    project.apply("Tap", [add_tap("ring", 1, 2)]).expect("applies");
    project.apply("Tap again", [add_tap("ring", 2, 3)]).expect("applies");
    project.undo();
    let saved: SavedHistory = serde_json::from_str(&serde_json::to_string(&project.save_history()).unwrap()).unwrap();
    assert_eq!(saved, project.save_history());

    let document = project.document().clone();
    let mut reopened = Project::with_history(document.clone(), saved.clone()).expect("the history fits");
    assert_eq!(reopened.history().collect::<Vec<_>>(), vec!["Line", "Tap"]);
    assert_eq!(reopened.redo().as_deref(), Some("Tap again"));
    assert_eq!(reopened.go_to(0), 0);
    assert_eq!(reopened.document(), &start);
    reopened.go_to(2);
    let added = reopened.apply("Tap 4", [add_tap("ring", 3, 4)]).expect("applies");
    assert_eq!(added, [ObjectId(3)], "the undone tap's ID 2 is not handed out again");
    assert!(reopened.line("lines", ids[0]).is_some());

    let mut changed = document.clone();
    changed.charts.pop();
    assert_eq!(
        Project::with_history(changed, saved.clone()).err(),
        Some(HistoryError::DocumentChanged)
    );
    let mut json = serde_json::to_value(&saved).unwrap();
    json["version"] = 3.into();
    let other: SavedHistory = serde_json::from_value(json).unwrap();
    assert_eq!(
        Project::with_history(document.clone(), other).err(),
        Some(HistoryError::Version(3))
    );
    // Version 2 only added operations, so a history saved in version 1 still reads.
    let mut json = serde_json::to_value(&saved).unwrap();
    json["version"] = 1.into();
    let older: SavedHistory = serde_json::from_value(json).unwrap();
    assert!(Project::with_history(document.clone(), older).is_ok());
    let mut json = serde_json::to_value(&saved).unwrap();
    json["undo"][1]["inverse"][0]["remove_ring_note"]["index"] = 7.into();
    let broken: SavedHistory = serde_json::from_value(json).unwrap();
    assert_eq!(
        Project::with_history(document, broken).err(),
        Some(HistoryError::Invalid("Tap".to_owned()))
    );
}

#[test]
fn an_empty_step_is_not_recorded() {
    let mut project = project();
    assert_eq!(project.apply("Nothing", []), Ok(Vec::new()));
    assert!(!project.can_undo());
}

#[test]
fn lines_keep_their_notes_through_property_edits() {
    let mut project = project();
    let ids = project
        .apply(
            "Line",
            [Edit::AddLine {
                chart: "lines".into(),
                line: line(None, vec![line_note(3, 0.0), line_note(1, 10.0)]),
            }],
        )
        .expect("applies");
    let (line_id, notes) = (ids[0], &ids[1..]);
    let stored = project.line("lines", line_id).expect("the line");
    let beats: Vec<_> = stored.notes.iter().map(|note| note.beat).collect();
    assert_eq!(
        beats,
        vec![Rational::from(1), Rational::from(3)],
        "notes are sorted by beat"
    );
    assert_eq!(
        project.line_note("lines", notes[0]).map(|(line, _)| line),
        Some(line_id)
    );

    let mut renamed = stored.clone();
    renamed.name = "main".into();
    renamed.notes.clear();
    project
        .apply(
            "Rename",
            [Edit::UpdateLine {
                chart: "lines".into(),
                line: renamed,
            }],
        )
        .expect("applies");
    let stored = project.line("lines", line_id).expect("the line");
    assert_eq!(stored.name, "main");
    assert_eq!(stored.notes.len(), 2, "the notes stay on the line");

    project.undo();
    let stored = project.line("lines", line_id).expect("the line");
    assert_eq!(stored.name, "");
    assert_eq!(stored.notes.len(), 2);
}

#[test]
fn line_notes_move_within_their_line() {
    let mut project = project();
    let ids = project
        .apply(
            "Line",
            [Edit::AddLine {
                chart: "lines".into(),
                line: line(None, vec![line_note(1, 0.0), line_note(2, 0.0)]),
            }],
        )
        .expect("applies");
    let added = project
        .apply(
            "Note",
            [Edit::AddLineNote {
                chart: "lines".into(),
                line: ids[0],
                note: line_note(0, 5.0),
            }],
        )
        .expect("applies");
    let order = |project: &Project| -> Vec<u64> {
        project
            .line("lines", ids[0])
            .expect("the line")
            .notes
            .iter()
            .map(|note| note.id.0)
            .collect()
    };
    assert_eq!(order(&project), vec![added[0].0, ids[1].0, ids[2].0]);

    let (_, note) = project.line_note("lines", added[0]).expect("the note");
    let mut moved = note.clone();
    moved.beat = Rational::from(9);
    moved.end_beat = moved.beat;
    project
        .apply(
            "Move",
            [Edit::UpdateLineNote {
                chart: "lines".into(),
                note: moved,
            }],
        )
        .expect("applies");
    assert_eq!(order(&project), vec![ids[1].0, ids[2].0, added[0].0]);

    project
        .apply(
            "Remove",
            [Edit::RemoveLineNote {
                chart: "lines".into(),
                id: ids[1],
            }],
        )
        .expect("applies");
    assert_eq!(order(&project), vec![ids[2].0, added[0].0]);
    project.undo();
    project.undo();
    assert_eq!(order(&project), vec![added[0].0, ids[1].0, ids[2].0]);
}

#[test]
fn parents_cannot_loop_or_be_removed_while_followed() {
    let mut project = project();
    let parent = project
        .apply(
            "Parent",
            [Edit::AddLine {
                chart: "lines".into(),
                line: line(None, Vec::new()),
            }],
        )
        .expect("applies")[0];
    let child = project
        .apply(
            "Child",
            [Edit::AddLine {
                chart: "lines".into(),
                line: line(Some(parent), Vec::new()),
            }],
        )
        .expect("applies")[0];

    let mut looping = project.line("lines", parent).expect("the line").clone();
    looping.parent = Some(child);
    assert_eq!(
        project.apply(
            "Loop",
            [Edit::UpdateLine {
                chart: "lines".into(),
                line: looping
            }]
        ),
        Err(EditError::ParentCycle {
            chart: "lines".into(),
            line: parent
        })
    );
    assert_eq!(
        project.apply(
            "Remove",
            [Edit::RemoveLine {
                chart: "lines".into(),
                id: parent
            }]
        ),
        Err(EditError::LineHasChildren {
            chart: "lines".into(),
            line: parent,
            child
        })
    );
    assert_eq!(
        project.apply(
            "Orphan",
            [Edit::AddLine {
                chart: "lines".into(),
                line: line(Some(ObjectId(77)), Vec::new())
            }]
        ),
        Err(EditError::LineNotFound {
            chart: "lines".into(),
            id: ObjectId(77)
        })
    );

    // Removing the child first, in the same step, makes the parent removable.
    project
        .apply(
            "Remove both",
            [
                Edit::RemoveLine {
                    chart: "lines".into(),
                    id: child,
                },
                Edit::RemoveLine {
                    chart: "lines".into(),
                    id: parent,
                },
            ],
        )
        .expect("applies");
    assert!(project.line("lines", parent).is_none());
    project.undo();
    assert!(project.line("lines", parent).is_some() && project.line("lines", child).is_some());
}

#[test]
fn a_ring_chart_has_no_lines_to_add_to() {
    let mut project = project();
    assert_eq!(
        project.apply(
            "Line",
            [Edit::AddLine {
                chart: "ring".into(),
                line: line(None, Vec::new())
            }]
        ),
        Err(EditError::NoLinePlayfield("ring".into()))
    );
    assert_eq!(
        project.apply("Tap", [add_tap("missing", 1, 1)]),
        Err(EditError::ChartNotFound("missing".into()))
    );
}

#[test]
fn charts_can_be_copied_and_removed() {
    let mut project = project();
    project.apply("Tap", [add_tap("ring", 1, 1)]).expect("applies");
    let mut copy = project.document().charts[0].clone();
    assert_eq!(
        project.apply("Copy", [Edit::AddChart(Box::new(copy.clone()))]),
        Err(EditError::DuplicateChart("ring".into()))
    );
    copy.id = "ring-easy".into();
    project
        .apply("Copy", [Edit::AddChart(Box::new(copy))])
        .expect("applies");
    assert_eq!(project.document().charts.len(), 3);

    project
        .apply("Remove", [Edit::RemoveChart { chart: "ring".into() }])
        .expect("applies");
    assert!(project.document().chart("ring").is_none());
    project.undo();
    assert_eq!(
        project.document().charts[0].id,
        "ring",
        "the chart comes back in its place"
    );
}

#[test]
fn a_chart_added_again_under_a_removed_id_does_not_reuse_ids() {
    let mut project = project();
    let first = project.apply("Tap", [add_tap("ring", 1, 1)]).expect("applies")[0];
    project
        .apply("Remove", [Edit::RemoveChart { chart: "ring".into() }])
        .expect("applies");
    project
        .apply(
            "Add",
            [Edit::AddChart(Box::new(Chart::new("ring", Rational::from(90))))],
        )
        .expect("applies");
    let second = project.apply("Tap", [add_tap("ring", 1, 1)]).expect("applies")[0];
    assert!(second > first);
}

#[test]
fn a_replaced_chart_keeps_its_place_and_its_ids_count_on() {
    let mut project = project();
    let first = project.apply("Tap", [add_tap("ring", 1, 1)]).expect("applies")[0];
    let before = project.document().clone();
    let mut replaced = before.charts[0].clone();
    replaced.name = "replaced".into();
    replaced.ring.as_mut().expect("a ring").notes.clear();
    project
        .apply("Replace", [Edit::ReplaceChart(Box::new(replaced.clone()))])
        .expect("applies");
    assert_eq!(project.document().charts[0], replaced);
    assert_eq!(project.document().charts[1].id, "lines");
    assert_eq!(project.history().count(), 2);
    // The tap's ID is gone from the chart but is not used again.
    let second = project.apply("Tap", [add_tap("ring", 1, 1)]).expect("applies")[0];
    assert!(second > first);
    project.undo();
    project.undo();
    assert_eq!(project.document(), &before);
    let mut missing = replaced;
    missing.id = "missing".into();
    assert_eq!(
        project.apply("Replace", [Edit::ReplaceChart(Box::new(missing))]),
        Err(EditError::ChartNotFound("missing".into()))
    );
}

#[test]
fn timing_edits_undo() {
    let mut project = project();
    let mut timing = project.document().charts[0].timing.clone();
    timing.offset = Rational::new(1, 10).expect("a rational");
    project
        .apply(
            "Offset",
            [Edit::SetTiming {
                chart: "ring".into(),
                timing: timing.clone(),
                shared: false,
            }],
        )
        .expect("applies");
    assert_eq!(project.document().charts[0].timing, timing);
    project.undo();
    assert_eq!(project.document().charts[0].timing.offset, Rational::ZERO);
}

#[test]
fn edits_serialize_with_a_tag() {
    let edit = Edit::RemoveRingNote {
        chart: "ring".into(),
        id: ObjectId(3),
    };
    let json = serde_json::to_value(&edit).expect("serializes");
    assert_eq!(
        json,
        serde_json::json!({"edit": "remove_ring_note", "chart": "ring", "id": 3})
    );
    assert_eq!(serde_json::from_value::<Edit>(json).expect("deserializes"), edit);
}

#[test]
fn edits_on_missing_objects_report_what_is_missing() {
    let mut project = project();
    let missing = ObjectId(99);
    let lines = || "lines".to_owned();
    let not_found = |id| EditError::LineNotFound { chart: lines(), id };
    assert_eq!(
        project.apply(
            "Remove",
            [Edit::RemoveRingNote {
                chart: "ring".into(),
                id: missing
            }]
        ),
        Err(EditError::RingNoteNotFound {
            chart: "ring".into(),
            id: missing
        })
    );
    let mut ghost = line(None, Vec::new());
    ghost.id = missing;
    assert_eq!(
        project.apply(
            "Update",
            [Edit::UpdateLine {
                chart: lines(),
                line: ghost
            }]
        ),
        Err(not_found(missing))
    );
    assert_eq!(
        project.apply(
            "Remove",
            [Edit::RemoveLine {
                chart: lines(),
                id: missing
            }]
        ),
        Err(not_found(missing))
    );
    assert_eq!(
        project.apply(
            "Add",
            [Edit::AddLineNote {
                chart: lines(),
                line: missing,
                note: line_note(1, 0.0)
            }]
        ),
        Err(not_found(missing))
    );
    let mut note = line_note(1, 0.0);
    note.id = missing;
    assert_eq!(
        project.apply("Update", [Edit::UpdateLineNote { chart: lines(), note }]),
        Err(EditError::LineNoteNotFound {
            chart: lines(),
            id: missing
        })
    );
    assert_eq!(
        project.apply(
            "Remove",
            [Edit::RemoveLineNote {
                chart: lines(),
                id: missing
            }]
        ),
        Err(EditError::LineNoteNotFound {
            chart: lines(),
            id: missing
        })
    );
    assert!(project.ring_note("ring", missing).is_none());
    assert!(project.ring_note("lines", missing).is_none());
    assert!(project.line("ring", missing).is_none());
    assert!(project.line_note("missing", missing).is_none());
    assert_eq!(project.into_document().charts.len(), 2);
}

fn audio(path: &str) -> Resource {
    Resource {
        rights: None,
        id: "music".into(),
        kind: ResourceKind::Music,
        path: path.into(),
        extensions: Extensions::new(),
    }
}

#[test]
fn resources_and_chart_info_change_in_one_step() {
    let mut project = project();
    let info = ChartInfo {
        name: "Master".into(),
        level: "13+".into(),
        designer: "Alice".into(),
        constant: Some(Rational::new(137, 10).expect("a constant")),
        color: Some([160, 64, 255]),
        music: Some("music".into()),
        ..ChartInfo::default()
    };
    let set_info = Edit::SetChartInfo {
        chart: "ring".into(),
        info: info.clone(),
    };
    // A chart cannot point at a resource that is not there yet.
    assert_eq!(
        project.apply("Info", [set_info.clone()]),
        Err(EditError::ResourceNotFound("music".into()))
    );
    project
        .apply("Add audio", [Edit::SetResource(audio("track.mp3")), set_info])
        .expect("applies");
    assert_eq!(project.document().resources, [audio("track.mp3")]);
    assert_eq!(ChartInfo::of(&project.document().charts[0]), info);

    project
        .apply("Rename audio", [Edit::SetResource(audio("song.ogg"))])
        .expect("applies");
    assert_eq!(project.document().resources, [audio("song.ogg")]);
    assert_eq!(
        project.apply("Remove", [Edit::RemoveResource { id: "music".into() }]),
        Err(EditError::ResourceInUse {
            resource: "music".into(),
            chart: "ring".into()
        })
    );

    assert_eq!(project.undo().as_deref(), Some("Rename audio"));
    assert_eq!(project.document().resources, [audio("track.mp3")]);
    assert_eq!(project.undo().as_deref(), Some("Add audio"));
    assert!(project.document().resources.is_empty());
    assert_eq!(ChartInfo::of(&project.document().charts[0]), ChartInfo::default());
    project.redo();
    assert_eq!(ChartInfo::of(&project.document().charts[0]), info);
}

#[test]
fn a_resource_no_chart_uses_can_be_removed() {
    let mut project = project();
    project
        .apply("Add", [Edit::SetResource(audio("track.mp3"))])
        .expect("applies");
    project
        .apply("Remove", [Edit::RemoveResource { id: "music".into() }])
        .expect("applies");
    assert!(project.document().resources.is_empty());
    assert_eq!(
        project.apply("Remove", [Edit::RemoveResource { id: "music".into() }]),
        Err(EditError::ResourceNotFound("music".into()))
    );
    project.undo();
    assert_eq!(project.document().resources, [audio("track.mp3")]);
}

#[test]
fn speed_changes_are_sorted_and_undo_removes_the_playfield_they_created() {
    let mut project = project();
    let change = |beat: i64, multiplier: i64| SpeedChange {
        beat: Rational::from(beat),
        target: SpeedTarget::Notes,
        multiplier: Rational::from(multiplier),
    };
    project
        .apply(
            "Speed",
            [Edit::SetSpeedChanges {
                chart: "ring".into(),
                speed_changes: vec![change(8, 2), change(0, 1)],
            }],
        )
        .expect("applies");
    let ring = project.document().charts[0]
        .ring
        .as_ref()
        .expect("the playfield was created");
    assert_eq!(ring.speed_changes, [change(0, 1), change(8, 2)]);
    project.undo();
    assert!(project.document().charts[0].ring.is_none());
}

/// Every JSON pointer to a whole number inside the saved steps, which are the list positions the operations keep.
fn index_pointers(value: &serde_json::Value, pointer: String, found: &mut Vec<String>) {
    match value {
        serde_json::Value::Number(number) if number.is_u64() => found.push(pointer),
        serde_json::Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                index_pointers(item, format!("{pointer}/{index}"), found);
            }
        }
        serde_json::Value::Object(fields) => {
            for (name, field) in fields {
                if matches!(name.as_str(), "index" | "chart" | "line") || field.is_object() || field.is_array() {
                    index_pointers(field, format!("{pointer}/{name}"), found);
                }
            }
        }
        _ => {}
    }
}

proptest::proptest! {
    /// A saved history with a list position changed is turned down when it is read, or else undoes and redoes
    /// without a panic.
    #[test]
    fn a_damaged_history_never_panics(pick in proptest::prelude::any::<proptest::sample::Index>(), to in 0u64..4) {
        let mut project = project();
        let ids = project
            .apply("Line", [Edit::AddLine { chart: "lines".into(), line: line(None, vec![line_note(1, 0.0)]) }])
            .expect("applies");
        project.apply("Taps", [add_tap("ring", 1, 2), add_tap("ring", 2, 1)]).expect("applies");
        project
            .apply("Note", [Edit::AddLineNote { chart: "lines".into(), line: ids[0], note: line_note(0, 1.0) }])
            .expect("applies");
        project.undo();
        let mut json = serde_json::to_value(project.save_history()).unwrap();
        let mut pointers = Vec::new();
        index_pointers(&json["undo"], "/undo".to_owned(), &mut pointers);
        index_pointers(&json["redo"], "/redo".to_owned(), &mut pointers);
        let pointer = pick.get(&pointers);
        *json.pointer_mut(pointer).unwrap() = to.into();
        let saved: SavedHistory = serde_json::from_value(json).unwrap();
        if let Ok(mut reopened) = Project::with_history(project.document().clone(), saved) {
            reopened.go_to(0);
            reopened.go_to(usize::MAX);
        }
    }
}

proptest::proptest! {
    /// A step records an undo step exactly when it changes the document, and undoing it brings the document back
    /// (D337).
    #[test]
    fn a_step_is_recorded_only_when_it_changes_something(
        changes in proptest::collection::vec((0usize..3, 0i64..3, proptest::prelude::any::<bool>()), 0..6),
    ) {
        let mut project = project();
        let ids = project
            .apply("Taps", [add_tap("ring", 1, 1), add_tap("ring", 2, 2), add_tap("ring", 3, 2)])
            .expect("applies");
        let before = project.document().clone();
        let edits: Vec<Edit> = changes
            .iter()
            .map(|&(pick, beat, is_moved)| {
                let mut note = project.ring_note("ring", ids[pick]).expect("the tap").clone();
                note.beat = Rational::from(beat);
                if is_moved {
                    note.kind = tap(8, beat).kind;
                }
                Edit::UpdateRingNote { chart: "ring".into(), note }
            })
            .collect();
        project.apply("Change", edits).expect("applies");
        let is_changed = project.document() != &before;
        let undone = project.undo();
        proptest::prop_assert_eq!(undone.as_deref(), Some(if is_changed { "Change" } else { "Taps" }));
        if is_changed {
            proptest::prop_assert_eq!(project.document(), &before);
        }
    }
}

fn view(chart: &str, selection: crate::clipboard::Selection) -> crate::workbench::View {
    crate::workbench::View {
        chart: Some(chart.into()),
        selection,
        cursor: 12.5,
        zoom: 3.0,
    }
}

#[test]
fn leaving_a_preview_keeps_the_view_and_drops_what_is_gone() {
    use crate::clipboard::Selection;
    use crate::workbench::{Mode, Start};

    let mut project = project();
    let taps = project
        .apply("Taps", [add_tap("ring", 1, 0), add_tap("ring", 2, 1)])
        .expect("taps");
    let before = view(
        "ring",
        Selection {
            ring_notes: taps.clone(),
            ..Default::default()
        },
    );
    let preview = before.preview(Mode::Playback, Start::Beginning).expect("a preview");
    assert_eq!(preview.start, 0.0);
    assert_eq!(preview.mode, Mode::Playback);
    project
        .apply(
            "Remove a tap",
            [Edit::RemoveRingNote {
                chart: "ring".into(),
                id: taps[1],
            }],
        )
        .expect("a removal");

    let restored = preview.leave(project.document());
    assert!(!restored.chart_gone);
    assert_eq!(restored.view.selection.ring_notes, vec![taps[0]]);
    assert_eq!(restored.dropped.ring_notes, vec![taps[1]]);
    assert_eq!((restored.view.cursor, restored.view.zoom), (12.5, 3.0));
}

#[test]
fn leaving_a_preview_checks_lines_and_line_notes() {
    use crate::clipboard::Selection;
    use crate::workbench::{Mode, Start};

    let mut project = project();
    let ids = project
        .apply(
            "A line",
            [Edit::AddLine {
                chart: "lines".into(),
                line: line(None, vec![line_note(0, 0.0), line_note(1, 0.0)]),
            }],
        )
        .expect("a line");
    let (line_id, notes) = (ids[0], &ids[1..]);
    let selection = Selection {
        ring_notes: vec![ObjectId(99)],
        lines: vec![line_id, ObjectId(98)],
        line_notes: notes.to_vec(),
    };
    let preview = view("lines", selection)
        .preview(Mode::Play, Start::At { seconds: 3.0 })
        .expect("a preview");
    assert_eq!(preview.start, 3.0);
    project
        .apply(
            "Remove a note",
            [Edit::RemoveLineNote {
                chart: "lines".into(),
                id: notes[0],
            }],
        )
        .expect("a removal");

    let restored = preview.leave(project.document());
    assert_eq!(restored.view.selection.lines, vec![line_id]);
    assert_eq!(restored.view.selection.line_notes, vec![notes[1]]);
    assert_eq!(
        restored.dropped,
        Selection {
            ring_notes: vec![ObjectId(99)],
            lines: vec![ObjectId(98)],
            line_notes: vec![notes[0]],
        }
    );
}

#[test]
fn leaving_a_preview_of_a_removed_chart_opens_nothing() {
    use crate::clipboard::Selection;
    use crate::workbench::{Mode, Start};

    let mut project = project();
    let taps = project.apply("A tap", [add_tap("ring", 1, 0)]).expect("a tap");
    let preview = view(
        "ring",
        Selection {
            ring_notes: taps.clone(),
            ..Default::default()
        },
    )
    .preview(Mode::Play, Start::Cursor)
    .expect("a preview");
    assert_eq!(preview.start, 12.5);
    project
        .apply("Remove the chart", [Edit::RemoveChart { chart: "ring".into() }])
        .expect("a removal");

    let restored = preview.leave(project.document());
    assert!(restored.chart_gone);
    assert_eq!(restored.view.chart, None);
    assert_eq!(restored.view.selection, Selection::default());
    assert_eq!(restored.dropped.ring_notes, taps);
}

#[test]
fn a_preview_needs_a_view_it_can_show_and_a_real_start() {
    use crate::clipboard::Selection;
    use crate::workbench::{Mode, Start, WorkbenchError};

    let good = view("ring", Selection::default());
    let mut bad = good.clone();
    bad.cursor = -1.0;
    assert_eq!(
        bad.preview(Mode::Play, Start::Beginning),
        Err(WorkbenchError::Cursor(-1.0))
    );
    let mut bad = good.clone();
    bad.zoom = 0.0;
    assert_eq!(bad.check(), Err(WorkbenchError::Zoom(0.0)));
    assert!(matches!(
        good.preview(Mode::Play, Start::At { seconds: f64::NAN }),
        Err(WorkbenchError::Start(_))
    ));
    let json = serde_json::to_string(&Start::At { seconds: 2.0 }).expect("json");
    assert_eq!(json, r#"{"from":"at","seconds":2.0}"#);
}

#[test]
fn charts_move_to_another_place_in_the_list() {
    let mut project = project();
    project
        .apply(
            "Add",
            [Edit::AddChart(Box::new(Chart::new("third", Rational::from(120))))],
        )
        .expect("applies");
    let order =
        |project: &Project| -> Vec<String> { project.document().charts.iter().map(|chart| chart.id.clone()).collect() };
    project
        .apply(
            "Move",
            [Edit::MoveChart {
                chart: "third".into(),
                index: 0,
            }],
        )
        .expect("applies");
    assert_eq!(order(&project), ["third", "ring", "lines"]);
    project
        .apply(
            "Move",
            [Edit::MoveChart {
                chart: "third".into(),
                index: 99,
            }],
        )
        .expect("applies");
    assert_eq!(order(&project), ["ring", "lines", "third"]);
    project.undo();
    assert_eq!(order(&project), ["third", "ring", "lines"]);
    project.undo();
    assert_eq!(order(&project), ["ring", "lines", "third"]);
    assert_eq!(
        project.apply(
            "Move",
            [Edit::MoveChart {
                chart: "missing".into(),
                index: 0
            }]
        ),
        Err(EditError::ChartNotFound("missing".into()))
    );
}

#[test]
fn edits_that_change_nothing_record_no_step() {
    let mut project = project();
    let ids = project
        .apply(
            "Add",
            [
                add_tap("ring", 1, 1),
                Edit::AddLine {
                    chart: "lines".into(),
                    line: line(None, vec![line_note(2, 0.5)]),
                },
            ],
        )
        .expect("applies");
    let before = project.document().clone();
    let note = project.ring_note("ring", ids[0]).expect("the tap").clone();
    let added = project.document().charts[1].lines.as_ref().expect("lines").lines[0].clone();
    let chart = &project.document().charts[0];
    let same = [
        Edit::SetMetadata(project.document().metadata.clone()),
        Edit::SetTiming {
            chart: "ring".into(),
            timing: chart.timing.clone(),
            shared: false,
        },
        Edit::SetChartInfo {
            chart: "ring".into(),
            info: ChartInfo::of(chart),
        },
        Edit::SetSpeedChanges {
            chart: "ring".into(),
            speed_changes: Vec::new(),
        },
        Edit::UpdateRingNote {
            chart: "ring".into(),
            note,
        },
        Edit::UpdateLine {
            chart: "lines".into(),
            line: added.clone(),
        },
        Edit::UpdateLineNote {
            chart: "lines".into(),
            note: added.notes[0].clone(),
        },
        Edit::ReplaceChart(Box::new(project.document().charts[1].clone())),
    ];
    assert_eq!(project.apply("Same", same), Ok(Vec::new()));
    assert_eq!(project.document(), &before);
    assert_eq!(
        project.undo().as_deref(),
        Some("Add"),
        "the step that changed nothing left no undo step"
    );
    assert!(!project.can_undo());
}

#[test]
fn a_step_keeps_the_edits_that_changed_something() {
    let mut project = project();
    let ids = project.apply("Add", [add_tap("ring", 1, 1)]).expect("applies");
    let before = project.document().clone();
    let note = project.ring_note("ring", ids[0]).expect("the tap").clone();
    let mut later = note.clone();
    later.beat = Rational::from(3);
    project
        .apply(
            "Move",
            [
                Edit::UpdateRingNote {
                    chart: "ring".into(),
                    note: note.clone(),
                },
                Edit::UpdateRingNote {
                    chart: "ring".into(),
                    note: later,
                },
            ],
        )
        .expect("applies");
    assert_eq!(ring_beats(&project), vec![(ids[0].0, Rational::from(3))]);
    assert_eq!(project.undo().as_deref(), Some("Move"));
    assert_eq!(project.document(), &before);
}

#[test]
fn empty_speed_changes_on_a_chart_without_a_ring_still_record_the_ring() {
    let mut project = project();
    let before = project.document().clone();
    project
        .apply(
            "Speed",
            [Edit::SetSpeedChanges {
                chart: "lines".into(),
                speed_changes: Vec::new(),
            }],
        )
        .expect("applies");
    assert!(project.document().charts[1].ring.is_some());
    assert_eq!(project.undo().as_deref(), Some("Speed"));
    assert_eq!(project.document(), &before);
}

#[test]
fn a_step_that_puts_things_back_records_nothing() {
    let mut project = project();
    let ids = project.apply("Add", [add_tap("ring", 1, 1)]).expect("applies");
    let before = project.document().clone();
    let mut renamed = before.metadata.clone();
    renamed.title = "Renamed".into();
    project
        .apply(
            "Back and forth",
            [
                Edit::SetMetadata(renamed),
                Edit::SetMetadata(before.metadata.clone()),
                add_tap("ring", 2, 3),
                Edit::RemoveRingNote {
                    chart: "ring".into(),
                    id: ObjectId(ids[0].0 + 1),
                },
            ],
        )
        .expect("applies");
    assert_eq!(project.document(), &before);
    assert_eq!(project.undo().as_deref(), Some("Add"));
}

#[test]
fn the_chart_index_finds_the_first_object_with_an_id() {
    let mut chart = Chart::new("ring", Rational::from(120));
    let ring_note = |id: u64, beat: i64| RingNote {
        id: ObjectId(id),
        ..tap(1, beat)
    };
    chart.ring = Some(urg_urc::ring::RingPlayfield {
        notes: vec![ring_note(1, 0), ring_note(1, 2), ring_note(2, 3)],
        ..Default::default()
    });
    let numbered = |id: u64, notes: Vec<LineNote>| JudgeLine {
        id: ObjectId(id),
        ..line(None, notes)
    };
    let noted = |id: u64| LineNote {
        id: ObjectId(id),
        ..line_note(0, 0.0)
    };
    chart.lines = Some(LinePlayfield {
        lines: vec![
            numbered(5, vec![noted(7)]),
            numbered(5, vec![noted(7)]),
            numbered(6, Vec::new()),
        ],
        ..Default::default()
    });
    let index = crate::lookup::ChartIndex::new(&chart);
    assert_eq!(index.ring_note(ObjectId(1)).map(|note| note.beat), Some(Rational::ZERO));
    assert_eq!(
        index.ring_note(ObjectId(2)).map(|note| note.beat),
        Some(Rational::from(3))
    );
    assert!(index.ring_note(ObjectId(9)).is_none());
    let lines = &chart.lines.as_ref().expect("lines").lines;
    assert!(
        index
            .line(ObjectId(5))
            .is_some_and(|line| std::ptr::eq(line, &lines[0]))
    );
    let (owner, found) = index.line_note(ObjectId(7)).expect("the line note");
    assert!(std::ptr::eq(owner, &lines[0]) && std::ptr::eq(found, &lines[0].notes[0]));
    assert!(index.line(ObjectId(6)).is_some_and(|line| line.notes.is_empty()));
    assert!(index.line_note(ObjectId(5)).is_none());
}
