use urg_urc::ChartFormat;
use urg_urc::geometry::key_position;

use super::*;

fn scene(text: &str) -> RingScene {
    let document = urg_format_simai::Simai
        .import(format!("&inote_5={text}\n").as_bytes())
        .expect("the chart reads")
        .document;
    RingScene::new(&document.charts[0], RingSettings::default()).expect("the chart has ring notes")
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// The default note speed, in MajdataPlay's units per second.
fn speed() -> f64 {
    RingSettings::default().note_speed()
}

#[test]
fn connected_slides_follow_each_segment_clock() {
    // Both segments are diameters, but their times are 0.5 s and 1 s after the 0.5 s wait.
    let scene = scene("(120){4}1-5[4:1]-1[2:1],E");
    for (at, distance) in [(0.75, 0.25), (1.0, 0.5), (1.5, 0.75)] {
        let frame = scene.auto_frame(at);
        let RingPart::SlidePath { progress, passed, .. } = frame.notes[0].part else {
            panic!("expected a slide path");
        };
        assert!(
            close(progress, distance) && close(passed, distance),
            "{at}: {progress}, {passed}"
        );
        let star = &frame.notes[1];
        let point = if at == 1.0 {
            key_position(Key::new(5).unwrap())
        } else {
            Point::CENTER
        };
        assert!(close(star.x, point.x) && close(star.y, point.y));
    }
}

#[test]
fn a_zero_duration_section_does_not_jump_before_its_song_time() {
    let document = urg_format_simai::Simai
        .import(b"&first=-0.9\n&inote_5=(120){4}1-5[4:1]-1[4:0]-5[4:1],E\n")
        .unwrap()
        .document;
    let scene = RingScene::new(&document.charts[0], RingSettings::default()).unwrap();
    // The slide starts at -0.4 s. Subtracting that from the time just before 0.1 s rounds to 0.5.
    for (at, expected) in [(0.1_f64.next_down(), 1.0 / 3.0), (0.1, 2.0 / 3.0)] {
        let frame = scene.auto_frame(at);
        let RingPart::SlidePath { progress, .. } = frame.notes[0].part else {
            panic!("expected a slide path");
        };
        assert!(close(progress, expected), "{at}: {progress}");
    }
}

#[test]
fn instantaneous_first_and_last_sections_leave_the_full_interval_for_the_middle() {
    let scene = scene("(120){4}1-5[4:0]-1[4:1]-5[4:0],E");
    for (at, expected) in [
        (0.5_f64.next_down(), 0.0),
        (0.5, 1.0 / 3.0),
        (0.75, 0.5),
        (1.0_f64.next_down(), 2.0 / 3.0),
    ] {
        let frame = scene.auto_frame(at);
        let RingPart::SlidePath { progress, .. } = frame.notes[0].part else {
            panic!("expected a slide path");
        };
        assert!(close(progress, expected), "{at}: {progress}");
    }
    assert!(scene.auto_frame(1.0).notes.is_empty());
}

#[test]
fn faster_approach_moves_the_next_head_without_accelerating_the_active_star() {
    let scene = scene("(120){4}1-5[4:2],,3,E");
    let fast = crate::Preview {
        scroll_rate: 2.0,
        ..Default::default()
    };
    let normal = scene.auto_frame(0.875);
    let faster = scene.preview_frame(0.875, fast);
    let star = |frame: &RingFrame| {
        frame
            .notes
            .iter()
            .find(|note| matches!(note.part, RingPart::SlideStar { .. }))
            .cloned()
    };
    let radius = |frame: &RingFrame| {
        let tap = frame
            .notes
            .iter()
            .find(|note| matches!(note.part, RingPart::Tap { .. }))
            .unwrap();
        tap.x.hypot(tap.y)
    };
    assert!(star(&normal).is_some());
    assert_eq!(star(&normal), star(&faster));
    assert!(radius(&faster) < radius(&normal));
    let path = star(&normal).unwrap().id;
    assert_eq!(scene.slide_paths(path, 0).count(), 1);
    assert_eq!(scene.slide_paths(path, 1).count(), 0);
}

#[test]
fn the_default_tap_speed_moves_notes_as_majdataplay_does() {
    assert!((speed() - 12.37).abs() < 0.01, "{}", speed());
    let reversed = RingSettings {
        tap_speed: -7.5,
        ..RingSettings::default()
    };
    assert!(close(reversed.note_speed(), -speed()));
}

#[test]
fn a_tap_grows_at_the_center_then_reaches_the_ring_at_its_time() {
    let scene = scene("(120){4},1,E");
    // It starts to grow when it would be 2.5486 units inside the center.
    let appears = 0.5 - (RING + (1.0 - 0.265 * START) / 0.265) / speed();
    assert!(scene.auto_frame(appears - 0.01).notes.is_empty());
    let growing = scene.auto_frame(appears + 0.05).notes;
    assert_eq!(growing.len(), 1);
    let tap = &growing[0];
    let inner = Point::polar(INNER_RADIUS, 22.5);
    assert!(close(tap.x, inner.x) && close(tap.y, inner.y));
    assert!(tap.scale > 0.0 && tap.scale < 1.0);
    assert!(matches!(
        tap.part,
        RingPart::Tap {
            guide: None,
            is_head: false,
            ..
        }
    ));

    let arriving = &scene.auto_frame(0.5 - 1e-9).notes[0];
    let key = key_position(Key::new(1).unwrap());
    assert!((arriving.x - key.x).abs() < 1e-6 && (arriving.y - key.y).abs() < 1e-6);
    assert_eq!(arriving.scale, 1.0);
    assert!(close(arriving.rotation, 22.5));
    let RingPart::Tap { guide: Some(guide), .. } = arriving.part else {
        panic!("{:?}", arriving.part);
    };
    assert!((guide - 1.0).abs() < 1e-6);

    // Hit at its time in auto play; while it is not played it carries on past the ring.
    assert!(scene.auto_frame(0.5).notes.is_empty());
    let late = &scene.frame(0.6, |_| Played::Waiting).notes[0];
    assert!(late.x.hypot(late.y) > 1.0);
    assert!(scene.frame(0.6, |_| Played::Missed).notes.is_empty());
}

#[test]
fn a_hold_stops_at_the_ring_while_its_tail_follows() {
    let scene = scene("(120){4},1h[4:1],E");
    let frame = scene.auto_frame(0.75);
    let hold = &frame.notes[0];
    assert!(close(hold.x.hypot(hold.y), 1.0));
    let RingPart::Hold {
        tail_x,
        tail_y,
        has_tail,
        guide,
        ..
    } = hold.part
    else {
        panic!("{:?}", hold.part);
    };
    assert!(has_tail);
    assert!(close(tail_x.hypot(tail_y), (RING - 0.25 * speed()) / RING));
    assert_eq!(guide, Some(1.0));
    assert_eq!(hold.opacity, 1.0);
    assert_eq!(scene.frame(0.75, |_| Played::Missed).notes[0].opacity, 0.5);
    assert!(scene.auto_frame(1.0).notes.is_empty());

    // Before the tail leaves the center, it has no cap.
    let early = scene.auto_frame(0.5 - 0.1).notes;
    let RingPart::Hold { has_tail, .. } = early[0].part else {
        panic!("{:?}", early[0].part);
    };
    assert!(!has_tail);
}

#[test]
fn touches_fade_in_then_close_in_and_touch_holds_fill_their_border() {
    let scene = scene("(120){4},B1,Ch[4:1],E");
    let whole = 3.209_385_682 * 7.5f64.powf(-0.954_962_175_2);
    assert!(scene.auto_frame(0.5 - whole - 0.01).notes.is_empty());
    let fading = &scene.auto_frame(0.5 - 0.95 * whole).notes[0];
    let RingPart::Touch { spread, has_border, .. } = fading.part else {
        panic!("{:?}", fading.part);
    };
    assert_eq!((spread, has_border), (1.0, false));
    assert!(close(fading.opacity, 0.25));
    let center = touch_center(TouchArea::new(TouchGroup::B, 1).unwrap());
    assert!(close(fading.x, center.x) && close(fading.y, center.y));
    assert!(close(center.x.hypot(center.y), 2.2 / 4.8));

    let closing = &scene.frame(0.5, |_| Played::Waiting).notes[0];
    let RingPart::Touch { spread, has_border, .. } = closing.part else {
        panic!("{:?}", closing.part);
    };
    assert_eq!((spread, has_border), (0.0, true));
    assert!(scene.auto_frame(0.5).notes.iter().all(|note| note.id != closing.id));

    let approaching = scene.auto_frame(0.85).notes;
    assert!(matches!(
        approaching[0].part,
        RingPart::Touch {
            hold: Some(0.0),
            has_border: false,
            ..
        }
    ));
    let holding = scene.auto_frame(1.25).notes;
    assert_eq!(holding.len(), 1);
    let RingPart::Touch { hold, area, .. } = holding[0].part else {
        panic!("{:?}", holding[0].part);
    };
    assert_eq!(area.group(), TouchGroup::C);
    assert_eq!(hold, Some(0.5));
    assert_eq!((holding[0].x, holding[0].y), (0.0, 0.0));
    assert!(scene.auto_frame(1.5).notes.is_empty());
}

#[test]
fn a_slide_fades_in_and_its_star_waits_then_moves_along_the_path() {
    let scene = scene("(120){4},1-5[4:1],E");
    let fade_in = 0.5 - 3.926_913 / speed();
    assert!(
        scene
            .auto_frame(fade_in - 0.01)
            .notes
            .iter()
            .all(|note| !matches!(note.part, RingPart::SlidePath { .. }))
    );
    let fading = scene.auto_frame(fade_in + 0.1).notes;
    let path = fading
        .iter()
        .find(|note| matches!(note.part, RingPart::SlidePath { .. }))
        .unwrap();
    assert!(close(path.opacity, 0.25));
    // The head is a star, listed after the path.
    let head = fading.last().unwrap();
    assert!(matches!(
        head.part,
        RingPart::Tap {
            style: TapStyle::Star,
            is_head: true,
            ..
        }
    ));
    assert_eq!(scene.auto_frame(0.5 - 0.01).notes[0].opacity, 1.0);

    let waiting = scene.auto_frame(0.75).notes;
    assert_eq!(waiting.len(), 2);
    let star = &waiting[1];
    assert!(matches!(star.part, RingPart::SlideStar { track: 0, fan: None }));
    assert!(close(star.opacity, 0.5) && close(star.scale, 1.0));
    let key = key_position(Key::new(1).unwrap());
    assert!(close(star.x, key.x) && close(star.y, key.y));

    let moving = scene.auto_frame(1.25).notes;
    assert!(matches!(
        moving[0].part,
        RingPart::SlidePath { progress, passed, .. } if close(progress, 0.5) && close(passed, 0.5)
    ));
    // A judged frame hides the arrows as far as the player has passed, whatever the star.
    let id = moving[0].id;
    let hit = |_| Played::Hit;
    let behind = scene.judged_frame(1.25, hit, |note, track| (note == id && track == 0).then_some(0.25));
    assert!(matches!(
        behind.notes[0].part,
        RingPart::SlidePath { progress, passed, .. } if close(progress, 0.5) && close(passed, 0.25)
    ));
    let unknown = scene.judged_frame(1.25, hit, |_, _| Some(f64::NAN));
    assert!(matches!(unknown.notes[0].part, RingPart::SlidePath { passed, .. } if close(passed, 0.5)));
    let star = &moving[1];
    assert!(star.x.abs() < 1e-9 && star.y.abs() < 1e-9);
    assert!((star.rotation - (202.5 - 360.0)).abs() < 1e-6, "{}", star.rotation);
    assert_eq!(star.scale, 1.5);
    assert!(scene.auto_frame(1.5).notes.is_empty());
}

#[test]
fn a_fan_has_three_stars_going_to_the_end_key_and_its_neighbors() {
    let fan = scene("(120){4},1w5[4:1],E");
    let moving = fan.auto_frame(1.25).notes;
    let stars: Vec<_> = moving
        .iter()
        .filter_map(|note| match note.part {
            RingPart::SlideStar { fan, .. } => Some((fan, note.x, note.y, note.rotation)),
            _ => None,
        })
        .collect();
    assert_eq!(stars.len(), 3);
    let key = |number| key_position(Key::new(number).unwrap());
    let halfway = |number| {
        let (from, to) = (key(1), key(number));
        ((from.x + to.x) / 2.0, (from.y + to.y) / 2.0)
    };
    for (fan, end, rotation) in [
        (None, 5, 202.5 - 360.0),
        (Some(FanStar::Counterclockwise), 4, 180.0),
        (Some(FanStar::Clockwise), 6, 225.0 - 360.0),
    ] {
        let star = stars.iter().find(|star| star.0 == fan).unwrap();
        let (x, y) = halfway(end);
        assert!(close(star.1, x) && close(star.2, y), "{fan:?} {star:?}");
        assert!((star.3 - rotation).abs() < 1e-6, "{fan:?} {}", star.3);
    }
    // A fan at the end of a chain has one star.
    let chained = scene("(120){4},1-3w7[4:1],E");
    let stars = chained
        .auto_frame(1.25)
        .notes
        .iter()
        .filter(|note| matches!(note.part, RingPart::SlideStar { .. }))
        .count();
    assert_eq!(stars, 1);
}

#[test]
fn a_headless_slide_draws_no_star_and_one_without_fade_in_shows_at_once() {
    let fading = scene("(120){4},1?-5[4:1],E");
    let fade_in = 0.5 - 3.926_913 / speed();
    let frame = fading.auto_frame(fade_in + 0.1);
    assert_eq!(frame.notes.len(), 1);
    assert!(close(frame.notes[0].opacity, 0.25));
    assert_eq!(fading.auto_frame(1.25).notes.len(), 1);

    let sudden = scene("(120){4},1!-5[4:1],E");
    assert_eq!(sudden.auto_frame(fade_in + 0.01).notes[0].opacity, 1.0);
}

#[test]
fn heads_turn_while_they_approach_unless_the_player_turns_it_off() {
    let turning = scene("(120){4},1-5[4:1],E");
    let a = turning.auto_frame(0.4).notes.last().unwrap().rotation;
    let b = turning.auto_frame(0.45).notes.last().unwrap().rotation;
    // 180 degrees over the 0.5 second path.
    assert!(close(b - a, 360.0 * 0.05), "{a} {b}");

    let document = urg_format_simai::Simai
        .import(b"&inote_5=(120){4},1-5[4:1],E\n")
        .unwrap()
        .document;
    let still = RingScene::new(
        &document.charts[0],
        RingSettings {
            is_star_rotation: false,
            ..RingSettings::default()
        },
    )
    .unwrap();
    assert!(close(still.auto_frame(0.45).notes.last().unwrap().rotation, 22.5));
}

#[test]
fn speed_changes_move_the_notes_after_them_faster() {
    let plain = scene("(120){4},1,E");
    let fast = scene("(120){4},<HS*2>1,E");
    let at = 0.5 - 0.1;
    let distance = |scene: &RingScene| {
        let note = &scene.auto_frame(at).notes[0];
        note.x.hypot(note.y) * RING
    };
    assert!(close(RING - distance(&plain), 0.1 * speed()));
    assert!(close(RING - distance(&fast), 0.2 * speed()));
}

#[test]
fn the_latest_speed_change_applies_even_when_the_list_is_out_of_order() {
    let document = urg_format_simai::Simai
        .import("&inote_5=(120){4},<HS*2>1,E\n".as_bytes())
        .expect("the chart reads")
        .document;
    let mut chart = document.charts[0].clone();
    let ring = chart.ring.as_mut().unwrap();
    // An earlier change listed after the later one, as a hand-written chart may have it.
    let mut earlier = ring.speed_changes[0];
    earlier.beat = Rational::ZERO;
    earlier.multiplier = Rational::from_integer(3);
    ring.speed_changes.push(earlier);
    let scene = RingScene::new(&chart, RingSettings::default()).unwrap();
    let note = &scene.auto_frame(0.4).notes[0];
    assert!(close(RING - note.x.hypot(note.y) * RING, 0.2 * speed()));
}

#[test]
fn notes_on_one_beat_are_eaches_even_when_listed_apart() {
    let document = urg_format_simai::Simai
        .import("&inote_5=(120){4},1/5,3,E\n".as_bytes())
        .expect("the chart reads")
        .document;
    let mut chart = document.charts[0].clone();
    // Listed out of order, as a hand-written chart may be: the two notes on beat 4 are no longer next to each other.
    chart.ring.as_mut().unwrap().notes.swap(1, 2);
    let scene = RingScene::new(&chart, RingSettings::default()).unwrap();
    let frame = scene.frame(0.45, |_| Played::Waiting);
    let mut each: Vec<_> = frame.notes.iter().map(|note| (note.id, note.is_each)).collect();
    each.sort_by_key(|(id, _)| *id);
    let ids: Vec<_> = chart.ring.as_ref().unwrap().notes.iter().map(|note| note.id).collect();
    let is_each = |id| each.iter().find(|(drawn, _)| *drawn == id).unwrap().1;
    assert_eq!([is_each(ids[0]), is_each(ids[1]), is_each(ids[2])], [true, false, true]);
}

#[test]
fn notes_on_one_beat_are_eaches_and_are_listed_by_layer() {
    let scene = scene("(120){4},1/2-6[4:1]/B3,3,E");
    let frame = scene.frame(0.45, |_| Played::Waiting);
    let kinds: Vec<_> = frame
        .notes
        .iter()
        .map(|note| match note.part {
            RingPart::SlidePath { .. } => "path",
            RingPart::Tap { is_head: true, .. } => "head",
            RingPart::Tap { .. } => "tap",
            RingPart::Hold { .. } => "hold",
            RingPart::Touch { .. } => "touch",
            RingPart::SlideStar { .. } => "star",
        })
        .collect();
    // The later tap on key 3 is drawn below the earlier ones.
    assert_eq!(kinds, ["path", "tap", "tap", "head", "touch"]);
    let each: Vec<_> = frame.notes.iter().map(|note| note.is_each).collect();
    assert_eq!(each, [false, false, true, true, true]);
}

#[test]
fn a_chart_without_ring_notes_has_no_scene() {
    let json = r#"{"META": {"RPEVersion": 150, "offset": 0}, "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
        "judgeLineList": [{"notes": []}]}"#;
    let document = urg_format_rpe::Rpe.import(json.as_bytes()).unwrap().document;
    assert!(RingScene::new(&document.charts[0], RingSettings::default()).is_none());
}

