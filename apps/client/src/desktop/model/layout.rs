//! Prepare uncached layouts off the window thread. The live player owns the only transport.

use urg_client::PreparedView;
use urg_client::audio::Plan;
use urg_client::diagnostics::Event;

use super::Model;
use crate::Field;
use crate::worker::{Wake, Worker};

struct Job {
    field: Field,
    handle: Worker<(PreparedView, Vec<u32>)>,
    retired: bool,
}

// Paired with the player's single alternate view. Model::sync refreshes the clock,
// mix controls and output profile before a cached plan can reach the audio worker.
struct Cached {
    density: Vec<u32>,
    plan: Option<Plan>,
}

#[derive(Default)]
pub(super) struct Layout {
    pub(super) wake: Wake,
    job: Option<Job>,
    requested: Option<Field>,
    other: Option<Cached>,
}

impl Layout {
    pub(super) fn forget_audio(&mut self) {
        if let Some(other) = &mut self.other {
            other.plan = None;
        }
    }

    pub(super) fn retire(&mut self) {
        self.other = None;
        self.requested = None;
        if let Some(job) = &mut self.job {
            job.retired = true;
        }
    }
}

impl Model {
    /// The target can be cleared even before the running job returns.
    pub fn requested_layout(&self) -> Option<Field> {
        self.layout.requested
    }

    pub fn layout_busy(&self) -> bool {
        self.layout.job.is_some()
    }

    /// Prepare the active view again if its effective layout settings changed.
    pub(crate) fn remap_layout(&mut self) {
        let options = self.view_settings().layout_choices();
        let Some(song) = &mut self.song else { return };
        song.player.set_layout(options);
        // The other layout is prepared again when it is next shown, since its options no longer match.
        self.layout.other = None;
        if let Some(job) = &mut self.layout.job {
            job.retired = true;
        }
        // Preserve a pending switch, including when it is waiting on a superseded worker.
        let target = self
            .layout
            .requested
            .take()
            .unwrap_or_else(|| match song.player.view().field() {
                urg_urc::PlayfieldKind::Ring => Field::Ring,
                urg_urc::PlayfieldKind::Lines => Field::Lines,
            });
        self.request_layout(target);
    }

    pub(super) fn request_layout(&mut self, field: Field) {
        let Some(song) = &mut self.song else { return };
        if song.player.view().field() == field.kind() && !song.player.needs_remap() {
            self.layout.requested = None;
            return;
        }
        if self.layout.requested == Some(field) {
            return;
        }
        let Some(request) = song.player.begin_switch(field.kind()) else {
            self.layout.requested = None;
            // A view selected at startup may be cached in the player before its first interactive switch.
            let next = self.layout.other.take().unwrap_or_else(|| Cached {
                density: song.player.view().notes().density(song.bucket),
                plan: None,
            });
            self.switched(next);
            return;
        };
        self.layout.requested = Some(field);
        // A job can be rebuilding this field or preparing the other one. Keep one worker
        // and resolve the newest target as soon as it returns.
        if self.layout.job.is_some() {
            return;
        }
        let bucket = song.bucket;
        let result = self.layout.wake.spawn("urg-layout", move || {
            let ready = request.prepare()?;
            let density = ready.view().notes().density(bucket);
            Ok((ready, density))
        });
        match result {
            Ok(handle) => {
                self.layout.job = Some(Job {
                    field,
                    handle,
                    retired: false,
                })
            }
            Err(error) => self.layout_failed(error.into()),
        }
    }

    pub(super) fn poll_layout(&mut self) -> bool {
        let Some(result) = self.layout.job.as_ref().and_then(|job| job.handle.poll()) else {
            return false;
        };
        self.accept_layout(result)
    }

    fn accept_layout(&mut self, result: anyhow::Result<(PreparedView, Vec<u32>)>) -> bool {
        let Some(job) = self.layout.job.take() else {
            return false;
        };
        let Some(field) = self.layout.requested.take() else {
            return false;
        };
        if job.retired || job.field != field {
            // Retry the latest intent. The old job cannot report an error for another field.
            self.request_layout(field);
            return true;
        }
        let remapping = self
            .song
            .as_ref()
            .is_some_and(|song| song.player.view().field() == field.kind());
        match result {
            Ok((ready, density)) if remapping => {
                if let Some(song) = &mut self.song
                    && song.player.finish_switch(ready)
                {
                    song.density = density;
                    self.plan = None;
                    self.refresh_skin();
                    let at = self.audible();
                    if let Err(error) = self.sync(at, false, true) {
                        self.output_failure(at, error);
                    }
                }
            }
            Ok((ready, density)) => {
                if let Some(song) = &mut self.song
                    && song.player.finish_switch(ready)
                {
                    self.switched(Cached { density, plan: None });
                }
            }
            Err(error) => self.layout_failed(error),
        }
        true
    }

    fn layout_failed(&mut self, error: anyhow::Error) {
        self.layout.requested = None;
        self.logs.record(Event::LoadFailed);
        let message = if error.is::<urg_client::PlayerError>() {
            self.t(
                "无法切换视图，已保留原视图。请检查谱面后重试。",
                "Could not switch views. Kept the previous view. Check the chart and retry.",
            )
        } else {
            self.t(
                "视图准备中断，已保留原视图。请重试。",
                "View preparation stopped. Kept the previous view. Please retry.",
            )
        };
        self.tell(message);
    }

