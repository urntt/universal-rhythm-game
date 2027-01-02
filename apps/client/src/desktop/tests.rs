//! Unit tests for the actual window state and hit targets, without an audio or graphics device.

use super::*;
use crate::model::{Action, Model, Page, Setting};
use crate::ui::Ui;
use anyhow::{Context, Result};
use urg_urc::PlayfieldKind;

fn model() -> Result<Model> {
    Model::new(&Options::try_parse_from([
        "urg-player",
        "--demo",
        "adx",
        "--at",
        "68.25",
        "--language",
        "en",
    ])?)
}

#[test]
fn quick_panels_keep_playing_but_settings_pause_the_loop_until_explicit_play() -> Result<()> {
    use crate::model::Popup;

    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--demo", "adx"])?)?;
    let now = model.clock();
    let player = &mut model.song.as_mut().context("demo")?.player;
    assert_eq!(player.transport().position(now).position, 0.0);
    player.seek(now, 42.0)?;
    player.set_loop(now, Some((40.0, 48.0)))?;
    player.play(now);
    for popup in [Popup::View, Popup::Mixer] {
        model.apply(Action::Popup(popup), false, None)?;
        assert!(model.is_playing());
    }
    model.apply(Action::Page(Page::Settings), false, None)?;
    assert!(!model.is_playing());
    assert!(model.popup.is_none());
    let position = |m: &Model| {
        m.song
            .as_ref()
            .map(|song| song.player.transport().position(m.clock()).position)
    };
    let paused = position(&model).context("paused")?;
    assert!((42.0..48.0).contains(&paused));
    for page in [Page::Player, Page::Library, Page::Settings, Page::Player] {
        model.apply(Action::Page(page), false, None)?;
        assert!(!model.is_playing());
        assert_eq!(position(&model), Some(paused));
    }
    assert!(
        model
            .song
            .as_ref()
            .context("demo")?
            .player
            .transport()
            .loop_range()
            .is_some()
    );
    Ok(())
}

#[test]
fn frame_monitor_preserves_fullscreen_and_mapping_labels_and_resets_on_pause() -> Result<()> {
    use std::time::Duration;

    let mut model = model()?;
    let mut ui = Ui::default();
    model.settings.monitor = true;
    model.backend = "Vulkan · IntegratedGpu".into();
    for i in 0..=100 {
        let start = model.origin + Duration::from_millis(10 * i);
        model.submitted(
            start,
            start + Duration::from_millis(3),
            Some(Duration::from_micros(1250)),
        );
    }
    assert!(model.sample_draw);
    model.gpu_ms = Some(0.375);
    model.stage_draw = Some(crate::draw::StageDraw {
        notes: 12,
        calls: 1,
        vertices: 356,
    });
    model.memory_reading = Some(crate::model::FrameMemory {
        resident: Some(1_573_888),
        graphics: crate::gpu::GraphicsMemory::Allocated(65_536),
    });
    model.audio_reading = Some(crate::model::FrameAudio {
        rate: 192_000,
        callback: Some(682),
        queued_ms: Some(18.666),
        latency: Some(Duration::from_micros(104_700)),
        underruns: urg_client::audio::UnderrunCounts { mixer: 2, backend: 1 },
        lead_ms: Some(-4.76),
        delivered_seconds: Some(4.0),
    });
    for field in [Field::Ring, Field::Lines] {
        model.apply(Action::Switch(field), false, None)?;
        model.wait_for_layout();
        for (lang, avg, mapping, geometry) in [
            (
                Language::English,
                "Avg",
                "Approximate",
                "Notes 12   Draws 1   Vertices 356",
            ),
            (Language::Chinese, "平均", "近似映射", "音符 12   绘制 1   顶点 356"),
        ] {
            model.settings.language = lang;
            for size in [
                [320.0, 280.0],
                [390.0, 844.0],
                [720.0, 480.0],
                [720.0, 513.0],
                [935.0, 558.0],
                [936.0, 557.0],
                [936.0, 558.0],
                [936.0, 595.0],
                [936.0, 596.0],
                [936.0, 633.0],
                [936.0, 634.0],
                [1280.0, 720.0],
            ] {
                ui.render(&mut model, size)?;
                let words = &ui.scene.words;
                let details = size[0] >= 936.0 && size[1] >= 558.0;
                // The wide player has a 68 px header and a 126 px control bar.
                let line = 68.0 + (size[1] - 194.0) * 5.0 / 6.0;
                let fps = words.iter().find(|w| w.value.contains("100.0 FPS")).context("FPS")?;
                let full = ui
                    .hits
                    .iter()
                    .find(|h| h.action == Action::Fullscreen)
                    .context("fullscreen")?;
                assert!(fps.bounds.right() <= full.area.x);
                if size == [320.0, 280.0] {
                    assert!(crate::font::bundled_width(fps) <= fps.bounds.w);
                }
                assert_eq!(words.iter().any(|w| w.value == mapping), field == Field::Lines);
                assert_eq!(words.iter().any(|w| w.value == geometry), size[0] >= 1280.0);
                for reading in [
                    model.t("界面线程 CPU", "UI thread CPU"),
                    model.t("GPU 绘制", "GPU pass"),
                    "1.25 ms",
                    "0.38 ms",
                ] {
                    let word = words.iter().find(|w| w.value == reading);
                    assert_eq!(word.is_some(), details && size[1] >= 634.0, "{size:?} {reading}");
                    if let Some(word) = word {
                        assert!(crate::font::bundled_width(word) <= word.bounds.w);
                        assert!(word.bounds.h >= word.size);
                        if field == Field::Lines {
                            assert!(word.bounds.bottom() + 10.0 <= line, "{size:?} {reading} meets the line");
                        }
                    }
                }
                for reading in [
                    "1.50 MiB",
                    "64.0 KiB",
                    model.t("驻留内存", "Resident memory"),
                    model.t("图形分配", "Graphics memory"),
                ] {
                    let word = words.iter().find(|w| w.value == reading);
                    assert_eq!(word.is_some(), details && size[1] >= 596.0, "{size:?} {reading}");
                    if let Some(word) = word {
                        assert!(crate::font::bundled_width(word) <= word.bounds.w);
                        assert!(word.bounds.bottom() < fps.bounds.y);
                        if field == Field::Lines {
                            assert!(word.bounds.bottom() + 10.0 <= line, "{size:?} {reading} meets the line");
                        }
                    }
                }
                for reading in ["192000 Hz   ≈104.7 ms", "18.7 ms", "-4.8 ms"] {
                    let word = words.iter().find(|w| w.value == reading);
                    assert_eq!(word.is_some(), details);
                    if let Some(word) = word {
                        let width = crate::font::bundled_width(word);
                        assert!(width <= word.bounds.w, "{reading}: {width} > {}", word.bounds.w);
                    }
                }
                if details {
                    let period = model.t("682 帧", "682 frames");
                    assert!(words.iter().any(|w| w.value == period));
                    for (label, number) in [
                        (model.t("混音欠载", "Mix underruns"), "2"),
                        (model.t("设备欠载", "Device underruns"), "1"),
                    ] {
                        let key = words.iter().find(|w| w.value == label).context("underrun source")?;
                        assert!(crate::font::bundled_width(key) <= key.bounds.w, "{label}");
                        assert!(words.iter().any(|w| w.value == number && w.bounds.y == key.bounds.y));
                    }
                    let audio = words.iter().find(|w| w.value == "-4.8 ms").context("audio")?;
                    assert!(audio.bounds.bottom() < fps.bounds.y);
                    assert!(audio.bounds.right() < size[0] / 2.0);
                    if field == Field::Lines {
                        assert!(audio.bounds.bottom() + 10.0 <= line, "{size:?} audio meets the line");
                    }
                }
                for word in words.iter().filter(|w| w.value != fps.value) {
                    let overlap = word.bounds.intersection(fps.bounds);
                    assert_eq!(overlap.w * overlap.h, 0.0, "{size:?} overlaps {}", word.value);
                }
                if size[0] >= 720.0 {
                    assert!(fps.value.contains(&format!("{avg} 100.0   1% Low 100.0")));
                    assert!(
                        words
                            .iter()
                            .any(|w| w.value.contains("3.0 ms") && w.value.ends_with(" 0/100"))
                    );
                }
            }
        }
    }
    model.audio_reading = None;
    model.gpu_ms = Some(0.0015);
    ui.render(&mut model, [936.0, 558.0])?;
    assert!(ui.scene.words.iter().any(|word| word.value == "<0.01 ms"));
    model.gpu_ms = None;
    model.memory_reading = Some(crate::model::FrameMemory {
        resident: None,
        graphics: crate::gpu::GraphicsMemory::Draw(256),
    });
    ui.render(&mut model, [936.0, 558.0])?;
    let words = &ui.scene.words;
    for text in ["—", "256 B", model.t("绘制资源", "Draw resources")] {
        assert!(words.iter().any(|w| w.value == text), "{text}");
    }
    let gpu = words.iter().find(|w| w.value == "GPU 绘制").context("GPU label")?;
    assert!(words.iter().any(|w| w.value == "—" && w.bounds.y == gpu.bounds.y));

    model.pause();
    assert!(model.monitor.is_none());
    assert!(model.memory_reading.is_none());
    assert!(model.gpu_ms.is_none());
    assert!(model.stage_draw.is_none() && !model.sample_draw && model.audio_reading.is_none());
    let later = model.origin + Duration::from_secs(60);
    model.submitted(later, later, None);
    assert!(model.monitor.is_none());
    ui.render(&mut model, [1280.0, 720.0])?;
    assert!(ui.scene.words.iter().any(|w| w.value.contains("暂停")));
    model.settings.monitor = false;
    ui.render(&mut model, [1280.0, 720.0])?;
    assert!(!ui.scene.words.iter().any(|w| w.value.contains("Vulkan")));
    Ok(())
}

