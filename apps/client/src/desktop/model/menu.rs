//! Drop-down lists opened from a button that would otherwise step through its choices (D794).

use super::*;
use crate::convert::labels;
use crate::library::{FILTERS, Filter, ORDERS, Order};

/// A list of choices shown under the button that opened it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Menu {
    /// The button's action, which also applies a choice.
    pub owner: Action,
    /// The highlighted choice.
    pub selected: usize,
}

/// The highlight of a list whose current value is none of its choices.
pub const NONE: usize = usize::MAX;

/// Multipliers as the buttons show them.
pub fn rate_label(rate: f64) -> String {
    format!("{rate}×")
}

impl Model {
    /// Keep the page, its jump list and the quick panel in the same order.
    pub fn sections(&self) -> Vec<(SettingsSection, &'static str)> {
        let mut entries = Vec::new();
        if self.page == Page::Settings {
            entries.push((SettingsSection::General, self.t("常规", "General")));
        }
        for item in &CHOICES.view_sections {
            if item.id == urg_client::choices::ViewSection::Contacts
                && self.page == Page::Player
                && !self.song.as_ref().is_some_and(|s| s.player.view().is_ring())
            {
                continue;
            }
            entries.push((SettingsSection::View(item.id), self.t(&item.zh, &item.en)));
            if self.page == Page::Settings && item.id == urg_client::choices::ViewSection::Playback {
                entries.extend([
                    (SettingsSection::Audio, self.t("声音与同步", "Audio & sync")),
                    (SettingsSection::Graphics, self.t("渲染与性能", "Rendering")),
                ]);
            }
        }
        if self.page == Page::Settings && self.song.is_some() {
            entries.push((SettingsSection::Skins, self.t("皮肤", "Skins")));
        }
        entries
    }

    /// The names of the choices `owner` steps through and which is current, or `None` when it has no list. A typed
    /// music speed between the listed ones has no current choice (D814).
    pub fn menu_choices(&self, owner: Action) -> Option<(Vec<String>, Option<usize>)> {
        if owner == Action::Sections && (self.popup == Some(Popup::View) || self.page == Page::Settings) {
            let names = self.sections().into_iter().map(|(_, title)| title.to_owned()).collect();
            return Some((names, None));
        }
        if owner == Action::Speed {
            let names = CHOICES.rates.iter().map(|&rate| rate_label(rate)).collect();
            let index = CHOICES.rates.iter().position(|&rate| rate == self.settings.rate);
            return Some((names, index));
        }
        self.listed_choices(owner).map(|(names, index)| (names, Some(index)))
    }

    fn listed_choices(&self, owner: Action) -> Option<(Vec<String>, usize)> {
        match owner {
            Action::Difficulty => {
                let song = self.song.as_ref()?;
                let charts = &song.player.source().document().charts;
                if charts.len() < 2 {
                    return None;
                }
                let current = charts.iter().position(|chart| chart.id == song.player.id())?;
                let index = self.library.pending_difficulty().unwrap_or(current);
                Some((charts.iter().map(Song::level_name).collect(), index))
            }
            Action::Unit => Some((
                self.unit_names().iter().map(|name| (*name).to_owned()).collect(),
                self.settings.unit,
            )),
            Action::Adjust(key) => self.setting_choices(key),
            Action::Skin(cmd) => self.skin_menu(cmd),
            Action::Convert(Command::Change(choice)) => self.conversion_choices(choice),
            Action::Browse(Browse::Filter) => {
                let current = self.library.browser.filter;
                let names = FILTERS
                    .iter()
                    .map(|&filter| self.filter_name(filter).to_owned())
                    .collect();
                Some((names, FILTERS.iter().position(|&f| f == current).unwrap_or(0)))
            }
            Action::Browse(Browse::Order) => {
                let current = self.library.browser.order;
                let names = ORDERS.iter().map(|&order| self.order_name(order).to_owned()).collect();
                Some((names, ORDERS.iter().position(|&o| o == current).unwrap_or(0)))
            }
            _ => None,
        }
    }