    fn switched(&mut self, next: Cached) {
        let Some(song) = &mut self.song else { return };
        self.layout.other = Some(Cached {
            density: std::mem::replace(&mut song.density, next.density),
            plan: std::mem::replace(&mut self.plan, next.plan),
        });
        self.logs.record(Event::Layout);
        if song.player.view().report().is_some() {
            self.logs.record(Event::Approximation);
        }
        self.refresh_skin();
        // Never restart music or replace a newer seek, loop or mixer change.
        let at = self.audible();
        if let Err(error) = self.sync(at, false, true) {
            self.output_failure(at, error);
        }
    }

    #[cfg(test)]
    pub fn wait_for_layout(&mut self) {
        while let Some(job) = &self.layout.job {
            let result = job.handle.finish();
            self.accept_layout(result);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::{Result, anyhow};
    use clap::Parser;
    use urg_urc::PlayfieldKind;

    use crate::{Language, Options};

    #[test]
    fn hit_and_label_adjustments_share_their_limits_and_follow_independent_sources() -> Result<()> {
        use crate::model::{Action, Setting};
        use urg_client::choices::CHOICES;
        use urg_library::local::{Adjustment, Feedback};

        assert_eq!(CHOICES.feedback.len(), Feedback::ALL.len());
        for (control, expected) in CHOICES.feedback.iter().zip(Feedback::ALL) {
            assert_eq!(control.id, expected);
            use urg_client::choices::FeedbackDefault;
            let initial = control
                .initial
                .unwrap_or_else(|| FeedbackDefault::Units(100 * control.units.unwrap_or(1)));
            assert_eq!(
                initial,
                expected
                    .initial_switch()
                    .map_or(FeedbackDefault::Units(expected.initial()), FeedbackDefault::Switch)
            );
            assert_eq!(control.units.unwrap_or(1), expected.units_per_percent());
            assert_eq!(control.ring.is_some(), expected.available(true));
            assert_eq!(control.line.is_some(), expected.available(false));
            let (min, max) = expected.range();
            assert_eq!(control.range, [min, max]);
        }
        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "adx"])?;
        let mut model = Model::new(&options)?;
        let duration = Setting::Feedback {
            ring: true,
            key: Adjustment::HitDuration,
        };
        let particles = Setting::Feedback {
            ring: false,
            key: Adjustment::Particles,
        };
        model.apply(Action::Scope(duration), false, None)?;
        model.settings.ring_feedback.hit_duration = Some(80);
        assert_eq!(model.view_settings().ring_feedback.hit_duration, Some(100));
        model.apply(Action::Adjust(duration), false, Some(1.0))?;
        model.apply(Action::Scope(particles), false, None)?;
        model.apply(Action::Adjust(particles), false, None)?;
        assert_eq!(model.view_settings().ring_feedback.hit_duration, Some(200));
        assert_eq!(model.view_settings().line_feedback.particles, Some(false));
        assert_eq!(model.settings.line_feedback.particles, None);
        model.apply(Action::Scope(duration), false, None)?;
        assert_eq!(model.view_settings().ring_feedback.hit_duration, Some(80));
        assert_eq!(model.local_scope(duration), Some(false));
        assert_eq!(model.local_scope(particles), Some(true));
        let size = Setting::Feedback {
            ring: false,
            key: Adjustment::LineSize,
        };
        model.apply(Action::Scope(size), false, None)?;
        assert_eq!(model.view_settings().line_feedback.line_size, Some(200));
        model.apply(Action::Adjust(size), false, None)?;
        assert_eq!(model.view_settings().line_feedback.factor(Adjustment::LineSize), 1.005);
        assert_eq!(model.settings.line_feedback.line_size, None);
        model.apply(Action::Adjust(size), false, Some(1.0))?;
        assert_eq!(model.view_settings().line_feedback.line_size, Some(240));
        model.apply(Action::Scope(size), false, None)?;
        assert_eq!(model.view_settings().line_feedback.line_size, None);
        for key in [
            Adjustment::TapSize,
            Adjustment::HoldSize,
            Adjustment::TouchSize,
            Adjustment::SlideSize,
        ] {
            let size = Setting::Feedback { ring: true, key };
            model.apply(Action::Scope(size), false, None)?;
            model.apply(Action::Adjust(size), true, None)?;
            assert_eq!(model.view_settings().ring_feedback.get(key), Some(99));
            model.apply(Action::Adjust(size), false, Some(0.0))?;
            assert_eq!(model.view_settings().ring_feedback.get(key), Some(0));
            assert_eq!(model.settings.ring_feedback.get(key), None);
            model.apply(Action::Scope(size), false, None)?;
            assert_eq!(model.view_settings().ring_feedback.get(key), None);
        }
        let rainbow = Setting::Feedback {
            ring: false,
            key: Adjustment::Rainbow,
        };
        model.apply(Action::Scope(rainbow), false, None)?;
        assert_eq!(model.view_settings().line_feedback.rainbow, Some(false));
        model.apply(Action::Adjust(rainbow), false, None)?;
        assert_eq!(model.view_settings().line_feedback.rainbow, Some(true));
        assert_eq!(model.view_settings().ring_feedback.rainbow, None);
        assert_eq!(model.settings.line_feedback.rainbow, None);
        model.apply(Action::Scope(rainbow), false, None)?;
        assert_eq!(model.view_settings().line_feedback.rainbow, None);
        Ok(())
    }

