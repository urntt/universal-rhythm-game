//! Safe start prompt. Only display known stage and feature names, never arbitrary file contents.

use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use urg_storage::launch::StartCheck;

use super::{Language, Stage};

type Labels = (&'static str, &'static str);

pub(super) fn stage(id: &str) -> Option<Labels> {
    [Stage::Loading, Stage::Window, Stage::Renderer, Stage::FirstFrame]
        .into_iter()
        .find(|step| step.id() == id)
        .map(|step| match step {
            Stage::Loading => ("读取曲库和谱面", "loading the library and chart"),
            Stage::Window => ("创建窗口", "opening the window"),
            Stage::Renderer => ("初始化图形设备", "initializing graphics"),
            Stage::FirstFrame => ("显示第一帧", "presenting the first frame"),
        })
}

pub(super) fn feature(id: &str) -> Option<Labels> {
    super::FEATURES
        .iter()
        .find_map(|(key, labels)| (*key == id).then_some(*labels))
}

pub(super) fn message(check: &StartCheck, language: Language) -> String {
    let (zh, en) = check
        .stage
        .as_deref()
        .and_then(stage)
        .unwrap_or(("未知阶段", "an unknown stage"));
    let count = check.failed_starts_in_a_row;
    let last = check.suspect.as_ref().and_then(|item| feature(&item.id));
    if language == Language::Chinese {
        let hint = last.map_or(String::new(), |(name, _)| format!("上次最后启用的是“{name}”。\n"));
        format!(
            "上次启动停在“{zh}”，已连续 {count} 次未完成启动。\n{hint}\n\
             使用安全模式启动吗？可以逐个测试图形选项，试调不会写入原设置。选“否”按原设置启动。"
        )
    } else {
        let hint = last.map_or(String::new(), |(_, name)| format!("Last option enabled: {name}.\n"));
        format!(
            "The last launch stopped while {en}. Consecutive incomplete launches: {count}.\n{hint}\n\
             Start in safe mode? You can test graphics options without changing saved preferences. \
             Choose No to start normally."
        )
    }
}

pub(super) fn offer(check: &StartCheck, language: Language) -> Option<bool> {
    let result = MessageDialog::new()
        .set_title("Universal Rhythm Game")
        .set_level(MessageLevel::Warning)
        .set_description(message(check, language))
        .set_buttons(MessageButtons::YesNoCancel)
        .show();
    match result {
        MessageDialogResult::Yes => Some(true),
        MessageDialogResult::No => Some(false),
        _ => None,
    }
}
