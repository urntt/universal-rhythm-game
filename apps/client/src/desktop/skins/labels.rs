//! Translate play-skin slots without interpreting metadata as UI commands.

use urg_client::skins::Installed;
use urg_resources::conversion::Part;
use urg_resources::mix::{Problem, Slot, Variant};

use super::*;

impl Skins {
    pub fn fallbacks(&self) -> impl Iterator<Item = (Slot, usize, Problem)> {
        self.selections.iter().filter_map(|row| {
            let Scope::Variant(slot) = row.scope else { return None };
            if row.count == 0 || row.selected.is_none() || slot.part.is_sound() {
                return None;
            }
            let reason = self.store.ready.as_ref()?.sprite(slot).err()?;
            let count = if slot == urg_client::skins::LineTextures::SLOT {
                self.lines.builtin
            } else {
                row.count
            };
            (count > 0).then_some((slot, count, reason))
        })
    }

    pub(super) fn targets(&self) -> Vec<Assignment> {
        let mut targets = vec![Assignment::Global, Assignment::Playfield];
        if self.context.chart.is_some() {
            targets.push(Assignment::Chart);
        }
        targets
    }

    pub(super) fn preset_choices(&self) -> Vec<Option<&str>> {
        let mut names = Vec::new();
        if self.target() != Assignment::Global {
            names.push(None);
        }
        names.push(Some(""));
        for key in self.store.book().presets.keys().filter(|key| !key.is_empty()) {
            names.push(Some(key.as_str()));
        }
        names
    }

    pub(super) fn pack_ids(&self) -> Vec<&str> {
        self.store
            .catalog
            .entries()
            .map(|entry| entry.id.as_str())
            .chain(self.store.missing.iter().map(String::as_str))
            .collect()
    }

    pub fn pack_id(&self) -> Option<&str> {
        let ids = self.pack_ids();
        self.pack
            .as_deref()
            .filter(|id| ids.contains(id))
            .or_else(|| ids.first().copied())
    }

    pub fn installed(&self) -> Option<&Installed> {
        let id = self.pack_id()?;
        self.store.catalog.entries().find(|entry| entry.id == id)
    }

    pub fn has_packs(&self) -> bool {
        self.pack_id().is_some()
    }

    pub fn has_missing(&self) -> bool {
        !self.store.missing.is_empty()
    }

    pub fn last_install(&self) -> Option<&str> {
        self.store.installed.as_deref()
    }
}