    #[test]
    fn original_slide_heads_reuse_ring_motion_without_writing_a_duplicate_override() -> Result<()> {
        use crate::model::{Action, Setting};
        use urg_library::local::{Adjustment, SlideStyle};

        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "adx"])?;
        let mut model = Model::new(&options)?;
        let spin = Setting::Feedback {
            ring: true,
            key: Adjustment::StarRotation,
        };
        model.apply(Action::Scope(spin), false, None)?;
        model.apply(Action::Adjust(spin), false, None)?;
        let mut settings = model.view_settings();
        assert_eq!(settings.grade_style(true).feedback.star_rotation, Some(false));
        settings.ring_feedback.tap_size = Some(70);
        settings.ring_feedback.slide_size = Some(80);
        settings.slide_style = SlideStyle::Original;
        let original = settings.grade_style(false).feedback;
        assert_eq!(original.star_rotation, Some(false));
        assert_eq!(original.tap_size, Some(70));
        assert_eq!(original.slide_size, Some(80));
        assert_eq!(settings.line_feedback.star_rotation, None);
        settings.slide_style = SlideStyle::Floating;
        assert_eq!(settings.grade_style(false).feedback, settings.line_feedback);
        model.apply(Action::Scope(spin), false, None)?;
        assert_eq!(model.view_settings().ring_feedback.star_rotation, None);
        Ok(())
    }

    #[test]
    fn group_faders_edit_the_displayed_source_and_keep_the_other_channels() -> Result<()> {
        use crate::model::{Action, Setting};
        use urg_library::local::HitGroup::{Break, Drag};

        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "adx"])?;
        let mut model = Model::new(&options)?;
        let master = model.playback_controls();
        let group = Setting::HitLevel(Break);
        let edit = Action::Adjust(group);
        model.apply(edit, false, Some(0.75))?;
        assert_eq!(model.settings.hit_levels.get(Break), Some(150));
        model.apply(Action::Scope(group), false, None)?;
        assert_eq!(model.library.overrides().hit_levels.get(Break), Some(150));
        model.apply(edit, false, Some(0.0))?;
        model.apply(Action::Adjust(Setting::HitLevel(Drag)), false, Some(1.0))?;
        assert_eq!(model.local_scope(group), Some(true));
        assert_eq!(model.view_settings().hit_levels.get(Break), Some(0));
        assert_eq!(model.settings.hit_levels.get(Drag), Some(200));
        assert_eq!(model.settings.hit_levels.get(Break), Some(150));
        model.apply(Action::Difficulty, false, None)?;
        model.wait_for_difficulty()?;
        assert_eq!(model.local_scope(group), Some(false));
        assert_eq!(model.view_settings().hit_levels.get(Break), Some(150));
        model.apply(edit, true, None)?;
        model.apply(Action::Difficulty, true, None)?;
        model.wait_for_difficulty()?;
        assert_eq!(model.view_settings().hit_levels.get(Break), Some(0));
        model.apply(Action::Scope(group), false, None)?;
        assert!(model.library.overrides().hit_levels.is_empty());
        assert_eq!(model.view_settings().hit_levels.get(Break), Some(145));
        assert_eq!(model.playback_controls(), master);
        Ok(())
    }

    #[test]
    fn loudness_waits_for_pause_and_applies_only_to_the_active_music_fader() -> Result<()> {
        use crate::model::{Action, Setting};
        use crate::song::MusicLevel;
        use std::time::{Duration, Instant};

        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "adx"])?;
        let mut model = Model::new(&options)?;
        let key = Setting::NormalizeMusic;
        let toggle = Action::Adjust(key);
        let scope = Action::Scope(key);
        let volume = Action::Adjust(Setting::Music);
        model.apply(volume, false, Some(0.75))?;
        let original = model.playback_controls();
        assert!(!model.normalizes_music());
        model.apply(toggle, false, None)?;
        assert!(model.settings.normalize_music);
        assert_eq!(model.playback_controls(), original);
        let song = model.song.as_mut().ok_or_else(|| anyhow!("missing demo"))?;
        assert_eq!(song.music_level(), MusicLevel::Analyzing);
        let started = Instant::now();
        while song.music_level() == MusicLevel::Analyzing {
            assert!(started.elapsed() < Duration::from_secs(90));
            song.poll(true);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(song.music_level(), MusicLevel::OnPause);
        assert_eq!(model.playback_controls(), original);
        model.poll();
        let measured = model.playback_controls();
        assert!((measured.music - 0.86382).abs() < 0.001);
        assert_eq!(measured.hits, original.hits);
        assert_eq!(measured.guide, original.guide);
        assert_eq!(model.settings.controls.music, 0.75);

        model.apply(Action::Adjust(Setting::ChartMusic), false, Some(0.4))?;
        assert!((model.playback_controls().music - 0.63347).abs() < 0.001);
        model.apply(Action::ResetChartMusic, false, None)?;
        model.apply(volume, false, Some(0.99))?;
        assert_eq!(model.playback_controls().music, 1.0);
        model.apply(volume, false, Some(0.0))?;
        assert_eq!(model.playback_controls().music, 0.0);
        model.apply(volume, false, Some(0.75))?;
        model.apply(scope, false, None)?;
        model.apply(toggle, false, None)?;
        assert_eq!(model.library.overrides().normalize_music, Some(false));
        assert!(model.settings.normalize_music);
        assert_eq!(model.playback_controls(), original);
        model.apply(Action::Difficulty, false, None)?;
        model.wait_for_difficulty()?;
        assert_eq!(model.local_scope(key), Some(false));
        assert_eq!(model.playback_controls(), measured);
        model.apply(Action::Difficulty, true, None)?;
        model.wait_for_difficulty()?;
        assert_eq!(model.playback_controls(), original);
        model.apply(scope, false, None)?;
        assert_eq!(model.playback_controls(), measured);
        Ok(())
    }

    #[test]
    fn chart_music_changes_only_the_track_and_respects_profile_mute_and_difficulty() -> Result<()> {
        use crate::model::{Action, Setting};

        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "adx"])?;
        let mut model = Model::new(&options)?;
        let music = Action::Adjust(Setting::Music);
        let chart = Action::Adjust(Setting::ChartMusic);
        model.apply(music, false, Some(0.75))?;
        let original = model.playback_controls();
        model.apply(chart, false, Some(0.25))?;
        assert_eq!(model.chart_music(), -50);
        let quieter = model.playback_controls();
        assert_eq!(quieter.music, 0.25);
        assert_eq!(quieter.hits, original.hits);
        assert_eq!(quieter.guide, original.guide);
        model.apply(music, false, Some(0.25))?;
        assert_eq!(model.playback_controls().music, 0.0);
        model.apply(chart, false, Some(1.0))?;
        assert_eq!(model.playback_controls().music, 1.0);
        model.apply(music, false, Some(0.0))?;
        assert_eq!(model.playback_controls().music, 0.0);
        model.apply(chart, true, None)?;
        assert_eq!(model.chart_music(), 95);
        model.apply(Action::Difficulty, false, None)?;
        model.wait_for_difficulty()?;
        assert_eq!(model.chart_music(), 0);
        model.apply(music, false, Some(0.5))?;
        assert_eq!(model.playback_controls().music, 0.5);
        model.apply(Action::Difficulty, true, None)?;
        model.wait_for_difficulty()?;
        assert_eq!(model.chart_music(), 95);
        model.apply(Action::ResetChartMusic, false, None)?;
        assert_eq!(model.library.overrides().music_offset, None);
        assert_eq!(model.playback_controls().music, 0.5);
        Ok(())
    }

    #[test]
    fn chart_background_is_shared_across_fields_but_never_across_difficulties() -> Result<()> {
        use crate::model::{Action, Setting};

        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "adx"])?;
        let mut model = Model::new(&options)?;
        model.apply(Action::Adjust(Setting::Brightness), false, Some(0.34))?;
        model.apply(Action::Scope(Setting::Brightness), false, None)?;
        model.apply(Action::Adjust(Setting::Brightness), false, Some(0.0))?;
        assert!(!model.view_settings().video_enabled());
        assert_eq!(model.settings.brightness, 34.0);
        model.apply(Action::Adjust(Setting::Brightness), false, Some(0.77))?;
        assert!(model.view_settings().video_enabled());
        model.apply(Action::Adjust(Setting::SkipVideo), false, None)?;
        assert!(model.settings.video);
        model.request_layout(Field::Lines);
        model.wait_for_layout();
        assert_eq!(model.view_settings().brightness, 77.0);
        assert!(!model.view_settings().video_enabled());
        model.apply(Action::Difficulty, false, None)?;
        model.wait_for_difficulty()?;
        assert!(model.view_settings().video_enabled());
        assert_eq!(model.view_settings().brightness, 34.0);
        model.apply(Action::Difficulty, true, None)?;
        model.wait_for_difficulty()?;
        assert!(!model.view_settings().video_enabled());
        assert_eq!(model.view_settings().brightness, 77.0);
        model.apply(Action::Adjust(Setting::Video), false, None)?;
        model.apply(Action::Adjust(Setting::SkipVideo), false, None)?;
        assert!(!model.view_settings().video_enabled());
        model.apply(Action::Scope(Setting::Brightness), false, None)?;
        assert_eq!(model.view_settings().brightness, 34.0);
        Ok(())
    }

    #[test]
    fn typed_ring_motion_uses_signed_offsets_and_does_not_reopen_the_view() -> Result<()> {
        use crate::editor::Edit;
        use crate::model::{Action, Setting, Speed};

        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "adx"])?;
        let mut model = Model::new(&options)?;
        let original = model.song.as_ref().unwrap().player.frame_at(68.25);
        let defaults = urg_renderer::ring::RingSettings::default();
        assert_eq!(model.speed(Speed::Growth), defaults.appear_rate);
        assert_eq!(model.speed(Speed::SlideFade), 1000.0 * defaults.slide_fade_in_offset);
        for (which, text, expected) in [(Speed::Growth, "0,337", 0.337), (Speed::SlideFade, "-148.5", -149.0)] {
            model.apply(Action::Scope(which.setting().unwrap()), false, None)?;
            model.edit_speed(which, false);
            model.edit_speed_text(Edit::Insert(text));
            assert_eq!(model.shown_speed(which), expected);
            model.commit_speed()?;
            assert_eq!(model.speed(which), expected);
            model.edit_speed(which, false);
            model.step_speed(-1)?;
            assert_eq!(model.speed(which), which.moved(expected, -1));
            model.cancel_speed()?;
            assert_eq!(model.speed(which), expected);
        }
        let style = model.view_settings().grade_style(true);
        assert_eq!(style.appear_rate, Some(0.337));
        assert_eq!(style.slide_fade_ms, Some(-149));
        model.apply(Action::Adjust(Setting::SlideFadeMs), false, Some(0.0))?;
        assert_eq!(model.speed(Speed::SlideFade), -5000.0);
        model.apply(Action::Adjust(Setting::SlideFadeMs), false, Some(1.0))?;
        assert_eq!(model.speed(Speed::SlideFade), 5000.0);
        model.apply(Action::Scope(Setting::SlideFadeMs), false, None)?;
        assert_eq!(model.speed(Speed::SlideFade), 0.0);
        assert_eq!(model.speed(Speed::Growth), 0.337);
        model.apply(Action::Scope(Setting::AppearRate), false, None)?;
        assert_eq!(model.speed(Speed::Growth), defaults.appear_rate);
        assert_eq!(model.song.as_ref().unwrap().player.frame_at(68.25), original);
        Ok(())
    }

    #[test]
    fn ring_grade_sliders_restore_the_effective_value_after_dropping_an_override() -> Result<()> {
        use crate::model::{Action, Setting};

        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "adx"])?;
        let mut model = Model::new(&options)?;
        let outer = Setting::OuterDistance;
        let inner = Setting::InnerDistance;
        model.apply(Action::Adjust(outer), false, Some(0.71))?;
        model.apply(Action::Scope(outer), false, None)?;
        model.apply(Action::Adjust(outer), false, Some(0.0))?;
        model.apply(Action::Adjust(inner), true, None)?;
        assert_eq!(model.settings.outer_distance, 71);
        assert_eq!(model.view_settings().outer_distance, 0);
        assert_eq!(model.local_scope(outer), Some(true));
        assert_eq!(model.view_settings().inner_distance, 95);
        model.apply(Action::Scope(outer), false, None)?;
        assert_eq!(model.view_settings().outer_distance, 71);
        assert_eq!(model.view_settings().inner_distance, 95);
        Ok(())
    }

    #[test]
    fn each_grade_filter_follows_only_its_own_scope_without_remapping_the_chart() -> Result<()> {
        use crate::model::{Action, Setting};
        use urg_library::local::RingFilter;

        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "adx", "--at", "28.21"])?;
        let mut model = Model::new(&options)?;
        for key in [
            Setting::NoteFilter,
            Setting::TouchFilter,
            Setting::SlideFilter,
            Setting::BreakFilter,
            Setting::FastLate,
            Setting::BreakFastLate,
            Setting::LineFilter,
            Setting::LineFade,
            Setting::AreaFeedback,
            Setting::TouchRadius,
            Setting::SensorStyle,
            Setting::RingPrimary,
            Setting::RingSecondary,
            Setting::RingCenter,
            Setting::SlideSpacing,
            Setting::LineIndicator,
            Setting::LineMirror,
            Setting::LineAspect,
            Setting::CoverBlur,
        ] {
            let action = Action::Adjust(key);
            let original = model.menu_choices(action);
            assert!(original.is_some());
            model.apply(Action::Scope(key), false, None)?;
            assert_eq!(model.local_scope(key), Some(true));
            model.apply(action, false, None)?;
            assert_ne!(model.menu_choices(action), original);
            assert_eq!(model.settings.note_filter, RingFilter::All);
            assert_eq!(model.settings.fast_late, RingFilter::Off);
            model.apply(Action::Scope(key), false, None)?;
            assert_eq!(model.menu_choices(action), original);
            assert!(model.layout.requested.is_none());
        }
        let song = model.song.as_ref().ok_or_else(|| anyhow!("missing preview"))?;
        assert_eq!(song.player.frame(model.clock()).seconds, 28.21);
        Ok(())
    }

    #[test]
    fn a_later_layout_request_preserves_the_latest_native_ring_orientation_and_position() -> Result<()> {
        use crate::model::{Action, Setting};
        use anyhow::Context;
        use urg_library::local::Mirror;

        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "adx", "--at", "28.21"])?;
        let mut model = Model::new(&options)?;
        let check = |model: &Model, field| -> Result<_> {
            let player = &model.song.as_ref().context("preview")?.player;
            assert_eq!(player.view().field(), field);
            assert!(
                !player.needs_remap(),
                "the visible field must use the latest preferences"
            );
            assert_eq!(player.frame(model.clock()).seconds, 28.21);
            Ok(player.frame_at(28.21))
        };
        let before = check(&model, PlayfieldKind::Ring)?;
        let mirror = Setting::RingMirror;
        model.apply(Action::Scope(mirror), false, None)?;
        model.apply(Action::Adjust(mirror), false, None)?;
        assert!(model.layout_busy());
        model.apply(Action::Adjust(Setting::RingRotation), false, None)?;
        // Clicking the already visible field must not discard its pending orientation.
        model.request_layout(Field::Ring);
        model.wait_for_layout();
        assert_eq!(model.settings.ring_mirror, Mirror::Off);
        assert_eq!(model.view_settings().ring_mirror, Mirror::Horizontal);
        assert_eq!(model.settings.ring_rotation.steps(), 1);
        let after = check(&model, PlayfieldKind::Ring)?;
        assert_ne!(after.picture, before.picture);
        assert_eq!(after.demo, before.demo);

        // A new target arriving after a superseded job must win over that job's original purpose.
        model.apply(Action::Scope(mirror), false, None)?;
        model.apply(Action::Adjust(Setting::RingRotation), true, None)?;
        model.request_layout(Field::Lines);
        model.wait_for_layout();
        check(&model, PlayfieldKind::Lines)?;
        model.request_layout(Field::Ring);
        model.wait_for_layout();
        assert!(check(&model, PlayfieldKind::Ring)? == before);
        Ok(())
    }

    #[test]
    fn switching_slide_styles_keeps_each_flick_choice_and_the_same_playback_position() -> Result<()> {
        use crate::model::{Action, Setting};
        use anyhow::Context;
        use urg_client::{SlidePreview, Sound};
        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "adx", "--at", "68.25"])?;
        let mut model = Model::new(&options)?;
        model.request_layout(Field::Lines);
        model.wait_for_layout();
        let check = |model: &Model, mode| -> Result<_> {
            let player = &model.song.as_ref().context("preview")?.player;
            assert_eq!(player.view().field(), PlayfieldKind::Lines);
            assert_eq!(player.frame(model.clock()).seconds, 68.25);
            assert_eq!(player.slide_preview(), mode);
            let cues = player.view().cues();
            Ok((cues, player.view().demo().at(68.25).combo))
        };
        let (paths, before) = check(&model, SlidePreview::Track)?;
        let fan = paths
            .iter()
            .find(|c| c.sound == Sound::Path && (68.2..68.25).contains(&c.start))
            .context("fan")?;
        model.apply(Action::Scope(Setting::PathFlick), false, None)?;
        model.apply(Action::Adjust(Setting::PathFlick), false, None)?;
        model.wait_for_layout();
        let (flicks, after) = check(&model, SlidePreview::StartFlick)?;
        assert_eq!(after, before + 1);
        assert!(
            flicks
                .iter()
                .any(|c| c.start == fan.start && c.judged == fan.start && c.sound == Sound::Flick)
        );
        assert_eq!(model.local_scope(Setting::SlideStyle), Some(false));
        assert_eq!(model.local_scope(Setting::PathFlick), Some(true));
        model.apply(Action::Adjust(Setting::SlideStyle), true, None)?;
        model.wait_for_layout();
        assert_eq!(model.slide_flick_setting(), Some(Setting::DragFlick));
        let (drags, _) = check(&model, SlidePreview::Independent)?;
        assert!(drags.len() > paths.len());
        model.apply(Action::Adjust(Setting::DragFlick), false, None)?;
        model.wait_for_layout();
        let (heads, _) = check(&model, SlidePreview::Independent)?;
        assert!(
            heads
                .iter()
                .any(|c| c.sound == Sound::Flick && (67.65..67.67).contains(&c.start))
        );
        model.apply(Action::Adjust(Setting::SlideStyle), false, None)?;
        model.wait_for_layout();
        assert_eq!(check(&model, SlidePreview::StartFlick)?, (flicks, after));
        model.apply(Action::Scope(Setting::PathFlick), false, None)?;
        model.wait_for_layout();
        assert_eq!(check(&model, SlidePreview::Track)?, (paths, before));
        Ok(())
    }

    #[test]
    fn unary_flicks_and_drags_use_the_selected_ring_mapping_without_rewriting_the_source() -> Result<()> {
        use crate::model::{Action, Setting};
        use anyhow::Context;
        use urg_urc::ring::RingNoteKind;

        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "pez", "--at", "18"])?;
        let mut model = Model::new(&options)?;
        let source = model.song.as_ref().context("source")?.player.view().demo().clone();
        let ring = |model: &Model| -> Result<_> {
            let player = &model.song.as_ref().context("preview")?.player;
            assert_eq!(player.view().field(), PlayfieldKind::Ring);
            assert!(player.view().report().is_some());
            assert!(!player.is_playing(model.clock()));
            assert_eq!(player.frame(model.clock()).seconds, 18.0);
            let (converted, _) = player.source().convert(PlayfieldKind::Ring, player.mapping())?;
            let notes = converted.document().charts[0]
                .ring
                .as_ref()
                .context("ring")?
                .notes
                .clone();
            Ok(notes)
        };
        model.request_layout(Field::Ring);
        model.wait_for_layout();
        let notes = ring(&model)?;
        let pair = notes.iter().filter(|n| n.beat.to_f64() == 53.5).collect::<Vec<_>>();
        assert_eq!(pair.len(), 2, "{pair:?}");
        for (number, flags) in [(3, false), (6, true)] {
            let note = pair
                .iter()
                .find(|n| matches!(n.kind, RingNoteKind::Tap { key, .. } if key.number() == number))
                .context("simultaneous Tap and mapped Flick")?;
            assert_eq!((note.modifiers.is_break, note.modifiers.is_ex), (flags, flags));
        }
        let head = notes.iter().find(|n| n.beat.to_f64() == 22.5).context("merged head")?;
        assert!(
            matches!(&head.kind, RingNoteKind::Slide { tracks, .. } if tracks.len() == 1),
            "{head:?}"
        );
        let hits = |model: &Model| -> Result<usize> {
            Ok(model.song.as_ref().context("demo")?.player.view().demo().hits().len())
        };
        let merged = hits(&model)?;
        model.apply(Action::Adjust(Setting::TouchLine), false, None)?;
        assert!(!model.layout_busy(), "Touch placement does not change a generated ring");
        assert_eq!(hits(&model)?, merged);
        for key in [Setting::RingDrags, Setting::RingFlicks] {
            model.apply(Action::Scope(key), false, None)?;
            assert_eq!(model.local_scope(key), Some(true));
            model.apply(Action::Adjust(key), false, None)?;
        }
        model.wait_for_layout();
        assert!(hits(&model)? > merged);
        let split = ring(&model)?;
        for beat in [22.75, 23.0, 23.5] {
            assert!(
                split.iter().any(|n| n.beat.to_f64() == beat
                    && n.modifiers.is_ex
                    && matches!(n.kind, RingNoteKind::Tap { .. })),
                "{beat}"
            );
        }
        assert!(
            split
                .iter()
                .any(|n| n.beat.to_f64() == 53.5 && n.modifiers.is_break && !n.modifiers.is_ex)
        );
        assert_eq!(
            model.settings.layout_choices().mapping.drags,
            urg_converter::DragMapping::Slide
        );
        // Cycle past EX and ordinary Taps to keep a Flick on a key, and then on its original line.
        // Exercise the worker queue while two independent per-chart choices change in succession.
        for _ in 0..2 {
            model.apply(Action::Adjust(Setting::RingFlicks), false, None)?;
        }
        for on_key in [true, false] {
            for key in [Setting::RingDrags, Setting::RingFlicks] {
                model.apply(Action::Adjust(key), false, None)?;
            }
            model.wait_for_layout();
            let player = &model.song.as_ref().context("retained gestures")?.player;
            assert_eq!(hits(&model)?, source.hits().len());
            assert_eq!(player.frame(model.clock()).seconds, 18.0);
            assert!(!player.is_playing(model.clock()));
            for kind in [urg_urc::line::LineNoteKind::Drag, urg_urc::line::LineNoteKind::Flick] {
                let mut retained = player
                    .view()
                    .demo()
                    .hits()
                    .iter()
                    .filter_map(|hit| player.view().ring_gesture(hit.id))
                    .filter(|action| action.kind == kind)
                    .peekable();
                assert!(retained.peek().is_some());
                assert!(retained.all(|action| action.key.is_some() == on_key));
            }
        }
        for key in [Setting::RingDrags, Setting::RingFlicks] {
            model.apply(Action::Scope(key), false, None)?;
        }
        model.wait_for_layout();
        assert_eq!(ring(&model)?, notes);
        assert_eq!(hits(&model)?, merged);
        model.request_layout(Field::Lines);
        model.wait_for_layout();
        let native = &model.song.as_ref().context("source again")?.player;
        assert!(native.view().report().is_none());
        assert_eq!(native.view().demo(), &source);
        Ok(())
    }

    #[test]
    fn the_touch_line_setting_lands_converging_touches_on_the_line_of_the_shown_view() -> Result<()> {
        use anyhow::Context;
        use urg_client::Picture;

        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "adx", "--chart", "master"])?;
        let mut model = Model::new(&options)?;
        model.request_layout(Field::Lines);
        model.wait_for_layout();
        let converging = |model: &Model| -> Result<usize> {
            let song = model.song.as_ref().context("song")?;
            assert_eq!(song.player.view().field(), PlayfieldKind::Lines);
            let Picture::Lines { field, .. } = song.player.frame_at(37.6).picture else {
                return Err(anyhow!("a falling view"));
            };
            // A converging Touch is drawn from its pieces where it is (D806).
            let view = song.player.view();
            Ok(field
                .notes
                .iter()
                .filter(|note| view.touch_piece(note.id).is_some())
                .count())
        };
        assert!(converging(&model)? > 0, "Touches converge where they are by default");
        model.perform(
            crate::model::Action::Adjust(crate::model::Setting::TouchLine),
            false,
            None,
        )?;
        assert!(model.layout_busy());
        model.wait_for_layout();
        assert!(model.settings.touch_line);
        assert_eq!(converging(&model)?, 0, "the shown view was prepared again");
        let song = model.song.as_ref().context("song")?;
        assert_eq!(song.density, song.player.view().notes().density(song.bucket));
        // Going to the ring and back keeps the choice.
        model.request_layout(Field::Ring);
        model.wait_for_layout();
        model.request_layout(Field::Lines);
        model.wait_for_layout();
        assert_eq!(converging(&model)?, 0);
        model.perform(
            crate::model::Action::Adjust(crate::model::Setting::TouchLine),
            false,
            None,
        )?;
        model.wait_for_layout();
        assert!(converging(&model)? > 0);
        // Two changes before the view is ready leave it as the setting says, not as the first change said.
        for _ in 0..2 {
            model.perform(
                crate::model::Action::Adjust(crate::model::Setting::TouchLine),
                false,
                None,
            )?;
        }
        assert!(!model.settings.touch_line);
        model.wait_for_layout();
        assert!(converging(&model)? > 0, "the view follows the last change");
        Ok(())
    }

    #[test]
    fn returning_to_a_layout_reuses_only_its_own_density_and_notes() -> Result<()> {
        use anyhow::Context;
        use urg_client::audio::{Controls, Mixer, Plan};
        use urg_wasm::{Chart, Format};

        // Give the two native views different cue lists, independent of mapping heuristics.
        let source = Chart::read(b"&title=Dual\n&inote_5=(120){4},1,,E\n", None)?;
        let (converted, _) = source.convert(PlayfieldKind::Lines, &urg_converter::Options::default())?;
        let mut document = converted.document().clone();
        for line in &mut document.charts[0].lines.as_mut().context("native lines")?.lines {
            line.notes.clear();
        }
        let bytes = Chart::from_document(document).export(Format::Urc, None)?.0;
        let root = tempfile::tempdir()?;
        let file = root.path().join("dual.urc");
        std::fs::write(&file, bytes)?;

        for start in ["ring", "lines"] {
            let options = Options::try_parse_from([
                "urg-player",
                "--temporary",
                "--view",
                start,
                file.to_str().context("file")?,
            ])?;
            let mut model = Model::new(&options)?;
            let first = if start == "ring" { Field::Ring } else { Field::Lines };
            let other = if first == Field::Ring {
                Field::Lines
            } else {
                Field::Ring
            };
            let mut original = None;
            for (index, field) in [first, other, first, other, first].into_iter().enumerate() {
                model.request_layout(field);
                model.wait_for_layout();
                let song = model.song.as_mut().context("song")?;
                assert_eq!(song.player.view().field(), field.kind());
                assert_eq!(song.density, song.player.view().notes().density(song.bucket));
                if field == first {
                    let storage = song.density.as_ptr();
                    assert_eq!(storage, *original.get_or_insert(storage));
                }
                if index < 2 {
                    assert!(model.plan.is_none());
                    model.plan = Some(Plan::new(&song.player, Controls::default()));
                }
                // The device path always refreshes the current clock and gains before sending.
                let plan = model.plan.as_mut().context("missing cached audio plan")?;
                song.player.seek(0.0, 0.5)?;
                song.player.set_loop(0.0, Some((0.5, 0.5625)))?;
                song.player.play(0.0);
                plan.update(&song.player, Controls::default());
                let mut mixer = Mixer::new(None, 8000)?;
                mixer.apply(plan.clone(), 0.0)?;
                let mut frames = [[0.0; 2]; 1000];
                mixer.render(&mut frames)?;
                assert_eq!(frames[..500], frames[500..]);
                assert_eq!(frames.iter().any(|frame| frame[0] != 0.0), field == Field::Ring);
            }
        }
        Ok(())
    }

    #[test]
    fn switching_difficulties_never_reuses_another_charts_layout_plan() -> Result<()> {
        use crate::model::Action;
        use anyhow::Context;
        use urg_client::audio::{Controls, Plan};

        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "adx"])?;
        let mut model = Model::new(&options)?;
        let song = model.song.as_ref().context("song")?;
        let id = song.player.id().to_owned();
        model.plan = Some(Plan::new(&song.player, Controls::default()));
        model.request_layout(Field::Lines);
        model.wait_for_layout();
        model.apply(Action::Difficulty, false, None)?;
        model.wait_for_difficulty()?;
        assert_ne!(model.song.as_ref().context("song")?.player.id(), id);
        for field in [Field::Lines, Field::Ring] {
            model.request_layout(field);
            model.wait_for_layout();
            let song = model.song.as_ref().context("new song")?;
            assert!(model.plan.is_none());
            assert_eq!(song.density, song.player.view().notes().density(song.bucket));
        }
        Ok(())
    }

    #[test]
    fn failed_layout_preserves_the_preview_and_a_cancelled_failure_is_not_shown() -> Result<()> {
        let mut model = Model::new(&Options::try_parse_from(["urg-player", "--demo", "adx"])?)?;
        let original = model
            .song
            .as_ref()
            .ok_or_else(|| anyhow!("song"))?
            .player
            .frame_at(68.25);
        for (lang, interrupted, expected) in [
            (Language::Chinese, false, Some("无法切换视图")),
            (Language::English, false, Some("Could not switch views")),
            (Language::Chinese, true, Some("视图准备中断")),
            (Language::English, true, Some("View preparation stopped")),
            (Language::English, false, None),
            (Language::Chinese, true, None),
        ] {
            model.settings.language = lang;
            model.notice = None;
            model.layout.requested = Some(Field::Lines);
            model.layout.job = Some(Job {
                field: Field::Lines,
                handle: model.layout.wake.spawn("layout-error", move || {
                    if interrupted {
                        Err(anyhow!("worker interrupted"))
                    } else {
                        Err(urg_client::PlayerError::NoPlayfield("private title".into()).into())
                    }
                })?,
                retired: false,
            });
            if expected.is_none() {
                model.request_layout(Field::Ring);
            }
            model.wait_for_layout();
            if let Some(text) = expected {
                let message = &model.notice.as_ref().ok_or_else(|| anyhow!("missing notice"))?.0;
                assert!(message.contains(text));
                assert!(!message.contains("private title"));
            } else {
                assert!(model.notice.is_none());
            }
            let song = model.song.as_ref().ok_or_else(|| anyhow!("kept song"))?;
            assert_eq!(song.player.frame_at(68.25), original);
        }
        model.request_layout(Field::Lines);
        model.wait_for_layout();
        let song = model.song.as_ref().ok_or_else(|| anyhow!("retry"))?;
        assert_eq!(song.player.view().field(), PlayfieldKind::Lines);
        Ok(())
    }
}
