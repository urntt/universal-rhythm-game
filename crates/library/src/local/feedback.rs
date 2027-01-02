//! Portable display preferences for one playfield. Every value can inherit independently.

use serde::{Deserialize, Serialize};
use urg_gameplay::ring::touch::{ContactRadii, FINGER_RADIUS};
use urg_urc::ring::TouchGroup;

/// A chart may pick a different source for each adjustment in each playfield.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Adjustment {
    /// Relative width and height of a grade label.
    GradeSize,
    /// Maximum opacity of a grade label.
    GradeOpacity,
    /// Lifetime of a label, including its fade.
    GradeDuration,
    /// Lifetime of a hit animation, relative to the selected asset.
    HitDuration,
    /// Brightness of the overlay, without affecting note or screen effects.
    HitStrength,
    /// Separately drawn particles, excluding those painted into a sprite.
    Particles,
    /// Current score or achievement.
    ShowScore,
    /// Remaining achievement on the ring or accuracy so far on lines.
    ShowProgress,
    /// The combo number and its caption, independent of the grade attached to it.
    ShowCombo,
    /// Highlight notes with simultaneous onsets without changing the notes themselves.
    MultiHint,
    /// Show the star that travels along an active Slide, independently of its tap head.
    SlideGuide,
    /// Show Slide arrows, including each band of a fan.
    SlideTrack,
    /// Rotate the hue of the playfield once every two chart seconds.
    Rainbow,
    /// Falling notes and their impacts, in half-percent steps (D888).
    LineSize,
    /// Tap heads, including star-shaped Taps and retained actions at a ring key.
    TapSize,
    /// Ring Hold width and end caps. The distance between the endpoints is unchanged.
    HoldSize,
    /// Touch and Touch Hold, including arrival and stack borders.
    TouchSize,
    /// Slide path arrows and fan bands. The moving guide star has its own animation.
    SlideSize,
    /// Show the outlines and boundaries of the eight generated lanes.
    LaneDividers,
    /// Light up active columns in a generated eight-lane preview.
    LaneHighlight,
    /// Show zero-based judgment line indices in falling layouts.
    LineNumbers,
    /// Outline ring touch areas and light up simulated contacts.
    SensorMap,
    /// Base opacity of the ring touch areas.
    SensorOpacity,
    /// Base reach of a simulated contact.
    FingerRadius,
    /// Extra reach for group A only.
    ExtraA,
    /// Extra reach for group B only.
    ExtraB,
    /// Extra reach for group C only.
    ExtraC,
    /// Extra reach for group D only.
    ExtraD,
    /// Extra reach for group E only.
    ExtraE,
    /// Turn star-shaped heads on approach.
    StarRotation,
    /// Tint both score slots by achievement, points or DX rank.
    ScoreColor,
    /// Color the difficulty badge from chart metadata or a named tier.
    DifficultyColor,
    /// Use source achievement and ring HUD choices on generated lanes.
    FollowRing,
}

impl Adjustment {
    /// Whether the control measures contact reach in tenths of one percent of the ring radius.
    pub const fn measures_radius(self) -> bool {
        matches!(
            self,
            Self::FingerRadius | Self::ExtraA | Self::ExtraB | Self::ExtraC | Self::ExtraD | Self::ExtraE
        )
    }

    /// Whether a profile may store this setting for the selected playfield.
    pub const fn available(self, ring: bool) -> bool {
        match self {
            Self::LineSize | Self::LaneDividers | Self::FollowRing | Self::LineNumbers | Self::LaneHighlight => !ring,
            Self::TapSize
            | Self::HoldSize
            | Self::TouchSize
            | Self::SlideSize
            | Self::StarRotation
            | Self::SensorMap
            | Self::SensorOpacity => ring,
            _ if self.measures_radius() => ring,
            _ => true,
        }
    }

    /// Increment in slider units for the keyboard and wheel controls.
    pub const fn step(self) -> i8 {
        match self {
            Self::LineSize
            | Self::TapSize
            | Self::HoldSize
            | Self::TouchSize
            | Self::SlideSize
            | Self::SensorOpacity => 1,
            _ if self.measures_radius() => 1,
            _ => 5,
        }
    }