#[test]
fn visual_mods_veil_resize_and_hide_parts() {
    let plain = scene("(120){4},1,1-5[4:1],E");
    let tap = &plain.notes[0];
    let SceneShape::Tap { speed, .. } = tap.shape else {
        panic!("the first note is a Tap");
    };
    // The Tap shows from `appear` to its time; Hidden takes it away 60% of the way.
    let appear = tap.time + appears(speed, plain.settings.appear_rate);
    let hidden = plain.clone().with_visuals(Visuals {
        veils: vec![urg_playback::Veil::HIDDEN],
        ..Visuals::default()
    });
    let at = |share: f64| appear + (tap.time - appear) * share;
    let taps = |scene: &RingScene, share: f64| {
        scene
            .auto_frame(at(share))
            .notes
            .into_iter()
            .filter(|note| note.id == tap.id)
            .count()
    };
    assert_eq!((taps(&plain, 0.5), taps(&hidden, 0.5)), (1, 1));
    assert_eq!((taps(&plain, 0.7), taps(&hidden, 0.7)), (1, 0));
    // With Sudden as well, the Tap shows only between 40% and 60% of the way.
    let both = plain.clone().with_visuals(Visuals {
        veils: vec![urg_playback::Veil::HIDDEN, urg_playback::Veil::SUDDEN],
        ..Visuals::default()
    });
    assert_eq!([0.3, 0.5, 0.7].map(|share| taps(&both, share)), [0, 1, 0]);

    // Notes and stars are drawn larger, slide tracks keep their size or are left out.
    let large = plain.clone().with_visuals(Visuals {
        note_size: 2.0,
        hides_slide_tracks: true,
        ..Visuals::default()
    });
    let moving = plain.auto_frame(1.25).notes;
    let large_moving = large.auto_frame(1.25).notes;
    assert!(matches!(moving[0].part, RingPart::SlidePath { .. }));
    assert_eq!(large_moving.len(), moving.len() - 1);
    assert!(matches!(large_moving[0].part, RingPart::SlideStar { .. }));
    assert!(close(large_moving[0].scale, moving[1].scale * 2.0));
    let odd = plain.clone().with_visuals(Visuals {
        note_size: f64::NAN,
        ..Visuals::default()
    });
    assert_eq!(odd.auto_frame(1.25), plain.auto_frame(1.25));
    assert_eq!(large.visuals().note_size, 2.0);
}

