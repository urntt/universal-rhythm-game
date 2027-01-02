use std::collections::BTreeMap;
use std::io::Cursor;

use urg_format_simai::Simai;
use urg_library::local::{File, Package};
use urg_playback::{Bookmark, Bookmarks};
use urg_urc::ChartFormat;
use urg_urc::package::{ArchiveFiles, write_entries};

use super::*;

const CHART: &[u8] = b"&title=Pulse\n&artist=Composer\n&inote_2=(120){4}1,2,E\n&inote_5=(120){4}2,3,E\n";
const MUSIC: &[u8] = b"original audio";
const INDEX_ONLY: Selection = Selection {
    settings: false,
    library: true,
    originals: false,
    ..Selection::STANDARD
};
const FILES_ONLY: Selection = Selection {
    settings: false,
    library: false,
    originals: true,
    ..Selection::STANDARD
};

fn entry(name: &str) -> Entry {
    let doc = Simai.import(CHART).unwrap().document;
    let package = Package::new(
        vec![File::describe(name, CHART), File::describe("track.ogg", MUSIC)],
        None,
    )
    .unwrap();
    let mut record = Entry::opened(package, &doc, "simai", "local", &doc.charts[0].id, 10).unwrap();
    record.managed = true;
    record.card.favorite = true;
    record
}

fn vector() -> serde_json::Value {
    serde_json::from_str(include_str!("../../tests/backup-vector.json")).unwrap()
}

fn preferences() -> Preferences {
    serde_json::from_value(vector()["preferences"].take()).unwrap()
}