#[test]
fn every_visible_target_is_inside_the_window_and_unambiguous() -> Result<()> {
    let mut model = model()?;
    let mut ui = Ui::default();
    for (width, height) in [
        (320, 280),
        (320, 480),
        (390, 844),
        (430, 460),
        (480, 320),
        (619, 360),
        (620, 459),
        (720, 510),
        (760, 390),
        (810, 800),
        (844, 390),
        (873, 690),
        (874, 620),
        (900, 520),
        (1280, 800),
        (1920, 1080),
    ] {
        let size = [width as f32, height as f32];
        for page in [
            Page::Player,
            Page::Settings,
            Page::Library,
            Page::Convert,
            Page::Backups,
            Page::Calibration,
            Page::Outputs,
            Page::Diagnostics,
        ] {
            model.page = page;
            ui.render(&mut model, size)?;
            for (i, hit) in ui.hits.iter().enumerate() {
                let r = hit.area;
                assert!(
                    r.x >= 0.0 && r.y >= 0.0 && r.right() <= size[0] && r.bottom() <= size[1],
                    "{size:?} {page:?} {hit:?}"
                );
                assert_eq!(ui.hit([r.cx(), r.cy()]).map(|h| h.action), Some(hit.action));
                for previous in &ui.hits[..i] {
                    let q = previous.area;
                    assert!(
                        r.x >= q.right() || q.x >= r.right() || r.y >= q.bottom() || q.y >= r.bottom(),
                        "{size:?} {page:?} {hit:?} intersects {previous:?}"
                    );
                }
            }
            if page == Page::Player {
                for action in [
                    Action::Toggle,
                    Action::Seek,
                    Action::Step(-1),
                    Action::Step(1),
                    Action::Fullscreen,
                ] {
                    assert!(ui.hits.iter().any(|h| h.action == action));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn the_frame_summary_preserves_the_ring_diameter_in_a_short_window() -> Result<()> {
    let mut model = model()?;
    let mut ui = Ui::default();
    for size in [[720.0, 480.0], [720.0, 513.0], [874.0, 460.0]] {
        model.settings.monitor = false;
        ui.render(&mut model, size)?;
        let game = ui.scene.stage_area().context("stage")?;
        let diameter = game.w.min(game.h);
        model.settings.monitor = true;
        ui.render(&mut model, size)?;
        let game = ui.scene.stage_area().context("stage")?;
        assert!(game.w.min(game.h) >= diameter, "{size:?} {diameter} {game:?}");
        let stats = ui
            .scene
            .words
            .iter()
            .find(|w| w.value.contains("Paused"))
            .context("monitor")?;
        assert!(stats.bounds.right() < game.x);
    }
    Ok(())
}

#[test]
fn progress_uses_the_score_group_even_when_the_score_itself_is_hidden() -> Result<()> {
    let mut ui = Ui::default();
    let mut model = model()?;
    for size in [[320.0, 589.0], [1280.0, 720.0]] {
        for (score, progress) in [(true, false), (true, true), (false, true), (false, false)] {
            model.settings.ring_feedback.score_color = Some(true);
            model.settings.ring_feedback.show_score = Some(score);
            model.settings.ring_feedback.show_progress = Some(progress);
            ui.render(&mut model, size)?;
            let shown = |label: &str| ui.scene.words.iter().any(|w| w.value == label);
            assert_eq!(shown("38.5466%"), score);
            assert_eq!(shown("MAX 101.0000%"), progress && score, "{size:?}");
            assert_eq!(shown("101.0000%"), progress && !score);
            for word in &ui.scene.words {
                match word.value.as_str() {
                    "101.0000%" | "MAX 101.0000%" => assert_eq!(word.color, 0xffdd84),
                    "38.5466%" => assert_eq!(word.color, 0xe2dcff),
                    _ => {}
                }
            }
        }
    }
    let mut lines = Model::new(&Options::try_parse_from([
        "urg-player",
        "--demo",
        "pez",
        "--language",
        "en",
    ])?)?;
    lines.settings.line_feedback.show_progress = Some(true);
    for size in [[320.0, 589.0], [1280.0, 720.0]] {
        ui.render(&mut lines, size)?;
        assert!(ui.scene.words.iter().any(|w| w.value == "ACC 100.00%"), "{size:?}");
    }
    Ok(())
}

#[test]
fn compact_and_full_difficulty_badges_use_independent_playfield_colors() -> Result<()> {
    let mut ui = Ui::default();
    let mut model = model()?;
    model.settings.ring_feedback.difficulty_color = Some(false);
    let label = model.song.as_ref().context("song")?.level();
    for field in [Field::Ring, Field::Lines] {
        model.apply(Action::Switch(field), false, None)?;
        model.wait_for_layout();
        for size in [[320.0, 589.0], [1280.0, 720.0]] {
            ui.render(&mut model, size)?;
            let badge = ui
                .scene
                .words
                .iter()
                .find(|word| word.value == label)
                .context("difficulty")?;
            assert_eq!(badge.color, if field == Field::Ring { 0xffffff } else { 0xffc0e5 });
        }
    }
    Ok(())
}

#[test]
fn ring_readings_follow_seeks_and_keep_a_zero_dx_loss_before_the_first_hit() -> Result<()> {
    use urg_library::local::RingMeter;

    let mut ui = Ui::default();
    let mut model = model()?;
    model.settings.ring_primary = RingMeter::SssBorder;
    model.settings.ring_secondary = RingMeter::Classic;
    model.settings.ring_center = RingMeter::DxLoss;
    model.settings.ring_feedback.show_progress = Some(true);
    for size in [[320.0, 589.0], [1280.0, 720.0]] {
        for at in [68.25, 0.0, 68.25] {
            let now = model.clock();
            model.song.as_mut().context("song")?.player.seek(now, at)?;
            ui.render(&mut model, size)?;
            let shown = |label: &str| {
                ui.scene.words.iter().any(|word| word.value == label)
                    || ui.scene.floor.iter().any(|(word, _, _)| word.text == label)
            };
            assert!(shown("1.0000%") && shown("DX LOSS") && shown("0"), "{size:?} at {at}");
            assert_eq!(shown("CLASSIC 0.00%"), at == 0.0, "{size:?} at {at}");
        }
    }
    Ok(())
}

#[test]
fn hidden_readouts_keep_the_grade_in_its_own_slot_on_compact_and_full_players() -> Result<()> {
    use urg_library::local::{Adjustment, GradePosition};
    let mut model = model()?;
    model.settings.ring_grade = GradePosition::Combo;
    let mut ui = Ui::default();
    for size in [[320.0, 589.0], [1280.0, 720.0]] {
        for (score, count) in [(true, true), (true, false), (false, false), (false, true)] {
            model
                .settings
                .ring_feedback
                .set(Adjustment::ShowScore, Some(if score { 100 } else { 0 }));
            model.settings.ring_feedback.show_combo = Some(count);
            ui.render(&mut model, size)?;
            let visible = |label: &str| {
                ui.scene.words.iter().any(|word| word.value == label)
                    || ui.scene.floor.iter().any(|(word, _, _)| word.text == label)
            };
            assert_eq!(visible("38.5466%"), score, "{size:?}");
            assert_eq!(visible("COMBO") || visible("C O M B O"), count, "{size:?}");
            let grade = ui.scene.stage.combo_grade.as_ref().context("combo grade")?;
            assert!(visible(&grade.text), "{size:?} {}", grade.text);
        }
    }
    Ok(())
}

#[test]
fn small_previews_keep_the_stage_clear_and_all_layout_buttons_reachable() -> Result<()> {
    let mut model = model()?;
    // Exercise the longest optional grade in the compact combo slot.
    model.settings.ring_grade = urg_library::local::GradePosition::Combo;
    model.settings.line_grade = urg_library::local::GradePosition::Combo;
    model.settings.perfect_label = urg_library::local::PerfectLabel::Critical;
    model.settings.break_label = urg_library::local::BreakLabel::Grade;
    let mut ui = Ui::default();
    for field in [Field::Ring, Field::Lines] {
        model.apply(Action::Switch(field), false, None)?;
        model.wait_for_layout();
        for language in [Language::English, Language::Chinese] {
            model.settings.language = language;
            for size in [
                [320.0, 280.0],
                [320.0, 340.0],
                [320.0, 370.0],
                [320.0, 371.0],
                [320.0, 480.0],
                [320.0, 589.0],
                [320.0, 700.0],
                [390.0, 844.0],
                [420.0, 420.0],
                [440.0, 312.0],
                [440.0, 580.0],
                [480.0, 308.0],
                [512.0, 400.0],
                [560.0, 450.0],
                [571.0, 280.0],
                [572.0, 280.0],
                [640.0, 320.0],
                [719.0, 514.0],
                [720.0, 280.0],
                [720.0, 480.0],
                [1280.0, 320.0],
            ] {
                ui.render(&mut model, size)?;
                let game = ui.scene.stage_area().context("stage")?;
                assert!(game.w >= 120.0 && game.h >= 120.0, "{size:?} {game:?}");
                for word in &ui.scene.words {
                    let overlap = game.intersection(word.bounds);
                    assert_eq!(overlap.w * overlap.h, 0.0, "{size:?} overlaps {}", word.value);
                }
                for action in [
                    Action::Difficulty,
                    Action::Switch(Field::Ring),
                    Action::Switch(Field::Lines),
                    Action::Fullscreen,
                ] {
                    let area = ui
                        .hits
                        .iter()
                        .find(|h| h.action == action)
                        .context("preview control")?
                        .area;
                    let overlap = game.intersection(area.inset(-2.0, -2.0));
                    assert_eq!(overlap.w * overlap.h, 0.0, "{size:?} meets {action:?}");
                    assert_eq!(ui.hit([area.cx(), area.cy()]).map(|h| h.action), Some(action));
                    ui.focus = None;
                    assert!((0..ui.hits.len()).any(|_| {
                        ui.tab(false);
                        ui.focus == Some(action)
                    }));
                }
                // The number of scoring objects in a mapped layout depends on its slide policy.
                let expected = if field == Field::Ring {
                    "38.5466%".to_owned()
                } else {
                    let player = &model.song.as_ref().context("song")?.player;
                    let score = player.view().demo().at(68.25).score;
                    let urg_gameplay::demo::Value::Points(points) = score else {
                        anyhow::bail!("expected falling score");
                    };
                    format!("{points:07}")
                };
                assert!(
                    ui.scene.words.iter().any(|w| w.value == expected),
                    "{size:?} {expected}"
                );
                assert!(ui.scene.words.iter().any(|w| w.value == "AUTO"));
                assert!(ui.scene.words.iter().any(|w| w.value == "COMBO"));
                if size == [320.0, 589.0] {
                    let grade = if field == Field::Ring {
                        "CRITICAL PERFECT"
                    } else {
                        "PERFECT"
                    };
                    let word = ui.scene.words.iter().find(|w| w.value == grade).context("grade")?;
                    assert!(crate::font::bundled_width(word) <= word.bounds.w);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn compact_score_and_status_fit_at_full_combo() -> Result<()> {
    let mut model = model()?;
    let mut ui = Ui::default();
    model.apply(Action::End, false, None)?;
    for field in [Field::Ring, Field::Lines] {
        model.apply(Action::Switch(field), false, None)?;
        model.wait_for_layout();
        for lang in [Language::English, Language::Chinese] {
            model.settings.language = lang;
            let labels = match field {
                Field::Ring => [model.t("达成率", "ACHIEVEMENT"), "101.0000%", "102 BPM"],
                Field::Lines => [model.t("分数", "SCORE"), "1000000", model.t("近似映射", "Approximate")],
            };
            for size in [[320.0, 280.0], [320.0, 480.0]] {
                ui.render(&mut model, size)?;
                for text in labels.into_iter().chain(["AUTO", "COMBO"]) {
                    let word = ui.scene.words.iter().find(|w| w.value == text).context(text)?;
                    assert!(crate::font::bundled_width(word) <= word.bounds.w, "{size:?} {text}");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn keyboard_focus_has_two_contrasting_edges_even_on_a_filled_button() -> Result<()> {
    use urg_renderer::batch::STRIDE;

    fn luminance(shape: &[f32]) -> f32 {
        let [r, g, b] = [shape[8], shape[9], shape[10]].map(|c| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    let mut model = model()?;
    let mut ui = Ui::default();
    for light in [false, true] {
        model.settings.light = light;
        for size in [[320.0, 280.0], [1280.0, 800.0]] {
            ui.focus = None;
            ui.render(&mut model, size)?;
            let plain = ui.scene.shapes.instances();
            for action in [Action::Open, Action::Toggle, Action::Page(Page::Settings)] {
                let hit = ui.hits.iter().find(|hit| hit.action == action).context("button")?.area;
                ui.focus = Some(action);
                ui.render(&mut model, size)?;
                assert_eq!(ui.hit([hit.cx(), hit.cy()]).context("hit")?.area, hit);
                // The two strokes must be adjacent and drawn above neighboring controls.
                let extra = &ui.scene.shapes.data()[plain * STRIDE..];
                assert_eq!(extra.len(), 2 * STRIDE, "{action:?}");
                let (outer, inner) = extra.split_at(STRIDE);
                for stroke in [outer, inner] {
                    assert_eq!(&stroke[..2], &[hit.cx(), hit.cy()]);
                    assert!(stroke[7] >= 2.0);
                    assert_eq!(stroke[11], 1.0);
                }
                assert_eq!(outer[4] - outer[7], inner[4]);
                assert_eq!(outer[5] - outer[7], inner[5]);
                let (a, b) = (luminance(outer), luminance(inner));
                assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 3.0);
            }
        }
    }
    Ok(())
}

#[test]
fn tab_visits_each_action_once_even_with_two_shortcuts_to_settings() -> Result<()> {
    let mut model = model()?;
    let mut ui = Ui::default();
    ui.render(&mut model, [1280.0, 800.0])?;
    let mut order = Vec::new();
    for hit in &ui.hits {
        if !order.contains(&hit.action) {
            order.push(hit.action);
        }
    }
    for reverse in [false, true] {
        ui.focus = None;
        if reverse {
            order.reverse();
        }
        for &action in order.iter().chain(order.iter()) {
            ui.tab(reverse);
            assert_eq!(ui.focus, Some(action));
        }
    }
    Ok(())
}

#[test]
fn settings_fit_after_scrolling_and_sliders_respond_to_keyboard_and_pointer() -> Result<()> {
    let mut model = model()?;
    model.apply(Action::Page(Page::Settings), false, None)?;
    let mut ui = Ui::default();
    ui.render(&mut model, [320.0, 280.0])?;
    assert!(ui.scroll_limit > 0.0);
    let limit = ui.scroll_limit;
    let mut reached = Vec::new();
    for step in 0..=8 {
        model.settings_scroll = (limit - step as f32 * 22.0).max(0.0);
        ui.render(&mut model, [320.0, 280.0])?;
        for hit in &ui.hits {
            if let Action::Adjust(key) = hit.action {
                assert_eq!(
                    ui.hit([hit.area.cx(), hit.area.cy()]).map(|h| h.action),
                    Some(hit.action)
                );
                reached.push(key);
            }
        }
    }
    for key in [Setting::TouchLine, Setting::SlideStyle, Setting::PathFlick] {
        assert!(reached.contains(&key), "{key:?}");
    }
    assert!(!reached.contains(&Setting::DragFlick));
    ui.render(&mut model, [1280.0, 800.0])?;
    assert!(ui.scroll_limit < limit);
    assert!(model.settings_scroll <= ui.scroll_limit);
    // A longer preference list can still scroll at 800 px. Grow by the actual remaining height.
    let full_height = 800.0 + ui.scroll_limit;
    ui.render(&mut model, [1280.0, full_height])?;
    assert_eq!(model.settings_scroll, 0.0);
    assert_eq!(ui.scroll_limit, 0.0);
    for key in [Setting::OuterDistance, Setting::InnerDistance] {
        let slider = ui
            .hits
            .iter()
            .find(|hit| hit.action == Action::Adjust(key))
            .context("distance")?;
        assert_eq!(slider.fraction(slider.area.cx()), Some(0.5));
    }
    let hit = ui
        .hits
        .iter()
        .find(|h| h.action == Action::Adjust(Setting::Offset))
        .context("slider")?;
    model.apply(hit.action, false, hit.fraction(hit.area.cx()))?;
    assert_eq!(model.settings.offset_ms, 0);
    model.apply(hit.action, true, None)?;
    assert_eq!(model.settings.offset_ms, -5);
    model.apply(hit.action, false, hit.fraction(hit.area.right() + 100.0))?;
    assert_eq!(model.settings.offset_ms, 500);
    model.apply(Action::Adjust(Setting::Language), false, None)?;
    model.apply(Action::Adjust(Setting::Theme), false, None)?;
    ui.render(&mut model, [1280.0, 800.0])?;
    assert!(model.settings.light);
    assert!(ui.scene.words.iter().any(|w| w.value == "设置"));
    Ok(())
}

#[test]
fn the_timeline_shows_measures_and_tempo_changes_without_covering_a_dense_range() -> Result<()> {
    use crate::song::{Input, Song};
    use urg_client::audio::Loading;

    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/samples/majsimai/features/maidata.txt");
    let song = Song::open(Input::selected(&[path])?, None, true, Loading::default())?;
    assert_eq!(song.measures, [-0.25, 1.25, 2.75, 4.25, 5.75, 7.35, 8.95, 10.55, 12.15]);
    assert_eq!(song.tempo_changes, [5.75]);

    let mut model = model()?;
    let mut ui = Ui::default();
    let size = [320.0, 480.0];
    model.song = Some(song);
    model.settings.wave = false;
    model.settings.density = false;
    model.timeline = [-0.25, 12.15];
    ui.render(&mut model, size)?;
    let all = ui.scene.shapes.instances();
    model.song.as_mut().context("selected")?.tempo_changes.clear();
    ui.render(&mut model, size)?;
    // A change has a stem and a foot. The first BPM only sets the initial value.
    assert_eq!(all, ui.scene.shapes.instances() + 2);
    model.song.as_mut().context("selected")?.measures.clear();
    ui.render(&mut model, size)?;
    let empty = ui.scene.shapes.instances();
    assert_eq!(all, empty + 8 + 2);

    let song = model.song.as_mut().context("selected")?;
    song.measures = (0..100_000).map(|i| f64::from(i) / 10_000.0).collect();
    song.tempo_changes = song.measures.clone();
    ui.render(&mut model, size)?;
    let dense = ui.scene.shapes.instances() - empty;
    assert!((3..=74).contains(&dense), "{dense} shapes for a 172 pixel timeline");
    Ok(())
}

#[test]
fn dense_timeline_columns_keep_sparse_notes_between_their_left_edges() -> Result<()> {
    let mut model = model()?;
    let mut ui = Ui::default();
    let size = [320.0, 480.0];
    model.settings.wave = false;
    model.settings.density = true;
    model.timeline = [-0.5, 171.5];
    let song = model.song.as_mut().context("selected")?;
    // Count just the density bars while changing the visible time range.
    song.measures.clear();
    song.tempo_changes.clear();
    song.density = vec![0; 1376];
    song.bucket = 0.125;
    ui.render(&mut model, size)?;
    let empty = ui.scene.shapes.instances();

    // 86 two-second columns. The first straddles time zero and the
    // final visible bucket ends exactly at the right edge.
    let song = model.song.as_mut().context("selected")?;
    for (index, value) in [(0, 1), (10, 4), (14, 2), (1371, 3), (1372, 1)] {
        song.density[index] = value;
    }
    ui.render(&mut model, size)?;
    assert_eq!(ui.scene.shapes.instances(), empty + 3);
    let visible = ui.scene.shapes.data().to_vec();
    let song = model.song.as_mut().context("selected")?;
    song.density[0] = 0;
    song.density[1372] = 0;
    ui.render(&mut model, size)?;
    assert_eq!(ui.scene.shapes.data(), visible);
    model.timeline = [64.0, 85.5];
    ui.render(&mut model, size)?;
    assert_eq!(ui.scene.shapes.instances(), empty);

    // Exactly one decimal bucket per column, alternating empty and full.
    model.timeline = [64.0, 72.6];
    let song = model.song.as_mut().context("selected")?;
    song.bucket = 0.1;
    song.density = (0..730).map(|i| i % 2).collect();
    ui.render(&mut model, size)?;
    assert_eq!(ui.scene.shapes.instances(), empty + 43);

    // Cancellation near time zero must not extend notes into the preceding column.
    model.timeline = [-23.0 * 1.1, 63.0 * 1.1];
    model.song.as_mut().context("selected")?.bucket = 1.1;
    ui.render(&mut model, size)?;
    assert_eq!(ui.scene.shapes.instances(), empty + 31);
    Ok(())
}

#[test]
fn opening_the_featured_demo_then_seeking_and_switching_restores_the_same_frame() -> Result<()> {
    let mut model = model()?;
    let mut ui = Ui::default();
    let size = [1280.0, 800.0];
    ui.render(&mut model, size)?;
    let stage = ui.scene.stage.batch.data().to_vec();
    assert!(ui.scene.words.iter().any(|t| t.value == "38.5466%"));
    // The ring's combo lies on its disc, under the notes (D807, D809).
    assert!(ui.scene.floor.iter().any(|(label, _, _)| label.text == "441"));
    assert!(!ui.scene.words.iter().any(|t| t.value == "441"));
    let say = |m: &mut Model, a| m.apply(a, false, None);
    say(&mut model, Action::Mark)?;
    say(&mut model, Action::Loop)?;
    say(&mut model, Action::Frame(1))?;
    say(&mut model, Action::Step(2))?;
    say(&mut model, Action::Loop)?;
    let song = model.song.as_ref().context("selected")?;
    let range = song.player.transport().loop_range().context("A-B")?;
    assert_eq!(range.start(), 68.25);
    assert!(range.end() > 70.0);
    say(&mut model, Action::Loop)?;
    say(&mut model, Action::Zoom)?;
    assert_eq!(model.zoom, 2.0);
    let seek = ui.hits.iter().find(|h| h.action == Action::Seek).context("timeline")?;
    model.apply(Action::Seek, false, seek.fraction(seek.area.right()))?;
    say(&mut model, Action::Switch(Field::Lines))?;
    model.wait_for_layout();
    ui.render(&mut model, size)?;
    assert!(ui.scene.words.iter().any(|t| t.value == "Approximate"));
    say(&mut model, Action::Switch(Field::Ring))?;
    model.wait_for_layout();
    say(&mut model, Action::NextMark)?;
    ui.render(&mut model, size)?;
    assert_eq!(stage, ui.scene.stage.batch.data());
    say(&mut model, Action::Mark)?;
    assert!(
        model
            .song
            .as_ref()
            .context("song")?
            .player
            .bookmarks()
            .list()
            .is_empty()
    );
    say(&mut model, Action::Difficulty)?;
    model.wait_for_difficulty()?;
    let next = model.song.as_ref().context("new chart")?;
    assert_eq!(next.player.view().field(), PlayfieldKind::Ring);
    assert_ne!(next.player.id(), "remaster");
    assert_eq!(model.zoom, 1.0);
    assert!(!model.is_playing());
    Ok(())
}

#[test]
fn bad_cli_arguments_and_mixed_selections_do_not_replace_a_valid_preview() -> Result<()> {
    assert!(Options::try_parse_from(["urg-player", "--demo", "adx", "another.pez"]).is_err());
    assert!(Options::try_parse_from(["urg-player", "--width", "0"]).is_err());
    for other in ["--settings", "--convert", "--backups", "--calibrate"] {
        assert!(Options::try_parse_from(["urg-player", "--diagnostics", other]).is_err());
    }
    let mut model = model()?;
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/songs/unary");
    assert!(
        model
            .open_and_wait(&[assets.join("Unary.adx"), assets.join("Unary.pez")])
            .is_err()
    );
    assert!(model.open_and_wait(&[assets.join("cover.png")]).is_err());
    assert_eq!(model.song.as_ref().context("song")?.player.id(), "remaster");
    model.open_and_wait(&[assets.join("Unary.pez")])?;
    let song = model.song.as_ref().context("song")?;
    assert_eq!(song.player.view().field(), PlayfieldKind::Lines);
    assert_eq!(song.title(), "Unary");
    Ok(())
}

#[test]
fn vertical_sync_changes_both_ways_and_shows_only_real_substitutions() -> Result<()> {
    use urg_platform::graphics::VSync;
    let mut state = Model::new(&Options::try_parse_from(["urg-player", "--language", "zh"])?)?;
    assert_eq!(state.sync_label(), "开启");
    state.apply(Action::Adjust(Setting::Vsync), true, None)?;
    assert_eq!(state.sync_label(), "快速");
    state.active_sync = Some(VSync::On);
    assert_eq!(state.sync_label(), "快速 → 开启");
    state.apply(Action::Adjust(Setting::Language), false, None)?;
    assert_eq!(state.sync_label(), "Fast → On");
    for label in ["On", "Off → On", "Adaptive → On", "Fast → On"] {
        state.apply(Action::Adjust(Setting::Vsync), false, None)?;
        assert_eq!(state.sync_label(), label);
    }
    state.active_sync = Some(VSync::Fast);
    assert_eq!(state.sync_label(), "Fast");
    assert_eq!(state.settings.fps, 0);
    Ok(())
}

#[test]
fn an_unpacked_phira_folder_opens_from_its_selected_files() -> Result<()> {
    use crate::song::Input;

    let folder = tempfile::tempdir()?;
    let root = folder.path().join("Loose song");
    std::fs::create_dir(&root)?;
    let chart = r#"{"BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}], "META": {"RPEVersion": 150, "offset": 0},
        "judgeLineList": [{"notes": [{"type": 1, "startTime": [4, 0, 1], "endTime": [4, 0, 1], "positionX": 0,
                                      "above": 1}]}]}"#;
    let mut paths = Vec::new();
    for (name, text) in [
        ("1234.json", chart),
        ("info.yml", "name: Loose\nchart: 1234.json\n"),
        ("info.txt", "#\n"),
    ] {
        let path = root.join(name);
        std::fs::write(&path, text)?;
        paths.push(path);
    }
    let input = Input::selected(&paths)?;
    assert_eq!(input.name, "Loose song.pez");
    assert!(input.attachments.is_empty());
    assert_eq!(input.read(false)?.document().metadata.title, "Loose");
    // The folder itself opens the same way, leaving out hidden files and folders inside it (D820).
    std::fs::write(root.join(".DS_Store"), "junk")?;
    std::fs::create_dir(root.join("extras"))?;
    let input = Input::selected(std::slice::from_ref(&root))?;
    assert_eq!(input.name, "Loose song.pez");
    assert_eq!(input.read(false)?.document().metadata.title, "Loose");
    // So does a folder holding a Simai chart and its music, and an empty folder is refused.
    let simai = folder.path().join("Simai song");
    std::fs::create_dir(&simai)?;
    std::fs::write(simai.join("maidata.txt"), "&title=Folder\n&inote_5=(120){4}1,E\n")?;
    std::fs::write(simai.join("bg.png"), [0_u8; 4])?;
    let input = Input::selected(&[simai])?;
    assert_eq!(input.name, "maidata.txt");
    assert_eq!(input.attachments.len(), 1);
    let empty = folder.path().join("Empty");
    std::fs::create_dir(&empty)?;
    assert!(Input::selected(&[empty]).is_err());
    Ok(())
}

#[test]
fn the_combo_lies_on_the_ring_under_an_approximation_and_over_a_chart_shown_as_written() -> Result<()> {
    use crate::scene::Layer;
    // Where the combo's caption comes among the layers: before the stage, after it, or on its floor (D809).
    fn place(ui: &Ui) -> Option<&'static str> {
        if ui.scene.floor.iter().any(|(label, _, _)| label.text == "C O M B O") {
            return Some("floor");
        }
        let stage = ui
            .scene
            .layers
            .iter()
            .position(|layer| matches!(layer, Layer::Stage(..)))?;
        let combo = ui
            .scene
            .layers
            .iter()
            .position(|layer| matches!(layer, Layer::Caption(label, _, _) if label.text == "C O M B O"))?;
        Some(if combo < stage { "under" } else { "over" })
    }
    let size = [1280.0, 800.0];
    let mut ui = Ui::default();
    let mut model = model()?;
    model.apply(Action::Seek, false, Some(0.4))?;
    ui.render(&mut model, size)?;
    assert_eq!(place(&ui), Some("floor"));
    model.apply(Action::Switch(Field::Lines), false, None)?;
    model.wait_for_layout();
    ui.render(&mut model, size)?;
    assert_eq!(place(&ui), Some("under"));
    let mut model = Model::new(&Options::try_parse_from([
        "urg-player",
        "--demo",
        "pez",
        "--language",
        "en",
    ])?)?;
    model.apply(Action::Seek, false, Some(0.4))?;
    ui.render(&mut model, size)?;
    assert_eq!(place(&ui), Some("over"));
    Ok(())
}

#[test]
fn a_line_carries_the_score_and_hides_the_combo_in_the_regular_and_compact_layouts() -> Result<()> {
    use crate::scene::Layer;
    // The score rides a line moved right and turned, and the combo a line without opacity, so it is hidden (D808).
    let rpe = br#"{"META": {"RPEVersion": 150, "offset": 0}, "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
        "judgeLineList": [{"notes": [], "attachUI": "score", "eventLayers": [{"moveXEvents": [{"start": 100,
        "end": 100, "startTime": [0, 0, 1], "endTime": [0, 0, 1]}], "rotateEvents": [{"start": 30, "end": 30,
        "startTime": [0, 0, 1], "endTime": [0, 0, 1]}], "alphaEvents": [{"start": 255, "end": 255,
        "startTime": [0, 0, 1], "endTime": [0, 0, 1]}]}]}, {"notes": [], "attachUI": "combonumber"},
        {"notes": [{"type": 1, "startTime": [1, 0, 1], "endTime": [1, 0, 1], "positionX": 0, "above": 1,
        "isFake": 0, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999, "alpha": 255}]}]}"#;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("attached.json");
    std::fs::write(&path, rpe)?;
    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--language", "en"])?)?;
    model.open_and_wait(std::slice::from_ref(&path))?;
    model.apply(Action::Seek, false, Some(0.9))?;
    let mut ui = Ui::default();
    for size in [[1280.0, 800.0], [420.0, 860.0]] {
        ui.render(&mut model, size)?;
        let score = ui.scene.layers.iter().find_map(|layer| match layer {
            Layer::Caption(label, _, anchor) if label.text.chars().all(|c| c.is_ascii_digit()) && *anchor == 1.0 => {
                Some(label.angle)
            }
            _ => None,
        });
        assert_eq!(score, Some(30.0), "the score turns with its line at {size:?}");
        model.settings.line_feedback.score_color = Some(true);
        ui.render(&mut model, size)?;
        assert!(ui.scene.layers.iter().any(|layer| matches!(layer,
            Layer::Caption(label, _, _) if label.text == "1000000" && label.angle == 30.0
                && label.color == [255, 221, 132]
        )));
        model.settings.line_feedback.score_color = Some(false);
        let combo = ui
            .scene
            .layers
            .iter()
            .any(|layer| matches!(layer, Layer::Caption(label, ..) if label.text == "1"));
        assert!(
            !combo && !ui.scene.words.iter().any(|word| word.value == "1"),
            "the combo is hidden at {size:?}"
        );
    }
    Ok(())
}

/// Write each file of the demo package into `dir`, as a player would see an unpacked folder.
fn unpacked_demo(dir: &std::path::Path) -> Result<Vec<PathBuf>> {
    use std::io::Read;

    let pez = std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/songs/unary/Unary.pez"))?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(pez))?;
    let mut files = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        let path = dir.join(entry.name());
        std::fs::write(&path, bytes)?;
        files.push(path);
    }
    Ok(files)
}

#[test]
fn a_screen_shader_and_a_hit_burst_can_each_play_without_the_other() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut files = unpacked_demo(dir.path())?;
    let extra = br#"{"bpm": 102, "effects": [
        {"start": [45,0,1], "end": [46,0,1], "shader": "grayscale", "vars": {"factor": 0.25}}
    ]}"#;
    let path = dir.path().join("extra.json");
    std::fs::write(&path, extra)?;
    files.push(path);
    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--temporary"])?)?;
    model.open_and_wait(&files)?;
    let now = model.clock();
    model
        .song
        .as_mut()
        .context("song")?
        .player
        .seek(now, 45.5 * 60.0 / 102.0 + 0.025)?;
    let mut ui = Ui::default();
    let mut draw = |model: &mut Model, screen| -> Result<_> {
        ui.render(model, [970.0, 660.0])?;
        assert_eq!(ui.scene.screen.is_some(), screen);
        Ok(ui.scene.stage.batch.clone())
    };
    let lit = draw(&mut model, true)?;
    model.apply(Action::Adjust(Setting::Effects), false, None)?;
    let plain = draw(&mut model, true)?;
    assert!(plain.instances() < lit.instances());
    model.apply(Action::Adjust(Setting::ScreenEffects), false, None)?;
    assert_eq!(draw(&mut model, false)?, plain);
    model.apply(Action::Adjust(Setting::Effects), false, None)?;
    assert_eq!(draw(&mut model, false)?, lit);
    model.apply(Action::Adjust(Setting::ScreenEffects), false, None)?;
    model.apply(Action::Adjust(Setting::Compatibility), false, None)?;
    assert!(draw(&mut model, false)?.instances() <= plain.instances());
    model.apply(Action::Adjust(Setting::Compatibility), false, None)?;
    assert_eq!(draw(&mut model, true)?, lit);
    Ok(())
}

#[test]
fn a_package_video_that_cannot_play_says_why_and_the_chart_plays_on() -> Result<()> {
    // The demo package with an extra.json video that is not a video at all (D833).
    let dir = tempfile::tempdir()?;
    let mut files = unpacked_demo(dir.path())?;
    std::fs::write(dir.path().join("clip.webm"), b"not a video at all")?;
    files.push(dir.path().join("clip.webm"));
    let extra = br#"{"bpm": 102, "videos": [{"path": "clip.webm", "time": [0, 0, 1], "scale": "fit"}]}"#;
    std::fs::write(dir.path().join("extra.json"), extra)?;
    files.push(dir.path().join("extra.json"));
    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--language", "en"])?)?;
    model.open_and_wait(&files)?;
    assert_eq!(model.song.as_ref().context("song")?.extras.len(), 1);
    // The decoder finds out in the background, so a later frame reports it.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while model.song.as_ref().context("song")?.issues.video.is_none() && std::time::Instant::now() < deadline {
        let frames = model.extra_frames(30.0, false);
        assert!(frames.iter().all(Option::is_none));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let song = model.song.as_ref().context("song")?;
    assert_eq!(song.issues.video, Some(crate::movie::Issue::Unsupported));
    let (notice, _) = model.notice.as_ref().context("notice")?;
    assert!(notice.contains("Unknown video container"), "{notice}");
    // The chart is still there to play, and the notice comes once.
    model.notice = None;
    model.extra_frames(30.5, false);
    assert!(model.notice.is_none());
    Ok(())
}

#[test]
#[ignore = "requires FFmpeg with libvpx-vp9"]
fn a_package_video_plays_from_its_start_under_the_lines_and_moves_with_its_line() -> Result<()> {
    use crate::scene::Layer;
    // The demo package's chart and song, with a clip of numbered pictures that plays from beat 8 (D810).
    let dir = tempfile::tempdir()?;
    let mut files = unpacked_demo(dir.path())?;
    let clip = crate::movie::tests::numbered_clip(true)?;
    std::fs::write(dir.path().join("clip.webm"), &*clip)?;
    files.push(dir.path().join("clip.webm"));
    let extra = br#"{"bpm": 102, "videos": [{"path": "clip.webm", "time": [8, 0, 1], "scale": "fit", "dim": 0.5,
        "attach": {"line": 0, "positionYFactor": 0, "rotationFactor": 0}}]}"#;
    std::fs::write(dir.path().join("extra.json"), extra)?;
    files.push(dir.path().join("extra.json"));
    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--language", "en"])?)?;
    model.open_and_wait(&files)?;
    let song = model.song.as_mut().context("song")?;
    assert_eq!(song.extras.len(), 1);
    assert!(
        song.extras[0]
            .duration
            .is_some_and(|seconds| (seconds - 3.75).abs() < 0.05)
    );
    let mut ui = Ui::default();
    let size = [1280.0, 800.0];
    let video = |ui: &Ui| {
        let stage = ui
            .scene
            .layers
            .iter()
            .position(|layer| matches!(layer, Layer::Stage(..)));
        ui.scene
            .layers
            .iter()
            .enumerate()
            .find_map(|(index, layer)| match layer {
                Layer::Video(video) => Some((index, video.placed)),
                _ => None,
            })
            .map(|(index, placed)| (stage.is_some_and(|stage| index < stage), placed))
    };
    // Beat 8 is at 4.71 s; the clip lasts 3.75 s.
    for (at, shown) in [(4.0, false), (6.0, true), (9.0, false)] {
        let now = model.audible();
        let song = model.song.as_mut().context("song")?;
        song.player.seek(now, at)?;
        // The decoder runs on its own thread, so give it a moment for the first picture.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        ui.render(&mut model, size)?;
        while shown && video(&ui).is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
            ui.render(&mut model, size)?;
        }
        match video(&ui) {
            Some((under, placed)) => {
                assert!(shown, "a video at {at} s");
                assert!(under, "the video goes under the lines");
                // The chart's own offset of 8 ms moves its clock, and the video's with it.
                assert!(
                    (placed.elapsed - (at - 0.008 - 8.0 * 60.0 / 102.0)).abs() < 1e-6,
                    "{placed:?}"
                );
                // A colorless line uses the current indicator, including the AP palette's alpha.
                // Reusing this paused frame must update its tint without moving or restarting the clip.
                use urg_library::local::LineIndicator;
                use urg_resources::phira::{DEFAULT_PERFECT_COLOR, Tint};

                let ap = Tint::from_argb(DEFAULT_PERFECT_COLOR);
                assert_eq!(
                    placed.color,
                    urg_client::stage::LINE_COLOR.map(|n| f64::from(n) / 255.0 * 0.5)
                );
                assert_eq!(placed.opacity, f64::from(ap.alpha) / 255.0);
                let mut white = placed;
                white.color = [0.5; 3];
                white.opacity = 1.0;
                for (mode, expected) in [(LineIndicator::White, white), (LineIndicator::ApFc, placed)] {
                    model.settings.line_indicator = mode;
                    ui.render(&mut model, size)?;
                    assert_eq!(video(&ui), Some((true, expected)));
                }
            }
            None => assert!(!shown, "no video at {at} s"),
        }
    }
    Ok(())
}
