//! Note speeds set with a slider and a typed value (D813): the ring's tap and touch speeds and the falling view's
//! multiplier, each kept on its own. The music speed takes a typed value beside its list in the same way (D814).

use anyhow::{Context, Result};
use urg_client::choices::{CHOICES, Stepper};
use urg_library::local::ViewOverrides;

use super::{Action, Model, Setting, Settings};
use crate::editor::{Change, Edit, Editor};

/// Numeric playback and note motion controls that share the typed speed editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speed {
    /// The ring's tap speed, as MajdataPlay's setting.
    Ring,
    /// The ring's touch speed, as MajdataPlay's setting.
    Touch,
    /// The falling view's multiplier.
    Lines,
    /// Growth per unit of travel before a ring head leaves the center.
    Growth,
    /// Milliseconds to delay the start of the ring path's fade.
    SlideFade,
    /// The music speed, picked from a list or typed.
    Rate,
}

impl Speed {
    pub fn setting(self) -> Option<Setting> {
        match self {
            Self::Ring => Some(Setting::RingSpeed),
            Self::Touch => Some(Setting::TouchSpeed),
            Self::Lines => Some(Setting::NoteSpeed),
            Self::Growth => Some(Setting::AppearRate),
            Self::SlideFade => Some(Setting::SlideFadeMs),
            Self::Rate => None,
        }
    }

    pub fn stepper(self) -> Stepper {
        match self {
            Self::Ring | Self::Touch => CHOICES.ring_speed,
            Self::Lines => CHOICES.scroll,
            Self::Growth => CHOICES.appear_rate,
            Self::SlideFade => CHOICES.slide_fade_ms,
            Self::Rate => CHOICES.rate,
        }
    }

    /// The value `steps` steps from `value`: a listed rate for the music speed, a step for the others.
    pub fn moved(self, value: f64, steps: i32) -> f64 {
        match self {
            Self::Rate => CHOICES.moved_rate(value, steps, false),
            _ => self.stepper().moved(value, steps),
        }
    }

    /// How the value reads: the ring's speeds as numbers, the multiplier with a times sign.
    pub fn label(self, value: f64) -> String {
        match self {
            Self::Lines => format!("×{value:.2}"),
            Self::Rate => super::menu::rate_label(value),
            Self::SlideFade => format!("{value:+.0} ms"),
            _ => value_text(self, value),
        }
    }
}

/// The longest typed value: four digits, a point and two decimals.
const MAX_CHARS: usize = 7;

/// A speed being typed, with its slider shown above the player's speed button when `popup` is set.
pub struct SpeedEdit {
    pub which: Speed,
    pub text: String,
    pub editor: Editor,
    /// The value when the edit began, which Esc and an unreadable value go back to.
    pub original: f64,
    pub popup: bool,
}

