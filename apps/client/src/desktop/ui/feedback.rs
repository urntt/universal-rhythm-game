//! Transient interface state. All deadlines use the window clock, never the music clock.

use super::*;
use crate::model::Speed;

const HOVER_DELAY: f64 = 0.42;
const KEY_DELAY: f64 = 0.32;
const CONTROL: f64 = 0.14;
const SWITCH: f64 = 0.22;
const PAGE: f64 = 0.28;

#[derive(Debug, Default, Clone, Copy)]
struct Transition {
    from: f32,
    target: f32,
    since: f64,
}

impl Transition {
    fn at(target: f32) -> Self {
        Self {
            from: target,
            target,
            since: 0.0,
        }
    }

    fn sample(self, now: f64, duration: f64) -> f32 {
        let t = ((now - self.since) / duration).clamp(0.0, 1.0) as f32;
        self.target + (self.from - self.target) * (1.0 - t).powi(3)
    }

    // A quick reversal starts exactly at the last visible position.
    fn move_to(&mut self, now: f64, duration: f64, target: f32, reduce: bool) -> f32 {
        if reduce {
            *self = Self::at(target);
        } else if target != self.target {
            self.from = self.sample(now, duration);
            self.target = target;
            self.since = now;
        }
        self.sample(now, duration)
    }
}

/// Interaction state retained while the underlying chart is paused.
#[derive(Default)]
pub struct Feedback {
    pub keyboard: bool,
    pub held: bool,
    now: f64,
    reduced: bool,
    running: bool,
    last: Option<(Page, Option<Popup>, [f32; 2])>,
    switches: Vec<(Action, Transition)>,
    hovered: Option<(Action, f64)>,
    hint: Option<(Action, bool, f64)>,
    deadline: Option<f64>,
    pause_until: Option<f64>,
    page_start: Option<f64>,
    panel: Option<Transition>,
}

impl Feedback {
    /// Only direct pointer activations reach this gate. Transport and keyboard commands always work.
    pub fn confirm_pause(&mut self, now: f64) -> bool {
        if self.pause_until.take().is_some_and(|until| now <= until) {
            return true;
        }
        let interval = f64::from(urg_client::choices::CHOICES.pause_confirm_ms) / 1000.0;
        self.pause_until = Some(now + interval);
        false
    }

    pub fn cancel_pause(&mut self) {
        self.pause_until = None;
    }

    pub fn animating(&self) -> bool {
        self.running
    }

    pub fn wake_at(&self) -> Option<f64> {
        self.deadline
    }

    pub(super) fn begin(&mut self, model: &Model, size: [f32; 2]) {
        self.now = model.clock();
        if self.pause_until.is_some_and(|until| {
            self.now > until || !model.settings.double_pause || model.page != Page::Player || !model.is_playing()
        }) {
            self.cancel_pause();
        }
        self.reduced = model.settings.reduce_motion;
        self.running = false;
        self.deadline = None;
        let current = (model.page, model.popup, size);
        if self.last != Some(current) {
            if self.last.is_some_and(|(page, _, _)| page != model.page) {
                self.page_start = Some(self.now);
            }
            self.switches.clear();
            self.hovered = None;
            self.hint = None;
            if self.last.is_none_or(|(page, _, old)| page != model.page || old != size) {
                self.panel = None;
            }
            self.last = Some(current);
        }
    }

    pub(super) fn switch(&mut self, key: Action, on: bool) -> f32 {
        let to = f32::from(on);
        let Some((_, state)) = self.switches.iter_mut().find(|(setting, _)| *setting == key) else {
            self.switches.push((key, Transition::at(to)));
            return to;
        };
        let at = state.move_to(self.now, SWITCH, to, self.reduced);
        self.running |= at != to;
        at
    }

    pub(super) fn game_width(&mut self, full: f32, target: f32) -> f32 {
        // Interpolate only the space reclaimed by the panel. A resized window or a new HUD
        // layout must not animate the position under a pointer.
        let delta = (full - target).max(0.0);
        let state = self.panel.get_or_insert_with(|| Transition::at(delta));
        let at = state.move_to(self.now, SWITCH, delta, self.reduced || self.held);
        self.running |= at != delta;
        (full - at).clamp(0.0, full)
    }

