//! End-to-end preview checks with packaged and hand-written charts.

use std::path::Path;

use urg_client::stage::{Layers, NoteCounter, Stage};
use urg_client::{Picture, Player, SlidePreview, Sound};
use urg_converter::{Options, Strategy};
use urg_gameplay::demo::Value;
use urg_playback::Unit;
use urg_urc::PlayfieldKind::{Lines, Ring};
use urg_wasm::{Chart, Format};

#[path = "preview/skin_layers.rs"]
mod skin_layers;
#[path = "../../../tests/support/unary_touch.rs"]
mod unary_touch;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const SLIDE: &[u8] = b"&first=0\n&inote_5=(120){4}1-5[4:2],,3h[4:2],,4b,E\n";

fn unary(file: &str) -> std::io::Result<Vec<u8>> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/songs/unary")
            .join(file),
    )
}

#[test]
fn a_slide_release_and_the_next_head_share_one_instant() -> Result {
    let sample = include_bytes!("../../../tests/samples/majsimai/features/maidata.txt");
    let player = Player::read(sample, None, None)?;
    let demo = player.view().demo();
    for (at, combo) in [(6.55_f64, 16), (7.35, 18)] {
        assert_eq!(demo.at(at.next_down()).combo, combo - 2);
        assert_eq!(demo.at(at).combo, combo, "at {at}");
        let pair = demo.settled(at.next_down(), at);
        let slide = pair.iter().find(|hit| hit.start < at).ok_or("missing slide release")?;
        let span = player.view().notes().spans().iter().find(|span| span.id == slide.id);
        assert_eq!(span.map(|note| note.end), Some(at));
        let Picture::Ring { notes, .. } = player.frame_at(at).picture else {
            return Err("expected a ring playfield".into());
        };
        assert!(
            !notes.notes.iter().any(|note| note.id == slide.id),
            "lingering path at {at}"
        );
    }
    Ok(())
}

#[test]
fn an_instant_slide_section_and_a_hold_release_share_their_song_time() -> Result {
    use urg_renderer::ring::RingPart;
    use urg_urc::geometry::key_position;
    use urg_urc::ring::Key;

    let source = b"&first=0.15\n&inote_1=(120){4}1-5[4:1]-1[4:0]-5[4:1]/3h[4:2],,7,E\n";
    let mut player = Player::read(source, None, None)?;
    let joint = 1.15_f64;
    // At the instant of the Hold release and Tap, the star jumps from key 5 back to key 1.
    for (at, key, distance, combo, earned) in [
        (joint.next_down(), 5, 1.0 / 3.0, 1, 500.0),
        (joint, 1, 2.0 / 3.0, 3, 2000.0),
        (joint.next_up(), 1, 2.0 / 3.0, 3, 2000.0),
    ] {
        let frame = player.frame_at(at);
        let demo = frame.demo.ok_or("demo")?;
        assert_eq!(demo.combo, combo);
        assert_eq!(demo.score, Value::Achievement(earned / 3500.0 * 100.0));
        let Picture::Ring { notes, fingers, .. } = frame.picture else {
            return Err("expected ring".into());
        };
        let expected = key_position(Key::new(key)?);
        let finger = fingers.iter().find(|f| f.track == Some(0)).ok_or("path finger")?;
        assert!((finger.point.x - expected.x).hypot(finger.point.y - expected.y) < 1e-9);
        let star = notes
            .notes
            .iter()
            .find(|note| matches!(note.part, RingPart::SlideStar { .. }))
            .ok_or("star")?;
        assert!(
            (star.x - expected.x).hypot(star.y - expected.y) < 1e-9,
            "star at {at} should be on key {key}"
        );
        let (progress, passed) = notes
            .notes
            .iter()
            .find_map(|note| match note.part {
                RingPart::SlidePath { progress, passed, .. } => Some((progress, passed)),
                _ => None,
            })
            .ok_or("path")?;
        assert!((progress - distance).abs() < 1e-9 && passed == progress);
    }
    player.play(0.0);
    let expected = player.frame(joint);
    player.seek(2.0, joint)?;
    assert_eq!(player.frame(2.0), expected);
    player.switch(Lines)?;
    player.begin_loop(2.0, joint, 1.65)?;
    assert_eq!(player.transport().position(2.5).laps, 1);
    assert_eq!(player.frame(2.5), player.frame_at(joint));
    player.switch(Ring)?;
    assert_eq!(player.frame(2.5), expected);
    Ok(())
}

#[test]
fn holds_crossing_zero_last_until_the_exact_release() -> Result {
    let player = Player::read(b"&first=-0.25\n&inote_1=(120){4}1h[#0.35]/Ch[#0.35],,E\n", None, None)?;
    for (at, visible, combo) in [(0.1_f64.next_down(), 2, 0), (0.1, 0, 2)] {
        let Picture::Ring { notes, .. } = player.frame_at(at).picture else {
            return Err("expected a ring playfield".into());
        };
        assert_eq!(notes.notes.len(), visible, "at {at}");
        assert_eq!(player.view().demo().at(at).combo, combo);
    }
    Ok(())
}