impl Model {
    /// Keep the persisted profile global. Resolve only when applying a view or showing a control.
    pub fn view_settings(&self) -> Settings {
        let prefs = self.library.overrides();
        Settings {
            normalize_music: self.normalizes_music(),
            brightness: prefs.brightness.unwrap_or(self.settings.brightness),
            video: self.settings.video && !prefs.skip_video.unwrap_or(false),
            ring_speed: prefs.ring_speed.unwrap_or(self.settings.ring_speed),
            touch_speed: prefs.touch_speed.unwrap_or(self.settings.touch_speed),
            scroll: prefs.scroll.unwrap_or(self.settings.scroll),
            appear_rate: prefs.appear_rate.unwrap_or(self.settings.appear_rate),
            slide_fade_ms: prefs.slide_fade_ms.unwrap_or(self.settings.slide_fade_ms),
            touch_line: prefs.touch_line.unwrap_or(self.settings.touch_line),
            break_flick: prefs.break_flick.unwrap_or(self.settings.break_flick),
            all_break: prefs.all_break.unwrap_or(self.settings.all_break),
            all_ex: prefs.all_ex.unwrap_or(self.settings.all_ex),
            all_touch: prefs.all_touch.unwrap_or(self.settings.all_touch),
            ring_flicks: prefs.ring_flicks.unwrap_or(self.settings.ring_flicks),
            ring_drags: prefs.ring_drags.unwrap_or(self.settings.ring_drags),
            ring_lanes: prefs.ring_lanes.unwrap_or(self.settings.ring_lanes),
            ring_rotation: prefs.ring_rotation.unwrap_or(self.settings.ring_rotation),
            ring_mirror: prefs.ring_mirror.unwrap_or(self.settings.ring_mirror),
            slide_style: prefs.slide_style.unwrap_or(self.settings.slide_style),
            path_flick: prefs.path_flick.unwrap_or(self.settings.path_flick),
            drag_flick: prefs.drag_flick.unwrap_or(self.settings.drag_flick),
            ring_grade: prefs.ring_grade.unwrap_or(self.settings.ring_grade),
            line_grade: prefs.line_grade.unwrap_or(self.settings.line_grade),
            perfect_label: prefs.perfect_label.unwrap_or(self.settings.perfect_label),
            break_label: prefs.break_label.unwrap_or(self.settings.break_label),
            hold_label: prefs.hold_label.unwrap_or(self.settings.hold_label),
            note_filter: prefs.note_filter.unwrap_or(self.settings.note_filter),
            touch_filter: prefs.touch_filter.unwrap_or(self.settings.touch_filter),
            slide_filter: prefs.slide_filter.unwrap_or(self.settings.slide_filter),
            break_filter: prefs.break_filter.unwrap_or(self.settings.break_filter),
            fast_late: prefs.fast_late.unwrap_or(self.settings.fast_late),
            break_fast_late: prefs.break_fast_late.unwrap_or(self.settings.break_fast_late),
            line_filter: prefs.line_filter.unwrap_or(self.settings.line_filter),
            line_fade: prefs.line_fade.unwrap_or(self.settings.line_fade),
            area_feedback: prefs.area_feedback.unwrap_or(self.settings.area_feedback),
            touch_radius: prefs.touch_radius.unwrap_or(self.settings.touch_radius),
            sensor_style: prefs.sensor_style.unwrap_or(self.settings.sensor_style),
            ring_primary: prefs.ring_primary.unwrap_or(self.settings.ring_primary),
            ring_secondary: prefs.ring_secondary.unwrap_or(self.settings.ring_secondary),
            ring_center: prefs.ring_center.unwrap_or(self.settings.ring_center),
            slide_spacing: prefs.slide_spacing.unwrap_or(self.settings.slide_spacing),
            line_indicator: prefs.line_indicator.unwrap_or(self.settings.line_indicator),
            line_mirror: prefs.line_mirror.unwrap_or(self.settings.line_mirror),
            line_aspect: prefs.line_aspect.unwrap_or(self.settings.line_aspect),
            cover_blur: prefs.cover_blur.unwrap_or(self.settings.cover_blur),
            outer_distance: prefs.outer_distance.unwrap_or(self.settings.outer_distance),
            inner_distance: prefs.inner_distance.unwrap_or(self.settings.inner_distance),
            ring_feedback: prefs.ring_feedback.over(self.settings.ring_feedback),
            hit_levels: prefs.hit_levels.over(self.settings.hit_levels),
            line_feedback: prefs.line_feedback.over(self.settings.line_feedback),
            ..self.settings
        }
    }