#[test]
fn settings_out_of_range_are_taken_at_their_defaults() {
    let defaults = RingSettings::default();
    assert!(defaults.is_valid());
    let wild = RingSettings {
        tap_speed: f64::NAN,
        touch_speed: 0.0,
        appear_rate: -1.0,
        slide_fade_in_offset: f64::INFINITY,
        is_star_rotation: false,
    };
    assert!(!wild.is_valid());
    assert_eq!(
        wild.or_defaults(),
        RingSettings {
            is_star_rotation: false,
            ..defaults
        }
    );
    let kept = RingSettings {
        tap_speed: -3.0,
        touch_speed: 2.0,
        appear_rate: 0.5,
        slide_fade_in_offset: -1.0,
        is_star_rotation: true,
    };
    assert!(kept.is_valid());
    assert_eq!(kept.or_defaults(), kept);
    let document = urg_format_simai::Simai
        .import(b"&inote_5=(120){4}1,1-5[4:1],B1,5h[4:1],\nE\n")
        .expect("the chart reads")
        .document;
    let chart = &document.charts[0];
    let scene = RingScene::new(chart, wild).unwrap();
    let plain = RingScene::new(chart, wild.or_defaults()).unwrap();
    for at in [0.0, 0.4, 1.0, 1.6] {
        assert_eq!(scene.auto_frame(at), plain.auto_frame(at));
        let svg = crate::svg::ring_svg(&scene, &scene.auto_frame(at), 400.0);
        assert!(!svg.contains("NaN") && !svg.contains("inf"), "{svg}");
    }
}