#[test]
fn unary_steps_report_the_target_bar_and_beat_in_both_directions() -> Result {
    let mut player = Player::read(&unary("Unary.pez")?, None, None)?;
    let bars = player.timeline().measure_lines(player.start(), player.end());
    assert_eq!(bars.len(), 70);
    for direction in [1, -1] {
        for i in 0..bars.len() {
            let bar = if direction == 1 { i } else { bars.len() - 1 - i };
            if i == 0 {
                player.seek(0.0, bars[bar])?;
            } else {
                player.step(0.0, Unit::Measures, direction)?;
            }
            for (step, beat) in [(0, 0.0), (1, 1.0), (-1, 0.0)] {
                player.step(0.0, Unit::Beats, step)?;
                let at = player.sample(0.0, None, 0.0).at;
                let place = player.timeline().locate(at);
                assert_eq!((place.measure, place.beat_in_measure), (bar as i64, beat));
                if beat == 0.0 {
                    assert_eq!(at, bars[bar]);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn unary_pez_recovers_the_original_lines_and_media() -> Result {
    let mut player = Player::read(&unary("Unary.pez")?, None, None)?;
    assert_eq!(player.source().format(), Format::Pez);
    assert_eq!(player.view().field(), Lines);
    assert_eq!(player.view().notes().spans().len(), 1024);
    assert_eq!(player.view().demo().hits().len(), 1024);
    let end = player.view().demo().at(player.end());
    assert_eq!(end.combo, 1024);
    assert_eq!(end.score, Value::Points(1_000_000));
    let media = player.source().media_paths(Some(player.id()))?;
    for path in [media.music, media.illustration] {
        assert!(player.source().file_bytes(path.expect("a media path")).is_some());
    }
    player.seek(1.0, 35.25)?;
    let original = player.frame(1.0);
    player.switch(Ring)?;
    assert!(player.view().report().is_some());
    assert!(!player.is_playing(7.0));
    assert_eq!(player.frame(7.0).seconds, original.seconds);
    player.switch(Lines)?;
    assert!(player.view().report().is_none());
    assert!(player.frame(9.0) == original);
    assert!(player.source().chart(None)?.ring.is_none());
    Ok(())
}

#[test]
fn unary_alternating_hits_restart_only_their_own_label_and_keep_all_four_impacts() -> Result {
    use urg_client::grades::Landing;
    use urg_urc::ring::Key;

    let mut player = Player::read(&unary("Unary.adx")?, None, Some("remaster"))?;
    let marks = player.view().ring_marks();
    let hits = marks.between(27.94, 28.19);
    assert_eq!(hits.len(), 4, "{hits:?}");
    for (hit, key) in hits.iter().zip([4, 5, 4, 5]) {
        assert_eq!(hit.landing, Landing::Key(Key::new(key)?));
        assert_eq!(hit.text(false, true), "PERFECT");
        assert_eq!(hit.text(true, true), "CRITICAL PERFECT");
    }
    assert_eq!(marks.latest(27.94, hits[2].at, |_| true), hits[1..3]);
    let latest = marks.latest(27.94, hits[3].at, |_| true);
    assert_eq!(latest, hits[2..]);
    assert_eq!(marks.latest(hits[2].at, hits[3].at, |_| true), hits[3..]);
    assert!(marks.latest(27.94, hits[3].at, |_| false).is_empty());
    let demo = player.view().demo();
    assert_eq!(demo.at(28.19).combo - demo.at(27.94).combo, 4);
    let result = demo.at(28.19);
    player.seek(0.0, 28.19)?;
    player.begin_loop(0.0, 27.94, 28.44)?;
    player.play(0.0);
    let at = player.transport().position(0.75).position;
    assert_eq!(player.view().ring_marks().latest(27.94, at, |_| true), latest);
    assert_eq!(player.view().demo().at(at), result);
    player.switch(Lines)?;
    assert!(player.view().ring_marks().between(27.94, 28.19).is_empty());
    Ok(())
}

#[test]
fn a_break_touch_hold_and_slide_use_their_own_landing_and_filter() -> Result {
    use urg_client::grades::{Family, Landing};
    use urg_urc::ring::{Key, TouchArea};

    let chart = b"&first=0\n&inote_5=(120){4}1b/Ch[4:2],,,1-5[4:1],,,E\n";
    let player = Player::read(chart, None, None)?;
    let marks = player.view().ring_marks();
    let events = marks.between(-1.0, 3.0);
    assert_eq!(events.len(), 5, "{events:?}");
    let held = marks.latest(-1.0, 0.5, |event| event.is_press);
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].family, Family::Touch);
    assert_eq!(held[0].landing, Landing::Touch(TouchArea::CENTER));
    let scored = marks.latest(-1.0, 0.5, |event| !event.is_press);
    assert_eq!(scored.len(), 1);
    assert_eq!(scored[0].family, Family::Break);
    assert_eq!(scored[0].text(false, true), "2600");
    assert_eq!(scored[0].text(false, false), "PERFECT");
    assert_eq!(events[3].family, Family::Key);
    assert_eq!(events[4].family, Family::Slide);
    assert_eq!(events[4].landing, Landing::Key(Key::new(5)?));
    assert_eq!(player.view().demo().at(3.0).combo, 4);
    Ok(())
}

#[test]
fn unary_skin_choices_count_exact_cross_line_variants_before_replacing_them() -> Result {
    use urg_resources::mix::{Decision, Mix, Part, Scope, Slot};
    use urg_resources::skin::Component;

    let player = Player::read(&unary("Unary.pez")?, None, None)?;
    let view = player.view();
    let counts = view.skin_counts();
    let style = urg_client::grades::GradeStyle {
        line_grade: urg_library::local::GradePosition::Hit,
        ..Default::default()
    };
    let labels = view.play_skin_counts(style);
    assert_eq!(labels.uses(Scope::Part(Part::JudgementText)), 1024);
    assert_eq!(labels.uses(Scope::Part(Part::HitEffect)), 1024);
    assert_eq!(counts.uses(Scope::Part(Part::JudgementText)), 0);
    let notes = Scope::Component(Component::Notes);
    let flick = Scope::Part(Part::Flick);
    let multi = Scope::Variant(Slot::note(Part::Flick, true));
    let single = Scope::Variant(Slot::normal(Part::Flick));
    let tap = Scope::Variant(Slot::note(Part::Tap, true));
    for (scope, count) in [(notes, 1024), (flick, 49), (multi, 46), (single, 3)] {
        assert_eq!(view.skin_uses(scope), count, "{scope:?}");
    }
    let sounds = Scope::Component(Component::HitSounds);
    let flick_sound = Scope::Part(Part::FlickSound);
    assert_eq!(view.skin_uses(sounds), 1024);
    assert_eq!(view.skin_uses(flick_sound), 49);
    let mut plain = style;
    plain.feedback.multi_hint = Some(false);
    let singles = view.play_skin_counts(plain);
    assert_eq!(singles.uses(single), 49);
    assert_eq!(singles.uses(multi), 0);
    assert_eq!(singles.uses(notes), 1024);
    assert_eq!(singles.uses(flick_sound), 49);
    assert_eq!(view.play_skin_counts(style), labels);
    let mut audio = Mix::default();
    audio.assign(flick_sound, "kit", Decision::Ask, counts)?;
    let conflict = audio.assign(sounds, "other", Decision::Ask, counts).unwrap_err();
    assert_eq!(conflict.settings, vec![flick_sound]);
    assert_eq!(conflict.affected, 49);
    let mut preset = Mix::default();
    preset.assign(notes, "blue", Decision::Ask, counts)?;
    preset.assign(multi, "rose", Decision::Ask, counts)?;
    let unchanged = preset.clone();
    let conflict = preset.assign(flick, "stars", Decision::Ask, counts).unwrap_err();
    assert_eq!(conflict.settings, vec![multi]);
    assert_eq!(conflict.affected, 46);
    assert_eq!(preset, unchanged);
    for (decision, expected) in [(Decision::Keep, "rose"), (Decision::Replace, "stars")] {
        let mut candidate = preset.clone();
        candidate.assign(flick, "stars", decision, counts)?;
        assert_eq!(candidate.selected(single), Some("stars"));
        assert_eq!(candidate.selected(multi), Some(expected));
        assert_eq!(candidate.selected(tap), Some("blue"));
    }
    Ok(())
}

#[test]
fn grade_filters_use_the_judged_bands_and_only_real_timing_directions() {
    use urg_client::grades::{Family, GradeStyle};
    use urg_gameplay::falling::Grade as LineGrade;
    use urg_gameplay::ring::{Grade, Timing};
    use urg_library::local::{LineFilter, RingFilter};

    for (filter, first) in [
        (RingFilter::All, 0),
        (RingFilter::BelowCp, 1),
        (RingFilter::BelowPerfect, 3),
        (RingFilter::BelowGreat, 6),
        (RingFilter::Miss, 7),
        (RingFilter::Off, 8),
    ] {
        let style = GradeStyle {
            note_filter: filter,
            fast_late: filter,
            ..GradeStyle::default()
        };
        for (rank, grade) in Grade::ALL.into_iter().enumerate() {
            assert_eq!(style.shows_ring(Family::Key, grade), rank >= first);
            for family in [Family::Touch, Family::Slide, Family::Break] {
                assert!(style.shows_ring(family, grade));
            }
            assert_eq!(style.timing(Family::Key, grade, None), None);
            for direction in [Timing::Fast, Timing::Late] {
                let actual = style.timing(Family::Key, grade, Some(direction));
                assert_eq!(actual, (rank >= first).then_some(direction));
                assert_eq!(style.timing(Family::Break, grade, Some(direction)), None);
            }
        }
    }
    for (filter, first) in [
        (LineFilter::All, 0),
        (LineFilter::BelowPerfect, 1),
        (LineFilter::BelowGood, 2),
        (LineFilter::Miss, 3),
        (LineFilter::Off, 4),
    ] {
        let style = GradeStyle {
            line_filter: filter,
            ..GradeStyle::default()
        };
        let grades = [LineGrade::Perfect, LineGrade::Good, LineGrade::Bad, LineGrade::Miss];
        for (rank, grade) in grades.into_iter().enumerate() {
            assert_eq!(style.shows_line(grade), rank >= first);
        }
    }
}

#[test]
fn filtering_a_shortened_critical_or_break_value_leaves_the_demo_unchanged() -> Result {
    use urg_library::local::{GradePosition, LineFilter, RingFilter};

    let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1b/C/3/4-8[4:1],,,,E\n", None, None)?;
    let mut stage = Stage::default();
    let size = [740.0, 500.0];
    let mut reference = Stage::default();
    let state = reference.draw(&player, 0.05, size, Layers::default());
    assert_eq!(reference.labels.len(), 4);
    stage.grade_style.note_filter = RingFilter::BelowCp;
    stage.grade_style.touch_filter = RingFilter::Off;
    assert_eq!(stage.draw(&player, 0.05, size, Layers::default()), state);
    assert_eq!(stage.labels.len(), 1);
    assert_eq!(stage.labels[0].text, "2600");
    stage.grade_style.break_filter = RingFilter::Miss;
    assert_eq!(stage.draw(&player, 0.05, size, Layers::default()), state);
    assert!(stage.labels.is_empty());
    assert_eq!(stage.batch, reference.batch);
    stage.grade_style.ring_grade = GradePosition::Combo;
    stage.draw(&player, 1.05, size, Layers::default());
    assert!(stage.combo_grade.is_some());
    stage.grade_style.slide_filter = RingFilter::BelowGreat;
    stage.draw(&player, 1.05, size, Layers::default());
    assert!(stage.combo_grade.is_none());

    player.switch(Lines)?;
    stage.grade_style.line_grade = GradePosition::Hit;
    stage.draw(&player, 0.05, size, Layers::default());
    assert!(!stage.labels.is_empty());
    stage.grade_style.line_filter = LineFilter::BelowPerfect;
    stage.draw(&player, 0.05, size, Layers::default());
    assert!(stage.labels.is_empty());
    Ok(())
}

#[test]
fn the_two_ring_distances_move_only_their_own_labels_and_zero_hides_them() -> Result {
    use urg_library::local::GradePosition;
    let player = Player::read(b"&first=0\n&inote_5=(120){4}1b/C,,,E\n", None, None)?;
    let mut stage = Stage::default();
    let draw = |stage: &mut Stage| stage.draw(&player, 0.14, [600.0, 600.0], Layers::default());
    let state = draw(&mut stage);
    let find = |stage: &Stage, text: &str| {
        stage
            .labels
            .iter()
            .find(|label| label.text == text)
            .map(|label| label.center)
    };
    let key = find(&stage, "2600").ok_or("key")?;
    let touch = find(&stage, "PERFECT").ok_or("touch")?;
    stage.grade_style.inner_distance = 50;
    assert_eq!(draw(&mut stage), state);
    assert_eq!(find(&stage, "2600"), Some(key));
    let moved = find(&stage, "PERFECT").ok_or("moved touch")?;
    assert!(moved.1 < touch.1);
    stage.grade_style.outer_distance = 25;
    assert_eq!(draw(&mut stage), state);
    assert_eq!(find(&stage, "PERFECT"), Some(moved));
    assert!(find(&stage, "2600").ok_or("moved key")?.0 < key.0);
    stage.grade_style.outer_distance = 0;
    draw(&mut stage);
    assert_eq!(stage.labels.len(), 1);
    assert_eq!(find(&stage, "PERFECT"), Some(moved));
    stage.grade_style.inner_distance = 0;
    assert_eq!(draw(&mut stage), state);
    assert!(stage.labels.is_empty());
    stage.grade_style.ring_grade = GradePosition::Combo;
    assert_eq!(draw(&mut stage), state);
    assert!(stage.combo_grade.is_some());
    Ok(())
}

#[test]
fn label_size_opacity_and_duration_are_independent_of_impacts_and_combo() -> Result {
    use urg_library::local::{Feedback, GradePosition};

    let player = Player::read(b"&first=0\n&inote_5=(120){4}1,,,,E\n", None, None)?;
    let draw = |stage: &mut Stage, at| stage.draw(&player, at, [600.0, 600.0], Layers::default());
    let mut stage = Stage::default();
    let score = draw(&mut stage, 0.02);
    let original = stage.clone();
    stage.grade_style.feedback = Feedback {
        grade_size: Some(125),
        grade_opacity: Some(40),
        grade_duration: Some(200),
        ..Feedback::default()
    };
    assert_eq!(draw(&mut stage, 0.02), score);
    assert_eq!(stage.batch, original.batch);
    assert_eq!(stage.labels[0].opacity, 0.4);
    assert_eq!(stage.labels[0].size, original.labels[0].size * 1.25);
    stage.grade_style.ring_grade = GradePosition::Combo;
    assert_eq!(draw(&mut stage, 0.5), score);
    let combo = stage.combo_grade.as_ref().ok_or("extended grade")?;
    assert_eq!(combo.scale, 1.25);
    assert!(combo.opacity > 0.0 && combo.opacity < 0.4);
    assert_eq!(draw(&mut stage, 0.85), score);
    assert!(stage.combo_grade.is_none());
    stage.grade_style.feedback.grade_opacity = Some(0);
    assert_eq!(draw(&mut stage, 0.02), score);
    assert!(stage.combo_grade.is_none());
    assert_eq!(stage.batch, original.batch);
    Ok(())
}

#[test]
fn a_skin_size_adjustment_changes_builtin_bursts_without_scaling_notes_or_moving_the_rim() -> Result {
    use urg_client::skins::{Catalog, Profile};
    use urg_renderer::batch::STRIDE;
    let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1,2,,,E\n", None, None)?;
    let media = Catalog::default();
    for field in [Ring, Lines] {
        player.switch(field)?;
        let draw = |size, effects| -> Result<Stage> {
            let profile = Profile {
                effect_size: size,
                ..Profile::default()
            };
            let mut stage = Stage::default();
            stage.skin = Some(media.prepare(&profile)?);
            stage.draw(
                &player,
                0.03,
                [640.0, 480.0],
                Layers {
                    effects,
                    ..Layers::default()
                },
            );
            Ok(stage)
        };
        assert_eq!(draw(70, false)?.batch, draw(155, false)?.batch);
        let small = draw(70, true)?.batch;
        let large = draw(155, true)?.batch;
        // The glow is the first changed instance. Larger arcs can use more segments.
        let (a, b) = small
            .data()
            .as_chunks::<STRIDE>()
            .0
            .iter()
            .zip(large.data().as_chunks::<STRIDE>().0)
            .find(|(a, b)| a != b)
            .ok_or("the built-in glow should scale")?;
        assert_eq!(&a[..4], &b[..4]);
        assert!((a[4] / b[4] - 70.0 / 155.0).abs() < 1e-5);
    }
    Ok(())
}

#[test]
fn builtin_bursts_keep_a_core_without_sparks_and_zero_strength_only_hides_effects() -> Result {
    let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1,,,,E\n", None, None)?;
    let mut stage = Stage::default();
    for field in [Ring, Lines] {
        player.switch(field)?;
        let draw = |stage: &mut Stage, effects| {
            let layers = Layers {
                effects,
                ..Layers::default()
            };
            stage.draw(&player, 0.03, [600.0, 600.0], layers)
        };
        stage.grade_style.feedback = Default::default();
        let score = draw(&mut stage, true);
        let full = stage.clone();
        stage.grade_style.feedback.particles = Some(false);
        assert_eq!(draw(&mut stage, true), score);
        let core = stage.batch.instances();
        assert!(core < full.batch.instances());
        stage.grade_style.feedback.hit_strength = Some(0);
        assert_eq!(draw(&mut stage, true), score);
        assert_eq!(stage.labels, full.labels);
        let dark = stage.batch.clone();
        assert!(dark.instances() < core);
        stage.grade_style.feedback = Default::default();
        assert_eq!(draw(&mut stage, false), score);
        assert_eq!(stage.batch, dark);
    }
    Ok(())
}

#[test]
fn grade_positions_only_change_the_labels_and_not_the_impacts_or_score() -> Result {
    use urg_library::local::{GradePosition, PerfectLabel};

    let mut player = Player::read(&unary("Unary.adx")?, None, Some("remaster"))?;
    let draw = |stage: &mut Stage, player: &Player| stage.draw(player, 28.21, [800.0, 500.0], Layers::default());
    let mut stage = Stage::default();
    let state = draw(&mut stage, &player).ok_or("missing autoplay")?;
    assert_eq!(state.combo, 152);
    let active: Vec<_> = stage.labels.iter().filter(|label| label.opacity > 0.5).collect();
    assert_eq!(active.len(), 2);
    assert!(active.iter().all(|label| label.text == "PERFECT"));
    assert!((active[0].center.0 - 400.0) * (active[1].center.0 - 400.0) < 0.0);
    assert!(stage.combo_grade.is_none());

    let mut hidden = Stage::default();
    hidden.grade_style.hud = false;
    assert_eq!(draw(&mut hidden, &player), Some(state));
    assert!(hidden.labels.is_empty() && hidden.combo_grade.is_none());
    assert_eq!(hidden.batch, stage.batch);

    stage.grade_style.ring_grade = GradePosition::Combo;
    stage.grade_style.perfect_label = PerfectLabel::Critical;
    assert_eq!(draw(&mut stage, &player), Some(state));
    assert!(stage.labels.is_empty());
    assert_eq!(stage.combo_grade.as_ref().ok_or("grade")?.text, "CRITICAL PERFECT");
    assert_eq!(hidden.batch, stage.batch);

    player.switch(Lines)?;
    let falling = draw(&mut stage, &player).ok_or("falling autoplay")?;
    assert!(stage.labels.is_empty() && stage.combo_grade.is_none());
    stage.grade_style.line_grade = GradePosition::Hit;
    assert_eq!(draw(&mut stage, &player), Some(falling));
    assert!(!stage.labels.is_empty());
    assert!(stage.labels.iter().all(|label| label.text == "PERFECT"));
    player.set_auto(false);
    assert!(draw(&mut stage, &player).is_none());
    assert!(stage.labels.is_empty() && stage.combo_grade.is_none());
    Ok(())
}

#[test]
fn hold_press_and_break_text_are_independent_of_the_scored_event() -> Result {
    use urg_library::local::{BreakLabel, HoldLabel, PerfectLabel};

    let player = Player::read(b"&first=0\n&inote_5=(120){4}1b/Ch[4:2],,,E\n", None, None)?;
    let mut stage = Stage::default();
    let draw = |stage: &mut Stage| stage.draw(&player, 0.1, [640.0, 480.0], Layers::default());
    let state = draw(&mut stage).ok_or("autoplay")?;
    assert_eq!(state.combo, 1);
    assert_eq!(stage.labels.len(), 1);
    assert_eq!(stage.labels[0].text, "2600");
    stage.grade_style.hold_label = HoldLabel::Both;
    assert_eq!(draw(&mut stage), Some(state));
    assert_eq!(stage.labels.len(), 2);
    assert!(stage.labels.iter().any(|label| label.text == "PERFECT"));
    stage.grade_style.break_label = BreakLabel::Grade;
    stage.grade_style.perfect_label = PerfectLabel::Critical;
    assert_eq!(draw(&mut stage), Some(state));
    assert!(stage.labels.iter().all(|label| label.text == "CRITICAL PERFECT"));
    stage.draw(&player, 1.1, [640.0, 480.0], Layers::default());
    assert_eq!(stage.labels.len(), 1);
    assert_eq!(stage.labels[0].text, "CRITICAL PERFECT");
    Ok(())
}

#[test]
fn sustained_ring_gestures_keep_their_own_feedback_without_the_finger_trail() -> Result {
    let chart = b"&first=0\n&inote_5=(120){4}1h[4:2]/Ch[4:2],,,1-5[4:1],,,E\n";
    let mut player = Player::read(chart, None, None)?;
    let draw = |player: &Player, at, effects| {
        let mut stage = Stage::default();
        let hud = stage.draw(
            player,
            at,
            [720.0, 720.0],
            Layers {
                effects,
                contacts: false,
            },
        );
        assert!(!stage.batch.is_truncated());
        (stage, hud)
    };
    for at in [0.0, 0.67, 1.05, 1.54, 2.25, 2.53] {
        let (lit, hud) = draw(&player, at, true);
        let (plain, expected) = draw(&player, at, false);
        assert_eq!(hud, expected);
        assert!(lit.batch.instances() > plain.batch.instances(), "no effect at {at}");
        player.seek(0.0, at)?;
        assert_eq!(draw(&player, at, true).0, lit);
    }
    for at in [1.42, 1.93, 2.98] {
        assert_eq!(draw(&player, at, true), draw(&player, at, false));
    }
    player.set_auto(false);
    assert_eq!(draw(&player, 0.67, true), draw(&player, 0.67, false));
    Ok(())
}

#[test]
fn unary_falling_hold_tracks_live_updates_without_retriggering_audio_or_score() -> Result {
    use urg_client::Scene;
    use urg_renderer::lines::{EffectClock, EffectPhase};

    let mut player = Player::read(&unary("Unary.pez")?, None, None)?;
    let start = player.timeline().seconds_at_f64(272.0);
    let end = player.timeline().seconds_at_f64(275.0);
    let view = player.view();
    let hit = view
        .demo()
        .hits()
        .iter()
        .find(|hit| (hit.start - start).abs() < 1e-6 && (hit.at - end).abs() < 1e-6)
        .ok_or("Unary Hold on beats 272–275")?;
    let Scene::Lines(scene) = view.scene() else {
        return Err("lines".into());
    };
    let mut clock = EffectClock::default();
    let mut sample = |at, rate| {
        scene
            .auto_effects_with_clock(at, rate, &mut clock)
            .into_iter()
            .filter(|effect| effect.id == hit.id)
            .collect::<Vec<_>>()
    };
    assert!(sample(hit.start - 0.01, 1.0).is_empty());
    assert!(sample(hit.start, 1.0).is_empty());
    assert_eq!(sample(hit.start + 0.01, 1.0)[0].phase, EffectPhase::Press);
    assert_eq!(sample(hit.start + 0.15, 2.0).len(), 1);
    assert_eq!(sample(hit.start + 0.16, 2.0).len(), 2);
    assert_eq!(sample(hit.start + 0.23, 2.0).len(), 3);
    assert_eq!(sample(hit.start + 0.70, 2.0).len(), 4);
    let release = sample(hit.at, 1.0);
    assert_eq!(release.len(), 1);
    assert_eq!(release[0].phase, EffectPhase::Release);
    assert_eq!(
        view.cues()
            .iter()
            .filter(|cue| cue.start == hit.start && cue.judged == hit.at)
            .count(),
        1
    );
    assert_eq!(
        view.demo()
            .settled(hit.start - 0.01, hit.at)
            .iter()
            .filter(|h| h.id == hit.id)
            .count(),
        1
    );

    let mut live = Stage::default();
    let mut reference = Stage::default();
    let draw = |stage: &mut Stage, player: &Player, at| {
        stage.draw(player, at, [800.0, 450.0], Layers::default());
        stage.batch.data().to_vec()
    };
    player.seek(0.0, start)?;
    player.play(0.0);
    draw(&mut live, &player, start);
    let late = draw(&mut live, &player, start + 0.4);
    assert_ne!(late, draw(&mut reference, &player, start + 0.4));
    player.pause(0.4);
    assert_eq!(late, draw(&mut live, &player, start + 0.4));
    player.seek(0.4, start + 0.7)?;
    assert_eq!(
        draw(&mut live, &player, start + 0.7),
        draw(&mut reference, &player, start + 0.7)
    );
    Ok(())
}

#[test]
fn rainbow_uses_chart_seconds_even_without_package_effects_or_a_running_clock() -> Result {
    use urg_client::screen::Pass;
    let mut player = Player::read(b"&first=1\n&inote_5=(120){4}1,2,3,4,5,6,7,8,E\n", None, None)?;
    assert!(player.screen_frame(0.99, false, true).is_none());
    assert!(player.screen_frame(2.0, true, false).is_none());
    for (field, rate) in [(Ring, 1.0), (Lines, 1.5), (Ring, 0.75)] {
        player.switch_with(field, &Options::default())?;
        player.set_rate(0.0, rate)?;
        for (at, shift) in [(1.0, 0.0), (2.5, 4.5), (3.0, 0.0), (1.25, 0.75)] {
            player.seek(0.0, at)?;
            let frame = player
                .screen_frame(player.frame(0.0).seconds, false, true)
                .ok_or("rainbow")?;
            assert!(!frame.global);
            assert_eq!(frame.passes, [Pass::Rainbow(shift)]);
            let (id, params) = frame.passes[0].packed().ok_or("packed")?;
            assert_eq!((id, params[0]), (-1, shift));
        }
    }
    Ok(())
}

#[test]
fn on_line_touch_conflicts_keep_one_attack_and_all_original_firework_times() -> Result {
    use urg_converter::{LINE_Y, TouchLayout};

    let data = b"&first=1\n&inote_5=(120){4}B1hf[1:1]/1,D2f/E2f,4/5/Cf,3h[8:1]/D3f,,,,E\n";
    let mut player = Player::read(data, None, None)?;
    let once_per_chord = [1.5, 2.0, 2.5, 3.0];
    assert_eq!(player.view().firework_times(), once_per_chord);
    let options = Options {
        touches: TouchLayout::Line,
        ..Default::default()
    };
    player.switch_with(Lines, &options)?;
    let view = player.view();
    assert_eq!(view.demo().hits().len(), 6);
    assert_eq!(view.cues().iter().filter(|cue| cue.start == 1.0).count(), 1);
    let bursts = |at| {
        view.line_fireworks(at, 1.0)
            .into_iter()
            .filter(|f| f.progress == 0.0)
            .collect::<Vec<_>>()
    };
    assert!(bursts(1.0).is_empty());
    assert_eq!(view.firework_times(), once_per_chord);
    let pair = bursts(1.5);
    assert_eq!(pair.len(), 2);
    assert_ne!(pair[0].id, pair[1].id);
    assert_eq!(pair[0].point, pair[1].point);
    assert_eq!(bursts(2.0)[0].point.x, 0.0);
    assert_eq!(bursts(2.5).len(), 1);
    assert_eq!(bursts(3.0)[0].point.y, LINE_Y);
    player.seek(0.0, 3.0)?;
    assert!(player.view().line_fireworks(3.0, 1.0).iter().any(|f| f.progress == 0.0));
    player.switch_with(
        Lines,
        &Options {
            touches: TouchLayout::Converge,
            ..options
        },
    )?;
    assert_eq!(player.view().demo().hits().len(), 9);
    assert_eq!(player.view().firework_times(), once_per_chord);
    Ok(())
}

#[test]
fn touch_hold_audio_merges_overlaps_and_survives_both_falling_mappings() -> Result {
    use urg_converter::TouchLayout;
    let data = b"&first=1\n&inote_5=(120){4}1/B1hf[1:1],Ch[2:1],D1h[1:1],2h[1:1],,,,E1h[4:1],E\n";
    let mut player = Player::read(data, None, None)?;
    let spans = [[1.0, 4.0], [4.5, 5.0]];
    assert_eq!(&*player.view().touch_holds(), &spans);
    for touches in [TouchLayout::Line, TouchLayout::Converge] {
        player.switch_with(
            Lines,
            &Options {
                touches,
                ..Options::default()
            },
        )?;
        assert_eq!(&*player.view().touch_holds(), &spans);
        assert_eq!(player.view().firework_times(), [3.0]);
    }
    let mut native = Player::read(&unary("Unary.pez")?, None, None)?;
    assert!(native.view().touch_holds().is_empty());
    native.switch(Ring)?;
    assert!(native.view().touch_holds().is_empty());
    Ok(())
}

#[test]
fn unary_touch_fireworks_follow_the_mapping_and_only_burst_at_settlement() -> Result {
    use urg_converter::{FireworkLayout, LINE_Y, TouchLayout};
    let mut player = Player::read(&unary("Unary.adx")?, None, Some("remaster"))?;
    for touches in [TouchLayout::Converge, TouchLayout::Line] {
        let options = Options {
            touches,
            fireworks: FireworkLayout::Lines,
            ..Options::default()
        };
        for mode in [SlidePreview::Track, SlidePreview::Independent] {
            player.set_slide_preview(mode);
            player.switch_with(Lines, &options)?;
            let view = player.view();
            let report = view.report().ok_or("mapped view")?;
            assert!(
                !report
                    .entries
                    .iter()
                    .any(|change| change.diagnostic.code.starts_with("convert.firework_"))
            );
            let hold = view
                .demo()
                .hits()
                .iter()
                .find(|hit| (160.0..160.1).contains(&hit.start) && (161.7..161.8).contains(&hit.at))
                .ok_or("closing Touch Hold")?;
            let bursts = |at: f64| {
                view.line_fireworks(at, 1.0)
                    .into_iter()
                    .filter(|burst| burst.id == hold.id)
                    .collect::<Vec<_>>()
            };
            assert!(bursts(hold.start).is_empty());
            assert!(bursts(hold.at.next_down()).is_empty());
            let [burst] = bursts(hold.at)[..] else {
                return Err("expected one burst".into());
            };
            assert_eq!(burst.progress, 0.0);
            assert_eq!(burst.point.x, 0.0);
            assert_eq!(burst.point.y == LINE_Y, touches == TouchLayout::Line);
            assert_eq!(bursts(hold.at + 0.75)[0].progress, 0.5);
            assert!(bursts(hold.at + 1.5).is_empty());
            let singles = view
                .demo()
                .hits()
                .iter()
                .filter(|hit| {
                    hit.start == hit.at && view.line_fireworks(hit.at, 1.0).iter().any(|burst| burst.id == hit.id)
                })
                .count();
            assert!(singles > 0);
        }
        let (export, report) = player
            .source()
            .convert_selected(Lines, &options, Some("remaster".into()))?;
        assert!(
            report
                .entries
                .iter()
                .any(|change| change.diagnostic.code == "convert.firework_lines")
        );
        let field = export.chart(Some("remaster"))?.lines.as_ref().ok_or("export")?;
        assert!(field.lines.iter().any(|line| line.name.starts_with("firework ")));
    }
    let native = Player::read(&unary("Unary.pez")?, None, None)?;
    assert!(native.view().line_fireworks(161.78, 1.0).is_empty());
    Ok(())
}

#[test]
fn unary_master_touch_helpers_disappear_together_and_never_score() -> Result {
    let mut player = Player::read(&unary("Unary.adx")?, None, Some("master"))?;
    player.set_slide_preview(SlidePreview::Track);
    let mapping = Options {
        touches: urg_converter::TouchLayout::Converge,
        ..Options::default()
    };
    player.switch_with(Lines, &mapping)?;
    let view = player.view();
    let report = view.report().ok_or("mapped view")?;
    let origin = report
        .origins
        .iter()
        .find(|origin| {
            view.touch_piece(origin.note)
                .is_some_and(|piece| piece.start == piece.end && (36.0..38.0).contains(&piece.start))
        })
        .ok_or("ordinary Touch near 37 seconds")?;
    let ids: Vec<_> = report
        .origins
        .iter()
        .filter(|item| item.source == origin.source)
        .map(|item| item.note)
        .collect();
    assert_eq!(ids.len(), 4);
    let time = view.touch_piece(origin.note).ok_or("piece")?.start;
    let source = origin.source;
    assert_eq!(view.demo().hits().iter().filter(|hit| ids.contains(&hit.id)).count(), 1);
    for auto in [true, false] {
        player.set_auto(auto);
        for (at, count) in [(time - 0.01, 4), (time + 0.01, usize::from(!auto)), (time + 0.5, 0)] {
            let Picture::Lines { field, .. } = player.frame_at(at).picture else {
                return Err("expected lines".into());
            };
            assert_eq!(
                field.notes.iter().filter(|note| ids.contains(&note.id)).count(),
                count,
                "time {at}"
            );
        }
    }
    player.switch(Ring)?;
    for auto in [false, true] {
        player.set_auto(auto);
        for (delta, shown) in [(-0.01, true), (0.08, !auto), (0.5, false), (-0.01, true)] {
            let frame = player.frame_at(time + delta);
            assert_eq!(frame.demo.is_some(), auto);
            let Picture::Ring { notes, .. } = frame.picture else {
                return Err("expected ring".into());
            };
            assert_eq!(
                notes.notes.iter().any(|note| note.id == source),
                shown,
                "auto {auto} delta {delta}"
            );
        }
    }
    Ok(())
}

#[test]
fn unary_presentation_previews_the_written_pez_without_scoring_its_touch_effects() -> Result {
    let adx = Chart::read(&unary("Unary.adx")?, None)?;
    let id = Some(String::from("remaster"));
    let (converted, _) = adx.convert_selected(Lines, &Options::from(Strategy::Presentation), id.clone())?;
    let (bytes, _) = converted.export_with_source(Format::Pez, id, Some(&adx))?;
    let mut player = Player::read(&bytes, None, None)?;
    assert_eq!(player.view().field(), Lines);
    assert_eq!(player.view().notes().spans().len(), 1770 + 234);
    assert_eq!(player.view().demo().at(player.end()).combo, 1770);
    for enabled in [true, false] {
        player.set_auto(enabled);
        unary_touch::check(player.source().chart(None)?, |at| {
            let Picture::Lines { field, .. } = player.frame_at(at).picture else {
                panic!("expected the exported line layout");
            };
            field
        });
    }
    Ok(())
}

#[test]
fn preparing_a_fresh_difficulty_shares_the_package_without_mutating_the_original() -> Result {
    let mut player = Player::read(SLIDE, None, None)?;
    player.set_rate(0.0, 1.5)?;
    player.set_scroll_rate(2.0)?;
    player.set_auto(false);
    player.set_loop(0.0, Some((0.5, 1.0)))?;
    player.bookmarks_mut().add(0.75, "example")?;
    player.switch(Lines)?;
    player.play(0.0);
    let current = player.frame(1.25);
    assert!(player.for_difficulty("missing").is_err());
    let mut next = player.for_difficulty(player.id())?;
    assert!(std::ptr::eq(next.source(), player.source()));
    assert_eq!(next.view().field(), Ring);
    assert_eq!(next.transport().rate(), 1.5);
    assert_eq!(next.scroll_rate(), 2.0);
    assert!(!next.is_auto());
    assert!(!next.is_playing(1.25));
    assert!(next.transport().loop_range().is_none());
    assert!(next.bookmarks().list().is_empty());
    next.seek(1.25, 1.0)?;
    assert!(player.is_playing(1.25));
    assert_eq!(player.bookmarks().list().len(), 1);
    assert!(player.frame(1.25) == current);
    Ok(())
}

#[test]
fn deferred_difficulty_owns_the_request_without_borrowing_the_live_clock() -> Result {
    let mut player = Player::read(b"&inote_4=(120){4}1,E\n&inote_5=(120){4}2,3,E\n", None, Some("expert"))?;
    player.set_rate(0.0, 1.5)?;
    player.set_scroll_rate(2.0)?;
    player.set_auto(false);
    player.play(0.0);
    let request = player.begin_difficulty("master");
    player.set_rate(0.1, 0.75)?;
    player.set_scroll_rate(1.0)?;
    player.set_auto(true);
    assert!(player.begin_difficulty("missing").prepare().is_err());
    let next = std::thread::spawn(move || request.prepare())
        .join()
        .map_err(|_| "worker")??;
    assert!(std::ptr::eq(next.source(), player.source()));
    assert_eq!(next.id(), "master");
    assert_eq!(next.transport().rate(), 1.5);
    assert_eq!(next.scroll_rate(), 2.0);
    assert!(!next.is_auto() && !next.is_playing(1.0));
    assert_eq!(player.id(), "expert");
    assert_eq!(player.transport().rate(), 0.75);
    assert!(player.is_auto() && player.is_playing(0.25));
    Ok(())
}

#[test]
fn unary_adx_maps_only_the_selected_difficulty_and_keeps_its_source() -> Result {
    let mut player = Player::read(&unary("Unary.adx")?, None, Some("remaster"))?;
    assert_eq!(player.source().format(), Format::Adx);
    assert_eq!(player.source().document().charts.len(), 5);
    assert_eq!(player.view().notes().spans().len(), 1022);
    assert_eq!(player.view().demo().hits().len(), 1111);
    player.set_rate(0.0, 0.75)?;
    player.set_loop(0.0, Some((10.0, 12.0)))?;
    player.play(0.0);
    let before = player.frame(15.0);
    assert_eq!(before.seconds, 11.25);
    player.switch(Lines)?;
    assert!(player.is_playing(15.0));
    let mapped = player.frame(15.0);
    assert_eq!(mapped.seconds, 11.25);
    assert_eq!(player.view().report().expect("mapped").summary.source_objects, 1022);
    assert!(
        player
            .source()
            .document()
            .charts
            .iter()
            .all(|chart| chart.lines.is_none())
    );
    assert!(player.select("missing").is_err());
    assert!(player.frame(15.0) == mapped);
    player.switch(Ring)?;
    assert!(player.frame(15.0) == before);
    player.select("basic")?;
    assert_eq!(player.id(), "basic");
    assert_eq!(player.view().notes().spans().len(), 217);
    assert!(!player.is_playing(20.0));
    assert!(player.transport().loop_range().is_none());
    assert_eq!(player.transport().rate(), 0.75);
    player.switch(Lines)?;
    assert_eq!(player.view().report().expect("new map").summary.source_objects, 217);
    Ok(())
}

#[test]
fn marking_a_loop_cues_its_earlier_endpoint_without_starting_or_stopping_playback() -> Result {
    let mut player = Player::read(SLIDE, None, None)?;
    player.begin_loop(1.0, 1.0, 0.5)?;
    assert!(!player.is_playing(1.0));
    assert_eq!(player.transport().position(3.0).position, 0.5);
    player.play(3.0);
    player.begin_loop(3.25, 0.25, 0.75)?;
    assert!(player.is_playing(3.25));
    assert_eq!(player.transport().position(3.25).position, 0.25);
    let expected = player.transport().position(3.875);
    assert_eq!((expected.position, expected.laps), (0.375, 1));
    for (a, b) in [(0.5, 0.5), (f64::NAN, 1.0), (0.0, f64::INFINITY)] {
        assert!(player.begin_loop(3.5, a, b).is_err());
        assert_eq!(player.transport().position(3.875), expected);
    }
    Ok(())
}

#[test]
fn unary_fan_and_split_paths_keep_their_own_settlements_after_seek_and_loop() -> Result {
    let mut player = Player::read(&unary("Unary.adx")?, None, Some("remaster"))?;
    let original = player.view().cues();
    let path_times = |cues: &[urg_client::Cue]| {
        cues.iter()
            .filter(|cue| {
                cue.sound == Sound::Path && ((68.2..68.3).contains(&cue.start) || (75.2..75.4).contains(&cue.start))
            })
            .map(|cue| (cue.start, cue.judged))
            .collect::<Vec<_>>()
    };
    let times = path_times(&original);
    assert_eq!(times.len(), 3, "{times:?}");
    assert!(times[0].0 < 68.25 && times[0].1 > 68.25);
    assert_eq!(times[1], times[2]);
    let render = |p: &Player, at: f64| {
        let mut stage = Stage::default();
        stage.draw(p, at, [1350.0, 900.0], Layers::default());
        assert!(!stage.batch.is_truncated());
        assert!(stage.batch.data().iter().all(|v| v.is_finite()));
        stage
    };
    let mut stages = Vec::new();
    for mode in [SlidePreview::Track, SlidePreview::Floating, SlidePreview::Original] {
        player.set_slide_preview(mode);
        player.switch(Lines)?;
        let cues = player.view().cues();
        assert_eq!(path_times(&cues), times);
        for (start, end) in &times {
            let expected = if *start < 70.0 { 1 } else { 2 };
            let demo = player.view().demo();
            let hits: Vec<_> = demo
                .settled(end.next_down(), *end)
                .iter()
                .filter(|hit| hit.start == *start)
                .collect();
            assert_eq!(hits.len(), expected);
            let spans = player.view().notes().overlapping(*start, *start);
            for hit in hits {
                assert!(
                    spans
                        .iter()
                        .any(|span| span.id == hit.id && span.start == *start && span.end == *end)
                );
            }
        }
        let still = render(&player, 68.25);
        for frame in 0..30 {
            render(&player, 67.75 + f64::from(frame) / 60.0);
        }
        assert_eq!(render(&player, 68.25), still);
        player.seek(0.0, 68.25)?;
        player.set_loop(0.0, Some((68.0, 69.0)))?;
        player.play(0.0);
        let lap = player.transport().position(1.0);
        assert_eq!(lap.laps, 1);
        assert_eq!(render(&player, lap.position), still);
        assert_eq!(player.frame(1.0).demo, player.frame_at(68.25).demo);
        player.pause(1.0);
        player.set_loop(1.0, None)?;
        assert!(!stages.contains(&still));
        stages.push(still);
    }
    player.switch(Ring)?;
    assert_eq!(player.view().cues(), original);
    Ok(())
}

#[test]
fn mapped_flicks_start_at_movement_not_the_head_and_inactive_options_are_cached() -> Result {
    let mut player = Player::read(SLIDE, None, None)?;
    player.set_slide_preview(SlidePreview::StartFlick);
    let pending = player.begin_switch(Lines).ok_or("uncached")?.prepare()?;
    assert!(player.finish_switch(pending));
    let sounds = |p: &Player| {
        p.view()
            .cues()
            .into_iter()
            .map(|cue| (cue.start, cue.sound))
            .collect::<Vec<_>>()
    };
    let start = sounds(&player);
    assert_eq!(start[0], (0.0, Sound::Tap));
    assert_eq!(start[1], (0.5, Sound::Flick));
    player.set_mapping(Options {
        slide_flicks: urg_converter::SlideFlickLayout::Head,
        ..Options::default()
    });
    assert!(player.begin_switch(Lines).is_none());
    player.set_slide_preview(SlidePreview::EndFlick);
    player.switch(Lines)?;
    assert!(sounds(&player).contains(&(1.5, Sound::Flick)));
    player.set_slide_preview(SlidePreview::Independent);
    player.switch(Lines)?;
    let independent = sounds(&player);
    assert_eq!(independent[0], (0.0, Sound::Flick));
    assert!(independent.iter().filter(|(_, sound)| *sound == Sound::Drag).count() > 1);
    player.set_slide_preview(SlidePreview::StartFlick);
    player.switch(Lines)?;
    assert_eq!(sounds(&player), start);
    let mut native = Player::read(&unary("Unary.pez")?, None, None)?;
    native.set_slide_preview(SlidePreview::Floating);
    assert!(native.begin_switch(Lines).is_none());
    Ok(())
}

#[test]
fn seeking_into_a_slide_matches_continuous_play_and_looping() -> Result {
    let mut player = Player::read(SLIDE, None, None)?;
    player.play(0.0);
    for frame in 0..48 {
        player.frame(f64::from(frame) / 60.0);
    }
    let expected = player.frame(0.875);
    let Picture::Ring { fingers, .. } = &expected.picture else {
        panic!("expected ring");
    };
    assert!(!fingers.is_empty());
    player.pause(2.0);
    player.seek(2.0, 0.875)?;
    assert_eq!(expected, player.frame(3.0));
    player.set_auto(false);
    let off = player.frame(4.0);
    assert_eq!(off.demo, None);
    assert!(matches!(off.picture, Picture::Ring { fingers, .. } if fingers.is_empty()));
    player.set_auto(true);
    player.set_loop(5.0, Some((0.5, 1.0)))?;
    player.play(6.0);
    assert_eq!(expected, player.frame(7.0));
    assert_eq!(player.transport().position(7.0).laps, 2);
    player.switch(Lines)?;
    player.switch(Ring)?;
    assert_eq!(expected, player.frame(7.0));
    Ok(())
}

#[test]
fn both_native_fields_take_precedence_even_with_a_strict_mapping_policy() -> Result {
    let (source, _) = Chart::read(SLIDE, None)?.convert(Lines, &Options::default())?;
    let mut player = Player::open(source, None)?;
    let strict = Options::from(Strategy::Strict);
    player.switch_with(Lines, &strict)?;
    assert!(player.view().report().is_none());
    assert!(matches!(player.frame(0.0).picture, Picture::Lines { .. }));
    player.switch_with(Ring, &strict)?;
    assert!(player.view().report().is_none());
    Ok(())
}

#[test]
fn time_bounds_match_all_native_notes_even_if_the_first_view_is_empty() -> Result {
    use urg_core::Rational;
    use urg_playback::NoteIndex;
    use urg_urc::line::LineNoteKind;

    let (source, _) = Chart::read(SLIDE, None)?.convert(Lines, &Options::default())?;
    let mut dual = source.document().clone();
    let chart = &mut dual.charts[0];
    chart.timing.offset = Rational::from(-2);
    let line = chart.lines.as_mut().ok_or("lines")?;
    let fake = line.lines.iter_mut().flat_map(|l| &mut l.notes).next().ok_or("note")?;
    fake.kind = LineNoteKind::Hold;
    fake.beat = Rational::from(0);
    fake.end_beat = Rational::from(20);
    fake.is_fake = true;

    let cases: &[(&[_], bool)] = &[
        (&[Ring], false),
        (&[Ring], true),
        (&[Lines], false),
        (&[Ring, Lines], false),
        (&[Ring, Lines], true),
    ];
    for &(fields, empty_ring) in cases {
        let mut document = dual.clone();
        let chart = &mut document.charts[0];
        if !fields.contains(&Ring) {
            chart.ring = None;
        } else if empty_ring {
            chart.ring.as_mut().ok_or("ring")?.notes.clear();
        }
        if !fields.contains(&Lines) {
            chart.lines = None;
        }
        let all = NoteIndex::new(chart);
        let start = all.spans().first().map_or(0.0, |note| note.start.min(0.0));
        let end = all.end().unwrap_or(0.0).max(0.0) + 2.0;
        let mut player = Player::open(Chart::from_document(document), None)?;
        assert_eq!((player.start(), player.end()), (start, end));
        for field in fields {
            player.switch(*field)?;
            assert_eq!((player.start(), player.end()), (start, end));
            assert!(player.view().report().is_none());
        }
        player.set_audio_length(0.0, Some(end + 5.0))?;
        assert_eq!(player.end(), end + 5.0);
        player.set_audio_length(0.0, None)?;
        assert_eq!((player.start(), player.end()), (start, end));
    }
    Ok(())
}

#[test]
fn deferred_layouts_use_the_live_clock_and_leave_both_cached_views_available() -> Result {
    let mut player = Player::read(SLIDE, None, None)?;
    let native = player.frame_at(0.75);
    assert!(player.begin_switch(Ring).is_none());
    let request = player.begin_switch(Lines).ok_or("uncached view")?;
    let pending = std::thread::spawn(move || request.prepare());
    assert_eq!(player.frame_at(0.75), native);
    player.begin_loop(0.0, 0.5, 1.25)?;
    player.play(1.0);
    player.set_rate(1.25, 1.5)?;
    player.seek(1.5, 0.875)?;
    player.set_scroll_rate(2.0)?;
    player.bookmarks_mut().add(0.75, "slide")?;
    let adjusted = player.frame_at(0.75);
    let before = player.transport().position(2.25);
    let ready = pending.join().map_err(|_| "view worker")??;
    assert_eq!(ready.view().field(), Lines);
    assert_eq!(player.view().field(), Ring);
    assert!(player.finish_switch(ready));
    assert_eq!(player.transport().position(2.25), before);
    assert_eq!(player.transport().rate(), 1.5);
    assert_eq!(player.scroll_rate(), 2.0);
    assert!(player.is_playing(2.25));
    assert_eq!(player.bookmarks().list().len(), 1);
    let mapped = player.frame_at(0.75);
    assert_eq!(player.view().field(), Lines);
    assert!(player.view().report().is_some());
    player.pause(2.25);
    assert!(player.begin_switch(Ring).is_none());
    assert_eq!(player.frame_at(0.75), adjusted);
    assert!(player.begin_switch(Lines).is_none());
    assert_eq!(player.frame_at(0.75), mapped);
    assert!(!player.is_playing(3.0));
    Ok(())
}

#[test]
fn a_prepared_view_cannot_replace_another_package_or_difficulty() -> Result {
    let data = b"&title=Levels\n&inote_4=(120){4}1,E\n&inote_5=(120){4}2,E\n";
    let mut player = Player::read(data, None, None)?;
    let first = player.id().to_owned();
    let second = player
        .source()
        .document()
        .charts
        .iter()
        .find(|c| c.id != first)
        .ok_or("second")?
        .id
        .clone();
    let other_level = player.begin_switch(Lines).ok_or("uncached view")?.prepare()?;
    let other_package = player.begin_switch(Lines).ok_or("still uncached")?.prepare()?;
    player.select(&second)?;
    let expected = player.frame_at(0.0);
    assert!(!player.finish_switch(other_level));
    assert_eq!(player.frame_at(0.0), expected);
    drop(player);
    let mut reopened = Player::read(data, None, Some(&first))?;
    let original = reopened.frame_at(0.0);
    assert!(!reopened.finish_switch(other_package));
    assert_eq!(reopened.frame_at(0.0), original);
    assert!(reopened.begin_switch(Lines).is_some());
    Ok(())
}

#[test]
fn failed_strict_mapping_retains_both_working_views() -> Result {
    let mut player = Player::read(SLIDE, None, None)?;
    let original = player.frame_at(1.125);
    player.switch(Lines)?;
    let mapped = player.frame_at(1.125);
    assert!(player.switch_with(Lines, &Options::from(Strategy::Strict)).is_err());
    assert_eq!(mapped, player.frame_at(1.125));
    player.switch(Ring)?;
    assert_eq!(original, player.frame_at(1.125));
    Ok(())
}

#[test]
fn a_silent_preview_steps_at_song_time_and_stops_before_rewinding() -> Result {
    let mut player = Player::read(SLIDE, None, None)?;
    assert!(player.source().media_paths(None)?.music.is_none());
    player.step(1.0, Unit::Measures, 1)?;
    player.step(1.0, Unit::Beats, -1)?;
    player.step(1.0, Unit::Seconds, -1)?;
    player.step(1.0, Unit::Frames { per_second: 60 }, 1)?;
    assert_eq!(player.frame(1.0).seconds, 31.0 / 60.0);
    assert!(!player.is_playing(1.0));
    let end = player.end();
    player.set_audio_length(1.0, Some(60.0))?;
    assert_eq!(player.end(), 60.0);
    player.set_audio_length(1.0, None)?;
    assert_eq!(player.end(), end);
    player.play(1.0);
    assert!(!player.is_playing(100.0));
    player.seek(101.0, 1.0)?;
    assert_eq!(player.frame(102.0).seconds, 1.0);
    assert!(!player.is_playing(102.0));
    player.seek(103.0, 500.0)?;
    player.play(104.0);
    assert_eq!(player.frame(104.5).seconds, 0.5);
    Ok(())
}

#[test]
fn scroll_changes_keep_audio_time_fingers_and_score_across_layouts() -> Result {
    let mut player = Player::read(SLIDE, None, None)?;
    player.play(0.0);
    let before = player.frame(0.875);
    player.set_scroll_rate(2.0)?;
    assert!(player.set_scroll_rate(f64::NAN).is_err());
    let after = player.frame(0.875);
    assert_eq!(before.demo, after.demo);
    assert_eq!(before.seconds, after.seconds);
    let Picture::Ring { fingers, .. } = before.picture else {
        panic!("expected ring")
    };
    assert!(matches!(after.picture, Picture::Ring { fingers: ref current, .. } if *current == fingers));
    player.switch(Lines)?;
    assert_eq!(player.scroll_rate(), 2.0);
    assert_eq!(player.transport().rate(), 1.0);
    player.switch(Ring)?;
    assert_eq!(player.frame(0.875), after);
    Ok(())
}

#[test]
fn drawing_a_slide_after_a_seek_does_not_carry_trails_between_frames() -> Result {
    let mut player = Player::read(SLIDE, None, None)?;
    let mut stage = Stage::default();
    for field in [Ring, Lines] {
        player.switch(field)?;
        for size in [[900.0, 540.0], [390.0, 740.0]] {
            let layers = Layers::default();
            for i in 0..=60 {
                stage.draw(&player, f64::from(i) / 60.0, size, layers);
            }
            let expected = stage.clone();
            assert!(!expected.batch.is_truncated());
            assert!(expected.batch.instances() > 0);
            stage.draw(&player, 2.0, size, layers);
            stage.draw(&player, 1.0, size, layers);
            assert!(stage == expected);
            stage.draw(
                &player,
                1.0,
                size,
                Layers {
                    contacts: false,
                    effects: false,
                },
            );
            assert!(stage.batch.instances() < expected.batch.instances());
        }
    }
    stage.draw(&player, 1.0, [0.0, 0.0], Layers::default());
    assert!(stage.batch.data().is_empty());
    assert_eq!(stage.fixed_instances, 0);
    assert!(stage.labels.is_empty());
    Ok(())
}

#[test]
fn only_the_disc_stays_fixed_through_playback_and_a_round_trip_between_layouts() -> Result {
    let mut stage = Stage::default();
    let mut player = Player::read(&unary("Unary.adx")?, None, Some("remaster"))?;
    for size in [[391.0, 744.0], [1280.0, 720.0]] {
        let layers = Layers::default();
        stage.draw(&player, 68.25, size, layers);
        let count = stage.fixed_instances;
        assert!(count > 0 && count < stage.batch.instances());
        let floats = count * urg_renderer::batch::STRIDE;
        let disc = stage.batch.data()[..floats].to_vec();

        stage.draw(&player, 69.0, size, layers);
        assert_eq!(stage.fixed_instances, count);
        assert_eq!(&stage.batch.data()[..floats], &disc);

        player.switch(Lines)?;
        stage.draw(&player, 69.0, size, layers);
        assert_eq!(stage.fixed_instances, 0);
        player.switch(Ring)?;
        stage.draw(&player, 68.25, size, layers);
        assert_eq!(stage.fixed_instances, count);
        assert_eq!(&stage.batch.data()[..floats], &disc);
    }
    Ok(())
}

#[test]
fn measuring_a_slide_counts_distinct_notes_without_changing_the_stage() -> Result {
    let mut player = Player::read(SLIDE, None, None)?;
    let mut stage = Stage::default();
    let mut counter = NoteCounter::default();
    let size = [900.0, 540.0];
    let Picture::Ring { notes, .. } = player.frame_at(1.0).picture else {
        return Err("expected a ring playfield".into());
    };
    let ids: std::collections::BTreeSet<_> = notes.notes.iter().map(|note| note.id).collect();
    assert!(notes.notes.len() > ids.len(), "a moving star shares the path ID");
    for field in [Ring, Lines] {
        player.switch(field)?;
        for enabled in [true, false] {
            let layers = Layers {
                effects: enabled,
                contacts: enabled,
            };
            let hud = stage.draw(&player, 1.0, size, layers);
            let reference = stage.clone();
            assert_eq!(
                stage.draw_with_notes(&player, 1.0, size, layers, Some(&mut counter)),
                hud
            );
            assert_eq!(stage, reference);
            if field == Ring {
                assert_eq!(counter.count(), ids.len());
            } else {
                assert!(counter.count() > 0);
            }
            stage.draw_with_notes(&player, f64::NAN, size, layers, Some(&mut counter));
            assert_eq!(counter.count(), 0);
        }
    }
    Ok(())
}

#[test]
fn unary_draws_finite_instances_on_both_layouts() -> Result {
    let mut stage = Stage::default();
    let mut player = Player::read(&unary("Unary.adx")?, None, Some("remaster"))?;
    for field in [Ring, Lines] {
        player.switch(field)?;
        for i in 0..100 {
            let at = f64::from(i) * player.end() / 100.0;
            let result = stage.draw(&player, at, [1280.0, 640.0], Layers::default());
            assert_eq!(result, Some(player.view().demo().at(at)));
            assert!(!stage.batch.is_truncated());
            assert!(stage.batch.data().iter().all(|n| n.is_finite()));
        }
    }
    Ok(())
}

#[test]
fn invalid_commands_preserve_the_loop_and_the_clock() -> Result {
    let mut player = Player::read(SLIDE, None, None)?;
    player.set_loop(0.0, Some((1.0, 2.0)))?;
    player.play(0.0);
    let before = player.transport().clone();
    assert!(player.set_loop(1.0, Some((3.0, 2.0))).is_err());
    assert!(player.set_loop(1.0, Some((f64::NAN, 2.0))).is_err());
    assert!(player.seek(1.0, f64::NEG_INFINITY).is_err());
    assert!(player.set_rate(1.0, 0.0).is_err());
    assert!(player.set_audio_length(1.0, Some(f64::NAN)).is_err());
    assert_eq!(player.transport(), &before);
    Ok(())
}

#[test]
fn visual_offset_follows_speed_without_advancing_tones_or_a_paused_frame() -> Result {
    let mut player = Player::read(SLIDE, None, None)?;
    player.set_rate(0.0, 2.0)?;
    player.play(0.0);
    let sample = player.sample(0.5, Some((0, 0.9375)), 0.125);
    assert_eq!(sample.at, 0.9375);
    assert_eq!(sample.visual, 1.1875);
    assert!(!sample.resync);
    assert_eq!(player.transport().position(0.5).position, 1.0);
    let silent = player.sample(0.5, None, -0.125);
    assert_eq!((silent.at, silent.visual), (1.0, 0.75));
    assert!(!silent.resync);
    for cursor in [f64::NAN, f64::INFINITY, -0.01, 0.5] {
        let stale = player.sample(0.5, Some((0, cursor)), f64::NAN);
        assert!(stale.resync);
        assert_eq!((stale.at, stale.visual), (1.0, 1.0));
    }
    player.pause(0.5);
    let still = player.sample(1.0, Some((0, 0.9375)), 0.125);
    assert_eq!((still.at, still.visual), (1.0, 1.0));
    player.play(1.0);
    let end = player.sample(100.0, Some((0, 0.0)), -0.5);
    assert_eq!((end.at, end.visual), (player.end(), player.end()));
    Ok(())
}

#[test]
fn samples_from_other_laps_and_outside_a_loop_do_not_leak_into_the_current_frame() -> Result {
    let mut player = Player::read(SLIDE, None, None)?;
    player.set_loop(0.0, Some((1.0, 1.125)))?;
    player.play(0.0);
    let before = player.sample(1.0625, Some((0, 1.125)), 0.5);
    assert!(before.resync && before.visual < 1.125);
    assert_eq!(before.visual, before.visual_end);
    assert!(before.visual_clipped);
    // Exactly B counts as clipped. Even a one-ULP correction must not enter the sync history.
    let edge = player.sample(1.0625, None, 0.0625);
    assert_eq!(edge.visual, 1.125_f64.next_down());
    assert!(edge.visual_clipped);
    assert_eq!(before.visual_wait, 0.0);
    let lap = player.sample(1.125, Some((0, 1.0625)), -0.5);
    assert!(lap.resync);
    assert_eq!((lap.at, lap.visual), (1.0, 1.0));
    assert!(!player.sample(1.125, Some((1, 1.0625)), -0.5).resync);
    assert!(player.sample(1.125, Some((1, 0.98)), 0.0).resync);
    player.seek(1.125, 1.1875)?;
    let beyond = player.sample(1.125, Some((0, 1.0625)), -0.25);
    assert!(beyond.resync);
    assert_eq!((beyond.at, beyond.visual), (1.1875, 1.125));
    assert_eq!(beyond.visual_end, player.end());
    assert_eq!(beyond.visual_wait, 0.1875);
    player.set_audio_length(1.25, Some(18.0))?;
    player.set_loop(1.25, Some((15.0, 18.0)))?;
    player.set_audio_length(1.25, None)?;
    assert_eq!(player.sample(1.25, None, 100.0).visual, player.end());
    Ok(())
}

#[test]
fn video_holds_follow_the_audible_sample_and_end_with_the_current_lap() -> Result {
    let mut player = Player::read(SLIDE, None, None)?;
    player.set_rate(0.0, 2.0)?;
    player.set_loop(0.0, Some((1.0, 2.0)))?;
    player.play(0.0);
    let low = player.sample(0.625, Some((0, 1.125)), -0.25);
    assert_eq!((low.at, low.visual, low.visual_wait), (1.125, 1.0, 0.375));
    assert_eq!(low.visual_end, 2_f64.next_down());
    assert!(low.visual_clipped);
    let moving = player.sample(0.75, None, -0.25);
    assert_eq!((moving.visual, moving.visual_wait), (1.0, 0.0));
    assert!(!moving.visual_clipped);
    let entire_lap = player.sample(1.125, None, -f64::MAX);
    assert_eq!(entire_lap.visual_wait, entire_lap.visual_end - entire_lap.at);
    player.pause(1.125);
    let still = player.sample(1.5, None, -0.25);
    assert_eq!((still.visual_wait, still.visual_end), (0.0, still.at));
    assert!(!still.visual_clipped);
    Ok(())
}

#[test]
fn replay_includes_notes_before_the_music_starts() -> Result {
    let mut player = Player::read(b"&first=-0.5\n&inote_1=(120){4}1,2,3,E\n", Some(Format::Simai), None)?;
    assert_eq!(player.start(), -0.5);
    player.play(0.0);
    let before = player.sample(0.375, Some((0, 0.0)), 0.0);
    assert!(before.resync);
    assert_eq!(before.at, -0.125);
    player.play(100.0);
    assert_eq!(player.sample(100.0, None, 0.0).at, -0.5);
    player.set_loop(100.0, Some((0.0, 0.25)))?;
    player.seek(100.0, player.end())?;
    player.play(110.0);
    assert_eq!(player.sample(110.0, None, 0.0).at, 0.0);
    Ok(())
}

fn package(files: &[(&str, &[u8])]) -> std::result::Result<Vec<u8>, Box<dyn std::error::Error>> {
    use std::io::Write;
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in files {
        writer.start_file(*name, zip::write::SimpleFileOptions::default())?;
        writer.write_all(bytes)?;
    }
    Ok(writer.finish()?.into_inner())
}

fn aspect_player(info: &str) -> Result<Player> {
    let layer = serde_json::json!({
        "moveXEvents": [{"start": 100, "end": 100, "startTime": [0, 0, 1], "endTime": [0, 0, 1]}],
        "moveYEvents": [{"start": -225, "end": -225, "startTime": [0, 0, 1], "endTime": [0, 0, 1]}],
        "alphaEvents": [{"start": 255, "end": 255, "startTime": [0, 0, 1], "endTime": [0, 0, 1]}],
    });
    let chart = serde_json::json!({
        "BPMList": [{"bpm": 60, "startTime": [0, 0, 1]}], "META": {"RPEVersion": 150, "offset": 0},
        "judgeLineList": [
            {"attachUI": "score", "eventLayers": [layer], "notes": []},
            {"eventLayers": [layer], "notes": [
                {"type": 1, "startTime": [2, 0, 1], "endTime": [2, 0, 1], "positionX": 0, "above": 1}
            ]}
        ]
    });
    let info = format!("chart: chart.json\n{info}");
    let bytes = package(&[
        ("info.yml", info.as_bytes()),
        ("chart.json", &serde_json::to_vec(&chart)?),
    ])?;
    Ok(Player::read(&bytes, Some(Format::Pez), None)?)
}

#[test]
fn phira_resizes_the_notes_effects_grade_and_carried_score_together() -> Result {
    let player = aspect_player("aspectRatio: 2\n")?;
    let original = player.frame_at(2.0);
    let mut stage = Stage::default();
    stage.grade_style.line_grade = urg_library::local::GradePosition::Hit;
    for (width, ratio) in [(1350.0, 2.0), (675.0, 1.0), (1800.0, 2.0), (675.0, 1.0)] {
        let size = [width, 675.0];
        let scene = player.view().lines_for(size).ok_or("native lines")?;
        assert_eq!(scene.canvas_size(), (1350.0, 1350.0 / ratio));
        let parts = urg_client::attach::carried(&player, 2.0, size);
        assert_eq!(parts.len(), 1);
        let dx = 50.0 * ratio;
        assert_eq!(parts[0].offset, [dx, 168.75]);
        let center = [width / 2.0 + dx, 506.25];
        let state = stage.draw(&player, 2.13, size, Layers::default()).ok_or("auto")?;
        assert_eq!(state.combo, 1);
        let label = stage.labels.iter().find(|l| l.text == "PERFECT").ok_or("grade")?;
        assert_eq!(label.center.0, center[0]);
        assert!((label.center.1 - (center[1] - 675.0 * 0.055)).abs() < 1e-6);
        assert!(
            stage
                .batch
                .data()
                .as_chunks::<{ urg_renderer::batch::STRIDE }>()
                .0
                .iter()
                .any(|row| row[0] == center[0] as f32 && row[1] == center[1] as f32)
        );
    }
    assert!(player.frame_at(2.0) == original);
    Ok(())
}

#[test]
fn phira_forced_ratio_and_package_defaults_survive_narrow_screens_and_bad_metadata() -> Result {
    for (info, wide, narrow) in [
        ("aspectRatio: 2\nforceAspectRatio: true\n", 2.0, 2.0),
        ("aspectRatio: 0\n", 16.0 / 9.0, 0.5),
        ("aspectRatio: 1e30\n", 16.0 / 9.0, 0.5),
        ("", 16.0 / 9.0, 0.5),
    ] {
        let player = aspect_player(info)?;
        for (width, ratio) in [(1800.0, wide), (400.0, narrow), (0.0, 1.5), (f64::NAN, 1.5)] {
            let scene = player.view().lines_for([width, 800.0]).ok_or("lines")?;
            assert_eq!(scene.canvas_size(), (1350.0, 1350.0 / ratio));
        }
    }
    Ok(())
}

#[test]
fn aspect_choices_override_forced_metadata_without_changing_mapped_touch_layouts() -> Result {
    use urg_library::local::LineAspect::*;

    let player = aspect_player("aspectRatio: 2\nforceAspectRatio: true\n")?;
    let size = [800.0, 1000.0];
    let mut stage = Stage::default();
    stage.grade_style.line_grade = urg_library::local::GradePosition::Hit;
    for (aspect, ratio) in [
        (Original, 1.5),
        (Screen, 0.8),
        (Ratio16x9, 16.0 / 9.0),
        (Ratio16x10, 1.6),
        (Ratio4x3, 4.0 / 3.0),
        (Ratio1x1, 1.0),
        (Ratio9x16, 9.0 / 16.0),
        (Chart, 2.0),
    ] {
        let scene = player.view().lines_with_aspect(size, aspect).ok_or("native lines")?;
        let (width, height) = scene.canvas_size();
        assert!((width / height - ratio).abs() < 1e-9);
        stage.grade_style.line_aspect = aspect;
        stage.draw(&player, 2.13, size, Layers::default());
        let label = stage.labels.iter().find(|l| l.text == "PERFECT").ok_or("grade")?;
        let used = (size[0] / ratio).min(size[1]);
        let inset = if aspect == Original {
            [0.0; 2]
        } else {
            [(size[0] - used * ratio) / 2.0, (size[1] - used) / 2.0]
        };
        for (actual, expected) in stage.inset.into_iter().zip(inset) {
            assert!((actual - expected).abs() < 1e-6);
        }
        assert!((label.center.1 - (500.0 + used * 0.25 - 800.0 * 0.055)).abs() < 1e-6);
    }
    let mut mapped = Player::read(&unary("Unary.adx")?, Some(Format::Adx), Some("remaster"))?;
    assert!(mapped.view().lines_with_aspect(size, Screen).is_none());
    stage.draw(&mapped, 0.0, size, Layers::default());
    assert_eq!(stage.inset, [0.0; 2]);
    mapped.switch(Lines)?;
    let original = mapped.view().lines_for(size).ok_or("converted lines")?;
    let chosen = mapped
        .view()
        .lines_with_aspect(size, Ratio9x16)
        .ok_or("converted lines")?;
    assert_eq!(original.canvas_size(), chosen.canvas_size());
    stage.grade_style.line_aspect = Ratio9x16;
    stage.draw(&mapped, 0.0, size, Layers::default());
    assert_eq!(stage.inset, [0.0; 2]);
    Ok(())
}

#[test]
fn a_phira_package_brings_its_screen_effects_and_background_dim() -> Result {
    use urg_client::screen::{Pass, Preset};

    let chart = br#"{"BPMList": [{"bpm": 60, "startTime": [0, 0, 1]}], "META": {"RPEVersion": 150, "offset": 0},
        "judgeLineList": [{"notes": [{"type": 1, "startTime": [8, 0, 1], "endTime": [8, 0, 1], "positionX": 0,
                                      "above": 1}]}]}"#;
    let extra = br#"{"bpm": 60, "effects": [
        {"start": [1, 0, 1], "end": [3, 0, 1], "shader": "grayscale", "vars": {"factor": 0.25}},
        {"start": [2, 0, 1], "end": [4, 0, 1], "shader": "/fx.glsl", "vars": {"amount": 0.75}},
        {"start": [2, 0, 1], "end": [4, 0, 1], "shader": "/loop.glsl"}]}"#;
    let shader = b"uniform float amount;\nuniform vec4 tint; // %1.0, 0.5, 0.0, 1.0%\n\
                   void main() { gl_FragColor = tint * amount; }";
    let bytes = package(&[
        ("info.yml", b"chart: chart.json\nbackgroundDim: 0.3\n"),
        ("chart.json", chart),
        ("extra.json", extra),
        ("fx.glsl", shader),
        (
            "loop.glsl",
            b"uniform sampler2D noise;\nvoid main() { gl_FragColor = texture2D(noise, vec2(0.0)); }",
        ),
    ])?;
    let player = Player::read(&bytes, Some(Format::Pez), None)?;
    assert_eq!(player.background_dim(), Some(0.3));
    assert!((Player::background_shade(player.background_dim(), 0.52) - 0.26).abs() < 1e-12);
    assert_eq!(Player::background_shade(None, 0.52), 0.52);
    let screen = player.view().screen().ok_or("the package has effects")?;
    let programs: Vec<_> = screen
        .programs()
        .iter()
        .map(|(path, program)| (path.as_str(), program.is_ok()))
        .collect();
    assert_eq!(programs, [("fx.glsl", true), ("loop.glsl", false)]);
    assert!(screen.passes(0.5).1.is_empty());
    let (time, passes) = screen.passes(2.5);
    assert_eq!(time, 2.5);
    assert_eq!(player.screen_frame(2.5, true, false).ok_or("chart")?.passes, passes);
    assert_eq!(
        player.screen_frame(2.5, false, true).ok_or("user")?.passes,
        [Pass::Rainbow(1.5)]
    );
    let both = player.screen_frame(2.5, true, true).ok_or("both")?;
    assert_eq!(both.passes[..2], passes);
    assert_eq!(both.passes[2..], [Pass::Rainbow(1.5)]);
    assert_eq!(
        passes,
        [
            Pass::Preset {
                preset: Preset::Grayscale,
                params: [0.25, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
            },
            Pass::Custom {
                program: 0,
                values: vec![[0.75, 0.0, 0.0, 0.0], [1.0, 0.5, 0.0, 1.0]]
            }
        ],
        "the shader that reads another texture is left out"
    );
    Ok(())
}

#[test]
fn the_files_of_an_unpacked_phira_package_open_as_the_package() -> Result {
    use urg_client::exchange::{is_loose_package, pack_loose};

    let chart = br#"{"BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}], "META": {"RPEVersion": 150, "offset": 0},
        "judgeLineList": [{"notes": [{"type": 1, "startTime": [4, 0, 1], "endTime": [4, 0, 1], "positionX": 0,
                                      "above": 1}]}]}"#;
    let info = b"name: Loose\nchart: 1234.json\nmusic: song.ogg\n";
    let legacy = b"#\nName: Loose\nChart: 1234.json\n";
    assert!(is_loose_package(["1234.json", "Info.yml", "info.txt"]));
    assert!(!is_loose_package(["info.yml"]), "a lone file opens as itself");
    assert!(!is_loose_package(["maidata.txt", "track.mp3"]));
    let files: [(&str, &[u8]); 3] = [("1234.json", chart), ("info.yml", info), ("info.txt", legacy)];
    let packed = pack_loose(files)?;
    let player = Player::read(&packed, Some(Format::Pez), None)?;
    assert_eq!(player.source().document().metadata.title, "Loose");
    assert!(pack_loose([("a.json", &b""[..]), ("a.json", &b""[..])]).is_err());
    Ok(())
}