    /// None means the current page or setting has no chart-specific target.
    pub fn local_scope(&self, key: Setting) -> Option<bool> {
        let prefs = self.library.active()?.overrides();
        Some(match key {
            Setting::RingSpeed => prefs.ring_speed.is_some(),
            Setting::TouchSpeed => prefs.touch_speed.is_some(),
            Setting::NoteSpeed => prefs.scroll.is_some(),
            Setting::AppearRate => prefs.appear_rate.is_some(),
            Setting::SlideFadeMs => prefs.slide_fade_ms.is_some(),
            Setting::NormalizeMusic => prefs.normalize_music.is_some(),
            Setting::HitLevel(group) => prefs.hit_levels.get(group).is_some(),
            Setting::Brightness => prefs.brightness.is_some(),
            Setting::TouchLine => prefs.touch_line.is_some(),
            Setting::BreakFlick => prefs.break_flick.is_some(),
            Setting::AllBreak => prefs.all_break.is_some(),
            Setting::AllEx => prefs.all_ex.is_some(),
            Setting::AllTouch => prefs.all_touch.is_some(),
            Setting::RingFlicks => prefs.ring_flicks.is_some(),
            Setting::RingDrags => prefs.ring_drags.is_some(),
            Setting::RingLanes => prefs.ring_lanes.is_some(),
            Setting::RingRotation => prefs.ring_rotation.is_some(),
            Setting::RingMirror => prefs.ring_mirror.is_some(),
            Setting::SlideStyle => prefs.slide_style.is_some(),
            Setting::PathFlick => prefs.path_flick.is_some(),
            Setting::DragFlick => prefs.drag_flick.is_some(),
            Setting::RingGrade => prefs.ring_grade.is_some(),
            Setting::LineGrade => prefs.line_grade.is_some(),
            Setting::PerfectLabel => prefs.perfect_label.is_some(),
            Setting::BreakLabel => prefs.break_label.is_some(),
            Setting::HoldLabel => prefs.hold_label.is_some(),
            Setting::NoteFilter => prefs.note_filter.is_some(),
            Setting::TouchFilter => prefs.touch_filter.is_some(),
            Setting::SlideFilter => prefs.slide_filter.is_some(),
            Setting::BreakFilter => prefs.break_filter.is_some(),
            Setting::FastLate => prefs.fast_late.is_some(),
            Setting::BreakFastLate => prefs.break_fast_late.is_some(),
            Setting::LineFilter => prefs.line_filter.is_some(),
            Setting::LineFade => prefs.line_fade.is_some(),
            Setting::AreaFeedback => prefs.area_feedback.is_some(),
            Setting::TouchRadius => prefs.touch_radius.is_some(),
            Setting::SensorStyle => prefs.sensor_style.is_some(),
            Setting::RingPrimary => prefs.ring_primary.is_some(),
            Setting::RingSecondary => prefs.ring_secondary.is_some(),
            Setting::RingCenter => prefs.ring_center.is_some(),
            Setting::SlideSpacing => prefs.slide_spacing.is_some(),
            Setting::LineIndicator => prefs.line_indicator.is_some(),
            Setting::LineMirror => prefs.line_mirror.is_some(),
            Setting::LineAspect => prefs.line_aspect.is_some(),
            Setting::CoverBlur => prefs.cover_blur.is_some(),
            Setting::OuterDistance => prefs.outer_distance.is_some(),
            Setting::InnerDistance => prefs.inner_distance.is_some(),
            Setting::Feedback { ring, key } => (if ring { prefs.ring_feedback } else { prefs.line_feedback })
                .get(key)
                .is_some(),
            _ => return None,
        })
    }

    pub(super) fn edit_view(&mut self, edit: impl FnOnce(&mut ViewOverrides)) -> Result<()> {
        let message = self.t(
            "本谱设置未保存，请检查曲库权限后重试",
            "Chart setting not saved. Check library permissions and retry.",
        );
        self.library.edit_overrides(edit).context(message)?;
        self.refresh_bookmarks().context(message)
    }

    pub fn slide_flick_setting(&self) -> Option<Setting> {
        use urg_library::local::SlideStyle;
        match self.view_settings().slide_style {
            SlideStyle::Track | SlideStyle::Floating => Some(Setting::PathFlick),
            SlideStyle::Independent => Some(Setting::DragFlick),
            SlideStyle::Original => None,
        }
    }

