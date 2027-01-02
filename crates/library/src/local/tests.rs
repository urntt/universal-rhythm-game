use super::*;
use urg_urc::ChartFormat;

const CHART: &[u8] = b"&title=Song\n&artist=Composer\n&inote_2=(120){4}1,2,E\n&inote_5=(120){4}2,3,E\n";

fn package() -> Package {
    Package::new(
        vec![
            File::describe("notes.txt", CHART),
            File::describe("music.ogg", b"music"),
            File::describe("art/cover.png", b"cover"),
        ],
        None,
    )
    .unwrap()
}

fn opened() -> Entry {
    let doc = urg_format_simai::Simai.import(CHART).unwrap().document;
    assert_eq!(doc.charts.len(), 2);
    Entry::opened(package(), &doc, "simai", "local", &doc.charts[0].id, 1234).unwrap()
}

#[test]
fn building_the_catalog_can_stop_between_levels_without_publishing_a_partial_card() {
    let doc = urg_format_simai::Simai.import(CHART).unwrap().document;
    for stop in [1, 2] {
        let mut calls = 0;
        let template = EntryTemplate::try_new(&doc, "simai", || {
            calls += 1;
            if calls == stop { Err("replaced") } else { Ok(()) }
        });
        assert_eq!(template.unwrap_err(), "replaced");
        assert_eq!(calls, stop);
    }
}

#[test]
fn sharing_level_summaries_does_not_copy_a_previous_visits_history_or_preferences() {
    let mut doc = urg_format_simai::Simai.import(CHART).unwrap().document;
    let levels = Card::of("example", &doc, "simai", 0).levels;
    doc.metadata.title.clear();
    let template = EntryTemplate::new(&doc, "simai");
    let mut first = template.opened(package(), "local", "basic", 10).unwrap();
    assert_eq!(first.card.title, "notes.txt");
    first.card.favorite = true;
    first.managed = true;
    first.set_visual_offset_ms(42).unwrap();
    first.card.levels.clear();
    let next = template.opened(package(), "official", "master", 23).unwrap();
    assert_eq!(next.card.levels, levels);
    assert_eq!(next.selected, "master");
    assert_eq!(next.card.source, "official");
    assert_eq!(next.last_opened, Some(23));
    assert_eq!(next.card.added_at, 23);
    assert!(!next.managed && !next.card.favorite && next.visual_offsets_ms.is_empty());
    assert_eq!(
        next,
        Entry::opened(package(), &doc, "simai", "official", "master", 23).unwrap()
    );
    assert!(matches!(
        template.opened(package(), "local", "unknown", 42),
        Err(Error::Difficulty)
    ));
    let mut broken = package();
    broken.files.clear();
    assert!(matches!(
        template.opened(broken, "local", "basic", 1),
        Err(Error::Files)
    ));
}

#[test]
fn checking_an_original_can_stop_inside_one_file_without_describing_a_prefix() {
    let contents = (0..2 * HASH_CHUNK_BYTES + 3).map(|i| i as u8).collect::<Vec<_>>();
    let mut checks = 0;
    let stopped = File::try_describe("input", &contents, || {
        checks += 1;
        if checks == 2 { Err("stopped") } else { Ok(()) }
    });
    assert_eq!(stopped, Err("stopped"));
    assert_eq!(checks, 2);
    for bytes in [b"".as_slice(), &contents[..HASH_CHUNK_BYTES], &contents] {
        let file = File::try_describe("input", bytes, || Ok::<_, ()>(())).unwrap();
        assert_eq!(file, File::describe("input", bytes));
        assert!(file.matches(bytes));
        assert_eq!(file.hash, sha256_hex(bytes));
    }
}

#[test]
fn picker_order_does_not_change_the_identity_but_roles_names_and_content_do() {
    let package = package();
    let key = package.key().unwrap();
    let mut files = package.files.clone();
    files.swap(1, 2);
    assert_eq!(Package::new(files.clone(), None).unwrap().key().unwrap(), key);
    files.swap(0, 1);
    assert_ne!(Package::new(files, None).unwrap().key().unwrap(), key);
    let mut changed = package.clone();
    changed.files[2].name = "song.ogg".into();
    assert_ne!(changed.key().unwrap(), key);
    changed.files[2] = File::describe("music.ogg", b"other");
    assert_ne!(changed.key().unwrap(), key);
    assert!(!changed.files[2].matches(b"music"));
    assert!(changed.files[2].matches(b"other"));
    assert_ne!(
        Package::new(package.files, Some("5".into())).unwrap().key().unwrap(),
        key
    );
}