/// The player's falling view of Unary marks EACH where its ring does, Touches included: the four pieces of a
/// converging Touch, and the markers beside Breaks, are not other notes at the same time (D806).
#[test]
fn unary_marks_the_same_notes_each_in_the_ring_and_in_the_falling_view() -> Result {
    use std::collections::BTreeMap;
    use urg_client::Scene;
    let options = Options {
        touches: urg_converter::TouchLayout::Converge,
        fireworks: urg_converter::FireworkLayout::Lines,
        ..Options::default()
    };
    for chart in ["basic", "master", "remaster"] {
        let mut player = Player::read(&unary("Unary.adx")?, None, None)?;
        player.select(chart)?;
        let Scene::Ring { scene, .. } = player.view().scene() else {
            panic!("Unary is a ring chart");
        };
        let ring = scene.eaches();
        player.switch_with(Lines, &options)?;
        let view = player.view();
        let report = view.report().ok_or("an approximated view")?;
        // Each ring note that became a head on the line, with its mark there.
        let mut marks = BTreeMap::new();
        for origin in &report.origins {
            if view.is_each(origin.note) == Some(true) || ring.contains(&origin.source) {
                marks.entry(origin.source).or_insert(false);
            }
            if view.is_each(origin.note) == Some(true) {
                marks.insert(origin.source, true);
            }
        }
        assert!(!marks.is_empty(), "{chart} has EACH notes");
        for (source, each) in &marks {
            assert_eq!(*each, ring.contains(source), "{chart}: note {source}");
        }
        // Single Touches stay single, and some Touch is EACH in Re:Master.
        let touch_marks: Vec<_> = report
            .origins
            .iter()
            .filter_map(|origin| view.touch_piece(origin.note))
            .map(|piece| piece.is_each)
            .collect();
        assert!(touch_marks.iter().any(|each| !each), "{chart}: some Touch is single");
        if chart == "remaster" {
            assert!(touch_marks.iter().any(|each| *each), "a Touch is EACH");
        }
    }
    Ok(())
}