    /// Initial state of a switch, or no switch for a percentage control.
    pub const fn initial_switch(self) -> Option<bool> {
        match self {
            Self::Particles
            | Self::ShowScore
            | Self::ShowCombo
            | Self::MultiHint
            | Self::SlideGuide
            | Self::SlideTrack
            | Self::DifficultyColor
            | Self::StarRotation
            | Self::LaneDividers => Some(true),
            Self::Rainbow
            | Self::ShowProgress
            | Self::FollowRing
            | Self::ScoreColor
            | Self::SensorMap
            | Self::LineNumbers
            | Self::LaneHighlight => Some(false),
            _ => None,
        }
    }

    /// Whether this control only accepts off and on.
    pub const fn is_switch(self) -> bool {
        self.initial_switch().is_some()
    }

    /// Resolution of a percentage control. Phira uses a 0.005 step for its note multiplier.
    pub const fn units_per_percent(self) -> u8 {
        match self {
            Self::LineSize => 2,
            _ if self.measures_radius() => 10,
            _ => 1,
        }
    }

    /// Initial raw value before any preferences or local overrides.
    pub const fn initial(self) -> u8 {
        if matches!(self, Self::FingerRadius) {
            (FINGER_RADIUS * 100.0 * self.units_per_percent() as f64) as u8
        } else if self.measures_radius() {
            0
        } else if matches!(self, Self::SensorOpacity) {
            20
        } else if matches!(self.initial_switch(), Some(false)) {
            0
        } else {
            100 * self.units_per_percent()
        }
    }

    /// Limits in slider units. Switches have only two states, off and on.
    pub const fn range(self) -> (u8, u8) {
        match self {
            Self::GradeSize | Self::GradeDuration | Self::HitDuration => (25, 200),
            Self::LineSize => (160, 240),
            Self::SensorOpacity => (10, 90),
            Self::FingerRadius | Self::ExtraA | Self::ExtraB | Self::ExtraC | Self::ExtraD | Self::ExtraE => (0, 200),
            Self::TapSize | Self::HoldSize | Self::TouchSize | Self::SlideSize => (0, 200),
            Self::GradeOpacity
            | Self::HitStrength
            | Self::Particles
            | Self::ShowScore
            | Self::ShowCombo
            | Self::MultiHint
            | Self::SlideGuide
            | Self::Rainbow
            | Self::ShowProgress
            | Self::SlideTrack
            | Self::LaneDividers
            | Self::FollowRing
            | Self::DifficultyColor
            | Self::ScoreColor
            | Self::StarRotation
            | Self::SensorMap
            | Self::LineNumbers
            | Self::LaneHighlight => (0, 100),
        }
    }
}

/// Relative values for a playfield or a single difficulty. Missing values inherit. An explicit
/// 100% remains independent when a parent changes. Particle switches are stored as booleans.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Feedback {
    /// Relative size of grade labels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grade_size: Option<u8>,
    /// Peak visibility of grade labels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grade_opacity: Option<u8>,
    /// Length of the grade animation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grade_duration: Option<u8>,
    /// Length of a hit animation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_duration: Option<u8>,
    /// Strength of the light and particles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_strength: Option<u8>,
    /// Allow extra particles if the selected hit animation permits them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub particles: Option<bool>,
    /// Show score or achievement without affecting grades or combo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_score: Option<bool>,
    /// Secondary percentage, independent of the primary score.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_progress: Option<bool>,
    /// Show the combo independently from the grade that can accompany it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_combo: Option<bool>,
    /// Select multi-note sprites and draw simultaneous-note accents.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub multi_hint: Option<bool>,
    /// Show the moving guide star of a Slide.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slide_guide: Option<bool>,
    /// Show the path of a Slide, including a fan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slide_track: Option<bool>,
    /// Player-controlled hue cycling independent of authored chart shaders.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rainbow: Option<bool>,
    /// Size of falling notes in half-percent units. 200 leaves the selected skin at its current size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_size: Option<u8>,
    /// Tap heads, including star-shaped Taps and retained actions at a ring key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tap_size: Option<u8>,
    /// Ring Hold width and end caps. The distance between the endpoints is unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold_size: Option<u8>,
    /// Touch and Touch Hold, including arrival and stack borders.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub touch_size: Option<u8>,
    /// Slide path arrows and fan bands. The moving guide star has its own animation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slide_size: Option<u8>,
    /// Show the outlines and boundaries of the eight generated lanes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lane_dividers: Option<bool>,
    /// Light up active columns in a generated eight-lane preview.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lane_highlight: Option<bool>,
    /// Show zero-based judgment line indices in falling layouts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_numbers: Option<bool>,
    /// Outline ring touch areas and light up simulated contacts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sensor_map: Option<bool>,
    /// Base opacity of the ring touch areas, in percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sensor_opacity: Option<u8>,
    /// Base reach of a simulated contact. In tenths of a percent of the ring radius.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finger_radius: Option<u8>,
    /// Extra reach for group A only. In tenths of a percent of the ring radius.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_a: Option<u8>,
    /// Extra reach for group B only. In tenths of a percent of the ring radius.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_b: Option<u8>,
    /// Extra reach for group C only. In tenths of a percent of the ring radius.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_c: Option<u8>,
    /// Extra reach for group D only. In tenths of a percent of the ring radius.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_d: Option<u8>,
    /// Extra reach for group E only. In tenths of a percent of the ring radius.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_e: Option<u8>,
    /// Turn star-shaped heads on approach.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub star_rotation: Option<bool>,
    /// Tint both score slots by achievement, points or DX rank.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score_color: Option<bool>,
    /// Color the difficulty badge from chart metadata or a named tier.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub difficulty_color: Option<bool>,
    /// Use source achievement and ring HUD choices on generated lanes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow_ring: Option<bool>,
}