#[test]
fn auto_play_sets_off_a_firework_from_a_touch_at_its_time_and_from_a_touch_hold_at_its_end() {
    let scene = scene("(120){4}B1f,Chf[1:1],E2,E");
    assert!(scene.auto_fireworks(-0.01, 1.0).is_empty());
    let started = scene.auto_fireworks(0.75, 1.0);
    assert_eq!(started.len(), 1, "only the Touch at 0 s has gone off");
    assert!(close(started[0].progress, 0.5));
    assert_eq!(
        started[0].point,
        touch_center(TouchArea::new(TouchGroup::B, 1).unwrap())
    );
    assert!(
        scene.auto_fireworks(1.6, 1.0).is_empty(),
        "the Touch without a firework sets none off"
    );
    let held = scene.auto_fireworks(2.5, 1.0);
    assert_eq!(held.len(), 1, "the Touch Hold goes off when it ends");
    assert_eq!(held[0].progress, 0.0);
    assert_eq!(held[0].point, touch_center(TouchArea::new(TouchGroup::C, 1).unwrap()));
    // At double speed the firework covers twice as much song time, so it lasts as long in real time.
    assert_eq!(scene.auto_fireworks(1.6, 2.0).len(), 1);
    assert!(scene.auto_fireworks(1.0, 0.0).is_empty());
}

