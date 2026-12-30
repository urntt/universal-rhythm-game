//! Local playback memory preferences, independent of the selected output device.

use serde::{Deserialize, Serialize};
use urg_audio::loading::Strategy;
use urg_client::audio::{LoadStatus, Loading};

use super::{Model, Setting, choose};

const MIB: usize = 1024 * 1024;
pub(super) const BUDGETS: [usize; 6] = [8, 16, 32, 64, 128, 256];
pub(super) const STRATEGIES: [Option<Strategy>; 4] = [
    None,
    Some(Strategy::Stream),
    Some(Strategy::Chunks),
    Some(Strategy::Decode),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MusicLoading {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strategy: Option<Strategy>,
    pub cache_mib: usize,
}

impl Default for MusicLoading {
    fn default() -> Self {
        let default = Loading::default();
        Self {
            strategy: default.strategy,
            cache_mib: default.budget / MIB,
        }
    }
}

impl MusicLoading {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(super) fn valid(self) -> bool {
        BUDGETS.contains(&self.cache_mib)
    }

    pub(super) fn options(self) -> Loading {
        Loading {
            strategy: self.strategy,
            budget: self.cache_mib * MIB,
        }
    }
}

impl Model {
    pub(super) fn adjust_loading(&mut self, key: Setting, reverse: bool, picked: Option<usize>) {
        let value = &mut self.settings.music_loading;
        match key {
            Setting::MusicLoading => value.strategy = choose(&STRATEGIES, value.strategy, reverse, picked),
            Setting::MusicCache => value.cache_mib = choose(&BUDGETS, value.cache_mib, reverse, picked),
            _ => return,
        }
        // A closed stream has no worker to apply a new retention policy.
        self.device_track = None;
        if let Some(song) = &mut self.song
            && song.set_loading(value.options())
        {
            let playing = self.is_playing();
            self.pause();
            if playing {
                self.tell(self.t("音乐加载方式已更新，按播放继续", "Paused. Press Play to resume."));
            }
        } else if let Some(output) = &self.output
            && let Err(error) = output.update_stream_loading(value.options())
        {
            self.output_failure(self.audible(), error);
        }
    }

    pub fn loading_label(&self) -> &'static str {
        self.strategy_name(self.settings.music_loading.strategy)
    }

    pub fn strategy_name(&self, strategy: Option<Strategy>) -> &'static str {
        match strategy {
            None => self.t("自动", "Auto"),
            Some(Strategy::Stream) => self.t("流式", "Stream"),
            Some(Strategy::Chunks) => self.t("分块缓存", "Chunks"),
            Some(Strategy::Decode) => self.t("整曲预载", "Preload"),
        }
    }

    pub fn loading_status(&self) -> Option<String> {
        let music = self.song.as_ref()?.audio.as_ref()?;
        Some(
            match music.status() {
                LoadStatus::Streaming => self.t("本曲 · 流式", "Streaming"),
                LoadStatus::Cached => self.t("本曲 · 分块", "Caching chunks"),
                LoadStatus::Preparing => self.t("预载中 · 流式", "Loading · stream"),
                LoadStatus::Ready => self.t("已载入整曲", "Song loaded"),
                LoadStatus::UnknownLength => self.t("时长未知 · 流式", "No length → stream"),
                LoadStatus::TooLarge => self.t("超限 · 流式", "Over limit → stream"),
                LoadStatus::Unavailable => self.t("失败 · 流式", "Failed → stream"),
            }
            .to_owned(),
        )
    }
}
