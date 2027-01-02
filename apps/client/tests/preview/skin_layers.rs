//! Draw small synthetic skins, identifying each source from its atlas coordinates and pixels.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::Arc;

use urg_client::skins::Skin;
use urg_renderer::batch::{ATLAS_EDGE, STRIDE};
use urg_resources::mix::{Decision, Mix, Part, Scope, Slot, Variant};
use urg_resources::pack::Pack;

use super::{Layers, Player, Result, Stage};

fn pack(images: &[(&str, u8)]) -> Result<Pack> {
    let mut files = Vec::new();
    for &(path, id) in images {
        let mut bytes = Cursor::new(Vec::new());
        let image = image::RgbaImage::from_pixel(128, 160, image::Rgba([id, 240, 112, 200]));
        image.write_to(&mut bytes, image::ImageFormat::Png)?;
        files.push((path.to_owned(), bytes.into_inner()));
    }
    Ok(Pack::from_files(files)?)
}

fn stage(images: &[(&str, u8)]) -> Result<Stage> {
    let packs = BTreeMap::from([("one".to_owned(), pack(images)?)]);
    let mut stage = Stage::default();
    stage.skin = Some(Arc::new(Skin::build(&Mix::whole("one"), &packs)?));
    Ok(stage)
}

fn chart(notes: &str) -> Result<Player> {
    let text = format!("&first=1\n&inote_5=(120){{4}}{notes},,,,,E\n");
    Ok(Player::read(text.as_bytes(), None, None)?)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Image {
    id: u8,
    placement: [f32; 6],
    tint: [u8; 3],
}

fn images(stage: &mut Stage, player: &Player, at: f64) -> Vec<Image> {
    stage.draw(player, at, [1080.0, 720.0], Layers::default());
    let atlas = stage
        .skin
        .as_ref()
        .and_then(|skin| skin.pixels())
        .expect("a synthetic skin with image data");
    stage
        .batch
        .data()
        .as_chunks::<STRIDE>()
        .0
        .iter()
        .filter(|row| row[6] <= -4.0)
        .map(|row| {
            let x = (-4.0 - row[6]) as u32 % ATLAS_EDGE;
            // An inward-facing Hold flips its strips vertically (see Batch::sprite).
            let v = if row[7] < 0.0 { -1.0 - row[7] } else { row[7] };
            let y = v as u32 % ATLAS_EDGE;
            Image {
                id: atlas.get_pixel(x, y)[0],
                placement: std::array::from_fn(|i| row[i]),
                tint: std::array::from_fn(|i| (255.0 * row[i + 8]).round() as u8),
            }
        })
        .collect()
}

#[test]
fn majdata_ex_layers_preserve_the_underlying_note_and_the_other_pack() -> Result {
    let base = pack(&[
        ("TapSkins/tap.png", 1),
        ("TapSkins/tap_each.png", 2),
        ("TapSkins/tap_break.png", 3),
        ("TapSkins/tap_ex.png", 4),
    ])?;
    let accent = pack(&[("TapSkins/tap_ex.png", 5)])?;
    let mut mix = Mix::whole("one");
    let ex = Slot {
        part: Part::Tap,
        variant: Variant::Ex,
    };
    let bx = Slot {
        variant: Variant::BreakEx,
        ..ex
    };
    mix.assign(Scope::Variant(bx), "two", Decision::Keep, &BTreeMap::new())?;
    let mut drawing = Stage::default();
    let packs = BTreeMap::from([("one".to_owned(), base), ("two".to_owned(), accent)]);
    drawing.skin = Some(Arc::new(Skin::build(&mix, &packs)?));
    for (text, body, mask, tint) in [
        ("1x", 1, 4, [255, 172, 225]),
        ("1x/4h[4:1]", 2, 4, [255, 254, 119]),
        ("1bx", 3, 5, [255, 254, 119]),
    ] {
        let player = chart(text)?;
        let uses = |scope| player.view().skin_uses(scope);
        assert_eq!(uses(Scope::Part(Part::Tap)), 1);
        assert_eq!(uses(Scope::Variant(if mask == 4 { ex } else { bx })), 1);
        let frames = images(&mut drawing, &player, 0.95);
        let [bottom, top] = frames.as_slice() else {
            panic!("{text}: {frames:?}")
        };
        assert_eq!((bottom.id, top.id), (body, mask));
        assert_eq!(bottom.placement, top.placement);
        assert_eq!(bottom.tint, [255; 3]);
        assert_eq!(top.tint, tint);
    }
    Ok(())
}

#[test]
fn partial_ex_packs_leave_the_other_layer_visible_and_stretch_to_the_hold() -> Result {
    let player = chart("1x")?;
    for (file, id) in [("TapSkins/tap.png", 7), ("TapSkins/tap_ex.png", 8)] {
        let mut drawing = stage(&[(file, id)])?;
        assert_eq!(images(&mut drawing, &player, 0.92)[0].id, id);
        assert!(drawing.batch.data().as_chunks::<STRIDE>().0.iter().any(|r| r[6] > -4.0));
    }
    let mut drawing = stage(&[("HoldSkins/hold.png", 1), ("HoldSkins/hold_ex.png", 2)])?;
    let player = chart("2xh[4:4]")?;
    let frames = images(&mut drawing, &player, 1.3);
    let (base, overlay) = frames.split_at(frames.len() / 2);
    assert!(base.len() >= 2, "{frames:?}");
    assert_eq!(base.len(), overlay.len());
    for (image, mask) in base.iter().zip(overlay) {
        assert_eq!((image.id, mask.id), (1, 2));
        assert_eq!(image.placement, mask.placement);
    }
    Ok(())
}

#[test]
fn hold_state_keeps_each_or_break_priority_when_pausing_rewinding_and_disabling_auto() -> Result {
    let mut drawing = stage(&[
        ("HoldSkins/hold.png", 1),
        ("HoldSkins/hold_each.png", 2),
        ("HoldSkins/hold_break.png", 3),
        ("HoldSkins/hold_on.png", 4),
        ("HoldSkins/hold_each_on.png", 5),
        ("HoldSkins/hold_break_on.png", 6),
        ("HoldSkins/hold_ex.png", 7),
        ("HoldSkins/hold_mine.png", 8),
        ("HoldSkins/hold_mine_on.png", 9),
    ])?;
    for (notes, body, active) in [
        ("1h[4:3]", 1, 4),
        ("1h[4:3]/4", 2, 5),
        ("1bh[4:3]/4", 3, 6),
        ("1mh[4:3]/4", 8, 8),
    ] {
        let mut player = chart(notes)?;
        assert_eq!(player.view().skin_uses(Scope::Part(Part::Hold)), 1);
        for (at, expected) in [(1.25, active), (0.99, body), (1.0, active), (2.49, active)] {
            let rows = images(&mut drawing, &player, at);
            assert!(
                !rows.is_empty() && rows.iter().all(|r| r.id == expected),
                "{notes} at {at}: {rows:?}"
            );
        }
        assert!(images(&mut drawing, &player, 2.5).is_empty());
        player.set_auto(false);
        assert_eq!(images(&mut drawing, &player, 1.25)[0].id, body);
    }
    let player = chart("1bxh[4:3]")?;
    let rows = images(&mut drawing, &player, 1.2);
    assert!(rows.iter().any(|r| r.id == 6) && rows.iter().any(|r| r.id == 7));
    assert_eq!(player.view().skin_uses(Scope::Part(Part::Hold)), 1);
    let mut partial = stage(&[("HoldSkins/hold_break.png", 13)])?;
    let active = Slot {
        part: Part::Hold,
        variant: Variant::ActiveBreak,
    };
    let skin = partial.skin.as_ref().ok_or("missing partial skin")?;
    assert_eq!(skin.replacement(active), active.resting());
    assert_eq!(images(&mut partial, &player, 1.25)[0].id, 13);
    Ok(())
}

#[test]
fn only_real_multi_track_heads_use_the_double_star_and_its_own_ex_layer() -> Result {
    let mut drawing = stage(&[
        ("StarSkins/star.png", 1),
        ("StarSkins/star_double.png", 2),
        ("StarSkins/star_each_double.png", 3),
        ("StarSkins/star_break_double.png", 4),
        ("StarSkins/star_ex_double.png", 5),
        ("StarSkins/star_each.png", 6),
        ("TapSkins/tap_mine.png", 7),
        ("TapSkins/tap_break_mine.png", 8),
    ])?;
    for (notes, expected) in [
        ("1-5[4:1]*-3[4:1]", vec![2]),
        ("1x-5[4:1]*-3[4:1]/4", vec![3, 5]),
        ("1bx-5[4:1]*-3[4:1]/4", vec![4, 5]),
        ("1w5[4:1]", vec![1]),
        ("1-5[4:1]*-3m[4:1]", vec![1]),
        ("1-5[4:1]/4m", vec![1, 7]),
        ("1-5[4:1]/4bm", vec![1, 8]),
    ] {
        let player = chart(notes)?;
        let mut ids: Vec<_> = images(&mut drawing, &player, 0.96).into_iter().map(|r| r.id).collect();
        ids.sort_unstable();
        assert_eq!(ids, expected, "{notes}");
    }
    let player = chart("1-5[4:1]*-3[4:1]")?;
    assert_eq!(
        images(&mut drawing, &player, 1.75)
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>(),
        [6, 6]
    );
    Ok(())
}

#[test]
fn touch_hold_keeps_four_independent_corners_before_and_after_arrival_in_both_views() -> Result {
    let mut player = chart("Ch[4:2]")?;
    let mut whole = stage(&[
        ("TouchSkins/touch.png", 1),
        ("TouchSkins/touch_point.png", 2),
        ("TouchHoldSkins/touchhold_0.png", 3),
        ("TouchHoldSkins/touchhold_1.png", 4),
        ("TouchHoldSkins/touchhold_2.png", 5),
        ("TouchHoldSkins/touchhold_3.png", 6),
        ("TouchHoldSkins/touchhold_border.png", 7),
    ])?;
    let mut partial = stage(&[("TouchSkins/touch.png", 1), ("TouchHoldSkins/touchhold_2.png", 5)])?;
    let mut one = stage(&[("TouchHoldSkins/touchhold_3.png", 6)])?;
    let ids = |items: &[Image]| {
        let mut ids: Vec<_> = items.iter().map(|i| i.id).collect();
        ids.sort_unstable();
        ids
    };
    for field in [super::Ring, super::Lines] {
        if field == super::Lines {
            player.switch_with(
                field,
                &super::Options {
                    touches: urg_converter::TouchLayout::Converge,
                    ..super::Options::default()
                },
            )?;
        }
        for part in Part::TOUCH_HOLD_CORNERS {
            assert_eq!(player.view().skin_uses(Scope::Part(part)), 1);
        }
        assert_eq!(
            player
                .view()
                .skin_uses(Scope::Component(urg_resources::skin::Component::Notes)),
            1
        );
        for at in [0.87, 1.38, 0.87] {
            let layers = images(&mut whole, &player, at);
            let expected = if at < 1.0 {
                vec![2, 3, 4, 5, 6]
            } else {
                vec![2, 3, 4, 5, 6, 7]
            };
            assert_eq!(ids(&layers), expected, "{field:?} at {at}");
            let position = |id| layers.iter().find(|i| i.id == id).unwrap().placement;
            let [x, y, ..] = position(2);
            // MajdataPlay starts with a downward-pointing image. Assert the transformation
            // as well as the position: a symmetric test texture cannot reveal a wrong turn.
            for (id, cos, sin) in [(3, -1.0, 0.0), (4, 0.0, -1.0), (5, 1.0, 0.0), (6, 0.0, 1.0)] {
                let [_, _, c, s, ..] = position(id);
                assert!(
                    (c - cos).abs() < 1e-5 && (s - sin).abs() < 1e-5,
                    "{field:?} {id} {c} {s}"
                );
            }
            assert!(position(3)[1] < y && position(4)[0] > x);
            assert!(position(5)[1] > y && position(6)[0] < x);
            assert_eq!(ids(&images(&mut partial, &player, at)), [1, 1, 1, 5]);
            assert_eq!(ids(&images(&mut one, &player, at)), [6]);
        }
        assert!(images(&mut whole, &player, 2.2).is_empty());
    }
    Ok(())
}

#[test]
fn touch_center_and_corners_keep_the_original_break_or_each_on_falling_helper_lines() -> Result {
    let mut skin = stage(&[
        ("TouchSkins/touch_point_each.png", 2),
        ("TouchSkins/touch_break_point.png", 3),
        ("TouchSkins/touch_each.png", 4),
        ("TouchSkins/touch_break.png", 5),
        ("TouchHoldSkins/touchhold_0.png", 6),
    ])?;
    for (notes, point, corner) in [("B1b", 3, 5), ("B1/1", 2, 4), ("Ch[4:2]/1", 2, 4)] {
        let mut player = chart(notes)?;
        for field in [super::Ring, super::Lines] {
            if field == super::Lines {
                player.switch_with(
                    field,
                    &super::Options {
                        touches: urg_converter::TouchLayout::Converge,
                        ..super::Options::default()
                    },
                )?;
            }
            let layers = images(&mut skin, &player, 0.93);
            let count = |id| layers.iter().filter(|layer| layer.id == id).count();
            assert_eq!(count(point), 1, "{field:?} {notes}");
            let hold = usize::from(notes.starts_with('C'));
            assert_eq!(count(corner), 4 - hold, "{field:?} {notes}");
            assert_eq!(count(6), hold);
            if hold == 0 {
                let point = layers.iter().find(|layer| layer.id == point).unwrap().placement;
                for row in layers.iter().filter(|row| row.id == corner) {
                    let [x, y, cos, sin, ..] = row.placement;
                    assert!((x - point[0]) * -sin + (y - point[1]) * cos > 0.0, "{field:?} {notes}");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn fan_bands_rotate_with_the_start_key_follow_progress_and_come_back_on_rewind() -> Result {
    let paths: Vec<_> = (0..11).map(|i| format!("WifiSkins/wifi_{i}.png")).collect();
    let images_by_path: Vec<_> = paths
        .iter()
        .enumerate()
        .map(|(i, path)| (path.as_str(), i as u8 + 1))
        .collect();
    let mut fan = stage(&images_by_path)?;
    for (notes, cos, sin) in [("1w5[4:1]", -1.0, 0.0), ("3w7[4:1]", 0.0, -1.0)] {
        let player = chart(notes)?;
        let initial = images(&mut fan, &player, 1.26);
        assert_eq!(
            initial.iter().map(|s| s.id).collect::<Vec<_>>(),
            (1..=11).collect::<Vec<_>>()
        );
        let [x, y, c, s, ..] = initial[0].placement;
        assert!((c - cos).abs() < 1e-5 && (s - sin).abs() < 1e-5, "{notes} {c} {s}");
        let [last_x, last_y, ..] = initial.last().unwrap().placement;
        assert!(last_x < x && ((last_y > y) == (cos < 0.0)));
        let mid = images(&mut fan, &player, 1.75);
        assert!(!mid.is_empty() && mid.len() < initial.len(), "{notes} {mid:?}");
        assert_eq!(&initial[11 - mid.len()..], mid.as_slice());
        assert!(images(&mut fan, &player, 2.2).is_empty());
        assert_eq!(images(&mut fan, &player, 1.26), initial);
        for part in Part::FAN_BANDS {
            assert_eq!(player.view().skin_uses(Scope::Part(part)), 1);
        }
        assert_eq!(
            player
                .view()
                .skin_uses(Scope::Component(urg_resources::skin::Component::Tracks)),
            1
        );
    }
    Ok(())
}

#[test]
fn a_partial_fan_keeps_ordinary_arrows_only_in_unfilled_bands() -> Result {
    let mut fan = stage(&[
        ("WifiSkins/wifi_0.png", 1),
        ("WifiSkins/wifi_10.png", 11),
        ("WifiSkins/wifi_break_10.png", 12),
        ("SlideSkins/slide.png", 20),
    ])?;
    let mut plain = stage(&[("SlideSkins/slide.png", 20)])?;
    let player = chart("1w5[4:1]")?;
    let layers = images(&mut fan, &player, 1.26);
    assert_eq!(layers.iter().filter(|row| row.id == 20).count(), 9 * 3);
    assert_eq!(layers.first().unwrap().id, 1);
    assert_eq!(layers.last().unwrap().id, 11);
    let ordinary = chart("1-5[4:1]")?;
    assert_eq!(ordinary.view().skin_uses(Scope::Part(Part::Fan01)), 0);
    let ordinary_layers = images(&mut fan, &ordinary, 1.26);
    assert!(!ordinary_layers.is_empty());
    assert_eq!(ordinary_layers, images(&mut plain, &ordinary, 1.26));
    let high = chart("1w5b[4:1]")?;
    assert_eq!(
        images(&mut fan, &high, 1.26)
            .iter()
            .map(|row| row.id)
            .collect::<Vec<_>>(),
        [12]
    );
    Ok(())
}

#[test]
fn asset_reports_split_each_and_single_fallbacks_without_counting_hidden_arrows() -> Result {
    let player = chart("Ch[4:1],,Ch[4:1]/2,,,1w5[4:1],,,,1-5[4:1]")?;
    let atlas = stage(&[
        ("TouchSkins/touch.png", 1),
        ("TouchSkins/touch_each.png", 2),
        ("TouchHoldSkins/touchhold_0.png", 3),
        ("SlideSkins/slide.png", 4),
        ("WifiSkins/wifi_0.png", 5),
    ])?;
    let counts = player.view().skin_counts();
    let rows = atlas.skin.unwrap().usage(counts, 0);
    let right: Vec<_> = rows
        .iter()
        .filter(|row| row.slot.part == Part::TouchHoldRight)
        .collect();
    assert_eq!(right.len(), 2);
    for (row, each) in right.into_iter().zip([false, true]) {
        assert_eq!(row.count, 1);
        assert_eq!(row.problem, Some(urg_resources::mix::Problem::Missing));
        assert_eq!(row.replacement, Some(Slot::note(Part::Touch, each)));
    }
    assert!(!rows.iter().any(|row| row.slot.part == Part::Touch));
    let band = rows.iter().find(|row| row.slot.part == Part::Fan11).unwrap();
    let arrow = Slot::normal(Part::SlidePath);
    assert_eq!(band.replacement, Some(arrow));
    assert_eq!(rows.iter().find(|row| row.slot == arrow).unwrap().count, 1);
    assert_eq!(counts.uses(Scope::Part(Part::SlidePath)), 2);

    let simple = stage(&[("SlideSkins/slide.png", 7)])?;
    let rows = simple.skin.unwrap().usage(counts, 0);
    assert!(rows.iter().all(|row| !row.slot.part.is_fan_band()));
    assert_eq!(rows.iter().find(|row| row.slot == arrow).unwrap().count, 2);
    Ok(())
}

#[test]
fn overlap_sprites_count_one_source_through_speed_changes_promotions_and_cached_views() -> Result {
    let mut player = chart("C,C,Cb")?;
    let mut skin = stage(&[
        ("TouchSkins/touch_border_2.png", 2),
        ("TouchSkins/touch_break_border_3.png", 3),
        ("TouchSkins/touch_break_border_2.png", 4),
        ("TouchSkins/touch_just.png", 5),
    ])?;
    let ids = |stage: &mut Stage, player: &Player, at| {
        images(stage, player, at)
            .into_iter()
            .map(|image| image.id)
            .collect::<Vec<_>>()
    };
    let count = |player: &Player, part| player.view().skin_uses(Scope::Part(part));
    player.set_ring_speeds([7.5, 1.0])?;
    assert_eq!(ids(&mut skin, &player, 0.95), [2, 3]);
    assert_eq!(ids(&mut skin, &player, 1.20), [4]);
    assert_eq!(ids(&mut skin, &player, 0.95), [2, 3]);
    assert_eq!(count(&player, Part::TouchSecond), 2);
    assert_eq!(count(&player, Part::TouchThird), 1);
    assert_eq!(count(&player, Part::TouchArrival), 0);
    let notes = Scope::Component(urg_resources::skin::Component::Notes);
    assert_eq!(player.view().skin_uses(notes), 3);
    let mut mix = Mix::default();
    for part in Part::TOUCH_LAYERS {
        let slot = Slot {
            part,
            variant: Variant::Break,
        };
        mix.assign(
            Scope::Variant(slot),
            "borders",
            Decision::Keep,
            player.view().skin_counts(),
        )?;
    }
    assert_eq!(mix.conflicts(notes, "other", player.view().skin_counts()).affected, 1);
    player.set_auto(false);
    assert_eq!(count(&player, Part::TouchArrival), 3);
    assert_eq!(ids(&mut skin, &player, 1.08), [5, 2, 3]);
    assert_eq!(ids(&mut skin, &player, 1.20), [4]);
    player.switch(super::Lines)?;
    assert_eq!(count(&player, Part::TouchThird), 0);
    player.set_ring_speeds([7.5, 10.0])?;
    player.set_auto(true);
    player.switch(super::Ring)?;
    assert_eq!(count(&player, Part::TouchSecond), 0);
    assert_eq!(count(&player, Part::TouchThird), 0);
    assert_eq!(count(&player, Part::TouchArrival), 0);
    assert!(images(&mut skin, &player, 0.95).is_empty());
    assert_eq!(mix.conflicts(notes, "other", player.view().skin_counts()).affected, 0);
    player.set_ring_speeds([7.5, 1.0])?;
    assert_eq!(count(&player, Part::TouchThird), 1);
    Ok(())
}

#[test]
fn break_text_follows_the_earned_points_and_only_shines_at_settlement() -> Result {
    use urg_library::local::{BreakLabel, HoldLabel, PerfectLabel, RingFilter};

    let player = chart("1bh[4:2],,,2")?;
    let mut stage = stage(&[
        ("JudgeTextSkins/judge_text_break_2600.png", 1),
        ("JudgeTextSkins/judge_text_break_2600_shine.png", 2),
        ("JudgeTextSkins/judge_text_perfect.png", 3),
        ("JudgeTextSkins/judge_text_perfect_break.png", 4),
        ("JudgeTextSkins/judge_text_cPerfect.png", 5),
        ("JudgeTextSkins/judge_text_cPerfect_break.png", 6),
        ("JudgeTextSkins/judge_text_break_2600_late.png", 7),
        ("JudgeTextSkins/judge_text_perfect_fast.png", 8),
    ])?;
    stage.grade_style.hold_label = HoldLabel::Both;
    let ids = |stage: &mut Stage, at| images(stage, &player, at).into_iter().map(|i| i.id).collect::<Vec<_>>();
    assert_eq!(ids(&mut stage, 1.02), [3]);
    let settled = images(&mut stage, &player, 2.02);
    assert_eq!(settled.iter().map(|i| i.id).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(settled[0].placement, settled[1].placement);
    assert!(stage.labels.is_empty());
    assert_eq!(ids(&mut stage, 2.52), [3]);
    assert_eq!(images(&mut stage, &player, 2.02), settled);
    stage.grade_style.break_label = BreakLabel::Grade;
    assert_eq!(ids(&mut stage, 2.02), [3, 4]);
    stage.grade_style.perfect_label = PerfectLabel::Critical;
    assert_eq!(ids(&mut stage, 2.02), [5, 6]);
    assert_eq!(ids(&mut stage, 1.02), [5]);
    stage.grade_style.break_filter = RingFilter::BelowCp;
    assert!(ids(&mut stage, 2.02).is_empty());
    assert_eq!(ids(&mut stage, 2.52), [5]);
    Ok(())
}

#[test]
fn missing_break_digits_do_not_use_words_or_a_highlight_alone() -> Result {
    let player = chart("1b")?;
    let mut stage = stage(&[
        ("JudgeTextSkins/judge_text_break_2600_shine.png", 1),
        ("JudgeTextSkins/judge_text_perfect.png", 2),
        ("JudgeTextSkins/judge_text_break_2550.png", 3),
    ])?;
    assert!(images(&mut stage, &player, 1.02).is_empty());
    assert_eq!(stage.labels.len(), 1);
    assert_eq!(stage.labels[0].text, "2600");
    Ok(())
}

#[test]
fn combo_art_keeps_the_accessible_score_and_rebuilds_both_layers_on_seek() -> Result {
    use urg_library::local::{Feedback, GradePosition};

    let player = chart("1b,,2")?;
    let mut stage = stage(&[
        ("JudgeTextSkins/judge_text_break_2600.png", 1),
        ("JudgeTextSkins/judge_text_break_2600_shine.png", 2),
    ])?;
    stage.grade_style.ring_grade = GradePosition::Combo;
    let label = |stage: &mut Stage, at| {
        assert!(images(stage, &player, at).is_empty());
        stage.combo_grade.clone().expect("visible combo grade")
    };
    let first = label(&mut stage, 1.02);
    assert_eq!(first.text, "2600");
    let art = first.art.as_ref().ok_or("combo images")?;
    assert_eq!(art.layers.len(), 2);
    assert!(art.layers.iter().all(|row| row[6] <= -4.0));
    let later = label(&mut stage, 1.12);
    let later = later.art.ok_or("fading highlight")?;
    assert_eq!(later.layers[0], art.layers[0]);
    assert!(later.layers[1][11] < art.layers[1][11]);
    let plain = label(&mut stage, 2.02);
    assert_eq!(plain.text, "PERFECT");
    assert!(plain.art.is_none());
    assert_eq!(label(&mut stage, 1.02), first);
    stage.grade_style.feedback = Feedback {
        grade_size: Some(150),
        grade_opacity: Some(50),
        ..Feedback::default()
    };
    let adjusted = label(&mut stage, 1.02);
    assert_eq!(adjusted.scale, 1.5);
    assert_eq!(adjusted.opacity, first.opacity * 0.5);
    assert_eq!(adjusted.art, first.art);
    Ok(())
}

#[test]
fn feedback_counts_follow_filters_and_never_multiply_one_label_by_its_highlight() -> Result {
    use urg_client::grades::GradeStyle;
    use urg_library::local::{BreakLabel, GradePosition, HoldLabel, PerfectLabel, RingFilter};
    use urg_resources::skin::Component;

    let player = chart("1bh[4:2],,,2,Cb")?;
    let view = player.view();
    let grades = Scope::Component(Component::JudgementText);
    let points = Scope::Part(Part::Break2600);
    let shine = Scope::Variant(Slot {
        part: Part::Break2600,
        variant: Variant::Shine,
    });
    let mut style = GradeStyle::default();
    let counts = view.play_skin_counts(style);
    assert_eq!(counts.uses(Scope::Part(Part::HitEffect)), 3);
    assert_eq!(counts.uses(grades), 3);
    assert_eq!(counts.uses(points), 2);
    assert_eq!(counts.uses(shine), 2);
    let mut mix = Mix::whole("one");
    for scope in [Scope::Variant(Slot::normal(Part::Break2600)), shine] {
        mix.assign(scope, "two", Decision::Replace, &counts)?;
    }
    assert_eq!(mix.conflicts(grades, "three", &counts).affected, 2);
    style.hold_label = HoldLabel::Both;
    style.outer_distance = 0;
    assert_eq!(view.play_skin_counts(style).uses(grades), 1);
    style.ring_grade = GradePosition::Combo;
    assert_eq!(view.play_skin_counts(style).uses(grades), 4);
    style.perfect_label = PerfectLabel::Critical;
    style.break_label = BreakLabel::Grade;
    let counts = view.play_skin_counts(style);
    assert_eq!(counts.uses(points), 0);
    assert_eq!(counts.uses(grades), 4);
    let glow = Scope::Variant(Slot {
        part: Part::JudgementText,
        variant: Variant::CriticalPerfectShine,
    });
    assert_eq!(counts.uses(glow), 2);
    style.break_filter = RingFilter::Off;
    assert_eq!(view.play_skin_counts(style).uses(grades), 1);
    style.hud = false;
    assert_eq!(view.play_skin_counts(style).uses(grades), 0);
    Ok(())
}

#[test]
fn a_plain_score_needs_no_highlight_and_reports_the_base_if_a_pinned_one_is_missing() -> Result {
    let player = chart("1b")?;
    let counts = player.view().play_skin_counts(Default::default());
    let packs = BTreeMap::from([(
        "one".to_owned(),
        pack(&[("JudgeTextSkins/judge_text_break_2600.png", 1)])?,
    )]);
    let shine = Slot {
        part: Part::Break2600,
        variant: Variant::Shine,
    };
    let mut mix = Mix::whole("one");
    let plain = Skin::build(&mix, &packs)?;
    assert!(plain.usage(&counts, 0).iter().all(|use_| use_.slot != shine));
    mix.assign(Scope::Variant(shine), "deleted", Decision::Keep, &counts)?;
    let lost = Skin::build(&mix, &packs)?;
    let usage = lost.usage(&counts, 0);
    let fallback = usage.iter().find(|row| row.slot == shine).ok_or("missing highlight")?;
    assert_eq!(fallback.problem, Some(urg_resources::mix::Problem::Uninstalled));
    assert_eq!(fallback.replacement, Some(Slot::normal(Part::Break2600)));
    assert_eq!(fallback.count, 1);
    Ok(())
}

#[test]
fn disabling_multi_hints_does_not_strip_ex_shared_heads_or_scoring() -> Result {
    let mut drawing = stage(&[
        ("StarSkins/star_double.png", 1),
        ("StarSkins/star_each_double.png", 2),
        ("StarSkins/star_ex_double.png", 3),
        ("HoldSkins/hold_on.png", 4),
        ("HoldSkins/hold_each_on.png", 5),
        ("TapSkins/tap_break.png", 6),
        ("TapSkins/tap_mine.png", 7),
    ])?;
    let player = chart("1x-5[4:1]*-3[4:1]/4h[4:3]/5b/6m")?;
    let ids = |drawing: &mut Stage, at| {
        let mut layers: Vec<_> = images(drawing, &player, at).into_iter().map(|row| row.id).collect();
        layers.sort_unstable();
        layers.dedup();
        layers
    };
    assert_eq!(ids(&mut drawing, 0.96), [2, 3, 6, 7]);
    assert!(ids(&mut drawing, 1.25).contains(&5));
    let first = drawing.draw(&player, 1.25, [640.0, 480.0], Layers::default());
    drawing.grade_style.feedback.multi_hint = Some(false);
    assert_eq!(ids(&mut drawing, 0.96), [1, 3, 6, 7]);
    assert!(ids(&mut drawing, 1.25).contains(&4));
    assert_eq!(drawing.draw(&player, 1.25, [640.0, 480.0], Layers::default()), first);
    let counts = player.view().play_skin_counts(drawing.grade_style);
    for (part, variant) in [(Part::Slide, Variant::Double), (Part::Hold, Variant::Active)] {
        assert_eq!(counts.uses(Scope::Variant(Slot { part, variant })), 1);
    }
    drawing.grade_style.feedback.multi_hint = Some(true);
    assert_eq!(ids(&mut drawing, 0.96), [2, 3, 6, 7]);
    Ok(())
}

#[test]
fn multi_hint_switch_changes_the_converging_corners_in_both_views() -> Result {
    let mut drawing = stage(&[
        ("TouchSkins/touch.png", 1),
        ("TouchSkins/touch_each.png", 2),
        ("TouchSkins/touch_point.png", 3),
        ("TouchSkins/touch_point_each.png", 4),
    ])?;
    let mut player = chart("B1/1")?;
    for field in [super::Ring, super::Lines] {
        player.switch_with(
            field,
            &super::Options {
                touches: urg_converter::TouchLayout::Converge,
                ..super::Options::default()
            },
        )?;
        for (setting, corner, point) in [(Some(false), 1, 3), (None, 2, 4)] {
            drawing.grade_style.feedback.multi_hint = setting;
            let got = images(&mut drawing, &player, 0.92);
            assert_eq!(got.iter().filter(|row| row.id == corner).count(), 4);
            assert_eq!(got.iter().filter(|row| row.id == point).count(), 1);
        }
    }
    Ok(())
}

#[test]
fn half_percent_falling_sizes_scale_sprites_and_impacts_without_moving_the_hold_or_scoring() -> Result {
    let mut view = stage(&[("TapSkins/tap.png", 1), ("HoldSkins/hold.png", 2)])?;
    let mut tap = chart("1")?;
    let mut hold = chart("1h[4:3]")?;
    tap.switch(super::Lines)?;
    hold.switch(super::Lines)?;
    let body = |s: &mut Stage| {
        images(s, &hold, 0.95)
            .into_iter()
            .filter(|i| i.id == 2)
            .max_by(|a, b| a.placement[5].total_cmp(&b.placement[5]))
            .unwrap()
            .placement
    };
    let hit = |s: &mut Stage| {
        let score = s.draw(&tap, 1.02, [1080.0, 720.0], Layers::default());
        let glow = s
            .batch
            .data()
            .as_chunks::<STRIDE>()
            .0
            .iter()
            .find(|v| v[7] < 0.0 && v[4] == v[5])
            .unwrap();
        (score, glow[4])
    };
    let initial = images(&mut view, &tap, 0.95)[0].placement;
    let middle = body(&mut view);
    let (score, radius) = hit(&mut view);
    assert_eq!(score.unwrap().combo, 1);
    for raw in [160, 201, 240, 200] {
        let factor = f32::from(raw) / 200.0;
        view.grade_style.feedback.line_size = Some(raw);
        let current = images(&mut view, &tap, 0.95)[0].placement;
        assert_eq!(current[..4], initial[..4]);
        for axis in [4, 5] {
            assert!((current[axis] - initial[axis] * factor).abs() < 1e-4);
        }
        let held = body(&mut view);
        assert_eq!(held[..4], middle[..4]);
        assert_eq!(held[5], middle[5]);
        assert!((held[4] - middle[4] * factor).abs() < 1e-4);
        let (after, resized) = hit(&mut view);
        assert_eq!(score, after);
        assert!((resized - radius * factor).abs() < 1e-4);
    }
    Ok(())
}

#[test]
fn falling_fades_use_the_same_song_time_for_skin_heads_and_bodies_at_every_scroll_speed() -> Result {
    use urg_library::local::LineFade;

    let mut stage = stage(&[("TapSkins/tap.png", 1), ("HoldSkins/hold.png", 2)])?;
    let alpha = |stage: &mut Stage, player: &Player, at, fade| {
        stage.grade_style.line_fade = fade;
        stage.draw(player, at, [1080.0, 720.0], Layers::default());
        stage
            .batch
            .data()
            .as_chunks::<STRIDE>()
            .0
            .iter()
            .filter(|row| row[6] <= -4.0)
            .map(|row| row[11])
            .collect::<Vec<_>>()
    };
    for notes in ["1", "1h[4:3]"] {
        let mut player = chart(notes)?;
        player.switch(super::Lines)?;
        for speed in [0.5, 1.0, 1.5] {
            player.set_scroll_rate(speed)?;
            for (until, visibility) in [(0.44, 0.0), (0.33, 0.5), (0.22, 1.0), (0.05, 1.0), (0.33, 0.5)] {
                let at = 1.0 - until;
                let all = alpha(&mut stage, &player, at, LineFade::Off);
                assert!(!all.is_empty(), "{notes} {at} {speed}");
                for (fade, factor) in [(LineFade::FadeIn, visibility), (LineFade::FadeOut, 1.0 - visibility)] {
                    let faded = alpha(&mut stage, &player, at, fade);
                    if factor == 0.0 {
                        assert!(faded.iter().all(|&a| a < 0.00001));
                    } else {
                        assert_eq!(faded.len(), all.len());
                        assert!(faded.iter().zip(&all).all(|(a, b)| (a - b * factor).abs() < 0.00001));
                    }
                }
            }
        }
        if notes.contains('h') {
            let held = alpha(&mut stage, &player, 1.2, LineFade::FadeIn);
            assert!(!held.is_empty());
            assert_eq!(held, alpha(&mut stage, &player, 1.2, LineFade::Off));
            assert!(alpha(&mut stage, &player, 1.2, LineFade::FadeOut).is_empty());
        }
        player.switch(super::Ring)?;
        assert_eq!(
            alpha(&mut stage, &player, 0.93, LineFade::Off),
            alpha(&mut stage, &player, 0.93, LineFade::FadeOut)
        );
    }
    Ok(())
}

#[test]
fn falling_mirror_moves_the_playfield_and_hits_but_keeps_grades_upright() -> Result {
    use urg_library::local::{GradePosition, Mirror};
    let mut stage = stage(&[("TapSkins/tap.png", 1), ("TouchSkins/touch.png", 2)])?;
    stage.grade_style.line_grade = GradePosition::Hit;
    let size = [1080.0, 720.0];
    stage.grade_style.feedback.multi_hint = Some(false);
    let mut player = chart("3/B2")?;
    player.switch_with(
        super::Lines,
        &super::Options {
            touches: urg_converter::TouchLayout::Converge,
            ..super::Options::default()
        },
    )?;
    let plain = images(&mut stage, &player, 0.92);
    assert!(
        plain.iter().any(|image| image.id == 1 && image.placement[0] != 540.0),
        "{plain:?}"
    );
    assert!(plain.iter().any(|image| image.id == 2));
    // Measure after the grade's brief opening movement.
    let settled = 1.12;
    stage.draw(&player, settled, size, Layers::default());
    let grades = stage.labels[stage.line_labels..].to_vec();
    assert!(!grades.is_empty());
    for mirror in [Mirror::Horizontal, Mirror::Vertical, Mirror::Both, Mirror::Off] {
        stage.grade_style.line_mirror = mirror;
        let [x, y] = mirror.axes();
        let shown = images(&mut stage, &player, 0.92);
        assert_eq!(shown.len(), plain.len());
        for (before, after) in plain.iter().zip(&shown) {
            assert_eq!((before.id, before.tint), (after.id, after.tint));
            let [u, v, cos, sin, w, h] = before.placement;
            assert_eq!(
                after.placement,
                [
                    if x { 1080.0 - u } else { u },
                    if y { 720.0 - v } else { v },
                    if x { -cos } else { cos },
                    if y { -sin } else { sin },
                    w,
                    h,
                ]
            );
        }
        stage.draw(&player, settled, size, Layers::default());
        let shown = &stage.labels[stage.line_labels..];
        assert_eq!(shown.len(), grades.len());
        for (before, after) in grades.iter().zip(shown) {
            assert_eq!(
                (&before.text, before.angle, before.scale),
                (&after.text, after.angle, after.scale)
            );
            let target = before.center.mirrored(size, mirror.axes());
            assert!((after.center.0 - target.0).abs() < 0.001);
            let gap = if y { 2.0 * size[1] * 0.055 } else { 0.0 };
            assert!((after.center.1 - target.1 + gap).abs() < 0.001);
        }
    }
    player.switch(super::Ring)?;
    let normal = images(&mut stage, &player, 0.92);
    stage.grade_style.line_mirror = Mirror::Both;
    assert_eq!(normal, images(&mut stage, &player, 0.92));
    Ok(())
}

#[test]
fn slide_guide_and_track_switches_keep_the_head_and_fan_judgments_independent() -> Result {
    let mut stage = stage(&[
        ("StarSkins/star.png", 1),
        ("SlideSkins/slide.png", 2),
        ("WifiSkins/wifi_5.png", 3),
    ])?;
    for notes in ["1-5[4:2]", "1w5[4:2]"] {
        let player = chart(notes)?;
        let target = player.view().demo().at(2.6);
        for track in [true, false] {
            for guide in [true, false] {
                stage.grade_style.feedback.slide_track = Some(track);
                stage.grade_style.feedback.slide_guide = Some(guide);
                let starting = images(&mut stage, &player, 0.97);
                assert!(
                    starting.iter().any(|art| art.id == 1),
                    "the playable head is still drawn"
                );
                let travel = images(&mut stage, &player, 1.78);
                assert_eq!(travel.iter().any(|art| art.id == 1), guide);
                assert_eq!(travel.iter().any(|art| art.id == 2), track);
                assert_eq!(travel.iter().any(|art| art.id == 3), track && notes.contains('w'));
                let counts = player.view().play_skin_counts(stage.grade_style);
                assert_eq!(counts.uses(Scope::Part(Part::SlidePath)), usize::from(track));
                for band in Part::FAN_BANDS {
                    assert_eq!(
                        counts.uses(Scope::Part(band)),
                        usize::from(track && notes.contains('w'))
                    );
                }
                assert_eq!(counts.uses(Scope::Part(Part::Slide)), 1);
                assert_eq!(
                    stage.draw(&player, 2.6, [900.0, 600.0], Layers::default()),
                    Some(target)
                );
            }
        }
    }
    Ok(())
}

#[test]
fn ring_sizes_respect_hold_endpoints_touch_stacks_and_ex_masks() -> Result {
    let mut view = stage(&[
        ("TapSkins/tap.png", 1),
        ("TapSkins/tap_ex.png", 2),
        ("HoldSkins/hold.png", 3),
        ("TouchSkins/touch_border_2.png", 4),
        ("TouchSkins/touch_point.png", 5),
    ])?;
    let tap = chart("1x")?;
    let hold = chart("1h[4:3]")?;
    let mut touch = chart("C,C")?;
    touch.set_ring_speeds([7.5, 1.0])?;
    let held = |s: &mut Stage| {
        images(s, &hold, 0.95)
            .into_iter()
            .max_by(|a, b| a.placement[5].total_cmp(&b.placement[5]))
            .unwrap()
            .placement
    };
    let heads = images(&mut view, &tap, 0.95);
    let body = held(&mut view);
    let borders = images(&mut view, &touch, 0.95);
    for id in [1, 2, 4, 5] {
        assert!(heads.iter().chain(&borders).any(|image| image.id == id));
    }
    assert_eq!(heads[0].placement, heads[1].placement);
    view.grade_style.feedback.tap_size = Some(125);
    view.grade_style.feedback.hold_size = Some(50);
    view.grade_style.feedback.touch_size = Some(200);
    for (player, original, factor) in [(&tap, &heads, 1.25), (&touch, &borders, 2.0)] {
        let now = images(&mut view, player, 0.95);
        assert_eq!(now.len(), original.len());
        for (image, before) in now.iter().zip(original) {
            assert_eq!(image.id, before.id);
            assert_eq!(image.placement[..4], before.placement[..4]);
            for axis in [4, 5] {
                assert!((image.placement[axis] - before.placement[axis] * factor).abs() < 1e-4);
            }
        }
    }
    let resized = held(&mut view);
    assert_eq!(body[..4], resized[..4]);
    assert_eq!(body[5], resized[5]);
    assert!((body[4] * 0.5 - resized[4]).abs() < 1e-4);
    view.grade_style.feedback.tap_size = Some(0);
    view.grade_style.feedback.hold_size = Some(0);
    view.grade_style.feedback.touch_size = Some(0);
    for (player, part) in [(&tap, Part::Tap), (&hold, Part::Hold), (&touch, Part::Touch)] {
        assert!(images(&mut view, player, 0.95).is_empty());
        assert!(player.view().skin_uses(Scope::Part(part)) > 0);
        let visible = player.view().play_skin_counts(view.grade_style);
        assert_eq!(visible.uses(Scope::Part(part)), 0);
        assert!(visible.uses(Scope::Part(Part::HitEffect)) > 0);
        let score = view.draw(player, 2.7, [1080.0, 720.0], Layers::default());
        assert_eq!(score, Some(player.view().demo().at(2.7)));
    }
    Ok(())
}

#[test]
fn resizing_arrows_preserves_spacing_guide_stars_and_curved_or_fan_paths() -> Result {
    let mut view = stage(&[
        ("StarSkins/star.png", 1),
        ("SlideSkins/slide.png", 2),
        ("WifiSkins/wifi_5.png", 3),
    ])?;
    for notes in ["1-5[4:2]", "1p5[4:2]", "1w5[4:2]"] {
        let player = chart(notes)?;
        view.grade_style.feedback = Default::default();
        let baseline = images(&mut view, &player, 1.78);
        assert!(baseline.iter().any(|art| art.id == 1));
        assert!(baseline.iter().any(|art| art.id == 2));
        assert_eq!(baseline.iter().any(|art| art.id == 3), notes.contains('w'));
        view.grade_style.feedback.slide_size = Some(63);
        view.grade_style.feedback.tap_size = Some(0);
        assert!(images(&mut view, &player, 0.97).iter().all(|art| art.id != 1));
        let actual = images(&mut view, &player, 1.78);
        assert_eq!(actual.len(), baseline.len());
        for (art, old) in actual.iter().zip(&baseline) {
            assert_eq!(art.id, old.id);
            assert_eq!(art.placement[..4], old.placement[..4]);
            let factor = if old.id == 1 { 1.0 } else { 0.63 };
            for axis in [4, 5] {
                assert!((art.placement[axis] - old.placement[axis] * factor).abs() < 1e-4);
            }
        }
        view.grade_style.feedback.slide_size = Some(0);
        let stars: Vec<_> = baseline.into_iter().filter(|art| art.id == 1).collect();
        assert_eq!(images(&mut view, &player, 1.78), stars);
        let counts = player.view().play_skin_counts(view.grade_style);
        assert_eq!(counts.uses(Scope::Part(Part::SlidePath)), 0);
    }
    Ok(())
}

#[test]
fn chained_arrow_modes_change_only_the_layout_at_authored_connections() -> Result {
    use urg_library::local::SlideSpacing::{ArcFill, Classic, Continuous};

    let mut stage = stage(&[("SlideSkins/slide.png", 1), ("StarSkins/star.png", 2)])?;
    let mut render = |player: &Player, spacing, at| {
        stage.grade_style.slide_spacing = spacing;
        let frame = images(&mut stage, player, at);
        frame.into_iter().partition::<Vec<_>, _>(|art| art.id == 1)
    };
    let first = chart("1^2[4:1]")?;
    let second = chart("2^3[4:1]")?;
    let chain = chart("1^2^3[4:2]")?;
    let a = render(&first, Classic, 0.97).0;
    let b = render(&second, Classic, 0.97).0;
    assert!(!a.is_empty() && !b.is_empty());
    assert_eq!(a, render(&first, Continuous, 0.97).0);
    assert_eq!(a, render(&first, ArcFill, 0.97).0);
    let (plain, head) = render(&chain, Classic, 0.97);
    assert_eq!(plain, [a.as_slice(), b.as_slice()].concat());
    let (filled, same) = render(&chain, ArcFill, 0.97);
    assert_eq!(head, same);
    assert_eq!(filled.len(), plain.len() + 1);
    assert_eq!(filled[..a.len()], a);
    assert_eq!(filled[a.len() + 1..], b);
    assert_ne!(plain, render(&chain, Continuous, 0.97).0);
    for at in [1.75, 2.1, 1.99] {
        let (base, stars) = render(&chain, Classic, at);
        let (joined, guide) = render(&chain, ArcFill, at);
        assert_eq!(joined.len(), base.len() + usize::from(at < 2.0));
        assert!(!stars.is_empty());
        assert_eq!(stars, guide);
        assert_eq!(stars, render(&chain, Continuous, at).1);
    }
    let straight = chart("1^2-5[4:2]")?;
    assert_eq!(render(&straight, Classic, 0.97), render(&straight, ArcFill, 0.97));
    Ok(())
}

#[test]
fn falling_size_scales_converging_art_without_displacing_the_hold_or_its_travel() -> Result {
    let mut player = chart("Ch[4:2]")?;
    player.switch_with(
        super::Lines,
        &super::Options {
            touches: urg_converter::TouchLayout::Converge,
            ..Default::default()
        },
    )?;
    let mut stage = stage(&[
        ("TouchSkins/touch_point.png", 1),
        ("TouchHoldSkins/touchhold_0.png", 2),
        ("TouchHoldSkins/touchhold_1.png", 3),
        ("TouchHoldSkins/touchhold_2.png", 4),
        ("TouchHoldSkins/touchhold_3.png", 5),
    ])?;
    let layers = |stage: &mut Stage, at| {
        let mut parts = images(stage, &player, at);
        parts.sort_by_key(|part| part.id);
        assert_eq!(parts.len(), 5);
        parts
    };
    let held = layers(&mut stage, 1.3);
    let before = layers(&mut stage, 0.95);
    for raw in [160, 201, 240] {
        stage.grade_style.feedback.line_size = Some(raw);
        let factor = f32::from(raw) / 200.0;
        let after = layers(&mut stage, 1.3);
        let moving = layers(&mut stage, 0.95);
        let arrival = layers(&mut stage, 1.0 - 1e-8);
        for index in 0..5 {
            let old = held[index].placement;
            let new = after[index].placement;
            for axis in [0, 1] {
                let center = held[0].placement[axis];
                assert!((new[axis + 4] - old[axis + 4] * factor).abs() < 1e-4);
                assert!((new[axis] - center - (old[axis] - center) * factor).abs() < 1e-4);
                assert!((arrival[index].placement[axis] - new[axis]).abs() < 1e-3);
                let travel = before[index].placement[axis] - old[axis];
                assert!((moving[index].placement[axis] - new[axis] - travel).abs() < 1e-4);
            }
        }
    }
    Ok(())
}