#[test]
fn notes_on_one_beat_are_joined_by_arcs_the_short_way_while_they_approach() {
    // Beat 1 at 0.5 s: keys 1, 7h, the head of a slide from 3, a Touch that is not joined and an EX Tap on 5.
    let chart = scene("(120){4},1/7h[4:1]/3-6[4:1]/B2/5x,E");
    let at = 0.45;
    let frame = chart.frame(at, |_| Played::Waiting);
    // 1 to 7 is two keys counterclockwise, so the arc starts at 7; 7 to 3 is opposite, so it starts at 3; the
    // Touch is skipped, so 3 joins 5.
    let arcs: Vec<_> = frame.each_lines.iter().map(|line| (line.from, line.span)).collect();
    let key = |number| key_angle(Key::new(number).unwrap());
    assert_eq!(arcs, [(key(7), 90.0), (key(3), 180.0), (key(3), 90.0)]);
    let holds: Vec<_> = frame.each_lines.iter().map(|line| line.hold_count).collect();
    assert_eq!(holds, [1, 1, 0]);
    let two = scene("(120){4},1h[4:1]/2h[4:1],E").auto_frame(at);
    assert_eq!(two.each_lines[0].hold_count, 2);
    let tap = frame
        .notes
        .iter()
        .find(|note| matches!(note.part, RingPart::Tap { is_head: false, .. }))
        .unwrap();
    for line in &frame.each_lines {
        assert!(close(line.radius, tap.x.hypot(tap.y)), "{line:?}");
        assert!(line.radius < 1.0 && line.opacity > 0.0);
    }
    // Not yet more than 0.3 grown, then hit in auto play: no arcs.
    let appears = 0.5 - (RING + (1.0 - 0.265 * START) / 0.265) / speed();
    let growing = chart.frame(appears + 0.01, |_| Played::Waiting);
    assert!(!growing.notes.is_empty() && growing.each_lines.is_empty());
    assert!(chart.auto_frame(0.5).each_lines.is_empty());
    // One played note takes away the arcs that reach it.
    let played = frame
        .notes
        .iter()
        .find(|note| matches!(note.part, RingPart::Hold { .. }))
        .unwrap()
        .id;
    let rest = chart.frame(at, |id| if id == played { Played::Holding } else { Played::Waiting });
    let left: Vec<_> = rest.each_lines.iter().map(|line| (line.from, line.span)).collect();
    assert_eq!(left, [(key(3), 90.0)]);
    // Two notes on one key are not joined.
    assert!(
        scene("(120){4},1/1h[4:1],E")
            .frame(at, |_| Played::Waiting)
            .each_lines
            .is_empty()
    );
}