fn write(plan: Export) -> Vec<u8> {
    let mut writer = plan.begin(Cursor::new(Vec::new())).unwrap();
    while let Some(original) = writer.next_original() {
        let data = if original.hash == sha256_hex(MUSIC) {
            MUSIC
        } else {
            CHART
        };
        writer.append(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn full(entries: &[Entry]) -> Vec<u8> {
    write(Export::plan(12, Selection::STANDARD, Some(&preferences()), entries, &[]).unwrap())
}

fn open(data: &[u8]) -> Chain<Cursor<&[u8]>> {
    Chain::open([Cursor::new(data)]).unwrap()
}

fn rewrite(data: &[u8], change: impl FnOnce(&mut BTreeMap<String, Vec<u8>>)) -> Vec<u8> {
    let mut zip = ArchiveFiles::open(Cursor::new(data), limits()).unwrap();
    let mut map = zip
        .names()
        .into_iter()
        .map(|name| {
            let data = zip.read(&name).unwrap();
            (name, data)
        })
        .collect();
    change(&mut map);
    let mut out = Cursor::new(Vec::new());
    write_entries(map, &mut out).unwrap();
    out.into_inner()
}

#[test]
fn a_full_backup_round_trips_and_deduplicates_files_across_cards() {
    let first = entry("one.txt");
    let second = entry("two.txt");
    let data = full(&[first.clone(), second.clone()]);
    assert_eq!(full(&[second.clone(), first.clone()]), data);
    let mut chain = open(&data);
    assert_eq!(chain.available(), Selection::STANDARD);
    assert_eq!(chain.manifests()[0].files.len(), 4);
    let snapshot = chain.snapshot(Selection::STANDARD).unwrap();
    assert_eq!(snapshot.preferences, Some(preferences()));
    assert_eq!(snapshot.originals.len(), 2);
    assert_eq!(chain.original(&sha256_hex(CHART)).unwrap(), CHART);
    assert_eq!(chain.original(&sha256_hex(MUSIC)).unwrap(), MUSIC);
    assert!(chain.original("../missing").is_err());
    let restored = merge(&[], &snapshot.entries.unwrap(), &snapshot.originals).unwrap();
    assert_eq!(restored.added, 2);
    assert!(restored.entries.contains(&first) && restored.entries.contains(&second));
    assert_eq!(restored.missing, 0);
}

#[test]
fn missing_counts_use_verified_files_even_for_packages_already_managed_locally() {
    let entries = [entry("one.txt"), entry("two.txt")];
    let data = full(&entries);
    let files = open(&data).snapshot(FILES_ONLY).unwrap().originals;
    assert_eq!(files.len(), 2);
    let restored = merge(&entries, &entries, &files[..1]).unwrap();
    assert_eq!(restored.matched, 2);
    assert_eq!(restored.missing, 2);
    let mut expected = entries.clone();
    expected[0].managed = false;
    assert_eq!(merge(&entries, &entries[..1], &[]).unwrap().entries, expected);
    expected[1].managed = false;
    assert_eq!(restored.entries, expected);
    assert_eq!(merge(&restored.entries, &[], &files).unwrap().entries, entries);
    assert_eq!(merge(&entries, &entries, &files).unwrap().missing, 0);
    assert_eq!(merge(&entries, &[], &[]).unwrap().missing, 0);

    let mut preview = entries[0].clone();
    preview.managed = false;
    let unverified = merge(&entries, &[preview], &[]).unwrap();
    assert_eq!(unverified.missing, 0);
    assert_eq!(unverified.entries, entries);
    let mut inconsistent = files;
    inconsistent[0].bytes += 1;
    assert!(matches!(
        merge(&entries, &entries, &inconsistent),
        Err(Error::Integrity)
    ));
}

#[test]
fn index_only_archive_excludes_originals_and_files_only_reconnects_them() {
    let entries = [entry("song.txt")];
    let data = write(Export::plan(1, INDEX_ONLY, None, &entries, &[]).unwrap());
    let mut index = open(&data);
    assert_eq!(index.available(), INDEX_ONLY);
    let names = ArchiveFiles::open(Cursor::new(&data), limits()).unwrap().names();
    assert_eq!(names, [HEADER, LIBRARY]);
    assert!(index.original(&sha256_hex(MUSIC)).is_err());
    assert!(index.snapshot(Selection::STANDARD).is_err());
    let snapshot = index.snapshot(INDEX_ONLY).unwrap();
    assert!(snapshot.preferences.is_none() && snapshot.originals.is_empty());
    let partial = merge(&[], &snapshot.entries.unwrap(), &[]).unwrap();
    assert_eq!(partial.missing, 1);
    assert!(!partial.entries[0].managed);
    assert!(partial.entries[0].card.favorite);

    let files = write(Export::plan(2, FILES_ONLY, None, &entries, &[]).unwrap());
    let snapshot = open(&files).snapshot(FILES_ONLY).unwrap();
    assert!(snapshot.entries.is_none());
    assert_eq!(
        merge(&partial.entries, &[], &snapshot.originals).unwrap().entries,
        entries
    );
    let fewer = merge(&partial.entries, &[], &snapshot.originals[..1]).unwrap();
    assert!(!fewer.entries[0].managed);
}

#[test]
fn companion_files_only_reconnect_local_packages_touched_by_an_original() {
    let mut first = entry("one.txt");
    first.managed = false;
    let mut second = entry("two.txt");
    second.managed = false;
    let mut unrelated = entry("other.txt");
    unrelated.managed = false;
    unrelated.package.files = vec![File::describe("other.txt", MUSIC)];
    unrelated.card.id = unrelated.package.key().unwrap();
    let local = [first, second, unrelated];
    let chart = Original {
        hash: sha256_hex(CHART),
        bytes: CHART.len() as u64,
    };
    let music = Original {
        hash: sha256_hex(MUSIC),
        bytes: MUSIC.len() as u64,
    };
    let supplied = std::slice::from_ref(&chart);
    let companions = companion_files(&local, supplied).unwrap();
    assert_eq!(companions, std::slice::from_ref(&music));
    assert!(companion_files(&local, &[]).unwrap().is_empty());
    assert!(companion_files(&[entry("saved.txt")], supplied).unwrap().is_empty());
    let files = merge_with_companions(&local, &[], supplied, &companions).unwrap();
    assert_eq!(
        files.entries.iter().map(|e| e.managed).collect::<Vec<_>>(),
        [true, true, false]
    );
    let empty = merge_with_companions(&local, &[], &[], &companions).unwrap();
    assert_eq!(empty.entries, local);
    let incomplete = merge_with_companions(&[], &local, supplied, &companions).unwrap();
    assert_eq!(incomplete.entries, local);
    let mut damaged = music;
    damaged.bytes += 1;
    assert!(matches!(
        merge_with_companions(&local, &[], supplied, &[damaged]),
        Err(Error::Integrity)
    ));
    let mut conflict = local;
    conflict[0].package.files[1].bytes += 1;
    assert!(matches!(companion_files(&conflict, supplied), Err(Error::Integrity)));
}

#[test]
fn increment_chain_is_order_independent_and_carries_unselected_categories_forward() {
    let mut records = [entry("song.txt")];
    let base = full(&records);
    let initial = open(&base);
    records[0].selected = records[0].ids[1].clone();
    let delta = Export::plan(14, INDEX_ONLY, None, &records, initial.manifests()).unwrap();
    assert!(delta.originals().is_empty());
    let delta = write(delta);
    let mut chain = Chain::open([Cursor::new(&delta), Cursor::new(&base)]).unwrap();
    let snapshot = chain.snapshot(Selection::STANDARD).unwrap();
    assert_eq!(snapshot.entries.unwrap(), records);
    assert_eq!(snapshot.preferences, Some(preferences()));
    assert_eq!(chain.original(&sha256_hex(CHART)).unwrap(), CHART);

    let tail = write(Export::plan(15, FILES_ONLY, None, &[], chain.manifests()).unwrap());
    let mut latest = Chain::open([Cursor::new(&tail), Cursor::new(&base), Cursor::new(&delta)]).unwrap();
    let snapshot = latest.snapshot(Selection::STANDARD).unwrap();
    assert!(snapshot.originals.is_empty());
    assert!(latest.original(&sha256_hex(CHART)).is_err());
    assert_eq!(latest.manifests()[2].removed.len(), 2);
    assert!(Chain::open([Cursor::new(&tail), Cursor::new(&base)]).is_err());
    assert!(Chain::open([Cursor::new(&delta)]).is_err());
    let fork = write(Export::plan(16, INDEX_ONLY, None, &records, initial.manifests()).unwrap());
    assert!(Chain::open([Cursor::new(&base), Cursor::new(&fork), Cursor::new(&delta)]).is_err());
    assert!(Chain::open([Cursor::new(&base), Cursor::new(&base)]).is_err());
}

#[test]
fn a_writer_cannot_publish_missing_changed_or_extra_originals() {
    let entries = [entry("chart.txt")];
    let start = || {
        Export::plan(12, FILES_ONLY, None, &entries, &[])
            .unwrap()
            .begin(Cursor::new(Vec::new()))
            .unwrap()
    };
    let mut writer = start();
    assert!(writer.append(b"other").is_err());
    assert!(writer.finish().is_err());
    let mut writer = start();
    while let Some(file) = writer.next_original() {
        let content = if file.hash == sha256_hex(CHART) { CHART } else { MUSIC };
        writer.append(content).unwrap();
    }
    assert!(writer.append(b"extra").is_err());
}

#[test]
fn corrupt_or_unexpected_content_never_passes_verification() {
    let data = full(&[entry("chart.txt")]);
    let extra = rewrite(&data, |files| {
        files.insert("extra".into(), vec![0]);
    });
    assert!(Chain::open([Cursor::new(extra)]).is_err());
    let missing = rewrite(&data, |files| {
        files.remove(LIBRARY);
    });
    assert!(Chain::open([Cursor::new(missing)]).is_err());
    let bad_header = rewrite(&data, |files| {
        let mut header: Header = serde_json::from_slice(&files[HEADER]).unwrap();
        header.manifest.created_at += 1;
        files.insert(HEADER.to_owned(), serde_json::to_vec(&header).unwrap());
    });
    assert!(Chain::open([Cursor::new(bad_header)]).is_err());
    let damaged = rewrite(&data, |files| {
        files.get_mut(LIBRARY).unwrap()[0] ^= 1;
    });
    assert!(open(&damaged).snapshot(INDEX_ONLY).is_err());
    let damaged = rewrite(&data, |files| {
        files.get_mut(&format!("{ORIGINALS}{}", sha256_hex(MUSIC))).unwrap()[0] ^= 1;
    });
    let mut chain = open(&damaged);
    assert!(chain.snapshot(INDEX_ONLY).is_ok());
    assert!(matches!(chain.original(&sha256_hex(MUSIC)), Err(Error::Integrity)));
}

#[test]
fn merge_keeps_local_visits_and_labels_even_if_the_backup_mark_is_earlier() {
    let mut here = entry("name.txt");
    here.last_opened = Some(25);
    here.card.favorite = false;
    here.managed = false;
    let mut marks = Bookmarks::new();
    marks.add(4.0, "local").unwrap();
    here.set_bookmarks(&marks);
    let mut there = entry("name.txt");
    there.marks.insert(
        there.selected.clone(),
        vec![
            Bookmark {
                position: 2.0,
                label: "second".into(),
            },
            Bookmark {
                position: 3.9995,
                label: "other".into(),
            },
            Bookmark {
                position: 4.0009,
                label: "later".into(),
            },
            Bookmark {
                position: 9.0,
                label: "end".into(),
            },
        ],
    );
    there.selected = there.ids[1].clone();
    let result = merge(&[here.clone()], &[there], &[]).unwrap();
    assert_eq!((result.added, result.matched, result.bookmarks), (0, 1, 2));
    let merged = &result.entries[0];
    assert_eq!(merged.last_opened, Some(25));
    assert_eq!(merged.selected, here.selected);
    assert!(merged.card.favorite);
    let marks = merged.bookmarks().unwrap();
    let labels: Vec<_> = marks.list().iter().map(|mark| &mark.label).collect();
    assert_eq!(labels, ["second", "local", "end"]);
}

#[test]
fn chart_view_restore_fills_only_absent_fields_and_validates_the_players_ranges() {
    let mut local = entry("name.txt");
    local
        .edit_overrides(|p| {
            p.scroll = Some(1.0);
            p.touch_line = Some(false);
        })
        .unwrap();
    let mut source = entry("name.txt");
    source
        .edit_overrides(|p| {
            p.ring_speed = Some(7.25);
            p.scroll = Some(1.5);
            p.touch_line = Some(true);
        })
        .unwrap();
    source.selected = source.ids[1].clone();
    source.edit_overrides(|p| p.touch_speed = Some(8.5)).unwrap();
    let data = full(std::slice::from_ref(&source));
    let incoming = open(&data).snapshot(INDEX_ONLY).unwrap().entries.unwrap();
    let merged = merge(&[local], &incoming, &[]).unwrap();
    let row = &merged.entries[0];
    assert_eq!(row.overrides().ring_speed, Some(7.25));
    assert_eq!(row.overrides().scroll, Some(1.0));
    assert_eq!(row.overrides().touch_line, Some(false));
    assert_eq!(row.view_overrides[&source.selected].touch_speed, Some(8.5));
    assert_eq!(merge(&merged.entries, &incoming, &[]).unwrap().entries, merged.entries);
    assert_eq!(
        merge(&merged.entries, &[entry("name.txt")], &[]).unwrap().entries,
        merged.entries
    );
    source.edit_overrides(|p| p.scroll = Some(99.0)).unwrap();
    assert!(matches!(merge(&[], &[source], &[]), Err(Error::Index)));
}

#[test]
fn library_backup_restores_chart_corrections_without_replacing_local_ones() {
    let mut local = entry("name.txt");
    local.set_visual_offset_ms(-10).unwrap();
    let mut source = entry("name.txt");
    source.set_visual_offset_ms(50).unwrap();
    source.selected = source.ids[1].clone();
    source.set_visual_offset_ms(CHOICES.offset_limit_ms).unwrap();
    let data = full(std::slice::from_ref(&source));
    let snapshot = open(&data).snapshot(INDEX_ONLY).unwrap();
    assert!(snapshot.preferences.is_none());
    let incoming = snapshot.entries.unwrap();
    assert_eq!(incoming, [source.clone()]);
    assert_eq!(merge(&[], &incoming, &[]).unwrap().offsets, 2);
    let merged = merge(&[local], &incoming, &[]).unwrap();
    assert_eq!(merged.offsets, 1);
    assert_eq!(merge(&merged.entries, &incoming, &[]).unwrap().offsets, 0);
    let result = &merged.entries[0];
    assert_eq!(result.visual_offset_ms(), -10);
    assert_eq!(result.visual_offsets_ms[&source.selected], CHOICES.offset_limit_ms);
    assert_eq!(merge(&merged.entries, &incoming, &[]).unwrap().entries, merged.entries);

    for ms in [-CHOICES.offset_limit_ms - 1, CHOICES.offset_limit_ms + 1] {
        source.visual_offsets_ms.insert(source.selected.clone(), ms);
        assert!(matches!(encode_entry(&source), Err(Error::Index)));
        assert!(matches!(merge(&[], &[source.clone()], &[]), Err(Error::Index)));
    }
}

#[test]
fn restore_fills_only_the_nearest_unnamed_bookmark_without_moving_it() {
    let mut here = entry("name.txt");
    let mut there = here.clone();
    let mut marks = Bookmarks::new();
    for at in [5.0, 5.0015, 68.25] {
        marks.add(at, "").unwrap();
    }
    here.set_bookmarks(&marks);
    let mut source = Bookmarks::new();
    source.add(5.0009, "Near second").unwrap();
    source.add(68.25, "副歌").unwrap();
    source.add(72.0, "Bridge").unwrap();
    there.set_bookmarks(&source);
    let incoming = [there];
    let result = merge(&[here], &incoming, &[]).unwrap();
    assert_eq!(result.bookmarks, 1);
    let marks = result.entries[0].bookmarks().unwrap();
    let actual: Vec<_> = marks
        .list()
        .iter()
        .map(|mark| (mark.position, mark.label.as_str()))
        .collect();
    assert_eq!(
        actual,
        [(5.0, ""), (5.0015, "Near second"), (68.25, "副歌"), (72.0, "Bridge")]
    );
    let again = merge(&result.entries, &incoming, &[]).unwrap();
    assert_eq!(again.entries, result.entries);
    assert_eq!(again.bookmarks, 0);
}

#[test]
fn invalid_preferences_and_unusable_indexes_are_rejected_before_writing() {
    let mut bad = preferences();
    bad.offset = CHOICES.offset_limit_ms + 1;
    assert!(matches!(
        Export::plan(1, Selection::STANDARD, Some(&bad), &[], &[]),
        Err(Error::Settings)
    ));
    assert!(Export::plan(1, Selection::default(), None, &[], &[]).is_err());
    let mut record = entry("name.txt");
    assert!(Export::plan(1, INDEX_ONLY, None, &[record.clone(), record.clone()], &[]).is_err());
    record.selected = "missing".into();
    assert!(Export::plan(1, INDEX_ONLY, None, &[record], &[]).is_err());
}

#[test]
fn native_and_web_exports_share_a_manifest_identity() {
    let vector = vector();
    assert_eq!(vector["chart"].as_str().unwrap().as_bytes(), CHART);
    assert_eq!(vector["music"].as_str().unwrap().as_bytes(), MUSIC);
    let data = full(&[entry("maidata.txt")]);
    assert_eq!(open(&data).manifests()[0].id, vector["manifest"]);
}

#[test]
fn the_hud_layout_travels_in_preferences_and_a_place_off_the_panel_is_refused() {
    let older = preferences();
    assert_eq!(older.hud_layout, None);
    let mut json = serde_json::to_value(&older).unwrap();
    assert!(json.get("hudLayout").is_none());
    json["hudLayout"] = serde_json::json!({ "score": [0.25, 0.5], "combo": [0.5, 0.75] });
    let newer: Preferences = serde_json::from_value(json.clone()).unwrap();
    let layout = newer.hud_layout.unwrap();
    assert!(layout.is_moved(crate::hud::Part::Score) && !layout.is_moved(crate::hud::Part::Title));
    assert!(newer.valid());
    assert_eq!(serde_json::to_value(&newer).unwrap()["hudLayout"], json["hudLayout"]);
    // A part docked to a side travels by its side and its place along it.
    json["hudLayout"] = serde_json::json!({ "title": { "side": "left", "at": 0.4 } });
    let docked: Preferences = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(
        docked.hud_layout.unwrap().side(crate::hud::Part::Title),
        Some(crate::hud::Side::Left)
    );
    assert!(docked.valid());
    assert_eq!(serde_json::to_value(&docked).unwrap()["hudLayout"], json["hudLayout"]);
    json["hudLayout"] = serde_json::json!({ "title": { "side": "left", "at": 1.4 } });
    assert!(!serde_json::from_value::<Preferences>(json.clone()).unwrap().valid());
    json["hudLayout"] = serde_json::json!({ "score": [1.5, 0.5] });
    assert!(!serde_json::from_value::<Preferences>(json.clone()).unwrap().valid());
    json["hudLayout"] = serde_json::json!({ "sidebar": [0.5, 0.5] });
    assert!(serde_json::from_value::<Preferences>(json).is_err());
}

#[test]
fn the_touch_line_setting_travels_in_preferences_and_older_backups_leave_it_unset() {
    let older = preferences();
    assert_eq!(older.touch_line, None);
    let mut json = serde_json::to_value(&older).unwrap();
    assert!(json.get("touchLine").is_none());
    json["touchLine"] = serde_json::Value::Bool(true);
    let newer: Preferences = serde_json::from_value(json).unwrap();
    assert_eq!(newer.touch_line, Some(true));
    assert!(newer.valid());
    assert_eq!(serde_json::to_value(&newer).unwrap()["touchLine"], true);
}

#[test]
fn ring_motion_validates_both_preferences_and_individual_difficulty_records() {
    let mut shared = full_preferences();
    assert_eq!((shared.appear_rate, shared.slide_fade_ms), (Some(0.337), Some(-149)));
    let mut legacy = serde_json::to_value(&shared).unwrap();
    legacy
        .as_object_mut()
        .unwrap()
        .retain(|key, _| !matches!(key.as_str(), "appearRate" | "slideFadeMs"));
    let legacy: Preferences = serde_json::from_value(legacy).unwrap();
    assert!(legacy.valid());
    assert_eq!((legacy.appear_rate, legacy.slide_fade_ms), (None, None));

    let mut source = entry("name.txt");
    for (growth, offset, valid) in [
        (0.001, -5000, true),
        (1.0, 5000, true),
        (0.337, 0, true),
        (0.3371, 0, false),
        (1.001, -100, false),
        (0.265, 5001, false),
        (0.265, -5001, false),
    ] {
        shared.appear_rate = Some(growth);
        shared.slide_fade_ms = Some(offset);
        assert_eq!(shared.valid(), valid);
        source
            .edit_overrides(|local| {
                local.appear_rate = Some(growth);
                local.slide_fade_ms = Some(offset);
            })
            .unwrap();
        assert_eq!(encode_entry(&source).is_ok(), valid);
    }
    let mut target = entry("name.txt");
    target.edit_overrides(|local| local.slide_fade_ms = Some(0)).unwrap();
    source.edit_overrides(|local| local.slide_fade_ms = Some(-149)).unwrap();
    let combined = merge(&[target], &[source], &[]).unwrap();
    let restored = combined.entries[0].overrides();
    assert_eq!((restored.appear_rate, restored.slide_fade_ms), (Some(0.265), Some(0)));
}

#[test]
fn note_speeds_travel_in_preferences_typed_values_finer_than_a_step_included() {
    let shared = preferences();
    assert_eq!(
        (shared.ring_speed, shared.touch_speed, shared.scroll),
        (Some(8.25), Some(6.5), 1.5)
    );
    assert!(shared.valid());
    let mut typed = shared.clone();
    typed.ring_speed = Some(8.3);
    typed.scroll = 1.37;
    assert!(typed.valid());
    for (ring, touch, scroll) in [(10.25, 7.5, 1.0), (7.5, 0.5, 1.0), (7.5, 7.5, 4.05), (7.333, 7.5, 1.0)] {
        let mut bad = shared.clone();
        (bad.ring_speed, bad.touch_speed, bad.scroll) = (Some(ring), Some(touch), scroll);
        assert!(!bad.valid(), "{ring} {touch} {scroll}");
    }
    let mut older = serde_json::to_value(&shared).unwrap();
    older
        .as_object_mut()
        .unwrap()
        .retain(|key, _| key != "ringSpeed" && key != "touchSpeed");
    let older: Preferences = serde_json::from_value(older).unwrap();
    assert_eq!((older.ring_speed, older.touch_speed), (None, None));
    assert!(older.valid());
}

/// The shared sample that both hosts export and import, with every portable preference set.
fn full_preferences() -> Preferences {
    let sample: serde_json::Value = serde_json::from_str(include_str!("../../tests/preferences-sample.json")).unwrap();
    serde_json::from_value(sample["preferences"].clone()).unwrap()
}

#[test]
fn the_shared_preferences_sample_sets_every_portable_preference() {
    let sample = full_preferences();
    assert!(sample.valid());
    // Naming every field makes a new preference fail to compile here until the sample, and with it both hosts'
    // backup tests, cover it.
    let Preferences {
        lang: _,
        theme: _,
        strategy,
        rate: _,
        scroll: _,
        ring_speed,
        touch_speed,
        appear_rate,
        slide_fade_ms,
        unit: _,
        music: _,
        normalize_music,
        hits: _,
        hit_levels,
        guide: _,
        pitch: _,
        nightcore: _,
        offset: _,
        brightness,
        auto: _,
        effects: _,
        screen_effects: _,
        contacts: _,
        hud: _,
        wave: _,
        density: _,
        fps: _,
        monitor: _,
        vsync,
        compatibility,
        hide,
        double_pause,
        input_markers,
        reduce_motion,
        touch_line,
        break_flick,
        all_break,
        all_ex,
        all_touch,
        ring_flicks,
        ring_drags,
        ring_lanes,
        slide_style,
        path_flick,
        drag_flick,
        ring_grade,
        line_grade,
        perfect_label,
        break_label,
        hold_label,
        note_filter,
        touch_filter,
        slide_filter,
        break_filter,
        fast_late,
        break_fast_late,
        line_filter,
        line_fade,
        area_feedback,
        touch_radius,
        sensor_style,
        ring_primary,
        ring_secondary,
        ring_center,
        slide_spacing,
        line_indicator,
        ring_rotation,
        ring_mirror,
        line_mirror,
        line_aspect,
        cover_blur,
        outer_distance,
        inner_distance,
        ring_feedback,
        line_feedback,
        hud_layout,
    } = sample.clone();
    assert!(strategy.is_some() && ring_speed.is_some() && touch_speed.is_some() && brightness.is_some());
    assert_eq!((appear_rate, slide_fade_ms), (Some(0.337), Some(-149)));
    assert!(vsync.is_some() && compatibility.is_some() && hide.is_some() && touch_line.is_some());
    assert_eq!(double_pause, Some(true));
    assert_eq!(input_markers, Some(true));
    assert_eq!(reduce_motion, Some(true));
    assert_eq!(ring_flicks, Some(urg_library::local::RingFlicks::Break));
    assert_eq!(ring_drags, Some(urg_library::local::RingDrags::Tap));
    assert_eq!(ring_lanes, Some(urg_library::local::RingLanes::Line));
    assert_eq!(slide_style, Some(urg_library::local::SlideStyle::Floating));
    assert_eq!(path_flick, Some(urg_library::local::PathFlick::Start));
    assert_eq!(drag_flick, Some(urg_library::local::DragFlick::Head));
    assert_eq!(ring_grade, Some(urg_library::local::GradePosition::Combo));
    assert_eq!(line_grade, Some(urg_library::local::GradePosition::Hit));
    assert_eq!(perfect_label, Some(urg_library::local::PerfectLabel::Critical));
    assert_eq!(break_label, Some(urg_library::local::BreakLabel::Grade));
    assert_eq!(hold_label, Some(urg_library::local::HoldLabel::Both));
    assert_eq!(note_filter, Some(urg_library::local::RingFilter::BelowCp));
    assert_eq!(touch_filter, Some(urg_library::local::RingFilter::BelowPerfect));
    assert_eq!(slide_filter, Some(urg_library::local::RingFilter::BelowGreat));
    assert_eq!(break_filter, Some(urg_library::local::RingFilter::Miss));
    assert_eq!(fast_late, Some(urg_library::local::RingFilter::All));
    assert_eq!(break_fast_late, Some(urg_library::local::RingFilter::BelowCp));
    assert_eq!(line_filter, Some(urg_library::local::LineFilter::BelowGood));
    assert_eq!(line_fade, Some(urg_library::local::LineFade::FadeIn));
    assert_eq!(area_feedback, Some(urg_library::local::AreaFeedback::Inner));
    assert_eq!(touch_radius, Some(urg_library::local::TouchRadius::Base));
    assert_eq!(sensor_style, Some(urg_library::local::SensorStyle::Classic));
    assert_eq!(ring_primary, Some(urg_library::local::RingMeter::DxRank));
    assert_eq!(ring_secondary, Some(urg_library::local::RingMeter::ClassicBase));
    assert_eq!(ring_center, Some(urg_library::local::RingMeter::CriticalCombo));
    assert_eq!(slide_spacing, Some(urg_library::local::SlideSpacing::ArcFill));
    assert_eq!(line_indicator, Some(urg_library::local::LineIndicator::Achievement));
    assert_eq!(
        ring_rotation,
        Some(urg_library::local::RingRotation::try_from(3).unwrap())
    );
    assert_eq!(ring_mirror, Some(urg_library::local::Mirror::Vertical));
    assert_eq!(break_flick, Some(true));
    assert_eq!(all_break, Some(true));
    assert_eq!(all_ex, Some(true));
    assert_eq!(all_touch, Some(true));
    assert_eq!(line_mirror, Some(urg_library::local::Mirror::Horizontal));
    assert_eq!(line_aspect, Some(urg_library::local::LineAspect::Ratio16x10));
    assert_eq!(normalize_music, Some(true));
    assert_eq!(cover_blur, Some(urg_library::local::CoverBlur::Light));
    assert_eq!(outer_distance, Some(70));
    assert_eq!(inner_distance, Some(0));
    assert_eq!(ring_feedback.unwrap().hit_duration, Some(80));
    let levels = hit_levels.unwrap();
    assert_eq!(levels.get(urg_library::local::HitGroup::Break), Some(150));
    assert_eq!(levels.get(urg_library::local::HitGroup::Drag), Some(0));
    assert_eq!(levels.get(urg_library::local::HitGroup::Firework), Some(60));
    assert_eq!(line_feedback.unwrap().particles, Some(false));
    assert!(hud_layout.is_some_and(|layout| !layout.is_default()));
    let data = write(Export::plan(12, Selection::STANDARD, Some(&sample), &[entry("maidata.txt")], &[]).unwrap());
    assert_eq!(
        open(&data).snapshot(Selection::STANDARD).unwrap().preferences,
        Some(sample)
    );
}

#[test]
fn skin_increments_keep_unselected_presets_or_media_without_repeating_them() {
    use crate::skins::{Book, Profile};
    use urg_resources::mix::Mix;

    let hash = sha256_hex(MUSIC);
    let file = Original {
        hash: hash.clone(),
        bytes: MUSIC.len() as u64,
    };
    let mut book = Book::default();
    book.presets.insert(
        "Night".into(),
        Profile {
            mix: Mix::whole(&hash),
            ..Profile::default()
        },
    );
    book.assignments.global = Some("Night".into());
    let presets = Selection {
        presets: true,
        ..Selection::default()
    };
    let packs = Selection {
        packs: true,
        ..Selection::default()
    };
    let both = Selection { presets: true, ..packs };
    let source = PlaySkins {
        presets: Some(book.clone()),
        packs: Some(vec![file.clone()]),
    };
    let full = Export::plan_with_skins(100, both, None, &[], &[], &source).unwrap();
    let mut writer = full.begin(Cursor::new(vec![])).unwrap();
    assert!(writer.next_original().is_none());
    assert_eq!(writer.next_pack(), Some(&file));
    assert!(writer.append(b"not the pack").is_err());
    writer.append(MUSIC).unwrap();
    assert!(writer.next_pack().is_none());
    let data = writer.finish().unwrap().into_inner();
    let mut base = open(&data);
    base.verify().unwrap();
    assert_eq!(base.available(), both);
    assert_eq!(base.snapshot(both).unwrap().skins, source);
    assert_eq!(base.pack(&hash).unwrap(), MUSIC);
    assert!(base.original(&hash).is_err());
    assert!(base.pack("../file").is_err());
    assert!(base.snapshot(presets).unwrap().skins.packs.is_none());
    assert!(base.snapshot(packs).unwrap().skins.presets.is_none());

    book.presets.get_mut("Night").unwrap().note_size = 137;
    let update = PlaySkins {
        presets: Some(book.clone()),
        packs: None,
    };
    let delta = write(Export::plan_with_skins(101, presets, None, &[], base.manifests(), &update).unwrap());
    let mut next = Chain::open([Cursor::new(&delta), Cursor::new(&data)]).unwrap();
    assert_eq!(next.manifests()[1].files.len(), 1);
    assert_eq!(next.manifests()[1].files[0].path, PRESETS);
    assert!(next.manifests()[1].removed.is_empty());
    assert_eq!(next.pack(&hash).unwrap(), MUSIC);
    assert_eq!(next.snapshot(both).unwrap().skins.presets, Some(book.clone()));
    let empty = PlaySkins {
        presets: None,
        packs: Some(vec![]),
    };
    let tail = write(Export::plan_with_skins(102, packs, None, &[], next.manifests(), &empty).unwrap());
    let mut end = Chain::open([Cursor::new(&data), Cursor::new(&delta), Cursor::new(&tail)]).unwrap();
    end.verify().unwrap();
    let snapshot = end.snapshot(both).unwrap();
    assert_eq!(snapshot.skins.presets, Some(book));
    assert_eq!(snapshot.skins.packs, Some(vec![]));
    assert!(end.pack(&hash).is_err());
    assert!(end.manifests()[2].removed.contains(&format!("{PACK_FILES}{hash}")));

    let changed = rewrite(&data, |files| {
        files.get_mut(&format!("{PACK_FILES}{hash}")).unwrap()[0] ^= 1;
    });
    let mut damaged = open(&changed);
    assert!(damaged.verify().is_err());
    assert_eq!(damaged.snapshot(presets).unwrap().skins.presets, source.presets);
}

#[test]
fn independent_skin_backups_reject_inconsistent_references_inventory_and_category_expansion() {
    use crate::skins::{Book, Profile};
    use urg_resources::mix::Mix;

    let p = Selection {
        presets: true,
        ..Selection::default()
    };
    let f = Selection {
        packs: true,
        ..Selection::default()
    };
    let mut book = Book::default();
    book.assignments.global = Some("Removed".into());
    let invalid = PlaySkins {
        presets: Some(book),
        packs: None,
    };
    assert!(Export::plan_with_skins(1, p, None, &[], &[], &invalid).is_err());
    let mut book = Book::default();
    book.presets.insert(
        "bad".into(),
        Profile {
            mix: Mix::whole("../x"),
            ..Profile::default()
        },
    );
    assert!(
        PlaySkins {
            presets: Some(book),
            packs: None
        }
        .validate()
        .is_err()
    );
    let bytes = Original {
        hash: sha256_hex(CHART),
        bytes: CHART.len() as u64,
    };
    let invalid = PlaySkins {
        presets: None,
        packs: Some(vec![bytes.clone(), bytes]),
    };
    assert!(Export::plan_with_skins(1, f, None, &[], &[], &invalid).is_err());
    let empty = PlaySkins {
        presets: Some(Book::default()),
        packs: None,
    };
    let plain = write(Export::plan_with_skins(1, p, None, &[], &[], &empty).unwrap());
    let mut base = open(&plain);
    assert_eq!(base.available(), p);
    assert_eq!(base.snapshot(p).unwrap().skins, empty);
    let other = PlaySkins {
        presets: None,
        packs: Some(vec![]),
    };
    assert!(Export::plan_with_skins(2, f, None, &[], base.manifests(), &other).is_err());
    let old = full(&[]);
    assert!(open(&old).snapshot(p).is_err());
    assert!(!open(&old).available().packs);
}