#[test]
fn only_a_chart_shown_as_written_carries_parts_of_the_hud_on_its_lines() -> Result {
    use urg_urc::line::UiElement;
    let rpe = br#"{"META": {"RPEVersion": 150, "offset": 0}, "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
        "judgeLineList": [{"notes": [], "attachUI": "score", "eventLayers": [{"moveXEvents": [{"start": 100,
        "end": 100, "startTime": [0, 0, 1], "endTime": [0, 0, 1]}], "moveYEvents": [{"start": -50, "end": -50,
        "startTime": [0, 0, 1], "endTime": [0, 0, 1]}], "alphaEvents": [{"start": 255, "end": 255,
        "startTime": [0, 0, 1], "endTime": [0, 0, 1]}]}]},
        {"notes": [{"type": 1, "startTime": [4, 0, 1], "endTime": [4, 0, 1], "positionX": 0, "above": 1,
        "isFake": 0, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999, "alpha": 255}]}]}"#;
    let player = Player::read(rpe, None, None)?;
    // RPE's canvas is 1350 by 900, so a stage half as large halves the offset, and y points down on the stage.
    let parts = urg_client::attach::carried(&player, 1.0, [675.0, 450.0]);
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].element, UiElement::Score);
    assert_eq!(parts[0].offset, [50.0, 25.0]);
    assert_eq!(parts[0].opacity, 1.0);
    let mut unary = Player::read(&unary("Unary.adx")?, None, None)?;
    assert!(urg_client::attach::carried(&unary, 30.0, [675.0, 450.0]).is_empty());
    unary.switch(Lines)?;
    assert!(
        urg_client::attach::carried(&unary, 30.0, [675.0, 450.0]).is_empty(),
        "an approximation has none"
    );
    Ok(())
}