impl Feedback {
    /// All attributes in this group, including switches.
    pub const ALL: [Adjustment; 33] = [
        Adjustment::GradeSize,
        Adjustment::GradeOpacity,
        Adjustment::GradeDuration,
        Adjustment::HitDuration,
        Adjustment::HitStrength,
        Adjustment::Particles,
        Adjustment::ShowScore,
        Adjustment::ShowProgress,
        Adjustment::ShowCombo,
        Adjustment::MultiHint,
        Adjustment::SlideGuide,
        Adjustment::SlideTrack,
        Adjustment::Rainbow,
        Adjustment::LineSize,
        Adjustment::TapSize,
        Adjustment::HoldSize,
        Adjustment::TouchSize,
        Adjustment::SlideSize,
        Adjustment::LaneDividers,
        Adjustment::LaneHighlight,
        Adjustment::FollowRing,
        Adjustment::DifficultyColor,
        Adjustment::ScoreColor,
        Adjustment::StarRotation,
        Adjustment::SensorMap,
        Adjustment::SensorOpacity,
        Adjustment::FingerRadius,
        Adjustment::ExtraA,
        Adjustment::ExtraB,
        Adjustment::ExtraC,
        Adjustment::ExtraD,
        Adjustment::ExtraE,
        Adjustment::LineNumbers,
    ];

    /// No local preferences. Omit the group from older settings and library entries.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Keep the score group available when only the progress percentage is visible.
    pub fn shows_result(self) -> bool {
        self.show_score.unwrap_or(true) || self.show_progress.unwrap_or(false)
    }

    /// Existing profiles use the simultaneous-note appearance.
    pub fn highlights_multi(self) -> bool {
        self.multi_hint.unwrap_or(true)
    }

    /// Retain the moving guide by default, including on tracks with no tap head.
    pub fn shows_guide(self) -> bool {
        self.slide_guide.unwrap_or(true)
    }

    /// Retain path arrows by default, independently of the moving guide.
    pub fn shows_track(self) -> bool {
        self.slide_track.unwrap_or(true)
    }

    /// Reject out-of-range percentages in a library or backup before applying any changes.
    pub fn valid(self) -> bool {
        Self::ALL.into_iter().all(|key| {
            let (min, max) = key.range();
            self.get(key).is_none_or(|value| (min..=max).contains(&value))
        })
    }

    /// Reject values that would be lost when moving a profile to the other host.
    pub fn valid_for(self, ring: bool) -> bool {
        self.valid()
            && Self::ALL
                .into_iter()
                .all(|key| key.available(ring) || self.get(key).is_none())
    }