#[test]
fn an_area_with_more_touches_waiting_shows_how_many_follow_the_front_one() {
    // Three Touches on C a quarter beat apart from 0.5 s, the third a break, and one on B1 alone.
    let chart = scene("(120){4},{16}C/B1,C,Cb,E");
    let frame = chart.frame(0.45, |_| Played::Waiting);
    assert_eq!(frame.touch_stacks.len(), 1);
    let stack = &frame.touch_stacks[0];
    assert_eq!((stack.x, stack.y), (0.0, 0.0));
    let marks: Vec<_> = stack.behind.iter().map(|(modifiers, _)| modifiers.is_break).collect();
    assert_eq!(marks, [false, true]);
    // The first one played leaves two, then one, and the mark goes.
    assert_eq!(chart.auto_frame(0.55).touch_stacks[0].behind.len(), 1);
    assert!(chart.auto_frame(0.65).touch_stacks.is_empty());
}

#[test]
fn double_heads_count_real_paths_from_one_key_at_one_beat() {
    for (notes, expected) in [
        ("1-5[4:1]*-3[4:1]", 1),
        ("1-5[4:1]/1?-3[4:1]", 1),
        ("1-5[4:1]*-3m[4:1]", 0),
        ("1w5[4:1]", 0),
        ("1-5[4:1]/3-7[4:1]", 0),
        ("1-5[4:1],1-3[4:1]", 0),
    ] {
        let scene = scene(&format!("(120){{4}}{notes},E"));
        let taps: Vec<_> = scene
            .notes
            .iter()
            .filter(|note| matches!(note.shape, SceneShape::Tap { .. }))
            .collect();
        assert!(!taps.is_empty(), "{notes}");
        assert_eq!(
            taps.iter().filter(|n| scene.is_double_star(n.id)).count(),
            expected,
            "{notes}"
        );
    }
}