#[test]
fn a_falling_preview_keeps_the_marks_of_protected_firework_and_mine_notes() -> Result {
    let mut player = Player::read(b"&first=0\n&inote_1=(60){1}1x,Cf,2m,Cx,E\n", None, None)?;
    let options = Options {
        touches: urg_converter::TouchLayout::Converge,
        fireworks: urg_converter::FireworkLayout::Lines,
        mines: urg_converter::MineLayout::Fake,
        ..Options::default()
    };
    player.switch_with(Lines, &options)?;
    let report = player.view().report().ok_or("an approximated layout")?;
    // The ring notes in the order they were written, by the notes each became.
    let mut by_source = std::collections::BTreeMap::<_, Vec<_>>::new();
    for origin in &report.origins {
        by_source.entry(origin.source).or_default().push(origin.note);
    }
    let sources: Vec<_> = by_source.values().cloned().collect();
    assert_eq!(sources.len(), 4, "{sources:?}");
    let made = |index: usize| sources[index].clone();
    let view = player.view();
    // The protected Tap and Touch keep their halo; the firework Touch marks its middle; the mine is a gray fake.
    assert!(made(0).iter().any(|&id| view.is_ex(id)));
    assert!(
        made(3)
            .iter()
            .any(|&id| view.touch_piece(id).is_some_and(|piece| piece.is_ex))
    );
    assert!(
        made(1)
            .iter()
            .all(|&id| view.touch_piece(id).is_some_and(|piece| piece.firework && !piece.is_ex))
    );
    assert!(!made(2).is_empty());
    assert!(made(2).iter().all(|&id| !view.is_ex(id)));
    assert_eq!(player.view().demo().at(20.0).combo, 3, "the mine is never judged");
    Ok(())
}

fn play_skin(path: &str, scope: urg_resources::mix::Scope) -> Result<std::sync::Arc<urg_client::skins::Skin>> {
    timed_skin(path, scope, 0.5)
}

fn timed_skin(
    path: &str,
    scope: urg_resources::mix::Scope,
    duration: f64,
) -> Result<std::sync::Arc<urg_client::skins::Skin>> {
    use std::collections::BTreeMap;
    use std::io::Cursor;

    use urg_resources::mix::{Decision, Mix};
    use urg_resources::pack::Pack;

    let mut bytes = Cursor::new(Vec::new());
    let image = image::RgbaImage::from_pixel(40, 12, image::Rgba([216, 39, 102, 250]));
    image.write_to(&mut bytes, image::ImageFormat::Png)?;
    let mut files = vec![(path.to_owned(), bytes.into_inner())];
    if !path.contains('/') {
        let info = format!("hitFx: [1, 1]\nhitFxDuration: {duration}\nholdAtlas: [1, 2]\nholdAtlasMH: [1, 2]\n");
        files.push(("info.yml".to_owned(), info.as_bytes().to_vec()));
    }
    let pack = Pack::from_files(files)?;
    let mut mix = Mix::default();
    mix.assign(scope, "rose", Decision::Ask, &BTreeMap::new())?;
    let packs = BTreeMap::from([("rose".to_owned(), pack)]);
    Ok(std::sync::Arc::new(urg_client::skins::Skin::build(&mix, &packs)?))
}

#[test]
fn hit_duration_always_uses_the_current_sprite_or_the_actual_fallback() -> Result {
    use urg_resources::mix::Scope;
    let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1,,,,E\n", None, None)?;
    player.switch(Lines)?;
    let slow = timed_skin("hit_fx.png", Scope::Whole, 0.5)?;
    let fast = timed_skin("hit_fx.png", Scope::Whole, 0.3)?;
    let partial = timed_skin("click.png", Scope::Whole, 0.3)?;
    let mut stage = Stage::default();
    stage.grade_style.feedback.hit_duration = Some(80);
    for (skin, millis) in [(slow.clone(), 400.0), (fast, 240.0), (partial, 400.0), (slow, 400.0)] {
        stage.skin = Some(skin);
        let visible = |stage: &mut Stage, at| {
            let size = [580.0, 480.0];
            let mut layers = Layers::default();
            let score = stage.draw(&player, at, size, layers);
            let lit = stage.batch.clone();
            layers.effects = false;
            assert_eq!(stage.draw(&player, at, size, layers), score);
            lit != stage.batch
        };
        assert!(visible(&mut stage, (millis - 10.0) / 1000.0));
        assert!(!visible(&mut stage, (millis + 1.0) / 1000.0));
    }
    Ok(())
}