    /// Raw slider units if explicitly set. Switches are exposed to controls as 0 or 100.
    pub fn get(self, key: Adjustment) -> Option<u8> {
        match key {
            Adjustment::GradeSize => self.grade_size,
            Adjustment::GradeOpacity => self.grade_opacity,
            Adjustment::GradeDuration => self.grade_duration,
            Adjustment::HitDuration => self.hit_duration,
            Adjustment::HitStrength => self.hit_strength,
            Adjustment::Particles => self.particles.map(|on| if on { 100 } else { 0 }),
            Adjustment::ShowScore => self.show_score.map(|on| if on { 100 } else { 0 }),
            Adjustment::ShowProgress => self.show_progress.map(|on| if on { 100 } else { 0 }),
            Adjustment::ShowCombo => self.show_combo.map(|on| if on { 100 } else { 0 }),
            Adjustment::MultiHint => self.multi_hint.map(|on| if on { 100 } else { 0 }),
            Adjustment::SlideGuide => self.slide_guide.map(|on| if on { 100 } else { 0 }),
            Adjustment::SlideTrack => self.slide_track.map(|on| if on { 100 } else { 0 }),
            Adjustment::Rainbow => self.rainbow.map(|on| if on { 100 } else { 0 }),
            Adjustment::LineSize => self.line_size,
            Adjustment::TapSize => self.tap_size,
            Adjustment::HoldSize => self.hold_size,
            Adjustment::TouchSize => self.touch_size,
            Adjustment::SlideSize => self.slide_size,
            Adjustment::LaneDividers => self.lane_dividers.map(|on| if on { 100 } else { 0 }),
            Adjustment::LaneHighlight => self.lane_highlight.map(|on| if on { 100 } else { 0 }),
            Adjustment::LineNumbers => self.line_numbers.map(|on| if on { 100 } else { 0 }),
            Adjustment::SensorOpacity => self.sensor_opacity,
            Adjustment::FingerRadius => self.finger_radius,
            Adjustment::ExtraA => self.extra_a,
            Adjustment::ExtraB => self.extra_b,
            Adjustment::ExtraC => self.extra_c,
            Adjustment::ExtraD => self.extra_d,
            Adjustment::ExtraE => self.extra_e,
            Adjustment::SensorMap => self.sensor_map.map(|on| if on { 100 } else { 0 }),
            Adjustment::StarRotation => self.star_rotation.map(|on| if on { 100 } else { 0 }),
            Adjustment::ScoreColor => self.score_color.map(|on| if on { 100 } else { 0 }),
            Adjustment::DifficultyColor => self.difficulty_color.map(|on| if on { 100 } else { 0 }),
            Adjustment::FollowRing => self.follow_ring.map(|on| if on { 100 } else { 0 }),
        }
    }

    /// Store a percentage, or clear just this adjustment to resume inheritance.
    pub fn set(&mut self, key: Adjustment, value: Option<u8>) {
        match key {
            Adjustment::GradeSize => self.grade_size = value,
            Adjustment::GradeOpacity => self.grade_opacity = value,
            Adjustment::GradeDuration => self.grade_duration = value,
            Adjustment::HitDuration => self.hit_duration = value,
            Adjustment::HitStrength => self.hit_strength = value,
            Adjustment::Particles => self.particles = value.map(|v| v != 0),
            Adjustment::ShowScore => self.show_score = value.map(|v| v != 0),
            Adjustment::ShowProgress => self.show_progress = value.map(|v| v != 0),
            Adjustment::ShowCombo => self.show_combo = value.map(|v| v != 0),
            Adjustment::MultiHint => self.multi_hint = value.map(|v| v != 0),
            Adjustment::SlideGuide => self.slide_guide = value.map(|v| v != 0),
            Adjustment::SlideTrack => self.slide_track = value.map(|v| v != 0),
            Adjustment::Rainbow => self.rainbow = value.map(|v| v != 0),
            Adjustment::LineSize => self.line_size = value,
            Adjustment::TapSize => self.tap_size = value,
            Adjustment::HoldSize => self.hold_size = value,
            Adjustment::TouchSize => self.touch_size = value,
            Adjustment::SlideSize => self.slide_size = value,
            Adjustment::LaneDividers => self.lane_dividers = value.map(|v| v != 0),
            Adjustment::LaneHighlight => self.lane_highlight = value.map(|v| v != 0),
            Adjustment::LineNumbers => self.line_numbers = value.map(|v| v != 0),
            Adjustment::SensorOpacity => self.sensor_opacity = value,
            Adjustment::FingerRadius => self.finger_radius = value,
            Adjustment::ExtraA => self.extra_a = value,
            Adjustment::ExtraB => self.extra_b = value,
            Adjustment::ExtraC => self.extra_c = value,
            Adjustment::ExtraD => self.extra_d = value,
            Adjustment::ExtraE => self.extra_e = value,
            Adjustment::SensorMap => self.sensor_map = value.map(|v| v != 0),
            Adjustment::StarRotation => self.star_rotation = value.map(|v| v != 0),
            Adjustment::ScoreColor => self.score_color = value.map(|v| v != 0),
            Adjustment::DifficultyColor => self.difficulty_color = value.map(|v| v != 0),
            Adjustment::FollowRing => self.follow_ring = value.map(|v| v != 0),
        }
    }

