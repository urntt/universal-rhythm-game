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
            scroll: self.scroll,
            unit: unit_name(UNITS[self.unit]).to_owned(),
            music: f64::from(self.controls.music) * 100.0,
            hits: f64::from(self.controls.hits) * 100.0,
            guide: f64::from(self.controls.guide) * 100.0,
            pitch: self.controls.pitch == Pitch::Keep,
            offset: self.offset_ms,
            auto: self.auto,
            effects: self.layers.effects,
            contacts: self.layers.contacts,
            hud: self.hud,
            wave: self.wave,
            density: self.density,
            fps: self.fps,
            monitor: self.monitor,
            vsync: Some(self.vsync),
            compatibility: None,
            hide: None,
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
            scroll: source.scroll,
            unit,
            controls: Controls {
                music: (source.music / 100.0) as f32,
                hits: (source.hits / 100.0) as f32,
                guide: (source.guide / 100.0) as f32,
                pitch: if source.pitch { Pitch::Keep } else { Pitch::FollowSpeed },
            },
            offset_ms: source.offset,
            auto: source.auto,
            layers: Layers {
                effects: source.effects,
                contacts: source.contacts,
            },
            hud: source.hud,
            video: self.video,
            brightness: source.brightness.unwrap_or(self.brightness),
            wave: source.wave,
            density: source.density,
            fps: source.fps,
            monitor: source.monitor,
            vsync: source.vsync.unwrap_or(self.vsync),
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
}