impl Model {
    pub fn skin_problem(&self) -> Option<&'static str> {
        Some(match self.skins.error? {
            Failure::Storage(crate::profile::Issue::Conflict) => self.t(
                "皮肤设置已被另一窗口更改，请重新启动播放器。",
                "Skins changed in another window. Restart the player.",
            ),
            Failure::Storage(crate::profile::Issue::Invalid) => self.t(
                "皮肤记录无效，已保留原文件。",
                "Invalid skin data. Kept the original files.",
            ),
            Failure::Storage(_) => self.t(
                "请检查皮肤文件和目录权限。",
                "Check the skin file and folder permissions.",
            ),
            Failure::TooLarge => self.t("皮肤数据过大，请减少素材后重试。", "Too much data. Use smaller skins."),
            Failure::Empty => self.t("没有可用的游玩素材。", "No usable play assets."),
            Failure::Invalid => self.t("请选择一份有效的皮肤包。", "Select one valid play-skin archive."),
            Failure::Interrupted => self.t("准备皮肤中断，请重试。", "Skin preparation interrupted. Try again."),
        })
    }

    fn target_name(&self, target: Assignment) -> &'static str {
        match target {
            Assignment::Global => self.t("全局", "Global"),
            Assignment::Playfield => self.t("当前玩法", "This playfield"),
            Assignment::Chart => self.t("当前难度", "This chart"),
        }
    }

    fn preset_name(&self, name: Option<&str>) -> String {
        match name {
            None => self.t("恢复继承", "Follow parent").into(),
            Some("") => self.t("初始预设", "Initial preset").into(),
            Some(name) => name.to_owned(),
        }
    }

    pub fn skin_current(&self) -> String {
        let (name, target) = self.skins.store.book().current(&self.skins.context);
        format!("{} · {}", self.target_name(target), self.preset_name(Some(name)))
    }

    pub fn pack_name(&self, which: &str) -> String {
        let prefix: String = which.chars().take(6).collect();
        match self.skins.store.catalog.entries().find(|entry| entry.id == which) {
            Some(pack) if !pack.metadata.name.is_empty() => pack.metadata.name.clone(),
            Some(pack) => format!("{:?} · {prefix}", pack.metadata.format),
            None => format!("{} · {prefix}", self.t("未安装", "Not installed")),
        }
    }

    pub fn skin_scope_name(&self, scope: Scope) -> String {
        match scope {
            Scope::Whole => self.t("整套", "Whole skin").to_owned(),
            Scope::Component(component) => {
                let group = match component {
                    Component::Notes => self.t("音符", "Notes"),
                    Component::SpecialNotes => self.t("特殊音符", "Special notes"),
                    Component::Tracks => self.t("轨迹", "Tracks"),
                    Component::JudgementAreas => self.t("判定区", "Judgment areas"),
                    Component::JudgementText => self.t("判定文字", "Judgment text"),
                    Component::Effects => self.t("打击特效", "Hit effects"),
                    Component::HitSounds => self.t("打击音", "Hit sounds"),
                    Component::Fonts => self.t("字体", "Fonts"),
                    Component::Hud => "HUD",
                    Component::Theme => self.t("界面主题", "Theme"),
                };
                format!("{} · {group}", self.t("分组", "Group"))
            }
            Scope::Part(part) => format!("{} · {}", self.t("部件", "Part"), self.skin_part(part)),
            Scope::Variant(slot) => {
                let name = match slot.variant {
                    Variant::Normal => self.t("普通", "Normal"),
                    Variant::Simultaneous => self.t("多押", "Multi"),
                    Variant::Ex => "EX",
                    Variant::Break => "Break",
                    Variant::BreakEx => "Break EX",
                    Variant::CriticalPerfect => "Critical Perfect",
                    Variant::Perfect => "Perfect",
                    Variant::Great => "Great",
                    Variant::Good => "Good",
                    Variant::Bad => "Bad",
                    Variant::Miss => "Miss",
                    Variant::Fast => "Fast",
                    Variant::Late => "Late",
                };
                format!("{} · {name}", self.skin_part(slot.part))
            }
        }
    }

    pub fn skin_part(&self, part: Part) -> &'static str {
        match part {
            Part::Tap => "Tap",
            Part::Hold => "Hold",
            Part::Touch => "Touch",
            Part::Drag => "Drag",
            Part::Flick => "Flick",
            Part::Slide => self.t("星形头", "Star"),
            Part::SlidePath => self.t("滑条箭头", "Slide arrows"),
            Part::Ring => self.t("圆环", "Ring"),
            Part::JudgementLine => self.t("判定线", "Judgment line"),
            Part::JudgementText => self.t("判定文字", "Judgment text"),
            Part::HitEffect => self.t("打击动画", "Hit animation"),
            Part::TapSound => self.t("Tap 音", "Tap sound"),
            Part::DragSound => self.t("Drag 音", "Drag sound"),
            Part::FlickSound => self.t("Flick 音", "Flick sound"),
            Part::Break => "Break",
            Part::Simultaneous => self.t("多押", "Multi"),
        }
    }

    pub fn skin_menu_title(&self, cmd: Command) -> &'static str {
        match cmd {
            Command::Scope => self.t("替换范围", "Replace"),
            Command::Source | Command::Pack => self.t("资源包", "Pack"),
            Command::Target => self.t("应用范围", "Apply to"),
            Command::Preset => self.t("预设", "Preset"),
            Command::Priority(None) => self.t("默认顺序", "Default order"),
            Command::Priority(Some(Component::HitSounds)) => self.t("打击音", "Hit sounds"),
            Command::Priority(Some(_)) => self.t("判定区", "Judgment areas"),
            Command::Scale(Component::Notes) => self.t("音符尺寸", "Note size"),
            Command::Scale(_) => self.t("特效尺寸", "Effect size"),
            _ => "",
        }
    }

    fn preference(&self, component: Option<Component>) -> Option<Prefer> {
        let book = self.skins.store.book();
        let profile = book.presets.get(book.current(&self.skins.context).0);
        match component {
            None => Some(profile.map(|saved| saved.priority.prefer).unwrap_or_default()),
            Some(group) => profile?.priority.components.get(&group).copied(),
        }
    }

    fn preference_name(&self, value: Option<Prefer>) -> &'static str {
        match value {
            None => self.t("跟随默认", "Follow default"),
            Some(Prefer::Chart) => self.t("谱面优先", "Chart first"),
            Some(Prefer::Player) => self.t("玩家优先", "Player first"),
        }
    }

    fn skin_scale(&self, component: Component) -> u16 {
        let skins = &self.skins;
        let book = skins.store.book();
        let Some(profile) = book.presets.get(book.current(&skins.context).0) else {
            return 100;
        };
        let percent = if component == Component::Notes {
            profile.note_size
        } else {
            profile.effect_size
        };
        percent.clamp(25, 200)
    }

    fn row_name(&self, row: &Selection) -> String {
        let name = self.skin_scope_name(row.scope);
        if row.count == 0 {
            name
        } else {
            format!("{name} · {}", row.count)
        }
    }

    /// The collapsed picker draws every frame. Only format the visible label.
    pub fn skin_value(&self, cmd: Command) -> Option<String> {
        let skins = &self.skins;
        Some(match cmd {
            Command::Scope => self.row_name(skins.row()?),
            Command::Priority(component) => self.preference_name(self.preference(component)).into(),
            Command::Scale(component) => format!("{}%", self.skin_scale(component)),
            Command::Source => self.pack_name(skins.selected_source()?),
            Command::Pack => self.pack_name(skins.pack_id()?),
            Command::Target => self.target_name(skins.target()).to_owned(),
            Command::Preset => {
                let assigned = skins.store.book().assigned(&skins.context, skins.target());
                let current = if skins.target() == Assignment::Global {
                    Some(assigned.unwrap_or_default())
                } else {
                    assigned
                };
                self.preset_name(current)
            }
            _ => return None,
        })
    }

    pub fn skin_menu(&self, cmd: Command) -> Option<(Vec<String>, usize)> {
        let skins = &self.skins;
        let book = skins.store.book();
        let choices = match cmd {
            Command::Scope => {
                let current = skins.row()?.scope;
                let labels = skins.selections.iter().map(|row| self.row_name(row)).collect();
                (labels, skins.selections.iter().position(|row| row.scope == current)?)
            }
            Command::Priority(component) => {
                let selected = self.preference(component);
                let choices = Skins::priorities(component);
                (
                    choices
                        .iter()
                        .map(|&value| self.preference_name(value).to_owned())
                        .collect(),
                    choices.iter().position(|&value| value == selected)?,
                )
            }
            Command::Source | Command::Pack => {
                let (ids, selected) = if cmd == Command::Pack {
                    (skins.pack_ids(), skins.pack_id()?)
                } else {
                    (
                        skins.row()?.available.iter().map(String::as_str).collect(),
                        skins.selected_source()?,
                    )
                };
                (
                    ids.iter().map(|id| self.pack_name(id)).collect(),
                    ids.iter().position(|&id| id == selected)?,
                )
            }
            Command::Target => {
                let targets = skins.targets();
                (
                    targets.iter().map(|&x| self.target_name(x).into()).collect(),
                    targets.iter().position(|&x| x == skins.target())?,
                )
            }
            Command::Preset => {
                let names = skins.preset_choices();
                let current = book.assigned(&skins.context, skins.target());
                let current = if skins.target() == Assignment::Global {
                    Some(current.unwrap_or_default())
                } else {
                    current
                };
                (
                    names.iter().map(|&name| self.preset_name(name)).collect(),
                    names.iter().position(|&x| x == current)?,
                )
            }
            Command::Scale(component) => (
                (25..=200).map(|n| format!("{n}%")).collect(),
                usize::from(self.skin_scale(component) - 25),
            ),
            _ => return None,
        };
        Some(choices)
    }
}