    pub(super) fn toggle_scope(&mut self, key: Setting) -> Result<()> {
        let Some(local) = self.local_scope(key) else {
            return Ok(());
        };
        let before = self.view_settings();
        if let Setting::HitLevel(group) = key {
            let mut levels = self.library.overrides().hit_levels;
            let value = (!local).then_some(before.hit_levels.get(group).unwrap_or(100));
            levels.set(group, value).map_err(anyhow::Error::msg)?;
            self.edit_view(|prefs| prefs.hit_levels = levels)?;
            let at = self.audible();
            if let Err(error) = self.sync(at, false, true) {
                self.output_failure(at, error);
            }
            return Ok(());
        }
        self.edit_view(|prefs| match key {
            Setting::RingSpeed => prefs.ring_speed = (!local).then_some(before.ring_speed),
            Setting::TouchSpeed => prefs.touch_speed = (!local).then_some(before.touch_speed),
            Setting::NoteSpeed => prefs.scroll = (!local).then_some(before.scroll),
            Setting::AppearRate => prefs.appear_rate = (!local).then_some(before.appear_rate),
            Setting::SlideFadeMs => prefs.slide_fade_ms = (!local).then_some(before.slide_fade_ms),
            Setting::Brightness => prefs.brightness = (!local).then_some(before.brightness),
            Setting::TouchLine => prefs.touch_line = (!local).then_some(before.touch_line),
            Setting::BreakFlick => prefs.break_flick = (!local).then_some(before.break_flick),
            Setting::AllBreak => prefs.all_break = (!local).then_some(before.all_break),
            Setting::AllEx => prefs.all_ex = (!local).then_some(before.all_ex),
            Setting::AllTouch => prefs.all_touch = (!local).then_some(before.all_touch),
            Setting::RingFlicks => prefs.ring_flicks = (!local).then_some(before.ring_flicks),
            Setting::RingDrags => prefs.ring_drags = (!local).then_some(before.ring_drags),
            Setting::RingLanes => prefs.ring_lanes = (!local).then_some(before.ring_lanes),
            Setting::RingRotation => prefs.ring_rotation = (!local).then_some(before.ring_rotation),
            Setting::RingMirror => prefs.ring_mirror = (!local).then_some(before.ring_mirror),
            Setting::SlideStyle => prefs.slide_style = (!local).then_some(before.slide_style),
            Setting::PathFlick => prefs.path_flick = (!local).then_some(before.path_flick),
            Setting::DragFlick => prefs.drag_flick = (!local).then_some(before.drag_flick),
            Setting::RingGrade => prefs.ring_grade = (!local).then_some(before.ring_grade),
            Setting::LineGrade => prefs.line_grade = (!local).then_some(before.line_grade),
            Setting::PerfectLabel => prefs.perfect_label = (!local).then_some(before.perfect_label),
            Setting::BreakLabel => prefs.break_label = (!local).then_some(before.break_label),
            Setting::HoldLabel => prefs.hold_label = (!local).then_some(before.hold_label),
            Setting::NoteFilter => prefs.note_filter = (!local).then_some(before.note_filter),
            Setting::TouchFilter => prefs.touch_filter = (!local).then_some(before.touch_filter),
            Setting::SlideFilter => prefs.slide_filter = (!local).then_some(before.slide_filter),
            Setting::BreakFilter => prefs.break_filter = (!local).then_some(before.break_filter),
            Setting::FastLate => prefs.fast_late = (!local).then_some(before.fast_late),
            Setting::BreakFastLate => prefs.break_fast_late = (!local).then_some(before.break_fast_late),
            Setting::LineFilter => prefs.line_filter = (!local).then_some(before.line_filter),
            Setting::LineFade => prefs.line_fade = (!local).then_some(before.line_fade),
            Setting::AreaFeedback => prefs.area_feedback = (!local).then_some(before.area_feedback),
            Setting::TouchRadius => prefs.touch_radius = (!local).then_some(before.touch_radius),
            Setting::SensorStyle => prefs.sensor_style = (!local).then_some(before.sensor_style),
            Setting::RingPrimary => prefs.ring_primary = (!local).then_some(before.ring_primary),
            Setting::RingSecondary => prefs.ring_secondary = (!local).then_some(before.ring_secondary),
            Setting::RingCenter => prefs.ring_center = (!local).then_some(before.ring_center),
            Setting::SlideSpacing => prefs.slide_spacing = (!local).then_some(before.slide_spacing),
            Setting::LineIndicator => prefs.line_indicator = (!local).then_some(before.line_indicator),
            Setting::LineMirror => prefs.line_mirror = (!local).then_some(before.line_mirror),
            Setting::LineAspect => prefs.line_aspect = (!local).then_some(before.line_aspect),
            Setting::NormalizeMusic => prefs.normalize_music = (!local).then_some(before.normalize_music),
            Setting::CoverBlur => prefs.cover_blur = (!local).then_some(before.cover_blur),
            Setting::OuterDistance => prefs.outer_distance = (!local).then_some(before.outer_distance),
            Setting::InnerDistance => prefs.inner_distance = (!local).then_some(before.inner_distance),
            Setting::Feedback { ring, key } => {
                let (target, values) = if ring {
                    (&mut prefs.ring_feedback, before.ring_feedback)
                } else {
                    (&mut prefs.line_feedback, before.line_feedback)
                };
                target.set(key, (!local).then_some(values.get(key).unwrap_or(key.initial())));
            }
            _ => {}
        })?;
        if key == Setting::NormalizeMusic {
            let at = self.audible();
            if let Err(error) = self.sync(at, false, true) {
                self.output_failure(at, error);
            }
            return Ok(());
        }
        if key == Setting::Brightness {
            self.release_disabled_videos();
            return Ok(());
        }
        if matches!(
            key,
            Setting::Feedback { .. } | Setting::AppearRate | Setting::SlideFadeMs
        ) {
            return Ok(());
        }
        if before.layout_choices() != self.view_settings().layout_choices() {
            self.remap_layout();
        }
        self.apply_view_speeds()
    }

