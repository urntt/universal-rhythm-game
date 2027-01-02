//! Translate UI preferences at the backup boundary. The on-disk profile keeps its existing version.

use anyhow::{Context, Result, ensure};
use urg_audio::speed::Pitch;
use urg_client::audio::Controls;
use urg_client::backup::Preferences;
use urg_client::stage::Layers;
use urg_playback::Unit;

use crate::Language;
use crate::model::{Settings, UNITS};

fn unit_name(unit: Unit) -> &'static str {
    match unit {
        Unit::Seconds => "seconds",
        Unit::Beats => "beats",
        Unit::Measures => "measures",
        Unit::Frames { .. } => "frames",
    }
}

/// A volume stored as an `f32` fraction, as the percentage the backup holds. The `f32` cannot hold most fractions
/// exactly, so 60 % would come back as 60.0000024 %; rounding to a ten-thousandth of a percent keeps what was set.
fn percent(fraction: f32) -> f64 {
    (f64::from(fraction) * 1e6).round() / 1e4
}

impl Settings {
    pub(super) fn portable(self) -> Result<Preferences> {
        ensure!(self.valid(), "invalid local settings");
        Ok(Preferences {
            lang: match self.language {
                Language::Chinese => "zh-CN",
                Language::English => "en",
            }
            .to_owned(),
            theme: if self.light { "light" } else { "dark" }.to_owned(),
            rate: self.rate,
            nightcore: Some(self.nightcore),
            scroll: self.scroll,
            ring_speed: Some(self.ring_speed),
            touch_speed: Some(self.touch_speed),
            appear_rate: Some(self.appear_rate),
            slide_fade_ms: Some(self.slide_fade_ms),
            unit: unit_name(UNITS[self.unit]).to_owned(),
            music: percent(self.controls.music),
            normalize_music: Some(self.normalize_music),
            hits: percent(self.controls.hits),
            hit_levels: Some(self.hit_levels),
            guide: percent(self.controls.guide),
            pitch: self.controls.pitch == Pitch::Keep,
            offset: self.offset_ms,
            auto: self.auto,
            effects: self.layers.effects,
            screen_effects: Some(self.screen_effects_enabled()),
            contacts: self.layers.contacts,
            hud: self.hud,
            wave: self.wave,
            density: self.density,
            fps: self.fps,
            monitor: self.monitor,
            vsync: Some(self.vsync),
            compatibility: None,
            hide: Some(self.hide),
            input_markers: Some(self.input_markers),
            double_pause: Some(self.double_pause),
            reduce_motion: Some(self.reduce_motion),
            touch_line: Some(self.touch_line),
            break_flick: Some(self.break_flick),
            all_break: Some(self.all_break),
            all_ex: Some(self.all_ex),
            all_touch: Some(self.all_touch),
            ring_flicks: Some(self.ring_flicks),
            ring_drags: Some(self.ring_drags),
            ring_lanes: Some(self.ring_lanes),
            ring_rotation: Some(self.ring_rotation),
            ring_mirror: Some(self.ring_mirror),
            slide_style: Some(self.slide_style),
            path_flick: Some(self.path_flick),
            drag_flick: Some(self.drag_flick),
            ring_grade: Some(self.ring_grade),
            line_grade: Some(self.line_grade),
            perfect_label: Some(self.perfect_label),
            break_label: Some(self.break_label),
            hold_label: Some(self.hold_label),
            note_filter: Some(self.note_filter),
            touch_filter: Some(self.touch_filter),
            slide_filter: Some(self.slide_filter),
            break_filter: Some(self.break_filter),
            fast_late: Some(self.fast_late),
            break_fast_late: Some(self.break_fast_late),
            line_filter: Some(self.line_filter),
            line_fade: Some(self.line_fade),
            area_feedback: Some(self.area_feedback),
            touch_radius: Some(self.touch_radius),
            sensor_style: Some(self.sensor_style),
            ring_primary: Some(self.ring_primary),
            ring_secondary: Some(self.ring_secondary),
            ring_center: Some(self.ring_center),
            slide_spacing: Some(self.slide_spacing),
            line_indicator: Some(self.line_indicator),
            line_mirror: Some(self.line_mirror),
            line_aspect: Some(self.line_aspect),
            cover_blur: Some(self.cover_blur),
            outer_distance: Some(self.outer_distance),
            inner_distance: Some(self.inner_distance),
            ring_feedback: Some(self.ring_feedback),
            line_feedback: Some(self.line_feedback),
            hud_layout: Some(self.hud_layout),
            brightness: Some(self.brightness),
            strategy: None,
        })
    }