#[test]
fn unary_replacing_multi_flick_changes_only_its_images_at_the_cross_line_pair() -> Result {
    use urg_renderer::batch::STRIDE;
    use urg_resources::mix::{Part, Scope, Slot};
    use urg_urc::line::LineNoteKind;

    let mut player = Player::read(&unary("Unary.pez")?, None, None)?;
    let at = 45.5 * 60.0 / 102.0 - 0.1;
    player.seek(0.0, at)?;
    let position = player.transport().position(0.0);
    let Picture::Lines { field, .. } = player.frame_at(at).picture else {
        unreachable!()
    };
    let matching: Vec<_> = field
        .notes
        .iter()
        .filter(|note| note.kind == LineNoteKind::Flick && note.is_each && note.opacity > 0.0)
        .collect();
    assert!(matching.iter().any(|note| note.line == 4));
    assert!(
        field
            .notes
            .iter()
            .any(|note| note.line == 0 && note.kind == LineNoteKind::Tap && note.is_each)
    );
    let mut stage = Stage::default();
    let draw = |state: &mut Stage, time| state.draw(&player, time, [1080.0, 720.0], Layers::default());
    let demo = draw(&mut stage, at);
    let plain = stage.clone();
    stage.skin = Some(play_skin(
        "flick_mh.png",
        Scope::Variant(Slot::note(Part::Flick, true)),
    )?);
    assert_eq!(draw(&mut stage, at), demo);
    let rows = stage.batch.data().as_chunks::<STRIDE>().0;
    assert_eq!(rows.iter().filter(|row| row[6] <= -4.0).count(), matching.len());
    assert_eq!(stage.labels, plain.labels);
    let saved = stage.clone();
    draw(&mut stage, 0.0);
    draw(&mut stage, at);
    assert_eq!(stage, saved);
    stage.skin = None;
    assert_eq!(draw(&mut stage, at), demo);
    assert_eq!(stage, plain);
    assert_eq!(player.transport().position(0.0), position);
    Ok(())
}

#[test]
fn slide_arrows_and_star_heads_can_be_replaced_independently() -> Result {
    use urg_renderer::batch::STRIDE;
    use urg_resources::mix::Scope;

    let player = Player::read(SLIDE, None, None)?;
    let mut stage = Stage::default();
    let mut count = |path| -> Result<usize> {
        stage.skin = Some(play_skin(path, Scope::Whole)?);
        stage.draw(&player, 0.15, [760.0, 600.0], Layers::default());
        Ok(stage
            .batch
            .data()
            .as_chunks::<STRIDE>()
            .0
            .iter()
            .filter(|row| row[6] <= -4.0)
            .count())
    };
    assert_eq!(count("StarSkins/star.png")?, 1);
    assert!(count("SlideSkins/slide.png")? > 1);
    assert_eq!(count("SlideSkins/slide_each.png")?, 0);
    Ok(())
}

#[test]
fn a_chart_gif_and_skin_line_share_the_stage_and_seek_independently_of_host_time() -> Result {
    use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};
    use std::collections::BTreeMap;
    use std::io::Cursor;
    use std::sync::Arc;
    use urg_client::skins::{LineTextures, Skin};
    use urg_renderer::batch::STRIDE;
    use urg_renderer::lines::GifClock;
    use urg_resources::mix::{Mix, Problem, Scope};
    use urg_resources::pack::Pack;
    use urg_resources::skin::{Prefer, Source};

    let chart = br#"{"BPMList":[{"bpm":60,"startTime":[0,0,1]}],"META":{"RPEVersion":150,"offset":0},
        "judgeLineList":[
            {"Texture":"dots.gif","extended":{"gifEvents":[]},"notes":[
                {"type":1,"startTime":[8,0,1],"endTime":[8,0,1],"positionX":0,"above":1}]},
            {"Texture":"line.png","notes":[]},
            {"Texture":"dots.gif","notes":[]},
            {"Texture":"bad.png","notes":[]},
            {"Texture":"lost.png","notes":[]},
            {"Texture":"dots.gif","extended":{"textEvents":[{"startTime":[0,0,1],"endTime":[8,0,1],
                "start":"Lyrics","end":"Lyrics"}]},"notes":[]}
        ]}"#;
    let mut chart: serde_json::Value = serde_json::from_slice(chart)?;
    for line in chart["judgeLineList"].as_array_mut().ok_or("lines")? {
        line["eventLayers"] = serde_json::json!([{"alphaEvents":[{
            "start":255, "end":255, "startTime":[0,0,1], "endTime":[8,0,1]
        }]}]);
    }
    let chart = serde_json::to_vec(&chart)?;
    let mut gif = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut gif);
        for (red, delay) in [(200, 100), (40, 300)] {
            let image = RgbaImage::from_pixel(24, 12, Rgba([red, 40, 21, 255]));
            encoder.encode_frame(Frame::from_parts(image, 0, 0, Delay::from_numer_denom_ms(delay, 1)))?;
        }
    }
    let bytes = package(&[
        ("info.yml", b"chart: chart.json\n"),
        ("chart.json", &chart),
        ("dots.gif", &gif),
        ("bad.png", b"not an image"),
    ])?;
    let player = Player::read(&bytes, Some(Format::Pez), None)?;
    let view = player.view();
    let textures = view.line_textures();
    assert_eq!(view.skin_uses(Scope::Variant(LineTextures::SLOT)), 5);
    let pixels = textures.pixels().ok_or("missing chart atlas")?;
    assert_eq!(
        pixels.width() * pixels.height(),
        24 * 12 * 2,
        "shared animation loaded once"
    );
    for (clock, red) in [
        (None, 200),
        (Some(-0.1), 200),
        (Some(0.249), 200),
        (Some(0.25), 40),
        (Some(1.0), 200),
    ] {
        let region = textures.frame(0, clock.map(GifClock::At)).ok_or("GIF frame")?;
        assert_eq!(pixels.get_pixel(region.x, region.y)[0], red);
    }
    let rows: Vec<_> = textures.sources(None).collect();
    assert_eq!(rows[0].source, Source::Chart);
    assert_eq!(rows[1].source, Source::Default);
    assert_eq!(rows[3].problem, Some(Problem::Invalid));
    assert_eq!(rows[4].problem, Some(Problem::Missing));

    let mut png = Cursor::new(Vec::new());
    RgbaImage::from_pixel(32, 4, Rgba([30, 200, 4, 255])).write_to(&mut png, image::ImageFormat::Png)?;
    let pack = Pack::from_files(vec![
        (
            "pack.json".into(),
            br#"{"id":"x","name":"Green","parts":{"judgement_line":{"image":"green.png"}}}"#.to_vec(),
        ),
        ("green.png".into(), png.into_inner()),
    ])?;
    let mut skin = Skin::build(&Mix::whole("green"), &BTreeMap::from([("green".into(), pack)]))?;
    let usage = textures.usage(Some(&skin));
    assert_eq!((usage.chart, usage.player, usage.builtin, usage.damaged), (2, 3, 0, 2));
    let mut stage = Stage::default();
    let sprites = |stage: &Stage| {
        stage
            .batch
            .data()
            .as_chunks::<STRIDE>()
            .0
            .iter()
            .filter(|row| row[6] <= -4.0)
            .copied()
            .collect::<Vec<_>>()
    };
    let draw = |stage: &mut Stage, at| stage.draw(&player, at, [1350.0, 900.0], Layers::default());
    stage.skin = Some(Arc::new(skin.clone()));
    let score = draw(&mut stage, 0.15);
    assert!(stage.labels.iter().any(|label| label.text == "Lyrics"));
    let second = sprites(&stage);
    assert_eq!(second.iter().filter(|row| row[11] < 0.0).count(), 2);
    assert_eq!(second.iter().filter(|row| row[11] > 0.0).count(), 3);
    assert_eq!(&second[0][4..6], &[12.0, 6.0]);
    draw(&mut stage, 0.45);
    let first = sprites(&stage);
    assert_ne!(&first[0][6..8], &second[0][6..8]);
    assert_eq!(
        first[2], second[2],
        "a line with no GIF events stays on the first frame"
    );
    draw(&mut stage, 0.15);
    assert_eq!(sprites(&stage), second);
    skin.line_priority = Prefer::Player;
    assert_eq!(textures.usage(Some(&skin)).player, 5);
    stage.skin = Some(Arc::new(skin));
    assert_eq!(draw(&mut stage, 0.15), score);
    assert_eq!(sprites(&stage).len(), 5);
    assert!(sprites(&stage).iter().all(|row| row[11] > 0.0));
    Ok(())
}

#[test]
fn unary_retained_actions_have_one_visual_sound_and_judgment_and_keep_cross_line_doubles() -> Result {
    use urg_converter::{GesturePlacement, RingGestures};
    use urg_resources::mix::{Part, Scope, Slot};
    use urg_urc::line::LineNoteKind;

    let mut player = Player::read(&unary("Unary.pez")?, None, None)?;
    let at = player.timeline().seconds_at(urg_core::Rational::new(107, 2)?);
    let before = at - 0.032;
    let original = player.frame_at(before);
    let expected_cues = player.view().cues();
    let mut reference = None;
    for placement in [GesturePlacement::Key, GesturePlacement::Line] {
        player.set_ring_gestures(RingGestures {
            flicks: placement,
            drags: placement,
        });
        player.switch(Ring)?;
        let view = player.view();
        let pair = view.demo().settled(at.next_down(), at);
        assert_eq!(pair.len(), 2);
        let action = pair
            .iter()
            .find_map(|hit| view.ring_gesture(hit.id))
            .ok_or("missing flick")?;
        assert_eq!(action.kind, LineNoteKind::Flick);
        assert_eq!(view.skin_uses(Scope::Variant(Slot::note(Part::Flick, true))), 46);
        assert_eq!(view.skin_uses(Scope::Variant(Slot::normal(Part::Flick))), 3);
        assert_eq!(view.skin_uses(Scope::Part(Part::FlickSound)), 49);
        assert_eq!(view.demo().hits().len(), 1024);
        assert_eq!(view.demo().at(f64::INFINITY).score, Value::Achievement(100.0));
        let sounds = view.cues();
        assert_eq!(sounds.iter().filter(|c| c.judged == at).count(), 2);
        for sound in [Sound::Drag, Sound::Flick] {
            let onsets = |list: &[urg_client::Cue]| {
                list.iter()
                    .filter(|c| c.sound == sound)
                    .map(|c| c.start)
                    .collect::<Vec<_>>()
            };
            assert_eq!(onsets(&sounds), onsets(&expected_cues));
        }
        for quarter in [91, 92, 94] {
            let time = player.timeline().seconds_at(urg_core::Rational::new(quarter, 4)?);
            let hits = view.demo().settled(time.next_down(), time);
            assert_eq!(
                hits.iter()
                    .filter_map(|hit| view.ring_gesture(hit.id))
                    .filter(|g| g.kind == LineNoteKind::Drag)
                    .count(),
                1
            );
        }
        let Picture::Ring { notes, gestures, .. } = player.frame_at(before).picture else {
            return Err("not a ring".into());
        };
        let carrier_count = notes.notes.iter().filter(|note| note.id == action.target).count();
        assert!(
            notes.notes.iter().any(|note| {
                matches!(note.part, urg_renderer::ring::RingPart::Tap { key, .. } if key.number() == 3) && note.is_each
            }),
            "the Tap opposite a {placement:?} Flick must also be marked as simultaneous"
        );
        if placement == GesturePlacement::Line {
            assert!(action.key.is_none());
            assert_eq!(carrier_count, 0);
            let field = gestures.ok_or("missing original lines")?.field;
            let flick = field
                .notes
                .iter()
                .find(|note| note.id == action.target)
                .ok_or("hidden flick")?;
            assert!(flick.is_each);
            assert!(flick.opacity > 0.0);
            let Picture::Lines { field, .. } = &original.picture else {
                unreachable!()
            };
            assert_eq!(field.notes.iter().find(|n| n.id == action.source), Some(flick));
        } else {
            assert_eq!(action.key.map(|key| key.number()), Some(6));
            assert_eq!(carrier_count, 1);
            assert!(gestures.is_none());
            let Picture::Ring { fingers, .. } = player.frame_at(at + 0.04).picture else {
                unreachable!()
            };
            let finger = fingers
                .iter()
                .find(|finger| finger.note == action.target)
                .ok_or("missing flick swipe")?;
            assert!(finger.point.x.hypot(finger.point.y) > 1.0);
        }
        let mut stage = Stage::default();
        let size = [960.0, 540.0];
        let layers = Layers::default();
        stage.draw(&player, before, size, layers);
        if let Some(ring) = reference.take() {
            assert_ne!(stage, ring);
        }
        reference = Some(stage.clone());
        let after = at + 0.04;
        let result = stage.draw(&player, after, size, layers);
        let expected = stage.clone();
        stage.draw(&player, at + 1.5, size, layers);
        assert_eq!(stage.draw(&player, after, size, layers), result);
        assert_eq!(stage, expected);
        player.switch(Lines)?;
        assert!(player.frame_at(before) == original);
    }
    Ok(())
}

#[test]
fn ring_preview_reflects_then_turns_notes_tracks_and_auto_contacts_without_editing_the_source() -> Result {
    use urg_client::{PreviewLayout, RingPreview};
    use urg_library::local::{Mirror, RingRotation};
    use urg_urc::ring::RingNoteKind;
    let chart = |notes: &str| {
        let data = format!("&first=1\n&inote_5=(120){{4}}{notes},,,,,E\n");
        Player::read(data.as_bytes(), None, None)
    };
    let mut player = chart("1,2h[8:1],B3,4-8[4:2],,,,6bx")?;
    let expected = chart("2,1h[8:1],B8,7-3[4:2],,,,5bx")?;
    let original = player.frame_at(0.93);
    player.seek(0.0, 2.84)?;
    player.set_layout(PreviewLayout {
        ring: RingPreview {
            mirror: Mirror::Horizontal,
            rotation: RingRotation::try_from(2)?,
        },
        ..Default::default()
    });
    assert!(player.needs_remap());
    let ready = player
        .begin_switch(Ring)
        .ok_or("a native chart also needs its new orientation")?
        .prepare()?;
    assert!(player.frame_at(0.93) == original);
    assert!(player.finish_switch(ready));
    assert!(!player.needs_remap());
    assert!(player.begin_switch(Ring).is_none());
    assert!(player.view().report().is_none());
    assert_eq!(player.frame(10.0).seconds, 2.84);
    for at in [0.93, 1.02, 1.65, 1.94, 2.15, 2.84, 3.39, 3.68, 4.01, 4.5, 1.02] {
        assert!(player.frame_at(at) == expected.frame_at(at), "frame at {at}");
        let mut actual = Stage::default();
        let mut reference = Stage::default();
        actual.draw(&player, at, [1080.0, 720.0], Layers::default());
        reference.draw(&expected, at, [1080.0, 720.0], Layers::default());
        assert!(actual == reference, "drawing at {at}");
    }
    let ring = player.source().chart(None)?.ring.as_ref().ok_or("ring")?;
    assert!(matches!(ring.notes[0].kind, RingNoteKind::Tap { key, .. } if key.number() == 1));
    player.switch(Lines)?;
    let lines = player.frame_at(2.84);
    player.set_layout(PreviewLayout::default());
    assert!(!player.needs_remap());
    assert!(player.begin_switch(Lines).is_none());
    assert!(player.frame_at(2.84) == lines);
    player.switch(Ring)?;
    assert!(player.frame_at(0.93) == original);
    Ok(())
}

#[test]
fn turning_an_approximated_ring_preserves_time_and_score_and_keeps_the_native_view() -> Result {
    use urg_client::{PreviewLayout, RingPreview};
    use urg_library::local::{Mirror, RingRotation};
    let mut player = Player::read(&unary("Unary.pez")?, None, None)?;
    let native = player.frame_at(26.66);
    player.switch(Ring)?;
    let plain = player.frame_at(26.66);
    for mirror in [Mirror::Vertical, Mirror::Both, Mirror::Off] {
        for step in [-7, -1, 0, 3, 7] {
            player.set_layout(PreviewLayout {
                ring: RingPreview {
                    mirror,
                    rotation: RingRotation::try_from(step)?,
                },
                ..Default::default()
            });
            player.switch(Ring)?;
            let turned = player.frame_at(26.66);
            assert_eq!(turned.demo, plain.demo);
            assert_eq!(turned.picture == plain.picture, mirror == Mirror::Off && step == 0);
            assert!(player.view().report().is_some());
        }
    }
    assert!(player.begin_switch(Lines).is_none());
    assert!(player.frame_at(26.66) == native);
    Ok(())
}

#[test]
fn falling_slide_visibility_keeps_the_demo_and_does_not_count_automatic_trails_as_notes() -> Result {
    let mut player = Player::read(b"&first=1\n&inote_5=(120){4}1w5[4:2],,,,,E\n", None, None)?;
    let mut stage = Stage::default();
    let mut counter = NoteCounter::default();
    let size = [1080.0, 720.0];
    for mode in [
        SlidePreview::Original,
        SlidePreview::Track,
        SlidePreview::Floating,
        SlidePreview::Independent,
    ] {
        player.set_slide_preview(mode);
        player.switch(Lines)?;
        let at = 1.8;
        stage.grade_style.feedback = Default::default();
        let state = stage.draw(&player, at, size, Layers::default());
        let all = stage.batch.instances();
        for (path, star) in [(false, true), (true, false), (false, false)] {
            stage.grade_style.feedback.slide_track = Some(path);
            stage.grade_style.feedback.slide_guide = Some(star);
            let got = stage.draw_with_notes(&player, at, size, Layers::default(), Some(&mut counter));
            assert_eq!(got, state);
            if mode == SlidePreview::Independent {
                assert_eq!(stage.batch.instances(), all);
                continue;
            }
            assert!(stage.batch.instances() < all, "{mode:?}, {path}, {star}");
            assert_eq!(counter.count() > 0, path || star, "{mode:?}, {path}, {star}");
        }
    }
    Ok(())
}