    fn hover(&mut self, action: Option<Action>) -> f32 {
        let Some(action) = action else {
            self.hovered = None;
            return 0.0;
        };
        if self.hovered.is_none_or(|(last, _)| action != last) {
            self.hovered = Some((action, self.now));
        }
        let Some((_, start)) = self.hovered else { return 0.0 };
        if self.reduced {
            return 1.0;
        }
        let progress = ((self.now - start) / CONTROL).clamp(0.0, 1.0) as f32;
        self.running |= progress < 1.0;
        1.0 - (1.0 - progress).powi(3)
    }

    fn ready(&mut self, action: Option<Action>) -> bool {
        let Some(action) = action else {
            self.hint = None;
            return false;
        };
        if self
            .hint
            .is_none_or(|(last, keys, _)| last != action || keys != self.keyboard)
        {
            let delay = if self.keyboard { KEY_DELAY } else { HOVER_DELAY };
            self.hint = Some((action, self.keyboard, self.now + delay));
        }
        if let Some((_, _, due)) = self.hint
            && self.now < due
        {
            self.deadline = Some(due);
            return false;
        }
        true
    }
}

fn explain(model: &Model, action: Action) -> Option<String> {
    let t = |zh, en| model.t(zh, en);
    let key = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" };
    let text = match action {
        Action::Toggle if model.is_playing() && model.settings.double_pause => {
            t("双击暂停 · 空格", "Double-tap to pause · Space")
        }
        Action::Toggle if model.is_playing() => t("暂停 · 空格", "Pause · Space"),
        Action::Toggle => t("播放 · 空格", "Play · Space"),
        Action::Resume => t("从上次的位置直接播放", "Play from your last position"),
        Action::Open | Action::OpenPreview => return Some(format!("{} · {key}+O", t("打开文件", "Open file"))),
        Action::Favorite => return Some(format!("{} · {key}+D", t("切换收藏", "Toggle favorite"))),
        Action::Page(Page::Settings) => t("设置 · 进入后暂停", "Settings · Pauses playback"),
        Action::Page(Page::Library) => t("曲库", "Library"),
        Action::Page(Page::Player) => t("播放器", "Player"),
        Action::Page(Page::Convert) => t("转换 · C", "Convert · C"),
        Action::Page(Page::Calibration) => t("音画校准 · 进入后暂停", "Timing calibration · Pauses playback"),
        Action::Page(Page::Backups) => t("离线备份 · B", "Offline backups · B"),
        Action::Page(Page::Diagnostics) => t("日志与诊断 · L", "Logs & diagnostics · L"),
        Action::Popup(popup) if model.popup == Some(popup) => t("关闭面板 · Esc", "Close panel · Esc"),
        Action::Popup(Popup::Mixer) => t("音量和同步 · M", "Mixer & sync · M"),
        Action::Popup(Popup::View) => t("预览选项", "View options"),
        Action::Tune(crate::outputs::Control::Mono) => t(
            "合并左右声道。仅影响此设备的播放、校准和试音",
            "Average left and right for playback, calibration and tests on this device.",
        ),
        Action::Tune(crate::outputs::Control::Pair(_)) => t(
            "按输出编号调整，0% 静音。额外声道默认关闭",
            "By output number. 0% mutes the pair. Extra outputs start muted.",
        ),
        Action::Sections | Action::JumpTo(_) => t("跳到分组", "Jump to section"),
        Action::Popup(Popup::Skins) => t("安装和混搭游玩皮肤", "Install and mix play skins"),
        Action::Skin(crate::skins::Command::Install) => {
            t("安装后再选择替换范围", "Install, then choose what to replace")
        }
        Action::Skin(crate::skins::Command::InstallFolder) => t("选择一份已解压的皮肤", "Choose one unpacked skin"),
        Action::Skin(crate::skins::Command::Follow) => t("只清除这一级的选择", "Clear this choice only"),
        Action::Skin(crate::skins::Command::Copy) => {
            t("为所选范围创建独立预设", "Make a separate preset for this scope")
        }
        Action::Skin(crate::skins::Command::Scale(_)) => t("相对素材原尺寸调整", "Relative to the original asset size"),
        Action::Shortcuts => t("快捷键", "Shortcuts"),
        Action::Start => t("回到开头 · Home", "Start · Home"),
        Action::End => t("跳到结尾 · End", "Go to end · End"),
        Action::Step(n) if n < 0 => t("按所选单位后退 · ←", "Step back · ←"),
        Action::Step(_) => t("按所选单位前进 · →", "Step forward · →"),
        Action::Unit => t("步进单位 · U", "Step size · U"),
        Action::Zoom | Action::Adjust(Setting::Zoom) => t("缩放时间轴 · Z", "Zoom timeline · Z"),
        Action::Loop => t("依次设置 A、B 和关闭循环 · L", "Set A, set B, clear loop · L"),
        Action::Mark => t(
            "切换书签 · B，下一书签 · Shift+B",
            "Toggle bookmark · B. Next · Shift+B",
        ),
        Action::Difficulty => t("选择难度 · D", "Difficulty · D"),
        Action::Switch(_) => t("切换视图，保留进度 · V", "Switch view at this position · V"),
        Action::Speed | Action::EditSpeed(Speed::Rate) if model.settings.nightcore => t(
            "Nightcore 显示实际倍速，点按编辑基础倍速 · R",
            "Nightcore shows the final speed. Edit the base speed · R",
        ),
        Action::Speed | Action::EditSpeed(Speed::Rate) => t("音乐倍速 · R", "Playback rate · R"),
        Action::Fullscreen => t("全屏 · F", "Fullscreen · F"),
        Action::EditLayout => t("调整画面布局", "Arrange the HUD"),
        Action::ResetLayout => t("恢复默认布局", "Restore default layout"),
        Action::ResetChartOffset => t("移除本谱校正", "Reset chart offset"),
        Action::ResetChartMusic => t("移除本谱音乐调整", "Reset chart music"),
        Action::ResetOutputOffset => t("恢复跟随全局偏移", "Use the global offset"),
        Action::Scope(setting) if model.local_scope(setting) == Some(true) => t(
            "仅此谱面。点击恢复跟随全局，其他设置保持不变",
            "This chart. Use the global value again for this setting only.",
        ),
        Action::Scope(_) => t(
            "跟随全局。点击只为这个难度保存当前值",
            "Global. Keep a separate value for this difficulty.",
        ),
        Action::Adjust(Setting::AppearRate) | Action::EditSpeed(Speed::Growth) | Action::SlideSpeed(Speed::Growth) => {
            t(
                "调小会更早出现。Tap、Hold 和星星头的落点时间不变",
                "Lower values show Taps, Holds and star heads earlier. Hit times stay fixed.",
            )
        }
        Action::Adjust(Setting::SlideFadeMs)
        | Action::EditSpeed(Speed::SlideFade)
        | Action::SlideSpeed(Speed::SlideFade) => t(
            "按毫秒调整圆环箭头，负值提前，正值延后。引导星不变",
            "Move ring arrows earlier (negative ms) or later (positive ms). Guides keep their timing.",
        ),
        Action::SpeedPopup
        | Action::Scroll
        | Action::EditSpeed(_)
        | Action::SlideSpeed(_)
        | Action::Adjust(Setting::NoteSpeed | Setting::RingSpeed | Setting::TouchSpeed) => {
            let which = match action {
                Action::EditSpeed(speed) | Action::SlideSpeed(speed) => speed,
                Action::Adjust(Setting::NoteSpeed) => Speed::Lines,
                Action::Adjust(Setting::RingSpeed) => Speed::Ring,
                Action::Adjust(Setting::TouchSpeed) => Speed::Touch,
                _ => model.view_speed(),
            };
            let scope = if which.setting().and_then(|s| model.local_scope(s)) == Some(true) {
                model
                    .song
                    .as_ref()
                    .map(|song| song.level().to_string())
                    .unwrap_or_default()
            } else {
                t("跟随全局", "Global").to_owned()
            };
            let name = if which == model.view_speed() && model.page == Page::Player {
                t("音符流速 · S", "Note speed · S")
            } else {
                t("音符流速", "Note speed")
            };
            return Some(format!(
                "{name} · {scope}  {}",
                t("不改变音乐倍速", "Music speed stays the same.")
            ));
        }
        Action::Adjust(Setting::Effects | Setting::Trails | Setting::Video) if model.settings.compatibility => t(
            "兼容模式下暂时停用。关闭兼容模式后沿用原设置",
            "Paused in compatibility mode. Turn it off to use this setting.",
        ),
        Action::Adjust(Setting::CoverBlur) => t(
            "只模糊播放背景的曲绘，封面和视频保持清晰",
            "Soften the background artwork. Keep the cover and video sharp.",
        ),
        Action::Adjust(Setting::LineAspect) => t(
            "只调整原生下落谱。跟随谱面会读取谱包比例，原始画布则保留谱面格式的坐标",
            "Native Falling only. Follow chart uses package settings. Original canvas keeps source coordinates.",
        ),
        Action::Adjust(Setting::LineMirror) => t(
            "只翻转谱面和落点，背景、计分和控件保持原样",
            "Mirror the chart and hit positions. Keep the background, score and controls in place.",
        ),
        Action::Adjust(Setting::RingMirror) => t(
            "先翻转圆环键位、Touch 和 Slide，再按键位旋转",
            "Reflect keys, Touches and Slides before rotating the ring.",
        ),
        Action::Adjust(Setting::RingRotation) => t(
            "每键 45°，正数顺时针，负数逆时针",
            "Each key is 45°. Positive steps turn clockwise and negative steps turn counterclockwise.",
        ),
        Action::Adjust(Setting::LineIndicator) => t(
            "谱面指定颜色优先。自动演示按全 Perfect 着色，关闭演示后为白色",
            "Chart colors win. Auto uses all Perfect. With Auto off, plain lines are white.",
        ),
        Action::Adjust(Setting::SlideSpacing) => t(
            "改变圆环连锁轨迹接点的箭头排列，引导星和判定时刻不变",
            "Space arrows across ring Slide joints. Guide motion and timing stay unchanged.",
        ),
        Action::Adjust(slot @ (Setting::RingPrimary | Setting::RingSecondary | Setting::RingCenter)) => {
            let view = model.view_settings();
            let id = match slot {
                Setting::RingPrimary => view.ring_primary,
                Setting::RingSecondary => view.ring_secondary,
                _ => view.ring_center,
            };
            let stat = urg_client::choices::CHOICES
                .ring_meters
                .iter()
                .find(|item| item.id == id)?;
            let [zh, en] = stat.help.as_ref()?;
            model.t(zh, en)
        }
        Action::Adjust(Setting::SensorStyle) => t(
            "选择红绿轮廓、黑色明暗或经典蓝红填色。需打开圆环触区图。",
            "Choose outlines, light and dark shading or classic blue and red. Enable Ring touch areas to see them.",
        ),
        Action::Adjust(Setting::TouchRadius) => t(
            "显示演示触点的范围。绿色采样点与中心同区，黄色表示跨区。",
            "Green samples share the center area. Amber samples touch another area.",
        ),
        Action::Adjust(Setting::AreaFeedback) => t(
            "触点进入时短暂点亮。外圈为 A，内圈为 B、C、E。需打开打击特效。",
            "Pulse on entry. Outer covers A, inner covers B, C and E. Requires hit effects.",
        ),
        Action::Adjust(Setting::LineFade) => t(
            "命中前 440 到 220 毫秒渐变，长按按起点计算",
            "Fade 440 to 220 ms before each note starts, including Holds.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::SlideGuide,
            ..
        }) => t(
            "只控制沿轨迹移动的星星，起点和判定不变",
            "Show the moving star. The tap head and judgments stay unchanged.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::SlideTrack,
            ..
        }) => t(
            "控制轨迹和扇形箭头，不影响独立 Drag、Flick 或触摸轨迹",
            "Show paths and fan arrows. Independent Drags, Flicks and touch trails stay unchanged.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::ShowProgress,
            ring,
        }) => {
            if ring {
                t(
                    "可隐藏主项，只保留副项",
                    "You can hide the primary stat and keep only the secondary one.",
                )
            } else {
                t(
                    "只计算已经结算的音符。尚未结算时为 100%",
                    "Accuracy counts settled notes only and starts at 100%.",
                )
            }
        }
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::TapSize,
            ..
        }) => t(
            "按键音符和星形起点。调到 0% 可隐藏图像，保留音效与判定",
            "Key notes and star heads. At 0% the art hides, but sounds and judgments continue.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::HoldSize,
            ..
        }) => t(
            "调整长按宽度和两端大小，保留起止位置。0% 隐藏图像",
            "Resize the body and caps without moving either endpoint. 0% hides the art.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::TouchSize,
            ..
        }) => t(
            "同时调整 Touch、Touch Hold 和边框。0% 隐藏图像，仍会燃放烟花",
            "Resize Touch, Touch Hold and their borders. 0% hides the art and keeps fireworks.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::SlideSize,
            ..
        }) => t(
            "调整轨迹箭头与扇形条带，0% 隐藏。星形起点和引导星不变",
            "Resize path arrows and fan bands. 0% hides them. Star heads and guides stay unchanged.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::LaneDividers,
            ..
        }) => t(
            "仅在圆环转下落的八轨布局中显示边界。关闭后也会隐藏按列高亮",
            "Show boundaries in the eight-lane preview of a ring chart. Hiding them also hides lane highlights.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::FollowRing,
            ..
        }) => t(
            "同时沿用圆环的读数内容和开关。达成率与连击按原谱计算",
            "Use ring stats and visibility. Achievement and combo follow the original ring chart.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::DifficultyColor,
            ..
        }) => t(
            "优先用谱面指定颜色，再按难度名称或排列顺序选色",
            "Use the chart color, then its difficulty name or position in the song.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::ScoreColor,
            ..
        }) => t(
            "分数按达成率或满分占比着色，副项单独计算",
            "Color the two stats separately by achievement or share of the maximum score.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::StarRotation,
            ..
        }) => t(
            "星星头向外圈移动时自转。沿路径移动的引导星不受影响。",
            "Spin star heads on approach. Moving guides keep following their paths.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::FingerRadius,
            ..
        }) => t(
            "按圆环半径计算。设为 0% 时只取中心，再加各区的附加范围。",
            "Relative to the ring. At 0% only the center and group extensions count.",
        ),
        Action::Adjust(Setting::Feedback { key, .. }) if key.measures_radius() => t(
            "只扩大本组的触达范围。开启全部采样点后，蓝点标出附加采样。",
            "Extend only this group. All samples marks the extra contacts in blue.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::SensorOpacity,
            ..
        }) => t(
            "调整圆环触区的不透明度，接触时高亮。默认 20%。",
            "Set the base opacity of the touch map. Contacts add emphasis. Default 20%.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::SensorMap,
            ..
        }) => t(
            "查看 33 个触区。亮起的区域来自自动演示。",
            "Show 33 touch areas. Highlights follow the simulated fingers.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::LineNumbers,
            ..
        }) => t(
            "按谱面顺序从 0 开始，透明线也显示。重合的线共用一组编号。",
            "Show zero-based chart indices, including hidden lines. Coincident lines share a label.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::LaneHighlight,
            ..
        }) => t(
            "开启分道线后，自动演示按下的列会亮起。松开后用 100 毫秒淡出",
            "With dividers on, light up columns as auto play presses them. Fade out in 100 ms.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::LineSize,
            ..
        }) => t(
            "按半个百分点调整下落音符和打击效果，保留长按的起止位置",
            "Scale falling notes and impacts in 0.5% steps. Hold endpoints stay fixed.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::Rainbow,
            ..
        }) => t(
            "按谱面时间每两秒循环变色。兼容模式下不显示。",
            "Cycle colors every two chart seconds. Unavailable in compatibility mode.",
        ),
        Action::Adjust(Setting::Feedback {
            key: urg_library::local::Adjustment::MultiHint,
            ..
        }) => t(
            "关闭后多押使用单押外观，保留单独指定的皮肤",
            "Use single-note art when off. Keeps your multi-note skin choices.",
        ),
        Action::Adjust(Setting::AllBreak) => t(
            "圆环音符和 Slide 路径都转为 Break",
            "Turn ring notes and Slide paths into Breaks.",
        ),
        Action::Adjust(Setting::AllEx) => t(
            "圆环音符和 Slide 起点都加上 EX",
            "Apply EX to ring notes and Slide heads.",
        ),
        Action::Adjust(Setting::AllTouch) => t(
            "将按键和长按移到 A 区，Slide 保留路径",
            "Move presses and Holds to the A sensors. Keep Slide paths.",
        ),
        Action::Adjust(Setting::BreakFlick) => t(
            "适用于落到判定线的 Break 单击和 Slide 起点，长按不变",
            "Turn Break taps and Slide heads on the line into Flicks. Keep Holds.",
        ),
        Action::Adjust(Setting::TouchLine) => t(
            "将 Touch 和 Touch Hold 落到判定线。同拍同列优先保留按键，烟花照常绽放",
            "Map Touch and Touch Hold to the line. Simultaneous keys take priority. Keep all fireworks.",
        ),
        Action::Adjust(Setting::ChartOffset) => t("只校正当前难度的画面", "Adjust visuals for this difficulty only"),
        Action::Adjust(Setting::HitLevel(_)) => t(
            "相对于打击音音量。0% 静音，100% 保持原样，最高 200%",
            "Relative to Hit sounds. 0% mutes this group, 100% leaves it unchanged. Maximum 200%.",
        ),
        Action::Adjust(Setting::NormalizeMusic) => t(
            "按整曲响度和峰值调整音乐。播放中测完会在暂停后应用",
            "Match music loudness within peak limits. A scan that finishes during playback applies on pause.",
        ),
        Action::Adjust(Setting::ChartMusic) => t(
            "在音乐音量上加减，静音时保持静音。松开后应用",
            "Add to Music for this difficulty. Muting Music takes priority. Release to apply.",
        ),
        Action::Adjust(Setting::Offset) => t("画面偏晚时调大偏移", "Increase this offset if notes appear late"),
        Action::Adjust(Setting::Hide) => t(
            "播放中空闲 3 秒后隐藏，移动指针恢复",
            "Hide after 3 s idle. Move to reveal.",
        ),
        Action::Adjust(Setting::InputMarkers) => t(
            "标出手指或鼠标按下的位置，不会触发判定。",
            "Mark current touch and mouse positions. This does not judge notes.",
        ),
        Action::Adjust(Setting::DoublePause) => t(
            "连续点两次暂停键，空格键仍可直接暂停。",
            "Press Pause twice. Space still pauses immediately.",
        ),
        Action::Adjust(Setting::ReduceMotion) => t(
            "界面直接切换，谱面特效保持原设置",
            "Skip interface transitions. Chart effects stay unchanged.",
        ),
        Action::Adjust(Setting::Nightcore) => t(
            "基础倍速乘以 1.5，最高 4×，音高随速度变化",
            "Multiply the base speed by 1.5, up to 4×. Pitch follows speed.",
        ),
        Action::Adjust(Setting::Pitch) if model.settings.nightcore => t(
            "关闭 Nightcore 后使用此设置",
            "This preference applies when Nightcore is off.",
        ),
        Action::Adjust(Setting::Pitch) => t("变速时保持原音高", "Keep pitch when changing the playback rate"),
        Action::Adjust(Setting::Auto) => t("演示分数不记入成绩", "Auto play does not save a score"),
        _ => return None,
    };
    Some(text.to_owned())
}