#[test]
fn auto_play_holds_real_notes_but_never_presses_a_mine() {
    let scene = scene("(120){4}1h[4:3]/3mh[4:3],E");
    for (at, expected) in [
        (-0.01, Played::Waiting),
        (0.0, Played::Holding),
        (1.49, Played::Holding),
    ] {
        let frame = scene.auto_frame(at);
        assert_eq!(frame.notes.len(), 2);
        for note in &frame.notes {
            let RingPart::Hold { played, .. } = note.part else {
                panic!("expected Hold")
            };
            assert_eq!(
                played,
                if note.modifiers.is_mine {
                    Played::Waiting
                } else {
                    expected
                }
            );
        }
    }
    assert!(scene.auto_frame(1.5).notes.is_empty());
}

#[test]
fn unplayed_preview_touches_fade_without_losing_the_next_stack_or_expiring_a_hold_early() {
    let scene = scene("(120){4},C/Ch[4:2],,B1,E");
    let manual = crate::Preview {
        is_auto: false,
        ..crate::Preview::default()
    };
    let plain = |at| {
        scene
            .preview_frame(at, manual)
            .notes
            .into_iter()
            .find(|n| matches!(n.part, RingPart::Touch { hold: None, area, .. } if area.group() == TouchGroup::C))
    };
    let start = plain(0.5).unwrap();
    let half = plain(0.5 + crate::lines::FADE_OUT * 0.5).unwrap();
    assert!(close(half.opacity, start.opacity * 0.5));
    assert!(plain(0.5 + crate::lines::FADE_OUT).is_none());
    let held = scene.preview_frame(0.8, manual);
    assert_eq!(held.notes.len(), 1);
    assert!(matches!(held.notes[0].part, RingPart::Touch { hold: Some(_), .. }));
    assert!(held.touch_stacks.is_empty());
    assert!(scene.preview_frame(2.0, manual).notes.is_empty());
    assert_eq!(plain(0.5), Some(start));
    assert_eq!(scene.auto_frame(0.5).notes.len(), 1);
    assert_eq!(scene.frame(0.8, |_| Played::Waiting).notes.len(), 2);
}