    pub(crate) fn apply_view_speeds(&mut self) -> Result<()> {
        let view = self.view_settings();
        if let Some(song) = &mut self.song {
            song.player.set_scroll_rate(view.scroll)?;
            song.player.set_ring_speeds([view.ring_speed, view.touch_speed])?;
        }
        Ok(())
    }

    pub fn speed(&self, which: Speed) -> f64 {
        let view = self.view_settings();
        match which {
            Speed::Ring => view.ring_speed,
            Speed::Touch => view.touch_speed,
            Speed::Lines => view.scroll,
            Speed::Growth => view.appear_rate,
            Speed::SlideFade => f64::from(view.slide_fade_ms),
            Speed::Rate => self.settings.rate,
        }
    }

    /// The speed that a slider shows: the value being typed, kept within the limits, while it reads as a number,
    /// so typing moves the slider before the value is set.
    pub fn shown_speed(&self, which: Speed) -> f64 {
        self.speed_edit
            .as_ref()
            .filter(|edit| edit.which == which)
            .and_then(|edit| edit.text.trim().parse::<f64>().ok())
            .and_then(|value| which.stepper().clamp(value))
            .unwrap_or_else(|| self.speed(which))
    }

    /// The speed that the player's button sets: the ring's tap speed on the ring, the multiplier otherwise.
    pub fn view_speed(&self) -> Speed {
        if self.song.as_ref().is_some_and(|song| song.player.view().is_ring()) {
            Speed::Ring
        } else {
            Speed::Lines
        }
    }

    /// Apply a typed number or slider value at this control's precision.
    pub fn set_speed(&mut self, which: Speed, value: f64) -> Result<()> {
        let Some(value) = which.stepper().clamp(value) else {
            return Ok(());
        };
        if which == Speed::Rate {
            // The music speed goes through the button's own action, which keeps the position and reports it.
            if value != self.settings.rate {
                self.typed_rate = Some(value);
                let result = self.perform(Action::Speed, false, None);
                self.typed_rate = None;
                result?;
            }
            self.follow_rate();
            if let Some(edit) = &mut self.speed_edit
                && edit.which == which
            {
                edit.text = value_text(which, self.settings.rate);
                edit.editor = Editor::at_end(&edit.text);
                let _ = edit.editor.edit(&mut edit.text, Edit::SelectAll, MAX_CHARS, false);
            }
            return Ok(());
        }
        if which.setting().and_then(|key| self.local_scope(key)) == Some(true) {
            if value != self.speed(which) {
                self.edit_view(|prefs| match which {
                    Speed::Ring => prefs.ring_speed = Some(value),
                    Speed::Touch => prefs.touch_speed = Some(value),
                    Speed::Lines => prefs.scroll = Some(value),
                    Speed::Growth => prefs.appear_rate = Some(value),
                    Speed::SlideFade => prefs.slide_fade_ms = Some(value as i16),
                    Speed::Rate => {}
                })?;
            }
        } else {
            match which {
                Speed::Ring => self.settings.ring_speed = value,
                Speed::Touch => self.settings.touch_speed = value,
                Speed::Lines => self.settings.scroll = value,
                Speed::Growth => self.settings.appear_rate = value,
                Speed::SlideFade => self.settings.slide_fade_ms = value as i16,
                Speed::Rate => unreachable!("set above"),
            }
        }
        if !matches!(which, Speed::Growth | Speed::SlideFade) {
            self.apply_view_speeds()?;
        }
        if let Some(edit) = &mut self.speed_edit
            && edit.which == which
        {
            edit.text = value_text(which, value);
            edit.editor = Editor::at_end(&edit.text);
            let _ = edit.editor.edit(&mut edit.text, Edit::SelectAll, MAX_CHARS, false);
        }
        Ok(())
    }