    /// The names of a setting's choices and which is current, for a setting with more than two that is not a
    /// number.
    fn setting_choices(&self, key: Setting) -> Option<(Vec<String>, usize)> {
        fn preview<T: PartialEq>(
            items: &[urg_client::choices::PreviewChoice<T>],
            current: T,
            language: Language,
        ) -> (Vec<String>, usize) {
            let names = items
                .iter()
                .map(|item| match language {
                    Language::Chinese => item.zh.clone(),
                    Language::English => item.en.clone(),
                })
                .collect();
            (names, items.iter().position(|item| item.id == current).unwrap_or(0))
        }
        fn listed<T: PartialEq>(items: &[T], current: &T, name: impl Fn(&T) -> String) -> (Vec<String>, usize) {
            let index = items.iter().position(|item| item == current).unwrap_or(0);
            (items.iter().map(name).collect(), index)
        }
        let s = &self.settings;
        Some(match key {
            Setting::Language => listed(&LANGUAGES, &s.language, |language| {
                match language {
                    Language::Chinese => "简体中文",
                    Language::English => "English",
                }
                .to_owned()
            }),
            Setting::Theme => listed(&[false, true], &s.light, |&light| {
                if light {
                    self.t("浅色", "Light")
                } else {
                    self.t("深色", "Dark")
                }
                .to_owned()
            }),
            Setting::FrameRate => listed(&CHOICES.fps, &s.fps, |&fps| {
                if fps == 0 {
                    self.t("不限", "Unlimited").to_owned()
                } else {
                    format!("{fps} FPS")
                }
            }),
            Setting::Vsync => listed(&VSYNC_MODES, &s.vsync.0, |&mode| self.vsync_name(mode).to_owned()),
            Setting::Renderer => listed(&Backend::options(), &s.renderer, |api| api.label(s.language).to_owned()),
            Setting::RingFlicks => preview(&CHOICES.ring_flicks, self.view_settings().ring_flicks, s.language),
            Setting::RingDrags => preview(&CHOICES.ring_drags, self.view_settings().ring_drags, s.language),
            Setting::RingLanes => preview(&CHOICES.ring_lanes, self.view_settings().ring_lanes, s.language),
            Setting::RingRotation => preview(&CHOICES.ring_rotation, self.view_settings().ring_rotation, s.language),
            Setting::RingMirror => preview(&CHOICES.mirror, self.view_settings().ring_mirror, s.language),
            Setting::SlideStyle => preview(&CHOICES.slide_style, self.view_settings().slide_style, s.language),
            Setting::PathFlick => preview(&CHOICES.path_flick, self.view_settings().path_flick, s.language),
            Setting::DragFlick => preview(&CHOICES.drag_flick, self.view_settings().drag_flick, s.language),
            Setting::RingGrade => preview(&CHOICES.ring_grade, self.view_settings().ring_grade, s.language),
            Setting::LineGrade => preview(&CHOICES.line_grade, self.view_settings().line_grade, s.language),
            Setting::PerfectLabel => preview(&CHOICES.perfect_label, self.view_settings().perfect_label, s.language),
            Setting::BreakLabel => preview(&CHOICES.break_label, self.view_settings().break_label, s.language),
            Setting::HoldLabel => preview(&CHOICES.hold_label, self.view_settings().hold_label, s.language),
            Setting::NoteFilter => preview(&CHOICES.ring_filter, self.view_settings().note_filter, s.language),
            Setting::TouchFilter => preview(&CHOICES.ring_filter, self.view_settings().touch_filter, s.language),
            Setting::SlideFilter => preview(&CHOICES.ring_filter, self.view_settings().slide_filter, s.language),
            Setting::BreakFilter => preview(&CHOICES.ring_filter, self.view_settings().break_filter, s.language),
            Setting::FastLate => preview(&CHOICES.ring_filter, self.view_settings().fast_late, s.language),
            Setting::BreakFastLate => preview(&CHOICES.ring_filter, self.view_settings().break_fast_late, s.language),
            Setting::LineFilter => preview(&CHOICES.line_filter, self.view_settings().line_filter, s.language),
            Setting::LineFade => preview(&CHOICES.line_fade, self.view_settings().line_fade, s.language),
            Setting::AreaFeedback => preview(&CHOICES.area_feedback, self.view_settings().area_feedback, s.language),
            Setting::TouchRadius => preview(&CHOICES.touch_radius, self.view_settings().touch_radius, s.language),
            Setting::SensorStyle => preview(&CHOICES.sensor_style, self.view_settings().sensor_style, s.language),
            Setting::RingPrimary => preview(&CHOICES.ring_meters, self.view_settings().ring_primary, s.language),
            Setting::RingSecondary => preview(&CHOICES.ring_meters, self.view_settings().ring_secondary, s.language),
            Setting::RingCenter => preview(&CHOICES.ring_meters, self.view_settings().ring_center, s.language),
            Setting::SlideSpacing => preview(&CHOICES.slide_spacing, self.view_settings().slide_spacing, s.language),
            Setting::LineIndicator => preview(&CHOICES.line_indicator, self.view_settings().line_indicator, s.language),
            Setting::LineMirror => preview(&CHOICES.mirror, self.view_settings().line_mirror, s.language),
            Setting::LineAspect => preview(&CHOICES.line_aspect, self.view_settings().line_aspect, s.language),
            Setting::CoverBlur => preview(&CHOICES.cover_blur, self.view_settings().cover_blur, s.language),
            Setting::CalibrationTarget => {
                let targets = &CHOICES.calibration_targets;
                let index = targets
                    .iter()
                    .position(|target| target.id == s.outputs.group)
                    .unwrap_or(0);
                let names = targets
                    .iter()
                    .map(|target| match s.language {
                        Language::Chinese => target.zh.clone(),
                        Language::English => target.en.clone(),
                    })
                    .collect();
                (names, index)
            }
            Setting::MusicLoading => listed(&loading::STRATEGIES, &s.music_loading.strategy, |&strategy| {
                self.strategy_name(strategy).to_owned()
            }),
            Setting::Zoom => listed(&super::ZOOM_LEVELS, &self.zoom, |zoom| format!("{zoom}×")),
            Setting::MusicCache => listed(&loading::BUDGETS, &s.music_loading.cache_mib, |mib| {
                format!("{mib} MiB")
            }),
            _ => return None,
        })
    }