#[test]
fn malformed_file_references_cannot_be_used_as_storage_keys() {
    assert!(Package::new(Vec::new(), None).is_err());
    let mut original = package().files;
    for name in [
        "",
        ".",
        "..",
        "a/../b",
        "/root",
        "p//q",
        "C:/foo",
        "a\\b",
        "a\0b",
        "music.ogg",
    ] {
        original[0].name = name.into();
        assert!(Package::new(original.clone(), None).is_err());
    }
    let mut data = package();
    data.files[1].hash = "../bad".to_owned();
    assert!(data.key().is_err());
    let mut data = package();
    data.files[1].bytes = u64::MAX;
    assert!(data.key().is_err());
    assert_eq!(data.bytes(), None);
}

#[test]
fn a_backup_fills_missing_ring_mappings_without_overwriting_the_local_choice() {
    let mut entry = opened();
    let mut incoming = opened();
    entry
        .edit_overrides(|row| {
            row.ring_flicks = Some(RingFlicks::Tap);
            row.slide_style = Some(SlideStyle::Floating);
            row.path_flick = Some(PathFlick::None);
        })
        .unwrap();
    incoming
        .edit_overrides(|row| {
            row.ring_flicks = Some(RingFlicks::BreakEx);
            row.ring_drags = Some(RingDrags::Tap);
            row.ring_lanes = Some(RingLanes::Line);
            row.path_flick = Some(PathFlick::Start);
            row.drag_flick = Some(DragFlick::Head);
        })
        .unwrap();
    entry
        .edit_overrides(|row| row.fill_missing(incoming.overrides()))
        .unwrap();
    let json = serde_json::to_string(&entry).unwrap();
    let saved: Entry = serde_json::from_str(&json).unwrap();
    assert_eq!(saved.overrides().ring_flicks, Some(RingFlicks::Tap));
    assert_eq!(saved.overrides().ring_drags, Some(RingDrags::Tap));
    assert_eq!(saved.overrides().ring_lanes, Some(RingLanes::Line));
    assert_eq!(saved.overrides().slide_style, Some(SlideStyle::Floating));
    assert_eq!(saved.overrides().path_flick, Some(PathFlick::None));
    assert_eq!(saved.overrides().drag_flick, Some(DragFlick::Head));
    assert!(serde_json::from_str::<ViewOverrides>(r#"{"path_flick":"head"}"#).is_err());
    assert!(serde_json::from_str::<ViewOverrides>(r#"{"drag_flick":"start"}"#).is_err());
    assert!(serde_json::from_str::<ViewOverrides>(r#"{"ring_drags":"hold"}"#).is_err());
}

#[test]
fn music_adjustments_round_trip_independently_and_reject_out_of_range_backups() {
    let mut entry = opened();
    for offset in [-100, -23, 0, 17, 100] {
        entry.edit_overrides(|row| row.music_offset = Some(offset)).unwrap();
        let saved: Entry = serde_json::from_slice(&serde_json::to_vec(&entry).unwrap()).unwrap();
        let mut copy = ViewOverrides::default();
        copy.fill_missing(saved.overrides());
        assert_eq!(copy.music_offset, Some(offset));
        copy.fill_missing(ViewOverrides {
            music_offset: Some(1),
            ..Default::default()
        });
        assert_eq!(copy.music_offset, Some(offset));
    }
    for bad in [-101, 101, i8::MIN] {
        assert!(entry.edit_overrides(|row| row.music_offset = Some(bad)).is_err());
        assert_eq!(entry.overrides().music_offset, Some(100));
    }
}

#[test]
fn a_disabled_loudness_override_survives_saving_and_only_fills_missing_choices() {
    let mut entry = opened();
    entry.edit_overrides(|row| row.normalize_music = Some(false)).unwrap();
    let saved: Entry = serde_json::from_slice(&serde_json::to_vec(&entry).unwrap()).unwrap();
    let mut merged = ViewOverrides::default();
    assert_eq!(merged.normalize_music, None);
    merged.fill_missing(saved.overrides());
    assert_eq!(merged.normalize_music, Some(false));
    merged.fill_missing(ViewOverrides {
        normalize_music: Some(true),
        music_offset: Some(5),
        ..Default::default()
    });
    assert_eq!(merged.normalize_music, Some(false));
    assert_eq!(merged.music_offset, Some(5));
}

#[test]
fn chart_backgrounds_validate_percentages_and_keep_explicit_video_choices_when_merging() {
    let mut entry = opened();
    entry.edit_overrides(|row| row.skip_video = Some(false)).unwrap();
    for invalid in [f64::NAN, f64::INFINITY, -0.01, 100.01] {
        assert!(entry.edit_overrides(|row| row.brightness = Some(invalid)).is_err());
        assert_eq!(entry.overrides().brightness, None);
    }
    entry
        .edit_overrides(|row| {
            row.fill_missing(ViewOverrides {
                brightness: Some(36.5),
                skip_video: Some(true),
                ..Default::default()
            })
        })
        .unwrap();
    let saved: Entry = serde_json::from_slice(&serde_json::to_vec(&entry).unwrap()).unwrap();
    assert_eq!(saved.overrides().brightness, Some(36.5));
    assert_eq!(saved.overrides().skip_video, Some(false));
    for valid in [0.0, 100.0] {
        entry.edit_overrides(|row| row.brightness = Some(valid)).unwrap();
    }
}

#[test]
fn overriding_a_view_keeps_explicit_defaults_and_clearing_the_last_field_restores_inheritance() {
    let mut entry = opened();
    let original = entry.selected.clone();
    let old = serde_json::to_string(&entry).unwrap();
    assert!(!old.contains("view_overrides"));
    assert_eq!(
        serde_json::from_str::<Entry>(&old).unwrap().overrides(),
        ViewOverrides::default()
    );
    entry.edit_overrides(|p| p.scroll = Some(1.0)).unwrap();
    entry.edit_overrides(|p| p.touch_line = Some(false)).unwrap();
    entry.selected = entry.ids[1].clone();
    assert_eq!(entry.overrides(), ViewOverrides::default());
    let mut stored: Entry = serde_json::from_slice(&serde_json::to_vec(&entry).unwrap()).unwrap();
    assert!(stored.clear_recent());
    stored.selected = original.clone();
    assert_eq!(stored.overrides().scroll, Some(1.0));
    stored.edit_overrides(|p| p.scroll = None).unwrap();
    assert_eq!(stored.overrides().touch_line, Some(false));
    for invalid in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(stored.edit_overrides(|p| p.touch_speed = Some(invalid)).is_err());
        assert_eq!(stored.overrides().touch_speed, None);
    }
    stored.edit_overrides(|p| p.touch_line = None).unwrap();
    assert!(!stored.clear_recent());
    assert!(!serde_json::to_string(&stored).unwrap().contains("view_overrides"));
    stored.view_overrides.insert(original, ViewOverrides::default());
    assert!(matches!(stored.check(), Err(Error::ViewOverrides)));
    stored.view_overrides.clear();
    stored.selected = "absent".into();
    assert!(stored.edit_overrides(|p| p.ring_speed = Some(5.0)).is_err());
    assert!(stored.view_overrides.is_empty());
}

#[test]
fn unfinished_positions_follow_difficulty_and_clear_with_history() {
    let mut entry = opened();
    assert!(!serde_json::to_string(&entry).unwrap().contains("resume_seconds"));
    let first = entry.selected.clone();
    entry.resume_seconds.insert(first.clone(), 42.0);
    assert_eq!(entry.resume_position(0.0, 45.0), Some(42.0));
    assert_eq!(entry.resume_position(0.0, 42.0), None);
    assert_eq!(entry.resume_position(42.0, 45.0), None);
    entry.selected = entry.ids[1].clone();
    assert_eq!(entry.resume_position(0.0, 45.0), None);
    entry.resume_seconds.insert(entry.selected.clone(), -1.0);
    assert_eq!(entry.resume_position(-2.0, 45.0), Some(-1.0));
    let mut saved: Entry = serde_json::from_slice(&serde_json::to_vec(&entry).unwrap()).unwrap();
    saved.check().unwrap();
    assert!(!saved.clear_recent());
    assert!(saved.resume_seconds.is_empty());
    saved.resume_seconds.insert(first.clone(), 42.0);
    assert!(matches!(saved.check(), Err(Error::Resume)));
    entry.resume_seconds.insert(first, f64::NAN);
    assert!(matches!(entry.check(), Err(Error::Resume)));
    entry.resume_seconds.clear();
    entry.resume_seconds.insert("other".into(), 1.0);
    assert!(matches!(entry.check(), Err(Error::Resume)));
}

#[test]
fn visual_offsets_are_sparse_per_difficulty_and_survive_history_cleanup() {
    let mut entry = opened();
    let old = serde_json::to_string(&entry).unwrap();
    assert!(!old.contains("visual_offsets_ms"));
    assert_eq!(serde_json::from_str::<Entry>(&old).unwrap().visual_offset_ms(), 0);

    let key = entry.card.id.clone();
    entry.set_visual_offset_ms(-123).unwrap();
    entry.selected = entry.ids[1].clone();
    assert_eq!(entry.visual_offset_ms(), 0);
    entry.set_visual_offset_ms(50).unwrap();
    let mut loaded: Entry = serde_json::from_str(&serde_json::to_string(&entry).unwrap()).unwrap();
    loaded.check().unwrap();
    assert!(loaded.clear_recent());
    assert_eq!(loaded.card.id, key);
    assert_eq!(loaded.visual_offset_ms(), 50);
    loaded.set_visual_offset_ms(0).unwrap();
    assert!(loaded.clear_recent());
    loaded.selected = loaded.ids[0].clone();
    assert_eq!(loaded.visual_offset_ms(), -123);
    loaded.set_visual_offset_ms(0).unwrap();
    assert!(!loaded.clear_recent());
    assert!(!serde_json::to_string(&loaded).unwrap().contains("visual_offsets_ms"));
}

#[test]
fn invalid_chart_offsets_do_not_replace_previous_values_or_pass_validation() {
    let mut entry = opened();
    let limit = (urg_playback::MAX_OFFSET * 1000.0) as i32;
    for ms in [limit, -limit] {
        entry.set_visual_offset_ms(ms).unwrap();
        entry.check().unwrap();
    }
    for ms in [i32::MIN, -limit - 1, limit + 1, i32::MAX] {
        assert!(entry.set_visual_offset_ms(ms).is_err());
        assert_eq!(entry.visual_offset_ms(), -limit);
        let mut invalid = entry.clone();
        invalid.visual_offsets_ms.insert(invalid.selected.clone(), ms);
        assert!(matches!(invalid.check(), Err(Error::VisualOffset)));
    }
    entry.visual_offsets_ms.insert("absent".into(), 5);
    assert!(matches!(entry.check(), Err(Error::VisualOffset)));
}

#[test]
fn each_level_recovers_its_own_marks_after_a_json_round_trip() {
    let mut entry = opened();
    let mut first = Bookmarks::new();
    first.add(0.3, "verse").unwrap();
    entry.set_bookmarks(&first);
    entry.selected = entry.ids[1].clone();
    assert!(entry.bookmarks().unwrap().list().is_empty());
    let mut second = Bookmarks::new();
    second.add(0.8, "chorus").unwrap();
    entry.set_bookmarks(&second);
    let json = serde_json::to_string(&entry).unwrap();
    let mut loaded: Entry = serde_json::from_str(&json).unwrap();
    loaded.check().unwrap();
    assert_eq!(loaded.bookmarks().unwrap(), second);
    loaded.set_bookmarks(&Bookmarks::new());
    assert!(loaded.clear_recent());
    loaded.selected = loaded.ids[0].clone();
    assert_eq!(loaded.bookmarks().unwrap(), first);
    loaded.set_bookmarks(&Bookmarks::new());
    assert!(!loaded.clear_recent());
}

#[test]
fn clearing_history_does_not_evict_a_favorite_or_an_original() {
    let mut entry = opened();
    assert!(!entry.managed);
    assert_eq!(entry.last_opened, Some(1234));
    entry.card.favorite = true;
    assert!(entry.clear_recent());
    assert_eq!(entry.last_opened, None);
    entry.card.favorite = false;
    entry.managed = true;
    assert!(entry.clear_recent());
}

#[test]
fn validate_identity_selected_level_and_mark_order_separately() {
    let entry = opened();
    let mut bad = entry.clone();
    bad.card.id.push('0');
    assert!(matches!(bad.check(), Err(Error::Key)));
    let mut bad = entry.clone();
    bad.selected = "missing".into();
    assert!(matches!(bad.check(), Err(Error::Difficulty)));
    let mut bad = entry.clone();
    bad.ids[1] = bad.ids[0].clone();
    assert!(matches!(bad.check(), Err(Error::Difficulty)));
    let mark = |position| Bookmark {
        position,
        label: String::new(),
    };
    for list in [
        vec![mark(f64::NAN)],
        vec![mark(1.0), mark(0.0)],
        vec![mark(0.0), mark(SAME_BOOKMARK)],
    ] {
        let mut bad = entry.clone();
        bad.marks.insert(bad.selected.clone(), list);
        assert!(matches!(bad.check(), Err(Error::Bookmarks)));
    }
    let mut bad = entry;
    bad.marks.insert("absent".into(), vec![mark(0.0)]);
    assert!(matches!(bad.check(), Err(Error::Bookmarks)));
}