    /// Start typing a speed, with its whole value selected, and with the slider when `popup`.
    pub fn edit_speed(&mut self, which: Speed, popup: bool) {
        if self.speed_edit.as_ref().is_some_and(|edit| edit.which == which) {
            if let Some(edit) = &mut self.speed_edit {
                edit.popup |= popup;
            }
            return;
        }
        let value = self.speed(which);
        let mut text = value_text(which, value);
        let mut editor = Editor::at_end(&text);
        let _ = editor.edit(&mut text, Edit::SelectAll, MAX_CHARS, false);
        self.speed_edit = Some(SpeedEdit {
            which,
            text,
            editor,
            original: value,
            popup,
        });
    }

    /// Accept decimal commas and allow a minus sign only for controls with a negative range.
    pub fn edit_speed_text(&mut self, edit: Edit<'_>) -> Change {
        let Some(speed) = &mut self.speed_edit else {
            return Change::Unchanged;
        };
        let filtered;
        let edit = match edit {
            Edit::Insert(text) => {
                filtered = text
                    .chars()
                    .map(|c| if c == ',' { '.' } else { c })
                    .filter(|c| c.is_ascii_digit() || *c == '.' || (*c == '-' && speed.which.stepper().min < 0.0))
                    .collect::<String>();
                if filtered.is_empty() {
                    return Change::Unchanged;
                }
                Edit::Insert(&filtered)
            }
            edit => edit,
        };
        speed.editor.edit(&mut speed.text, edit, MAX_CHARS, false)
    }

    /// Move the speed being typed by `steps` steps, as the arrow keys do.
    pub fn step_speed(&mut self, steps: i32) -> Result<()> {
        let Some(edit) = &self.speed_edit else { return Ok(()) };
        let which = edit.which;
        let from = edit.text.parse().unwrap_or_else(|_| self.speed(which));
        self.set_speed(which, which.moved(from, steps))
    }

    /// Finish typing: a number is kept within the limits, and anything else leaves the value it had.
    pub fn commit_speed(&mut self) -> Result<()> {
        let Some(edit) = self.speed_edit.take() else {
            return Ok(());
        };
        self.close_rate_list(edit.which);
        match edit.text.trim().parse::<f64>() {
            Ok(value) if value.is_finite() => self.set_speed(edit.which, value),
            _ => self.set_speed(edit.which, edit.original),
        }
    }

    /// Stop typing and go back to the value the edit began with, as Esc does.
    pub fn cancel_speed(&mut self) -> Result<()> {
        let Some(edit) = self.speed_edit.take() else {
            return Ok(());
        };
        self.close_rate_list(edit.which);
        self.set_speed(edit.which, edit.original)
    }

    /// The music speed's list closes with its typed value.
    fn close_rate_list(&mut self, which: Speed) {
        if which == Speed::Rate && self.menu.is_some_and(|menu| menu.owner == Action::Speed) {
            self.menu = None;
        }
    }

    /// Keep the open list of music speeds on the rate now set, highlighting none for a rate between them.
    fn follow_rate(&mut self) {
        if let Some(menu) = &mut self.menu
            && menu.owner == Action::Speed
        {
            let index = CHOICES.rates.iter().position(|&rate| rate == self.settings.rate);
            menu.selected = index.unwrap_or(super::NONE);
        }
    }
}

/// The list uses a short rate. Other controls retain their configured number of decimal places.
fn value_text(which: Speed, value: f64) -> String {
    match which {
        Speed::Rate => format!("{value}"),
        _ => format!("{value:.*}", usize::from(which.stepper().decimals)),
    }
}