    /// The names of a conversion choice's options and which is current. Expanding the details is not a list.
    fn conversion_choices(&self, choice: Choice) -> Option<(Vec<String>, usize)> {
        let studio = &self.studio;
        match choice {
            Choice::Advanced | Choice::Original | Choice::Restore => None,
            Choice::Reader => {
                let input = studio.input.as_ref()?;
                let names = crate::convert::READERS
                    .iter()
                    .map(|reader| reader.map_or(self.t("自动", "Auto"), labels::format).to_owned())
                    .collect();
                let index = crate::convert::READERS
                    .iter()
                    .position(|reader| *reader == input.format)?;
                Some((names, index))
            }
            Choice::Level => {
                let package = studio.levels()?;
                let names = package
                    .levels
                    .iter()
                    .map(|level| {
                        if level.is_empty() {
                            ".".to_owned()
                        } else {
                            level.clone()
                        }
                    })
                    .collect();
                let index = package.levels.iter().position(|level| level == &package.root)?;
                Some((names, index))
            }
            _ => {
                let loaded = studio.loaded.as_ref()?;
                let count = loaded.source.inspection.info.charts.len();
                let (len, current) = loaded.form.options(choice, count)?;
                let names = (0..len)
                    .map(|index| {
                        let mut form = loaded.form.clone();
                        form.set(choice, count, index);
                        labels::describe_form(self, loaded, &form, choice).1
                    })
                    .collect();
                Some((names, current))
            }
        }
    }