#[test]
fn note_mods_compose_once_in_ring_and_converted_falling_previews() -> Result {
    use urg_client::grades::{Family, Landing};
    use urg_client::{NoteMods, PreviewLayout};
    use urg_urc::ring::{TouchArea, TouchGroup};

    let sample = b"&first=1\n&inote_5=(120){4}1,2h[8:1],B3,4-8[4:2],,,,6,E\n";
    let mut player = Player::read(sample, None, None)?;
    let original = player.frame_at(0.94);
    let cues = player.view().cues();
    for flags in 0..8 {
        let mods = NoteMods {
            all_break: flags & 1 != 0,
            all_ex: flags & 2 != 0,
            all_touch: flags & 4 != 0,
        };
        player.set_layout(PreviewLayout {
            mods,
            mapping: Options {
                touches: urg_converter::TouchLayout::Converge,
                ..Default::default()
            },
            ..Default::default()
        });
        player.switch(Ring)?;
        let view = player.view();
        let marks = view.ring_marks().between(0.0, 5.0);
        assert_eq!(view.demo().hits().len(), 6, "the Slide has one head and one path");
        assert_eq!(marks.iter().filter(|m| m.is_press).count(), 1);
        assert!(marks.iter().all(|m| (m.family == Family::Break) == mods.all_break));
        assert_eq!(
            view.demo().at(5.0).score,
            Value::Achievement(if mods.all_break { 101.0 } else { 100.0 })
        );
        if mods.all_touch {
            assert_eq!(marks[0].landing, Landing::Touch(TouchArea::new(TouchGroup::A, 1)?));
            assert_eq!(marks.iter().filter(|m| matches!(m.landing, Landing::Key(_))).count(), 1);
        }
        let Picture::Ring { notes, .. } = player.frame_at(0.94).picture else {
            return Err("expected ring".into());
        };
        let first = notes.notes.iter().find(|n| n.id == marks[0].id).ok_or("first note")?;
        assert_eq!(first.modifiers.is_ex, mods.all_ex);
        assert_eq!(first.modifiers.is_break, mods.all_break);
        assert_eq!(view.cues().len(), cues.len());
        player.switch(Lines)?;
        let Picture::Lines { field, .. } = player.frame_at(0.94).picture else {
            return Err("expected falling".into());
        };
        let view = player.view();
        assert!(field.notes.iter().any(|n| view.touch_piece(n.id).is_some()) == mods.all_touch);
        assert!(field.notes.iter().any(|n| view.is_ex(n.id)) == mods.all_ex);
        player.switch(Ring)?;
        assert!(!player.needs_remap());
    }
    player.set_layout(PreviewLayout::default());
    player.switch(Ring)?;
    assert_eq!(player.view().cues(), cues);
    assert!(player.frame_at(0.94) == original);
    Ok(())
}

#[test]
fn cue_groups_follow_the_mapped_action_even_when_the_sample_is_shared() -> Result {
    use urg_library::local::HitGroup::{Break, Drag, Ex, Flick, Slide, Tap, Touch};

    let mut player = Player::read(&unary("Unary.pez")?, None, None)?;
    let at = player.timeline().seconds_at(urg_core::Rational::new(107, 2)?);
    let pair = |player: &Player| {
        let mut groups: Vec<_> = player
            .view()
            .cues()
            .iter()
            .filter(|cue| cue.judged == at)
            .map(|cue| (cue.sound, cue.group))
            .collect();
        groups.sort();
        groups
    };
    assert_eq!(pair(&player), [(Sound::Tap, Tap), (Sound::Flick, Flick)]);
    assert!(player.view().cues().iter().any(|c| c.group == Drag));
    player.switch(Ring)?;
    assert_eq!(pair(&player), [(Sound::Tap, Tap), (Sound::Tap, Break)]);

    let sample = b"&first=1\n&inote_5=(120){4}1,2x,3bx,B3,Ch[8:1],4-8[4:2],,,,E\n";
    let mut player = Player::read(sample, None, None)?;
    player.set_mapping(Options {
        touches: urg_converter::TouchLayout::Converge,
        ..Default::default()
    });
    player.set_slide_preview(SlidePreview::Track);
    for field in [Ring, Lines] {
        player.switch(field)?;
        let groups: Vec<_> = player.view().cues().iter().map(|c| c.group).collect();
        assert_eq!(groups, [Tap, Ex, Break, Touch, Touch, Tap, Slide], "{field:?}");
    }
    Ok(())
}

#[test]
fn note_mods_preserve_kept_gestures_and_report_the_displayed_key_in_unary() -> Result {
    use urg_client::{NoteMods, PreviewLayout, RingPreview};
    use urg_converter::{GesturePlacement, RingGestures};
    use urg_library::local::{Mirror, RingRotation};
    use urg_urc::line::LineNoteKind;

    let mut player = Player::read(&unary("Unary.pez")?, None, None)?;
    let at = player.timeline().seconds_at(urg_core::Rational::new(107, 2)?);
    let native = player.frame_at(at);
    let mods = NoteMods {
        all_break: true,
        all_ex: true,
        all_touch: true,
    };
    for place in [GesturePlacement::Key, GesturePlacement::Line] {
        player.set_layout(PreviewLayout {
            gestures: RingGestures {
                flicks: place,
                drags: place,
            },
            ring: RingPreview {
                mirror: Mirror::Horizontal,
                rotation: RingRotation::try_from(1)?,
            },
            mods,
            ..Default::default()
        });
        assert!(
            !player.needs_remap(),
            "the authored falling field never uses ring changes"
        );
        player.switch(Ring)?;
        let view = player.view();
        let pair = view.demo().settled(at.next_down(), at);
        assert_eq!(pair.len(), 2);
        let action = pair
            .iter()
            .find_map(|hit| view.ring_gesture(hit.id))
            .ok_or("kept Flick")?;
        assert_eq!(action.kind, LineNoteKind::Flick);
        assert_eq!(view.demo().hits().len(), 1024);
        assert!(view.cues().iter().any(|cue| cue.judged == at
            && cue.sound == Sound::Flick
            && cue.group == urg_library::local::HitGroup::Flick));
        let Picture::Ring { notes, gestures, .. } = player.frame_at(at - 0.032).picture else {
            return Err("expected the mapped ring".into());
        };
        let carrier = notes.notes.iter().find(|note| note.id == action.target);
        if place == GesturePlacement::Key {
            let key = action.key.ok_or("Flick key")?;
            assert_eq!(key.number(), 4, "mirror key 6 to 3 and rotate one step clockwise");
            let note = carrier.ok_or("carrier")?;
            assert!(matches!(note.part, urg_renderer::ring::RingPart::Tap { key: actual, .. } if actual == key));
            assert!(!note.modifiers.is_break && !note.modifiers.is_ex);
        } else {
            assert!(action.key.is_none() && carrier.is_none());
            let lines = gestures.ok_or("retained lines")?;
            assert!(lines.field.notes.iter().any(|n| n.id == action.source));
        }
        assert!(player.begin_switch(Lines).is_none());
        assert!(native == player.frame_at(at));
    }
    Ok(())
}

#[test]
fn break_flicks_replace_only_taps_on_the_line_and_never_double_a_slide_or_lose_a_firework() -> Result {
    use urg_converter::{BreakLayout, SlideFlickLayout, TouchLayout};
    let data = b"&first=1\n&inote_5=(120){4}1b,2bh[8:1],3b-7[4:1],,,,Cbf,Ch[8:1],,,E\n";
    let mut player = Player::read(data, None, None)?;
    let native = player.frame_at(0.98);
    let options = Options {
        touches: TouchLayout::Line,
        breaks: BreakLayout::Flick,
        slide_flicks: SlideFlickLayout::Head,
        ..Default::default()
    };
    for mode in [
        SlidePreview::Track,
        SlidePreview::Original,
        SlidePreview::Independent,
        SlidePreview::Floating,
        SlidePreview::StartFlick,
        SlidePreview::EndFlick,
    ] {
        player.set_slide_preview(mode);
        player.switch_with(Lines, &options)?;
        let view = player.view();
        let sounds = view.cues();
        let at = |time| {
            sounds
                .iter()
                .filter(|c| c.start == time)
                .map(|c| c.sound)
                .collect::<Vec<_>>()
        };
        assert_eq!(at(1.0), [Sound::Flick]);
        assert_eq!(at(1.5), [Sound::Tap]);
        let head = if mode == SlidePreview::Original {
            Sound::Tap
        } else {
            Sound::Flick
        };
        assert_eq!(at(2.0), [head], "{mode:?}");
        assert_eq!(
            at(4.0),
            [Sound::Flick],
            "a Break Touch mapped to the line becomes a Tap first"
        );
        assert_eq!(at(4.5), [Sound::Tap]);
        assert_eq!(view.line_fireworks(4.01, 1.0).len(), 1);
    }
    player.switch_with(
        Lines,
        &Options {
            touches: TouchLayout::Converge,
            ..options
        },
    )?;
    let touches = player.view();
    assert!(
        touches
            .cues()
            .iter()
            .any(|cue| cue.start == 4.0 && cue.sound == Sound::Drag)
    );
    assert_eq!(touches.line_fireworks(4.01, 1.0).len(), 1);
    player.switch(Ring)?;
    assert!(native == player.frame_at(0.98));
    Ok(())
}

#[test]
fn lane_lights_follow_the_demo_clock_and_never_overlay_an_authored_playfield() -> Result {
    use urg_library::local::Mirror;
    use urg_renderer::batch::STRIDE;

    let mut player = Player::read(b"&first=1\n&inote_5=(120){4}1/8h[4:1],,,C,,,,E\n", None, None)?;
    player.switch(Lines)?;
    let mut stage = Stage::default();
    let shapes = |stage: &mut Stage, p: &Player, at: f64| {
        let layers = Layers {
            contacts: false,
            effects: false,
        };
        stage.draw(p, at, [1350.0, 900.0], layers);
        stage.batch.data().as_chunks::<STRIDE>().0.to_vec()
    };
    let lights = |stage: &mut Stage, p: &Player, at: f64| {
        shapes(stage, p, at)
            .into_iter()
            .filter(|row| row[6] == 0.0 && row[7] == -2.0)
            .collect::<Vec<_>>()
    };
    let original = shapes(&mut stage, &player, 1.0);
    assert!(lights(&mut stage, &player, 1.0).is_empty());
    let walls: Vec<_> = original
        .iter()
        .filter(|row| row[5] == 450.0 && row[11] == 0.25)
        .collect();
    assert_eq!(walls.len(), 9);
    assert_eq!((walls[0][0], walls[8][0]), (135.0, 1215.0));
    stage.grade_style.feedback.lane_highlight = Some(true);
    assert!(lights(&mut stage, &player, 0.99).is_empty());
    let pair = lights(&mut stage, &player, 1.0);
    assert_eq!(pair.len(), 2);
    assert_eq!((pair[0][0], pair[1][0]), (202.5, 1147.5));
    assert_eq!((pair[0][11], pair[1][11]), (0.22, 0.22));
    assert_eq!(pair[0][1] + pair[0][5], 750.0);
    let held = lights(&mut stage, &player, 1.4);
    assert_eq!(held, pair[1..]);
    assert_eq!(lights(&mut stage, &player, 1.0), pair);
    for rate in [0.5, 1.0, 2.0, 4.0] {
        player.set_rate(0.0, rate)?;
        let tail = lights(&mut stage, &player, 1.5 + 0.05 * rate);
        assert_eq!(tail.len(), 1);
        assert!((tail[0][11] - 0.11).abs() < 1e-5);
        assert!(lights(&mut stage, &player, 1.5 + 0.11 * rate).is_empty());
    }
    stage.grade_style.line_mirror = Mirror::Both;
    let reflected = lights(&mut stage, &player, 1.6);
    assert_eq!(reflected.len(), 1);
    assert_eq!(reflected[0][0], 202.5);
    assert_eq!(reflected[0][1] - reflected[0][5], 150.0);
    assert_eq!(reflected[0][2], -1.0);
    stage.grade_style.line_mirror = Mirror::Off;
    player.set_auto(false);
    assert!(lights(&mut stage, &player, 1.0).is_empty());
    player.set_auto(true);
    stage.grade_style.feedback.lane_dividers = Some(false);
    assert!(lights(&mut stage, &player, 1.0).is_empty());
    let native = Player::read(&unary("Unary.pez")?, None, None)?;
    let plain = shapes(&mut stage, &native, 15.2);
    stage.grade_style.feedback.lane_dividers = Some(true);
    assert_eq!(shapes(&mut stage, &native, 15.2), plain);
    Ok(())
}

#[test]
fn lane_lights_rebuild_fan_contacts_and_ignore_original_ring_overlays() -> Result {
    use urg_renderer::batch::STRIDE;
    let lit = |player: &Player, at: f64| {
        let mut stage = Stage::default();
        stage.grade_style.feedback.lane_highlight = Some(true);
        stage.draw(player, at, [1350.0, 900.0], Layers::default());
        stage
            .batch
            .data()
            .as_chunks::<STRIDE>()
            .0
            .iter()
            .filter(|row| row[6] == 0.0 && row[7] == -2.0)
            .map(|row| (row[0], row[11]))
            .collect::<Vec<_>>()
    };
    let mut player = Player::read(b"&first=1\n&inote_5=(120){4}1w5[4:2],,,,,E\n", None, None)?;
    for mode in [SlidePreview::Track, SlidePreview::Floating, SlidePreview::Original] {
        player.set_slide_preview(mode);
        player.switch(Lines)?;
        let lights = lit(&player, 2.49);
        if mode == SlidePreview::Original {
            assert!(lights.is_empty());
        } else {
            assert_eq!(
                lights.iter().filter(|(_, level)| *level == 0.22).count(),
                3,
                "{lights:?}"
            );
        }
        assert!(lit(&player, 2.61).is_empty());
    }
    let mut remaster = Player::read(&unary("Unary.adx")?, None, Some("remaster"))?;
    remaster.set_slide_preview(SlidePreview::Track);
    remaster.switch(Lines)?;
    let start = lit(&remaster, 68.25);
    assert_eq!(start, [(202.5, 0.22)]);
    assert!(lit(&remaster, 68.5).len() > 1);
    assert_eq!(lit(&remaster, 68.25), start);
    Ok(())
}

#[test]
fn generated_lanes_can_count_the_source_ring_without_changing_active_notes_or_cues() -> Result {
    use urg_client::{NoteMods, PreviewLayout};

    let sample = b"&first=1\n&inote_5=(120){4}1,2h[8:1],B3,4-8[4:2],,,,6,E\n";
    let mut player = Player::read(sample, None, None)?;
    let mut stage = Stage::default();
    let size = [900.0, 600.0];
    let times = [0.0, 2.1, 3.25, 7.0, 2.1];
    let ring = times.map(|at| player.frame_at(at).demo);
    let request = player.begin_switch(Lines).ok_or("uncached lines")?;
    assert!(player.finish_switch(request.prepare()?));
    let cues = player.view().cues();
    for (at, source) in times.into_iter().zip(ring) {
        stage.grade_style.feedback.follow_ring = Some(false);
        let converted = stage.draw(&player, at, size, Layers::default());
        assert!(matches!(converted.ok_or("demo")?.score, Value::Points(_)));
        let shapes = stage.batch.data().to_vec();
        let labels = stage.labels.clone();
        stage.grade_style.feedback.follow_ring = Some(true);
        assert_eq!(stage.draw(&player, at, size, Layers::default()), source);
        assert_eq!(stage.batch.data(), shapes);
        assert_eq!(stage.labels, labels);
        assert_eq!(player.frame_at(at).demo, converted);
        assert_eq!(player.view().cues(), cues);
    }
    // The inactive ring still has the original modifiers. Rebuild its score from the same
    // transformed input as the new lane conversion, then compare with a fresh ring switch.
    player.set_layout(PreviewLayout {
        mods: NoteMods {
            all_break: true,
            all_touch: true,
            ..NoteMods::default()
        },
        ..PreviewLayout::default()
    });
    player.switch(Lines)?;
    let modified = times.map(|at| stage.draw(&player, at, size, Layers::default()));
    assert_ne!(modified, ring);
    player.switch(Ring)?;
    assert_eq!(modified, times.map(|at| player.frame_at(at).demo));
    player.switch(Lines)?;
    player.set_auto(false);
    assert!(stage.draw(&player, 2.1, size, Layers::default()).is_none());
    let native = Player::read(&unary("Unary.pez")?, None, None)?;
    assert_eq!(
        stage.draw(&native, 15.2, size, Layers::default()),
        native.frame_at(15.2).demo
    );
    Ok(())
}