    pub(super) fn importing(self, source: &Preferences) -> Result<Self> {
        ensure!(source.valid(), "invalid backup preferences");
        let unit = UNITS
            .iter()
            .position(|&unit| unit_name(unit) == source.unit)
            .context("unknown step unit")?;
        Ok(Self {
            language: if source.lang == "en" {
                Language::English
            } else {
                Language::Chinese
            },
            light: source.theme == "light",
            rate: source.rate,
            nightcore: source.nightcore.unwrap_or(false),
            scroll: source.scroll,
            ring_speed: source.ring_speed.unwrap_or(self.ring_speed),
            touch_speed: source.touch_speed.unwrap_or(self.touch_speed),
            appear_rate: source.appear_rate.unwrap_or(self.appear_rate),
            slide_fade_ms: source.slide_fade_ms.unwrap_or(self.slide_fade_ms),
            unit,
            controls: Controls {
                music: (source.music / 100.0) as f32,
                hits: (source.hits / 100.0) as f32,
                guide: (source.guide / 100.0) as f32,
                pitch: if source.pitch { Pitch::Keep } else { Pitch::FollowSpeed },
            },
            offset_ms: source.offset,
            auto: source.auto,
            screen_effects: source.screen_effects.filter(|enabled| *enabled != source.effects),
            layers: Layers {
                effects: source.effects,
                contacts: source.contacts,
            },
            hud: source.hud,
            brightness: source.brightness.unwrap_or(self.brightness),
            wave: source.wave,
            density: source.density,
            fps: source.fps,
            monitor: source.monitor,
            vsync: source.vsync.unwrap_or(self.vsync),
            touch_line: source.touch_line.unwrap_or(self.touch_line),
            break_flick: source.break_flick.unwrap_or(self.break_flick),
            all_break: source.all_break.unwrap_or(self.all_break),
            all_ex: source.all_ex.unwrap_or(self.all_ex),
            all_touch: source.all_touch.unwrap_or(self.all_touch),
            ring_flicks: source.ring_flicks.unwrap_or(self.ring_flicks),
            ring_drags: source.ring_drags.unwrap_or(self.ring_drags),
            ring_lanes: source.ring_lanes.unwrap_or(self.ring_lanes),
            ring_rotation: source.ring_rotation.unwrap_or(self.ring_rotation),
            ring_mirror: source.ring_mirror.unwrap_or(self.ring_mirror),
            slide_style: source.slide_style.unwrap_or(self.slide_style),
            path_flick: source.path_flick.unwrap_or(self.path_flick),
            drag_flick: source.drag_flick.unwrap_or(self.drag_flick),
            ring_grade: source.ring_grade.unwrap_or(self.ring_grade),
            line_grade: source.line_grade.unwrap_or(self.line_grade),
            perfect_label: source.perfect_label.unwrap_or(self.perfect_label),
            break_label: source.break_label.unwrap_or(self.break_label),
            hold_label: source.hold_label.unwrap_or(self.hold_label),
            note_filter: source.note_filter.unwrap_or(self.note_filter),
            touch_filter: source.touch_filter.unwrap_or(self.touch_filter),
            slide_filter: source.slide_filter.unwrap_or(self.slide_filter),
            break_filter: source.break_filter.unwrap_or(self.break_filter),
            fast_late: source.fast_late.unwrap_or(self.fast_late),
            break_fast_late: source.break_fast_late.unwrap_or(self.break_fast_late),
            line_filter: source.line_filter.unwrap_or(self.line_filter),
            line_fade: source.line_fade.unwrap_or(self.line_fade),
            area_feedback: source.area_feedback.unwrap_or(self.area_feedback),
            touch_radius: source.touch_radius.unwrap_or(self.touch_radius),
            sensor_style: source.sensor_style.unwrap_or(self.sensor_style),
            ring_primary: source.ring_primary.unwrap_or(self.ring_primary),
            ring_secondary: source.ring_secondary.unwrap_or(self.ring_secondary),
            ring_center: source.ring_center.unwrap_or(self.ring_center),
            slide_spacing: source.slide_spacing.unwrap_or(self.slide_spacing),
            line_indicator: source.line_indicator.unwrap_or(self.line_indicator),
            line_mirror: source.line_mirror.unwrap_or(self.line_mirror),
            line_aspect: source.line_aspect.unwrap_or(self.line_aspect),
            cover_blur: source.cover_blur.unwrap_or(self.cover_blur),
            outer_distance: source.outer_distance.unwrap_or(self.outer_distance),
            inner_distance: source.inner_distance.unwrap_or(self.inner_distance),
            ring_feedback: source.ring_feedback.unwrap_or(self.ring_feedback),
            normalize_music: source.normalize_music.unwrap_or(self.normalize_music),
            hit_levels: source.hit_levels.unwrap_or(self.hit_levels),
            line_feedback: source.line_feedback.unwrap_or(self.line_feedback),
            hide: source.hide.unwrap_or(self.hide),
            input_markers: source.input_markers.unwrap_or(self.input_markers),
            double_pause: source.double_pause.unwrap_or(self.double_pause),
            reduce_motion: source.reduce_motion.unwrap_or(self.reduce_motion),
            hud_layout: source.hud_layout.unwrap_or(self.hud_layout),
            ..self
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_modes_and_legacy_booleans_survive_local_profiles_and_portable_backups() -> Result<()> {
        use crate::profile;
        use serde_json::{Value, json};
        use urg_platform::graphics::VSync;

        for (value, mode) in [
            (json!(true), VSync::On),
            (json!(false), VSync::Off),
            (json!("fast"), VSync::Fast),
            (json!("adaptive"), VSync::Adaptive),
        ] {
            let input = json!({ "version": 1, "settings": {"vsync": value} });
            let settings = profile::decode(&serde_json::to_vec(&input)?).map_err(|_| anyhow::anyhow!("profile"))?;
            assert_eq!(settings.vsync.0, mode);
            let copy = profile::encode(settings).map_err(|_| anyhow::anyhow!("encode"))?;
            assert_eq!(serde_json::from_slice::<Value>(&copy)?["settings"]["vsync"], value);
            let portable = serde_json::to_value(settings.portable()?)?;
            assert_eq!(portable["vsync"], value);
            let mut decoded: Preferences = serde_json::from_value(portable)?;
            assert_eq!(Settings::default().importing(&decoded)?.vsync.0, mode);
            decoded.vsync = None;
            assert_eq!(settings.importing(&decoded)?.vsync.0, mode);
        }
        assert!(profile::decode(br#"{"version":1,"settings":{"vsync":"unknown"}}"#).is_err());
        Ok(())
    }

    #[test]
    fn restoring_preferences_never_transfers_the_selected_output_or_its_calibration() -> Result<()> {
        use urg_client::audio::OutputKey;
        let mut sender = Settings {
            offset_ms: -30,
            preferred_output: Some(OutputKey::from_identifier("sending-device")),
            ..Settings::default()
        };
        sender.outputs.advance(false);
        sender.set_output_offset(170);
        let portable = sender.portable()?;
        assert_eq!(portable.offset, -30);
        let json = serde_json::to_string(&portable)?;
        assert!(!json.contains("speakers") && !json.contains("170"));
        assert!(!json.contains(&String::from(sender.preferred_output.context("device")?)));
        let mut receiver = Settings {
            preferred_output: Some(OutputKey::from_identifier("receiving-device")),
            ..Settings::default()
        };
        receiver.outputs.advance(true);
        receiver.set_output_offset(0);
        let restored = receiver.importing(&portable)?;
        assert_eq!(restored.outputs, receiver.outputs);
        assert_eq!(restored.preferred_output, receiver.preferred_output);
        assert_eq!(restored.offset_ms, -30);
        assert_eq!(restored.output_offset_ms(), 0);
        Ok(())
    }

    #[test]
    fn a_moved_hud_travels_in_a_backup_and_one_without_it_keeps_the_local_layout() -> Result<()> {
        use urg_client::hud::{Box, Part};
        let mut sender = Settings::default();
        let panel = Box::new(0.0, 0.0, 1000.0, 600.0);
        sender
            .hud_layout
            .set(Part::Combo, Box::new(100.0, 100.0, 120.0, 60.0), panel);
        let mut portable = sender.portable()?;
        let restored = Settings::default().importing(&portable)?;
        assert_eq!(restored.hud_layout, sender.hud_layout);
        // A backup from a device that never moved anything puts the parts back.
        assert!(Settings::default().portable()?.hud_layout.is_some());
        assert!(
            sender
                .importing(&Settings::default().portable()?)?
                .hud_layout
                .is_default()
        );
        portable.hud_layout = None;
        assert_eq!(
            Settings::default().importing(&portable)?.hud_layout,
            Settings::default().hud_layout
        );
        assert_eq!(sender.importing(&portable)?.hud_layout, sender.hud_layout);
        Ok(())
    }

    #[test]
    fn loudness_can_be_enabled_or_disabled_but_older_backups_keep_the_local_preference() -> Result<()> {
        let off = Settings::default();
        assert!(!off.normalize_music);
        let on = Settings {
            normalize_music: true,
            ..off
        };
        let encoded = crate::profile::encode(on).map_err(|_| anyhow::anyhow!("encode"))?;
        assert_eq!(crate::profile::decode(&encoded).ok(), Some(on));
        let mut backup = on.portable()?;
        assert!(off.importing(&backup)?.normalize_music);
        assert!(!on.importing(&off.portable()?)?.normalize_music);
        backup.normalize_music = None;
        assert!(on.importing(&backup)?.normalize_music);
        Ok(())
    }

    #[test]
    fn nightcore_keeps_the_unmodified_rate_and_pitch_in_profiles_and_portable_backups() -> Result<()> {
        use crate::profile;
        let settings = Settings {
            rate: 1.37,
            nightcore: true,
            ..Settings::default()
        };
        let encoded = profile::encode(settings).map_err(|_| anyhow::anyhow!("encode"))?;
        assert_eq!(profile::decode(&encoded).ok(), Some(settings));
        let mut backup = settings.portable()?;
        assert_eq!((backup.rate, backup.pitch, backup.nightcore), (1.37, true, Some(true)));
        let imported = Settings::default().importing(&backup)?;
        assert_eq!(imported.playback_rate(), 2.055);
        assert_eq!(imported.playback_controls().pitch, Pitch::FollowSpeed);
        backup.nightcore = None;
        let old = settings.importing(&backup)?;
        assert_eq!(old.playback_rate(), 1.37);
        assert_eq!(old.playback_controls().pitch, Pitch::Keep);
        Ok(())
    }

    #[test]
    fn older_profiles_and_archives_seed_both_effects_before_independent_changes() -> Result<()> {
        use crate::profile;
        for enabled in [false, true] {
            let saved = serde_json::json!({"version": 1, "settings": {
                "layers": { "effects": enabled, "contacts": true }
            }});
            let mut settings = profile::decode(&serde_json::to_vec(&saved)?).map_err(|_| anyhow::anyhow!("profile"))?;
            assert_eq!(settings.screen_effects_enabled(), enabled);
            let mut old = settings.portable()?;
            old.screen_effects = None;
            settings.set_effects(enabled, !enabled);
            assert_eq!(settings.importing(&old)?.screen_effects_enabled(), enabled);
            let independent = settings.portable()?;
            let restored = Settings::default().importing(&independent)?;
            assert_eq!(restored.layers.effects, enabled);
            assert_eq!(restored.screen_effects_enabled(), !enabled);
            let encoded = profile::encode(restored).map_err(|_| anyhow::anyhow!("encode"))?;
            let loaded = profile::decode(&encoded).map_err(|_| anyhow::anyhow!("decode"))?;
            assert_eq!(loaded, restored);
        }
        Ok(())
    }

    #[test]
    fn brightness_round_trips_without_overriding_local_decoder_choices() -> Result<()> {
        let current = Settings {
            video: false,
            brightness: 65.0,
            ..Settings::default()
        };
        let mut portable = Settings {
            video: true,
            brightness: 23.75,
            ..current
        }
        .portable()?;
        let restored = current.importing(&portable)?;
        assert_eq!(
            restored,
            Settings {
                brightness: 23.75,
                ..current
            }
        );
        portable.brightness = None;
        assert_eq!(current.importing(&portable)?, current);
        Ok(())
    }

    #[test]
    fn the_shared_preferences_sample_survives_a_desktop_backup_except_the_web_only_choices() -> Result<()> {
        let sample: serde_json::Value = serde_json::from_str(include_str!("../../../tests/preferences-sample.json"))?;
        // A value equal to the starting one would pass even if the desktop dropped that preference. The default
        // language follows the system's, so start from the language the sample does not use.
        let start = Settings {
            language: Language::Chinese,
            ..Settings::default()
        };
        let before = serde_json::to_value(start.portable()?)?;
        let preferences = sample["preferences"].as_object().context("sample preferences")?;
        for key in before.as_object().context("desktop preferences")?.keys() {
            assert!(preferences.contains_key(key), "the sample leaves out {key}");
        }
        for (key, value) in preferences {
            assert_ne!(before.get(key), Some(value), "{key} matches the desktop default");
        }
        let sample: Preferences = serde_json::from_value(sample["preferences"].clone())?;
        let restored = start.importing(&sample)?;
        assert!(restored.valid());
        // The conversion strategy and the compatibility mode are set on the web only.
        let expected = Preferences {
            strategy: None,
            compatibility: None,
            ..sample
        };
        assert_eq!(restored.portable()?, expected);
        Ok(())
    }
}
