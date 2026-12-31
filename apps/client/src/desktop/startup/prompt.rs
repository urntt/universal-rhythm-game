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

/// Whether a message box can be shown. On Linux and the BSDs rfd shows it with `zenity`; without it the box returns
/// at once as if Cancel had been pressed, and the player used to quit without a word (D826).
fn can_ask(path: Option<&std::ffi::OsStr>) -> bool {
    if cfg!(any(windows, target_os = "macos")) {
        return true;
    }
    path.is_some_and(|paths| std::env::split_paths(paths).any(|dir| dir.join("zenity").is_file()))
}

pub(super) fn offer(check: &StartCheck, language: Language) -> Option<bool> {
    if !can_ask(std::env::var_os("PATH").as_deref()) {
        // Safe mode is the careful answer after a launch that did not finish, and it lasts for this launch only.
        eprintln!(
            "{}",
            if language == Language::Chinese {
                "URG: 上次启动没有完成，也无法显示询问窗口（缺少 zenity），这次以安全模式启动。"
            } else {
                "URG: the last launch did not finish and no dialog can be shown (zenity is missing), \
                 so this launch uses safe mode."
            }
        );
        return Some(true);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_dialog_program_is_noticed_instead_of_read_as_cancel() {
        if cfg!(any(windows, target_os = "macos")) {
            assert!(can_ask(None));
            return;
        }
        let dir = tempfile::tempdir().expect("a temporary folder");
        assert!(!can_ask(None));
        assert!(!can_ask(Some(dir.path().as_os_str())));
        std::fs::write(dir.path().join("zenity"), b"").expect("a stand-in program");
        let paths = std::env::join_paths([std::path::Path::new("/nowhere"), dir.path()]).expect("a search path");
        assert!(can_ask(Some(&paths)));
    }
}