#[test]
fn falling_size_scales_the_pressable_head_and_moving_stars_without_retiming_a_slide() -> Result {
    use urg_renderer::batch::{STAR_SHARPNESS, STRIDE};

    let mut player = Player::read(b"&first=1\n&inote_5=(120){4}1-5[4:2],,,,E\n", None, None)?;
    let mut stage = Stage::default();
    for mode in [SlidePreview::Track, SlidePreview::Floating] {
        player.set_slide_preview(mode);
        player.switch(Lines)?;
        for at in [0.95, 1.75] {
            let mut stars = |raw| {
                stage.grade_style.feedback.line_size = Some(raw);
                let score = stage.draw(&player, at, [1350.0, 900.0], Layers::default());
                let shapes = stage
                    .batch
                    .data()
                    .as_chunks::<STRIDE>()
                    .0
                    .iter()
                    .filter(|row| row[6] == -(STAR_SHARPNESS as f32))
                    .copied()
                    .collect::<Vec<_>>();
                (score, shapes)
            };
            let (state, normal) = stars(200);
            assert!(!normal.is_empty(), "{mode:?} at {at}");
            for raw in [160, 201, 240] {
                let (resized_state, resized) = stars(raw);
                assert_eq!(state, resized_state);
                assert_eq!(normal.len(), resized.len());
                for (a, b) in normal.iter().zip(resized) {
                    assert_eq!(&a[..4], &b[..4]);
                    assert!((b[4] - a[4] * f32::from(raw) / 200.0).abs() < 1e-4, "{mode:?} at {at}");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn turning_star_heads_can_be_frozen_without_rotating_the_guide_on_either_ring() -> Result {
    use urg_renderer::batch::{STAR_SHARPNESS, STRIDE};

    let mut player = Player::read(b"&first=1\n&inote_5=(120){4}1-5[4:2],,,,E\n", None, None)?;
    let mut stage = Stage::default();
    player.set_slide_preview(SlidePreview::Original);
    for field in [Ring, Lines, Ring] {
        player.switch(field)?;
        let mut stars = |at, spin| {
            stage.grade_style.feedback.star_rotation = spin;
            let score = stage.draw(&player, at, [1350.0, 900.0], Layers::default());
            let shape = stage
                .batch
                .data()
                .as_chunks::<STRIDE>()
                .0
                .iter()
                .find(|row| row[6] == -(STAR_SHARPNESS as f32))
                .expect("visible star");
            (score, *shape)
        };
        let (score, normal) = stars(0.95, None);
        let (steady, frozen) = stars(0.95, Some(false));
        assert_eq!(score, steady);
        assert_eq!(&normal[..2], &frozen[..2]);
        assert_eq!(&normal[4..], &frozen[4..]);
        assert_ne!(&normal[2..4], &frozen[2..4]);
        assert_eq!(&frozen[2..4], &stars(0.90, Some(false)).1[2..4]);
        assert_eq!(stars(1.75, Some(true)), stars(1.75, Some(false)));
        assert_eq!(stars(0.95, Some(true)).1, normal);
    }
    Ok(())
}

#[test]
fn typed_motion_reaches_heads_and_paths_in_both_preview_layouts() -> Result {
    let mut player = Player::read(b"&first=1\n&inote_5=(120){4}1-5[4:2],,,,E\n", None, None)?;
    player.set_slide_preview(SlidePreview::Original);
    let mut stage = Stage::default();
    for field in [Ring, Lines] {
        player.switch(field)?;
        let mut render = |at, growth, ms, track| {
            stage.grade_style.appear_rate = Some(growth);
            stage.grade_style.slide_fade_ms = Some(ms);
            stage.grade_style.feedback.slide_track = Some(track);
            let score = stage.draw(&player, at, [1000.0, 720.0], Layers::default());
            (score, stage.batch.data().to_owned())
        };
        let (score, plain) = render(0.2, 0.265, 0, true);
        let (early, growing) = render(0.2, 0.025, 0, true);
        assert_eq!(early, score);
        assert!(growing.len() > plain.len());
        assert!(render(0.2, 0.265, -1000, true).1.len() > plain.len());
        let all = render(1.75, 0.265, 0, true);
        let late = render(1.75, 0.265, 2000, true);
        assert_eq!(late.0, all.0);
        assert!(late.1.len() < all.1.len());
        assert_eq!(late, render(1.75, 0.265, 0, false));
        assert_eq!(render(0.2, 0.265, 0, true).1, plain);
    }
    Ok(())
}

fn pressed_sensors(stage: &Stage) -> Vec<String> {
    use urg_renderer::batch::STRIDE;
    use urg_urc::geometry::{Point, touch_area_at};

    let mut names: Vec<_> = stage
        .batch
        .data()
        .as_chunks::<STRIDE>()
        .0
        .iter()
        .skip(stage.fixed_instances)
        .filter(|row| row[6] == (402.0 * 0.021) as f32 && row[7] == 0.0)
        .map(|row| {
            touch_area_at(Point {
                x: (f64::from(row[0]) - 500.0) / 402.0,
                y: (500.0 - f64::from(row[1])) / 402.0,
            })
            .to_string()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn ring_sensors_follow_the_current_contacts_only_even_with_effects_and_trails_disabled() -> Result {
    let mut player = Player::read(b"&first=1\n&inote_5=(120){4}1/A1/C/D3/E6,5,,E\n", None, None)?;
    let layers = Layers {
        effects: false,
        contacts: false,
    };
    let mut stage = Stage::default();
    let baseline = stage.draw(&player, 1.0, [1000.0; 2], layers);
    let idle = stage.fixed_instances;
    let plain = stage.batch.data().to_vec();
    assert!(pressed_sensors(&stage).is_empty());
    stage.grade_style.feedback.sensor_map = Some(true);
    assert_eq!(stage.draw(&player, 1.0, [1000.0; 2], layers), baseline);
    let cached = stage.fixed_instances;
    assert!(cached > idle);
    for (at, areas) in [
        (1.0, vec!["A1", "C", "D3", "E6"]),
        (1.5, vec!["A5"]),
        (1.4, vec![]),
        (1.0, vec!["A1", "C", "D3", "E6"]),
    ] {
        stage.draw(&player, at, [1000.0; 2], layers);
        assert_eq!(stage.fixed_instances, cached);
        assert_eq!(pressed_sensors(&stage), areas, "at {at}");
    }
    player.set_auto(false);
    stage.draw(&player, 1.0, [1000.0; 2], layers);
    assert_eq!(stage.fixed_instances, cached);
    assert!(pressed_sensors(&stage).is_empty());
    player.set_auto(true);
    stage.grade_style.feedback.sensor_map = Some(false);
    stage.draw(&player, 1.0, [1000.0; 2], layers);
    assert_eq!(stage.batch.data(), plain);
    Ok(())
}

#[test]
fn unary_remaster_fan_lights_three_areas_without_adding_scores() -> Result {
    let player = Player::read(&unary("Unary.adx")?, None, Some("remaster"))?;
    let mut stage = Stage::default();
    for (at, areas) in [(68.51, vec!["A4", "A5", "A6"]), (68.25, vec!["A1"])] {
        stage.grade_style.feedback.sensor_map = None;
        let score = stage.draw(&player, at, [1000.0; 2], Layers::default());
        stage.grade_style.feedback.sensor_map = Some(true);
        assert_eq!(stage.draw(&player, at, [1000.0; 2], Layers::default()), score);
        assert_eq!(pressed_sensors(&stage), areas, "at {at}");
    }
    Ok(())
}

#[test]
fn touch_map_opacity_changes_the_idle_layer_and_the_current_contact_without_moving_it() -> Result {
    use urg_renderer::batch::STRIDE;
    let player = Player::read(b"&first=1\n&inote_5=(120){4}1,,,E\n", None, None)?;
    let mut stage = Stage::default();
    stage.grade_style.feedback.sensor_map = Some(true);
    for (opacity, idle, pressed) in [(None, 0.2, 0.8), (Some(10), 0.1, 0.4), (Some(90), 0.9, 1.0)] {
        stage.grade_style.feedback.sensor_opacity = opacity;
        stage.draw(&player, 1.0, [1000.0; 2], Layers::default());
        let rows = stage.batch.data().as_chunks::<STRIDE>().0;
        let last = &rows[stage.fixed_instances - 1];
        assert_eq!(last[11], idle);
        let dot = rows
            .iter()
            .find(|row| row[6] == (402.0 * 0.021) as f32)
            .expect("active area");
        assert_eq!(dot[11], pressed);
        assert_eq!(pressed_sensors(&stage), ["A1"]);
    }
    Ok(())
}

#[test]
fn filled_sensor_styles_replace_the_idle_tint_and_follow_seek_without_rebuilding_the_chart() -> Result {
    use urg_library::local::SensorStyle;
    use urg_renderer::batch::{STRIDE, TRIANGLE};

    let player = Player::read(b"&first=1\n&inote_5=(120){4}C,5,,,E\n", None, None)?;
    let mut stage = Stage::default();
    stage.grade_style.feedback.sensor_map = Some(true);
    for (style, active, idle) in [
        (SensorStyle::Brightness, [0, 0, 0, 102], [0, 0, 0, 26]),
        (SensorStyle::Classic, [93, 13, 6, 51], [0, 13, 105, 51]),
    ] {
        stage.grade_style.sensor_style = style;
        for (at, expected) in [(1.0, active), (1.5, idle), (1.0, active)] {
            stage.draw(&player, at, [1000.0; 2], Layers::default());
            let rows = stage.batch.data().as_chunks::<STRIDE>().0;
            let center = rows
                .iter()
                .filter(|row| row[6] == TRIANGLE as f32 && row[..2] == [500.0; 2]);
            let circle = urg_urc::geometry::touch_outline(urg_urc::ring::TouchArea::CENTER);
            assert_eq!(center.clone().count(), circle.len() - 1);
            for row in center {
                let rgba = [row[8], row[9], row[10], row[11]].map(|v| (v * 255.0).round() as u8);
                assert_eq!(rgba, expected);
            }
        }
    }
    Ok(())
}

#[test]
fn sliding_across_the_center_lights_all_areas_sampled_by_the_touch_judge() -> Result {
    let player = Player::read(b"&first=0\n&inote_5=(120){4}1-5[4:2],,,,E\n", None, None)?;
    let mut stage = Stage::default();
    stage.grade_style.feedback.sensor_map = Some(true);
    // The center of the moving finger is 0.26 ring radii from the origin at 0.87 s.
    // C ends at 0.25, so only the simulated fingertip's perimeter enters it.
    for (at, expected) in [(0.87, vec!["B1", "C"]), (1.0, vec!["C"]), (1.13, vec!["B5", "C"])] {
        stage.draw(&player, at, [1000.0; 2], Layers::default());
        assert_eq!(pressed_sensors(&stage), expected, "at {at}");
    }
    Ok(())
}

#[test]
fn contact_radii_are_live_overlays_independent_of_trails_and_the_touch_map() -> Result {
    use urg_library::local::TouchRadius;
    use urg_renderer::batch::STRIDE;

    let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1-5[4:2],,,,E\n", None, None)?;
    let mut stage = Stage::default();
    let layers = Layers {
        contacts: false,
        effects: false,
    };
    let mut render = |player: &Player, mode| {
        stage.grade_style.touch_radius = mode;
        let score = stage.draw(player, 0.87, [1000.0; 2], layers);
        (score, stage.batch.data().to_vec())
    };
    let (score, off) = render(&player, TouchRadius::Off);
    let (base_score, base) = render(&player, TouchRadius::Base);
    let (all_score, all) = render(&player, TouchRadius::All);
    assert_eq!(score, base_score);
    assert_eq!(all_score, score);
    assert!(base.starts_with(&off));
    assert!(all.starts_with(&base));
    assert_eq!(base.len() - off.len(), 4 * STRIDE);
    assert_eq!(all.len() - base.len(), 8 * 2 * STRIDE);
    let circle = &base[off.len() + STRIDE..];
    assert_eq!(circle[6], (402.0 * urg_gameplay::ring::touch::FINGER_RADIUS) as f32);
    let mut other_area = 0;
    for dot in all[base.len()..].as_chunks::<STRIDE>().0.iter().skip(1).step_by(2) {
        let dx = dot[0] - circle[0];
        let dy = dot[1] - circle[1];
        assert!((dx.hypot(dy) - circle[6]).abs() < 0.001);
        other_area += usize::from(dot[8] > dot[9]);
    }
    assert!((1..8).contains(&other_area));
    player.set_auto(false);
    assert_eq!(render(&player, TouchRadius::Off), render(&player, TouchRadius::All));
    Ok(())
}

#[test]
fn ring_entry_pulses_follow_one_switch_per_area_and_never_repeat_during_an_overlap() -> Result {
    use urg_library::local::AreaFeedback::{All, Inner, Off, Outer};
    use urg_renderer::batch::STRIDE;

    let mut player = Player::read(b"&first=1\n&inote_5=(120){4}1h[4:2]/C/E4/B2/D3,A1,,1,,,E\n", None, None)?;
    let mut stage = Stage::default();
    assert_eq!(stage.grade_style.area_feedback, Outer);
    let mut pulses = |player: &Player, at, mode, effects, strength| {
        stage.grade_style.area_feedback = mode;
        stage.grade_style.feedback.hit_strength = strength;
        stage.draw(
            player,
            at,
            [1000.0; 2],
            Layers {
                contacts: false,
                effects,
            },
        );
        stage
            .batch
            .data()
            .as_chunks::<STRIDE>()
            .0
            .iter()
            .filter(|row| row[7] == -1.0 && row[8..11] == [105.0 / 255.0, 1.0, 220.0 / 255.0])
            .copied()
            .collect::<Vec<_>>()
    };
    let first = pulses(&player, 1.0, Outer, true, None);
    assert_eq!(first.len(), 1);
    assert!(first[0][0] > 500.0 && first[0][1] < 500.0, "A1 is top right");
    assert_eq!(pulses(&player, 1.0, Inner, true, None).len(), 3);
    assert_eq!(pulses(&player, 1.0, All, true, None).len(), 4, "D3 is excluded");
    assert!(pulses(&player, 1.0, Off, true, None).is_empty());
    assert!(pulses(&player, 1.0, All, false, None).is_empty());
    assert!(pulses(&player, 1.0, All, true, Some(0)).is_empty());
    assert!(pulses(&player, 1.5, All, true, None).is_empty(), "A1 already down");
    assert!(pulses(&player, 2.0, All, true, None).is_empty(), "release");
    assert_eq!(pulses(&player, 2.5, All, true, None).len(), 1);
    assert_eq!(pulses(&player, 1.0, Outer, true, None), first);
    player.set_auto(false);
    assert!(pulses(&player, 1.0, All, true, None).is_empty());
    Ok(())
}

#[test]
fn radius_sliders_extend_only_the_selected_group_and_rebuild_the_same_frame() -> Result {
    use urg_library::local::{Adjustment, TouchRadius};

    let player = Player::read(b"&first=0\n&inote_5=(120){4}1-5[4:2],,,,E\n", None, None)?;
    let mut stage = Stage::default();
    stage.grade_style.feedback.sensor_map = Some(true);
    stage.grade_style.touch_radius = TouchRadius::All;
    // At 0.84 s the base samples stay on B1. A further 4% towards C crosses the inner boundary.
    let mut lit = |key, raw| {
        stage.grade_style.feedback.set(key, raw);
        let score = stage.draw(&player, 0.84, [1000.0; 2], Layers::default());
        (pressed_sensors(&stage), score)
    };
    let (areas, score) = lit(Adjustment::FingerRadius, Some(50));
    assert_eq!(areas, ["B1"]);
    assert_eq!(
        lit(Adjustment::ExtraC, Some(40)),
        (vec!["B1".into(), "C".into()], score)
    );
    assert_eq!(lit(Adjustment::ExtraC, None), (areas.clone(), score));
    assert_eq!(lit(Adjustment::ExtraB, Some(40)), (areas.clone(), score));
    assert_eq!(lit(Adjustment::FingerRadius, Some(0)), (areas, score));
    // B still has 4% extra reach. With a 9% base it now also covers the neighboring B sectors.
    assert_eq!(lit(Adjustment::FingerRadius, Some(90)).0, ["B1", "B2", "B8", "C"]);
    assert_eq!(lit(Adjustment::ExtraB, None).0, ["B1", "C"]);
    Ok(())
}

#[test]
fn line_numbers_keep_chart_indices_for_hidden_and_coincident_lines_through_mirroring() -> Result {
    use urg_library::local::Mirror;

    let chart = br#"{"BPMList":[{"bpm":60,"startTime":[0,0,1]}],"META":{"RPEVersion":150,"offset":0},
        "judgeLineList":[
            {"notes":[],"zOrder":5,"eventLayers":[{"alphaEvents":[
                {"start":0,"end":0,"startTime":[0,0,1],"endTime":[1,0,1]}],
                "moveXEvents":[{"start":200,"end":200,"startTime":[0,0,1],"endTime":[1,0,1]}]}]},
            {"notes":[],"zOrder":4},{"notes":[],"zOrder":1},{"notes":[],"zOrder":0}
        ]}"#;
    let mut player = Player::read(chart, None, None)?;
    player.set_auto(false);
    let mut stage = Stage::default();
    stage.draw(&player, 0.5, [1350.0, 900.0], Layers::default());
    assert_eq!(stage.line_labels, 0);
    stage.grade_style.feedback.line_numbers = Some(true);
    for mirror in [Mirror::Off, Mirror::Both, Mirror::Off] {
        stage.grade_style.line_mirror = mirror;
        stage.draw(&player, 0.5, [1350.0, 900.0], Layers::default());
        let labels = &stage.labels[..stage.line_labels];
        assert_eq!(labels.len(), 2);
        let moved = labels
            .iter()
            .find(|label| label.text == "0")
            .ok_or("missing first line")?;
        assert_eq!(moved.center.0, if mirror == Mirror::Off { 875.0 } else { 475.0 });
        assert_eq!(moved.scale, [1.0; 2]);
        assert_eq!(moved.angle, 0.0);
        assert!(
            labels
                .iter()
                .any(|label| label.text == "1-3" && label.center.0 == 675.0)
        );
    }
    Ok(())
}