#[test]
fn counted_touch_borders_follow_the_visible_stack_with_speed_holds_and_auto_play() {
    let chart = scene("(120){4},Ch[4:1]/B1,C,Cb,C,,E");
    let preview = |touch_speed, is_auto| crate::Preview {
        touch_speed: Some(touch_speed),
        is_auto,
        ..crate::Preview::default()
    };
    for settings in [
        preview(1.0, true),
        preview(4.0, true),
        preview(10.0, true),
        preview(6.0, false),
    ] {
        let appearances = chart.touch_appearances(settings);
        assert_eq!(appearances.len(), 5);
        assert!(appearances.iter().filter(|a| a.is_each).all(|a| a.behind == [false; 2]));
        // The break is unique: compare the sweep with independently rendered frames.
        let mut expected = [false; 2];
        for ms in -3500..2600 {
            let frame = chart.preview_frame(f64::from(ms) / 1000.0, settings);
            for stack in frame.touch_stacks {
                for (rank, (flags, _)) in stack.behind.iter().enumerate() {
                    expected[rank] |= flags.is_break;
                }
            }
        }
        let found = appearances.iter().find(|a| a.modifiers.is_break).unwrap();
        assert_eq!(found.behind, expected, "{settings:?}");
    }
    let flags = |speed| {
        chart
            .touch_appearances(preview(speed, true))
            .into_iter()
            .find(|a| a.modifiers.is_break)
            .unwrap()
            .behind
    };
    assert_eq!(flags(10.0), [false, false]);
    assert_eq!(flags(1.0), [false, true]);
}

#[test]
fn slide_sections_retain_real_joints_even_when_a_curve_passes_other_keys() {
    for (code, has_arc) in [("1^2^3", true), ("1^2-5", false), ("1-4q7", false), ("1>3<2", true)] {
        let scene = scene(&format!("(120){{4}}{code}[4:2],,,,E"));
        let frame = scene.auto_frame(0.7);
        let track = frame
            .notes
            .iter()
            .find(|n| matches!(n.part, RingPart::SlidePath { .. }))
            .unwrap();
        let sections = scene.slide_sections(track.id, 0);
        let path = scene.slide_paths(track.id, 0).next().unwrap();
        assert_eq!(sections.len(), 2, "{code}");
        assert_eq!(sections[0].arc_joint, has_arc);
        assert!(!sections[1].arc_joint);
        assert!(sections[0].end < sections[1].end);
        assert_eq!(sections[1].end, path.points.len() - 1);
        assert!(close(sections[0].length + sections[1].length, path.length()));
        assert!(scene.slide_sections(track.id, 1).is_empty());
    }
}

#[test]
fn delaying_arrows_keeps_the_guide_star_on_its_own_clock() {
    let doc = urg_format_simai::Simai
        .import(b"&inote_5=(120){4},1-5[4:1],E\n")
        .unwrap()
        .document;
    let build = |slide_fade_in_offset| {
        let settings = RingSettings {
            slide_fade_in_offset,
            ..RingSettings::default()
        };
        RingScene::new(&doc.charts[0], settings).unwrap()
    };
    let original = build(0.0);
    let late = build(1.5);
    for at in [0.75, 1.25, 1.499, 1.5] {
        let mut wanted = original.auto_frame(at);
        wanted
            .notes
            .retain(|note| !matches!(note.part, RingPart::SlidePath { .. }));
        assert_eq!(wanted.notes.is_empty(), at >= 1.5);
        assert_eq!(late.auto_frame(at), wanted, "guide at {at}");
    }
}

#[test]
fn live_motion_matches_a_fresh_scene_in_both_directions_and_survives_seeks() {
    let doc = urg_format_simai::Simai
        .import(b"&inote_5=(120){4},1-5[4:1]/3h[4:1],4$$/C,2w6[4:1],E\n")
        .unwrap()
        .document;
    let compiled = |settings| RingScene::new(&doc.charts[0], settings).unwrap();
    let normal = RingSettings::default();
    let custom = RingSettings {
        is_star_rotation: false,
        appear_rate: 0.535,
        slide_fade_in_offset: -0.153,
        ..normal
    };
    for (from, to) in [(normal, custom), (custom, normal)] {
        let original = compiled(from);
        let wanted = compiled(to);
        let motion = RingMotion {
            is_star_rotation: Some(to.is_star_rotation),
            appear_rate: Some(to.appear_rate),
            slide_fade_in_offset: Some(to.slide_fade_in_offset),
        };
        for is_auto in [false, true] {
            let options = crate::Preview {
                is_auto,
                tap_speed: Some(6.75),
                ..Default::default()
            };
            for i in (0..260).rev() {
                let at = f64::from(i) * 0.01;
                let frame = original.preview_with_motion(at, options, motion);
                assert_eq!(frame, wanted.preview_frame(at, options), "live at {at}");
                let invalid = RingMotion {
                    is_star_rotation: None,
                    appear_rate: Some(if i % 2 == 0 { 0.0 } else { f64::NAN }),
                    slide_fade_in_offset: Some(f64::INFINITY),
                };
                assert_eq!(
                    original.preview_with_motion(at, options, invalid),
                    original.preview_frame(at, options)
                );
            }
        }
        assert_eq!(original.settings(), from);
    }
}