    /// Apply this group on top of a parent without modifying either source.
    pub fn over(mut self, parent: Self) -> Self {
        for key in Self::ALL {
            if self.get(key).is_none() {
                self.set(key, parent.get(key));
            }
        }
        self
    }

    /// Resolve the contact geometry without inheriting additional reach from another group.
    pub fn contact_radii(self) -> ContactRadii {
        ContactRadii::new(self.factor(Adjustment::FingerRadius))
            .with_extra(TouchGroup::A, self.factor(Adjustment::ExtraA))
            .with_extra(TouchGroup::B, self.factor(Adjustment::ExtraB))
            .with_extra(TouchGroup::C, self.factor(Adjustment::ExtraC))
            .with_extra(TouchGroup::D, self.factor(Adjustment::ExtraD))
            .with_extra(TouchGroup::E, self.factor(Adjustment::ExtraE))
    }

    /// The resolved multiplier or fraction of the ring radius.
    pub fn factor(self, key: Adjustment) -> f64 {
        let (min, max) = key.range();
        f64::from(self.get(key).unwrap_or(key.initial()).clamp(min, max)) / (100.0 * f64::from(key.units_per_percent()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_scale_override_and_a_disabled_switch_beat_the_global_values() {
        let parent = Feedback {
            hit_duration: Some(80),
            grade_opacity: Some(0),
            particles: Some(true),
            ..Feedback::default()
        };
        let mut local = Feedback::default();
        local.set(Adjustment::HitDuration, Some(100));
        local.set(Adjustment::Particles, Some(0));
        let values = local.over(parent);
        assert_eq!(values.particles, Some(false));
        assert_eq!(values.factor(Adjustment::HitDuration), 1.0);
        assert_eq!(values.factor(Adjustment::GradeOpacity), 0.0);
        local.set(Adjustment::HitDuration, None);
        assert_eq!(local.over(parent).hit_duration, Some(80));
    }

    #[test]
    fn ranges_reject_invalid_saved_data_but_keep_drawing_bounded() {
        for key in Feedback::ALL {
            let mut feedback = Feedback::default();
            let (min, max) = key.range();
            for value in [min, max] {
                feedback.set(key, Some(value));
                assert!(feedback.valid());
                for ring in [true, false] {
                    assert_eq!(feedback.valid_for(ring), key.available(ring));
                }
                assert_eq!(feedback.get(key), Some(value));
            }
            if !key.is_switch() {
                feedback.set(key, Some(max + 1));
                assert!(!feedback.valid());
                assert_eq!(
                    feedback.factor(key),
                    f64::from(max) / (100.0 * f64::from(key.units_per_percent()))
                );
            }
            feedback.set(key, None);
            assert!(feedback.is_empty());
            let original = match key {
                Adjustment::SensorOpacity => 0.20,
                Adjustment::FingerRadius => FINGER_RADIUS,
                _ if key.measures_radius() => 0.0,
                _ if key.initial_switch() == Some(false) => 0.0,
                _ => 1.0,
            };
            assert_eq!(feedback.factor(key), original);
        }
    }

    #[test]
    fn an_explicit_disabled_rainbow_is_distinct_from_following_an_enabled_parent() {
        let parent = Feedback {
            rainbow: Some(true),
            ..Default::default()
        };
        let mut local: Feedback = serde_json::from_str(r#"{"rainbow":false}"#).unwrap();
        assert_eq!(local.over(parent).rainbow, Some(false));
        assert_eq!(serde_json::to_string(&local).unwrap(), r#"{"rainbow":false}"#);
        local.set(Adjustment::Rainbow, None);
        assert!(local.is_empty());
        assert_eq!(local.over(parent).rainbow, Some(true));
        assert_eq!(serde_json::to_string(&local).unwrap(), "{}");
    }
}