fn placement(target: Rect, [width, height]: [f32; 2], text: &str) -> Option<(Rect, Vec<String>)> {
    if width < 80.0 {
        return None;
    }
    let units = text.chars().map(wrap_units).sum::<usize>();
    let w = (units as f32 * WRAP_UNIT + 26.0).clamp(64.0, (width - 16.0).min(336.0));
    let lines = wrap(text, w - 24.0);
    let h = 16.0 + 17.0 * lines.len() as f32;
    let x = (target.cx() - w / 2.0).clamp(8.0, width - w - 8.0);
    let y = if target.y >= h + 16.0 {
        target.y - h - 8.0
    } else if target.bottom() + h + 16.0 <= height {
        target.bottom() + 8.0
    } else {
        return None;
    };
    Some((Rect::new(x, y, w, h), lines))
}

impl Ui {
    pub(super) fn control_feedback(&mut self, model: &Model, top: f32) {
        let c = self.colors;
        if let Some(start) = self.feedback.page_start {
            let time = self.feedback.now - start;
            if self.feedback.reduced || time >= PAGE {
                self.feedback.page_start = None;
            } else {
                self.feedback.running = true;
                let [width, height] = self.scene.size;
                let alpha = (1.0 - time / PAGE).powi(3);
                let area = Rect::new(0.0, top, width, height - top);
                self.scene.panel(area, 0.0, Paint::hex(c.bg).fade(alpha * 0.36));
            }
        }
        let target = if self.feedback.held || self.quiet || model.menu.is_some() || model.shortcuts {
            None
        } else if self.feedback.keyboard {
            self.focus.and_then(|action| {
                self.hits
                    .iter()
                    .chain(&self.disabled_focus)
                    .find(|hit| hit.action == action && hit.area.h < self.scene.size[1] * 0.5)
                    .copied()
            })
        } else {
            self.mouse.and_then(|p| self.hit(p))
        };
        // The dismiss area for a panel spans the entire window. It is not a visible button.
        let target = target.filter(|hit| hit.area.h < self.scene.size[1] * 0.5);
        let hovered = target.filter(|_| !self.feedback.keyboard);
        let strength = self.feedback.hover(hovered.map(|h| h.action));
        if let Some(hit) = hovered {
            self.scene
                .panel(hit.area, 9.0, Paint::hex(c.text).fade(f64::from(strength) * 0.10));
        }
        let (hit, text) = if let Some(until) = self.feedback.pause_until {
            let Some(hit) = self.hits.iter().find(|hit| hit.action == Action::Toggle) else {
                return;
            };
            self.feedback.deadline = Some(until);
            (*hit, model.t("再点一次暂停", "Press again to pause").to_owned())
        } else {
            if !self.feedback.ready(target.map(|hit| hit.action)) {
                return;
            }
            let Some(hit) = target else { return };
            let Some(text) = explain(model, hit.action) else { return };
            (hit, text)
        };
        let Some((card, lines)) = placement(hit.area, self.scene.size, &text) else {
            return;
        };
        if self.hits.iter().any(|other| {
            other.action == Action::DismissNotice
                && other.area.intersection(card).w * other.area.intersection(card).h > 0.0
        }) {
            return;
        }
        // Glyphs are submitted after the shape layers. Drop covered labels before placing the tooltip.
        self.scene.words.retain(|word| {
            let overlap = word.bounds.intersection(card);
            overlap.w == 0.0 || overlap.h == 0.0
        });
        self.scene.panel(card, 10.0, Paint::hex(c.text));
        for (i, line) in lines.into_iter().enumerate() {
            let area = Rect::new(card.x + 12.0, card.y + 8.0 + i as f32 * 17.0, card.w - 24.0, 17.0);
            self.scene.label(area, line, 12.0, c.bg, 600, Align::Center);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_confirmation_expires_in_real_time_and_only_confirms_once() {
        let mut state = Feedback::default();
        assert!(!state.confirm_pause(0.0));
        assert!(state.confirm_pause(0.7));
        assert!(!state.confirm_pause(0.71));
        assert!(!state.confirm_pause(1.42));
        state.cancel_pause();
        assert!(!state.confirm_pause(1.43));
        assert!(state.confirm_pause(1.51));
    }

    #[test]
    fn switch_reversals_reuse_the_current_position_and_reduced_motion_finishes_immediately() {
        let mut state = Feedback::default();
        assert_eq!(state.switch(Action::Adjust(Setting::Hide), false), 0.0);
        assert_eq!(state.switch(Action::Adjust(Setting::Hide), true), 0.0);
        assert!(state.animating());
        state.now += SWITCH / 2.0;
        let mid = state.switch(Action::Adjust(Setting::Hide), true);
        assert!(mid > 0.0 && mid < 1.0);
        assert_eq!(state.switch(Action::Adjust(Setting::Hide), false), mid);
        state.reduced = true;
        state.running = false;
        assert_eq!(state.switch(Action::Adjust(Setting::Hide), false), 0.0);
        assert!(!state.animating());
    }

    #[test]
    fn a_tip_only_wakes_once_after_its_own_hover_or_keyboard_delay() {
        let mut state = Feedback::default();
        assert!(!state.ready(Some(Action::Toggle)));
        assert_eq!(state.wake_at(), Some(HOVER_DELAY));
        state.now = HOVER_DELAY;
        state.deadline = None;
        assert!(state.ready(Some(Action::Toggle)));
        assert_eq!(state.wake_at(), None);
        state.keyboard = true;
        assert!(!state.ready(Some(Action::Toggle)));
        state.now += KEY_DELAY;
        assert!(state.ready(Some(Action::Toggle)));
        assert!(!state.ready(None));
        assert!(!state.ready(Some(Action::Toggle)));
    }

    #[test]
    fn localized_tips_stay_in_bounds_without_covering_the_control() {
        for (x, y) in [(0.0, 0.0), (278.0, 238.0), (112.0, 106.0)] {
            let r = Rect::new(x, y, 42.0, 42.0);
            let (card, lines) = placement(r, [320.0, 280.0], "兼容模式下暂时停用。关闭兼容模式后沿用原设置").unwrap();
            assert!(card.x >= 8.0 && card.right() <= 312.0 && card.y >= 8.0 && card.bottom() <= 272.0);
            assert!(lines.len() > 1);
            assert_eq!(card.intersection(r).h, 0.0);
        }
    }
}