    /// What the list of `owner`'s choices sets, as its heading.
    pub fn menu_title(&self, owner: Action) -> &'static str {
        match owner {
            Action::Sections => self.t("跳到分组", "Jump to section"),
            Action::Difficulty => self.t("难度", "Difficulty"),
            Action::Skin(cmd) => self.skin_menu_title(cmd),
            Action::Speed => self.t("播放速度", "Playback speed"),
            Action::Scroll => self.t("音符流速", "Note speed"),
            Action::Adjust(Setting::RingFlicks) => self.t("Flick → 圆环", "Flick → Ring"),
            Action::Adjust(Setting::RingDrags) => self.t("Drag → 圆环", "Drag → Ring"),
            Action::Adjust(Setting::RingLanes) => self.t("圆环落点", "Ring keys"),
            Action::Adjust(Setting::RingRotation) => self.t("圆环旋转", "Ring rotation"),
            Action::Adjust(Setting::RingMirror) => self.t("圆环镜像", "Ring mirror"),
            Action::Adjust(Setting::SlideStyle) => self.t("Slide → 下落", "Slide → Falling"),
            Action::Adjust(Setting::PathFlick) => self.t("整条转 Flick", "Replace path"),
            Action::Adjust(Setting::DragFlick) => self.t("局部转 Flick", "Replace part"),
            Action::Adjust(Setting::RingGrade) => self.t("圆环判定", "Ring judgments"),
            Action::Adjust(Setting::LineGrade) => self.t("下落判定", "Falling judgments"),
            Action::Adjust(Setting::PerfectLabel) => self.t("最高判定", "Top ring grade"),
            Action::Adjust(Setting::BreakLabel) => self.t("Break 判定", "Break judgment"),
            Action::Adjust(Setting::HoldLabel) => self.t("圆环长按判定", "Ring hold labels"),
            Action::Adjust(Setting::NoteFilter) => self.t("普通筛选", "Key grades"),
            Action::Adjust(Setting::TouchFilter) => self.t("Touch 筛选", "Touch grades"),
            Action::Adjust(Setting::SlideFilter) => self.t("Slide 筛选", "Slide grades"),
            Action::Adjust(Setting::BreakFilter) => self.t("Break 筛选", "Break grades"),
            Action::Adjust(Setting::FastLate) => self.t("普通快慢", "Fast / Late"),
            Action::Adjust(Setting::BreakFastLate) => self.t("Break 快慢", "Break Fast / Late"),
            Action::Adjust(Setting::LineFilter) => self.t("下落筛选", "Falling grades"),
            Action::Adjust(Setting::LineFade) => self.t("下落音符淡化", "Falling note fade"),
            Action::Adjust(Setting::AreaFeedback) => self.t("圆环触区反馈", "Ring touch feedback"),
            Action::Adjust(Setting::TouchRadius) => self.t("圆环触点半径", "Ring contact radius"),
            Action::Adjust(Setting::SensorStyle) => self.t("圆环触区样式", "Ring touch area style"),
            Action::Adjust(Setting::RingPrimary) => self.t("圆环主项", "Primary ring stat"),
            Action::Adjust(Setting::RingSecondary) => self.t("圆环副项", "Secondary ring stat"),
            Action::Adjust(Setting::RingCenter) => self.t("圆环中央", "Center ring stat"),
            Action::Adjust(Setting::SlideSpacing) => self.t("连锁 Slide 箭头", "Chained Slide arrows"),
            Action::Adjust(Setting::LineIndicator) => self.t("判定线颜色", "Line color"),
            Action::Adjust(Setting::LineMirror) => self.t("下落镜像", "Falling mirror"),
            Action::Adjust(Setting::LineAspect) => self.t("下落画布比例", "Falling aspect ratio"),
            Action::Adjust(Setting::CoverBlur) => self.t("曲绘模糊", "Artwork blur"),
            Action::Unit => self.t("步进单位", "Step by"),
            Action::Browse(Browse::Filter) => self.t("显示", "Show"),
            Action::Browse(Browse::Order) => self.t("排序", "Sort by"),
            Action::Convert(Command::Change(Choice::Reader)) => self.t("读取格式", "Read as"),
            Action::Convert(Command::Change(Choice::Level)) => self.t("曲目目录", "Level folder"),
            Action::Convert(Command::Change(choice)) => self
                .studio
                .loaded
                .as_ref()
                .map_or("", |loaded| labels::describe(self, loaded, choice).0),
            _ => "",
        }
    }

    /// The name of a library filter in the interface language.
    pub fn filter_name(&self, filter: Filter) -> &'static str {
        match filter {
            Filter::All => self.t("全部", "All"),
            Filter::Favorites => self.t("收藏", "Favorites"),
            Filter::Recent => self.t("最近", "Recent"),
            Filter::Official => self.t("官方曲目", "Official"),
            Filter::Ring => self.t("圆环式", "Ring"),
            Filter::Lines => self.t("下落式", "Falling"),
        }
    }

    /// The name of a library order in the interface language.
    pub fn order_name(&self, order: Order) -> &'static str {
        match order {
            Order::Latest => self.t("最近打开", "Latest"),
            Order::Title => self.t("曲名", "Title"),
            Order::Artist => self.t("艺术家", "Artist"),
            Order::Level => self.t("定数", "Level"),
            Order::Length => self.t("时长", "Length"),
            Order::Bpm => "BPM",
        }
    }

    /// The names of [`UNITS`] in the interface language.
    pub fn unit_names(&self) -> [&'static str; 4] {
        [
            self.t("秒", "Sec"),
            self.t("拍", "Beat"),
            self.t("小节", "Bar"),
            self.t("帧", "Frame"),
        ]
    }

    /// Open the list of `owner`'s choices with the current one highlighted. Returns whether it has one. The music
    /// speed's list opens with its value ready to type.
    pub fn open_menu(&mut self, owner: Action) -> bool {
        let Some((_, current)) = self.menu_choices(owner) else {
            return false;
        };
        // A typed rate between the listed ones highlights none of them (D814).
        let selected = current.unwrap_or(NONE);
        self.menu = Some(Menu { owner, selected });
        if owner == Action::Speed {
            self.edit_speed(Speed::Rate, true);
        }
        true
    }

    /// Move the highlight by `step` choices, stopping at either end.
    pub fn move_menu(&mut self, step: isize) {
        let Some(menu) = self.menu else { return };
        let Some((names, _)) = self.menu_choices(menu.owner) else {
            self.menu = None;
            return;
        };
        let last = names.len().saturating_sub(1);
        let selected = match menu.selected {
            // Home and End are absolute even when a command list has no current value.
            NONE if step == isize::MIN => 0,
            NONE if step == isize::MAX => last,
            NONE if step > 0 => 0,
            NONE => last,
            selected => selected.saturating_add_signed(step).min(last),
        };
        self.menu = Some(Menu { selected, ..menu });
    }

    /// Close the list and apply its choice `index` through its button's action.
    pub(super) fn pick(&mut self, index: usize) -> Result<()> {
        let Some(menu) = self.menu.take() else { return Ok(()) };
        match self.menu_choices(menu.owner) {
            Some((names, current)) if index < names.len() && Some(index) != current => {
                self.drop_rate_edit(menu.owner);
                self.picked = Some(index);
                let result = self.perform(menu.owner, false, None);
                self.picked = None;
                result
            }
            _ => {
                self.drop_rate_edit(menu.owner);
                Ok(())
            }
        }
    }

    /// A rate picked from the list replaces what was being typed.
    fn drop_rate_edit(&mut self, owner: Action) {
        if owner == Action::Speed && self.speed_edit.as_ref().is_some_and(|edit| edit.which == Speed::Rate) {
            self.speed_edit = None;
        }
    }
}
