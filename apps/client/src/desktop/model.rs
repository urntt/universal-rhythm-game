//! Desktop state transitions. Window events and clickable controls use the same operations.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use image::RgbaImage;
use urg_audio::speed::Pitch;
use urg_client::audio::{Controls, Output, Plan, Track};
use urg_client::stage::Layers;
use urg_playback::{SAME_BOOKMARK, Unit};
use urg_urc::PlayfieldKind;

use crate::song::{Input, Song, sample_cover};
use crate::{Field, Language, Options, Sample};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Library,
    Player,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Language,
    Theme,
    Auto,
    Pitch,
    Music,
    Hits,
    Guide,
    Offset,
    FrameRate,
    Vsync,
    Monitor,
    Effects,
    Trails,
    Hud,
    Wave,
    Density,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Page(Page),
    Open,
    Sample(Sample),
    Toggle,
    Start,
    End,
    Step(i32),
    Frame(i32),
    Seek,
    Unit,
    Speed,
    Scroll,
    Loop,
    Mark,
    NextMark,
    Zoom,
    Switch(Field),
    Difficulty,
    Fullscreen,
    Adjust(Setting),
}

pub const UNITS: [Unit; 4] = [
    Unit::Seconds,
    Unit::Beats,
    Unit::Measures,
    Unit::Frames { per_second: 60 },
];
const RATES: &[f64] = &[0.25, 0.5, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0];
const FPS: &[u32] = &[0, 30, 60, 90, 120, 144, 240];

pub struct Settings {
    pub language: Language,
    pub light: bool,
    pub controls: Controls,
    pub offset_ms: i32,
    pub auto: bool,
    pub hud: bool,
    pub layers: Layers,
    pub wave: bool,
    pub density: bool,
    pub unit: usize,
    pub rate: f64,
    pub scroll: f64,
    pub fps: u32,
    pub vsync: bool,
    pub monitor: bool,
}

impl Settings {
    fn new(language: Option<Language>) -> Self {
        let language = language.unwrap_or_else(|| {
            if sys_locale::get_locale().is_some_and(|locale| locale.starts_with("zh")) {
                Language::Chinese
            } else {
                Language::English
            }
        });
        Self {
            language,
            light: false,
            controls: Controls::default(),
            offset_ms: 0,
            auto: true,
            hud: true,
            layers: Layers::default(),
            wave: true,
            density: true,
            unit: 0,
            rate: 1.0,
            scroll: 1.0,
            fps: 0,
            vsync: true,
            monitor: false,
        }
    }
}

pub struct Model {
    pub song: Option<Song>,
    pub settings: Settings,
    pub page: Page,
    pub sample_cover: Arc<RgbaImage>,
    pub notice: Option<(String, f64)>,
    pub monitor: String,
    pub origin: Instant,
    pub zoom: f64,
    pub timeline: [f64; 2],
    pub backend: String,
    pub settings_scroll: f32,
    output: Option<Output>,
    plan: Option<Plan>,
    scan_sync: bool,
}

impl Model {
    pub fn new(options: &Options) -> Result<Self> {
        let mut model = Self {
            song: None,
            settings: Settings::new(options.language),
            page: Page::Library,
            sample_cover: sample_cover()?,
            notice: None,
            monitor: String::new(),
            origin: Instant::now(),
            zoom: 1.0,
            timeline: [0.0, 1.0],
            backend: String::new(),
            settings_scroll: 0.0,
            output: None,
            plan: None,
            scan_sync: options.snapshot.is_some(),
        };
        if let Some(demo) = options.demo {
            model.open(Input::demo(demo), options.chart.as_deref(), options.at)?;
        } else if !options.files.is_empty() {
            model.open(Input::selected(&options.files)?, options.chart.as_deref(), options.at)?;
        }
        if let Some(field) = options.view {
            model.song.as_mut().context("a view requires a chart")?.switch(field)?;
        }
        Ok(model)
    }

    pub fn clock(&self) -> f64 {
        self.origin.elapsed().as_secs_f64()
    }

    pub fn audible(&self) -> f64 {
        let now = self.clock();
        self.output.as_ref().map_or(now, |o| o.audible_time(now))
    }

    pub fn t(&self, zh: &'static str, en: &'static str) -> &'static str {
        match self.settings.language {
            Language::Chinese => zh,
            Language::English => en,
        }
    }

    pub fn tell(&mut self, message: impl Into<String>) {
        self.notice = Some((message.into(), self.clock() + 4.5));
    }

    pub fn is_playing(&self) -> bool {
        self.song.as_ref().is_some_and(|s| s.player.is_playing(self.audible()))
    }

    pub fn pause(&mut self) {
        let at = self.audible();
        if let Some(song) = &mut self.song {
            song.player.pause(at);
        }
        self.output = None;
    }

    pub fn open_paths(&mut self, paths: &[PathBuf]) -> Result<()> {
        self.open(Input::selected(paths)?, None, None)
    }

    fn open(&mut self, input: Input, id: Option<&str>, at: Option<f64>) -> Result<()> {
        let featured = input.sample == Some(Sample::Adx) && id.is_none_or(|id| id == "remaster");
        let id = id.or(featured.then_some("remaster"));
        let mut song = Song::open(input, id, self.scan_sync)?;
        let player = &mut song.player;
        player.set_rate(0.0, self.settings.rate)?;
        player.set_scroll_rate(self.settings.scroll)?;
        player.set_auto(self.settings.auto);
        if let Some(at) = at.or(featured.then_some(68.25)) {
            player.seek(0.0, at)?;
        }
        self.timeline = [player.start(), player.end()];
        self.zoom = 1.0;
        self.plan = None;
        self.output = None;
        self.page = Page::Player;
        self.notice = None;
        if song.audio.is_none() {
            self.tell(self.t(
                "找不到音乐，继续无声预览",
                "Music missing. Silent preview is available.",
            ));
        }
        self.song = Some(song);
        Ok(())
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if self.notice.as_ref().is_some_and(|(_, until)| self.clock() >= *until) {
            self.notice = None;
            changed = true;
        }
        if let Some(song) = &mut self.song {
            changed |= song.poll();
            if let Some(error) = song.error.take() {
                self.tell(format!("{} · {error}", self.t("部分媒体不可用", "Media unavailable")));
                changed = true;
            }
        }
        if let Some(output) = &self.output
            && let Err(error) = output.check()
        {
            self.output = None;
            self.tell(format!("{} · {error}", self.t("继续无声预览", "Continuing silently")));
            changed = true;
        }
        changed
    }

    pub fn sound_status(&self) -> String {
        self.output.as_ref().map_or_else(
            || "—".to_owned(),
            |o| {
                let delay = o
                    .delay()
                    .map_or_else(|| "…".to_owned(), |d| format!("≈{:.1} ms", d * 1000.0));
                format!(
                    "{} Hz  ·  {delay}  ·  {} {}",
                    o.rate(),
                    o.underruns(),
                    self.t("次欠载", "underruns")
                )
            },
        )
    }

    fn sync(&mut self, at: f64, start: bool, mix_only: bool) -> Result<()> {
        let Some(song) = &mut self.song else { return Ok(()) };
        if start && self.output.is_none() {
            let track = song
                .audio
                .as_ref()
                .map(|bytes| Track::open(bytes.clone()))
                .transpose()?;
            self.output = Some(Output::open(self.origin, track)?);
        }
        let Some(output) = &mut self.output else { return Ok(()) };
        let now = self.origin.elapsed().as_secs_f64();
        if !mix_only {
            rebase(&mut song.player, at, now);
        }
        let controls = self.settings.controls;
        let plan = self.plan.get_or_insert_with(|| Plan::new(&song.player, controls));
        plan.update(&song.player, controls);
        if mix_only {
            output.update_mix(plan.clone())
        } else {
            output.apply(plan.clone(), now)
        }
    }

    pub fn apply(&mut self, action: Action, reverse: bool, fraction: Option<f64>) -> Result<()> {
        match action {
            Action::Sample(which) => return self.open(Input::demo(which), None, None),
            Action::Page(mut page) => {
                if page == Page::Player && self.song.is_none() {
                    page = Page::Library;
                }
                if page == Page::Library {
                    self.pause();
                }
                self.page = page;
                self.settings_scroll = 0.0;
                return Ok(());
            }
            Action::Adjust(key) => {
                self.adjust(key, reverse, fraction);
                if !matches!(
                    key,
                    Setting::Pitch | Setting::Auto | Setting::Music | Setting::Hits | Setting::Guide
                ) {
                    return Ok(());
                }
            }
            Action::Difficulty => {
                if let Some(song) = &self.song {
                    let charts = &song.player.source().document().charts;
                    let index = charts
                        .iter()
                        .position(|chart| chart.id == song.player.id())
                        .context("unknown chart")?;
                    if charts.len() > 1 {
                        let next = cycle(index, charts.len(), reverse);
                        let id = charts[next].id.clone();
                        self.open(song.input.clone(), Some(&id), None)?;
                    }
                }
                return Ok(());
            }
            _ => {}
        }
        let at = self.audible();
        let Some(song) = &mut self.song else { return Ok(()) };
        let player = &mut song.player;
        let position = player.transport().position(at).position;
        let playing = player.is_playing(at);
        let mut start = false;
        let mut center = false;
        match action {
            Action::Toggle if playing => player.pause(at),
            Action::Toggle => {
                player.play(at);
                start = true;
            }
            Action::Start => player.seek(at, player.start())?,
            Action::End => {
                player.pause(at);
                player.seek(at, player.end())?;
            }
            Action::Seek => {
                let [a, b] = self.timeline;
                let Some(value) = fraction else { return Ok(()) };
                player.seek(at, a + (b - a) * value.clamp(0.0, 1.0))?;
            }
            Action::Step(n) | Action::Frame(n) => {
                let unit = if matches!(action, Action::Frame(_)) {
                    UNITS[3]
                } else {
                    UNITS[self.settings.unit]
                };
                player.seek(at, player.timeline().step(position, unit, n))?;
            }
            Action::Loop => {
                if player.transport().loop_range().is_some() {
                    player.seek(at, position)?;
                    player.set_loop(at, None)?;
                } else if let Some(first) = song.pending_loop.take() {
                    if (first - position).abs() < SAME_BOOKMARK {
                        return Ok(());
                    }
                    let a = first.min(position);
                    player.set_loop(at, Some((a, first.max(position))))?;
                    player.seek(at, a)?;
                } else {
                    song.pending_loop = Some(position);
                    self.tell(self.t("已设 A 点，再按 L 设置 B 点", "A set. Press L again to set B."));
                    return Ok(());
                }
            }
            Action::Mark => {
                if player.bookmarks_mut().remove_near(position, SAME_BOOKMARK).is_none() {
                    player.bookmarks_mut().add(position, "")?;
                }
                return Ok(());
            }
            Action::NextMark => {
                let marks = player.bookmarks();
                if let Some(mark) = marks.next_after(position).or_else(|| marks.list().first()) {
                    player.seek(at, mark.position)?;
                } else {
                    self.tell(self.t("按 B 添加书签", "Press B to set a bookmark."));
                    return Ok(());
                }
            }
            Action::Zoom => {
                self.zoom = if self.zoom < 16.0 { self.zoom * 2.0 } else { 1.0 };
                center = true;
            }
            Action::Unit => {
                self.settings.unit = cycle(self.settings.unit, UNITS.len(), reverse);
                return Ok(());
            }
            Action::Switch(field) => {
                let ring = player.view().field() == PlayfieldKind::Ring;
                if ring == (field == Field::Ring) {
                    return Ok(());
                }
                song.switch(field)?;
                self.plan = None;
            }
            Action::Speed => {
                let rate = next(RATES, self.settings.rate, reverse);
                player.seek(at, position)?;
                player.set_rate(at, rate)?;
                self.settings.rate = rate;
            }
            Action::Scroll => {
                let scroll = next(RATES, self.settings.scroll, reverse);
                player.set_scroll_rate(scroll)?;
                self.settings.scroll = scroll;
                return Ok(());
            }
            Action::Adjust(_) => player.set_auto(self.settings.auto),
            _ => return Ok(()),
        }
        if center {
            self.center(position);
            return Ok(());
        }
        let mix_only = matches!(action, Action::Adjust(_) | Action::Switch(_));
        if let Err(error) = self.sync(at, start, mix_only) {
            self.output = None;
            self.tell(format!("{} · {error}", self.t("继续无声预览", "Continuing silently")));
        }
        Ok(())
    }

    pub fn center(&mut self, position: f64) {
        if let Some(song) = &self.song {
            let start = song.player.start();
            let end = song.player.end();
            let length = (end - start) / self.zoom;
            let left = (position - length * 0.5).min(end - length).max(start);
            self.timeline = [left, left + length];
        }
    }

    fn adjust(&mut self, key: Setting, reverse: bool, fraction: Option<f64>) {
        let s = &mut self.settings;
        let volume = |value: f32| {
            fraction.map_or_else(
                || {
                    let change = if reverse { -0.05 } else { 0.05 };
                    (value + change).clamp(0.0, 1.0)
                },
                |v| v.clamp(0.0, 1.0) as f32,
            )
        };
        match key {
            Setting::Language => {
                s.language = if s.language == Language::Chinese {
                    Language::English
                } else {
                    Language::Chinese
                }
            }
            Setting::Theme => s.light = !s.light,
            Setting::Auto => s.auto = !s.auto,
            Setting::Pitch => {
                s.controls.pitch = if s.controls.pitch == Pitch::Keep {
                    Pitch::FollowSpeed
                } else {
                    Pitch::Keep
                }
            }
            Setting::Music => s.controls.music = volume(s.controls.music),
            Setting::Hits => s.controls.hits = volume(s.controls.hits),
            Setting::Guide => s.controls.guide = volume(s.controls.guide),
            Setting::Offset => {
                s.offset_ms = fraction
                    .map_or_else(
                        || s.offset_ms + if reverse { -5 } else { 5 },
                        |v| (v * 1000.0).round() as i32 - 500,
                    )
                    .clamp(-500, 500);
            }
            Setting::FrameRate => s.fps = next(FPS, s.fps, reverse),
            Setting::Vsync => s.vsync = !s.vsync,
            Setting::Monitor => s.monitor = !s.monitor,
            Setting::Effects => s.layers.effects = !s.layers.effects,
            Setting::Trails => s.layers.contacts = !s.layers.contacts,
            Setting::Hud => s.hud = !s.hud,
            Setting::Wave => s.wave = !s.wave,
            Setting::Density => s.density = !s.density,
        }
    }
}

// Resolve transport changes against what the user actually heard, then start
// the new output revision on the wall clock. Keeping the previous device lag
// in its timestamp would accumulate another buffer of delay on every seek.
fn rebase(player: &mut urg_client::Player, audible: f64, wall: f64) {
    if player.transport().is_playing() {
        let playing = player.is_playing(audible);
        player.pause(audible);
        if playing {
            player.play(wall);
        }
    }
}

fn next<T: Copy + PartialEq>(items: &[T], current: T, reverse: bool) -> T {
    let i = items.iter().position(|v| *v == current).unwrap_or(0);
    items[cycle(i, items.len(), reverse)]
}

fn cycle(i: usize, len: usize, reverse: bool) -> usize {
    (i + if reverse { len - 1 } else { 1 }) % len
}

#[cfg(test)]
mod tests {
    use super::*;
    use urg_client::Player;

    #[test]
    fn a_fresh_device_anchor_does_not_accumulate_previous_buffer_delays() -> Result<()> {
        let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1,2,3,E", None, None)?;
        player.play(0.0);
        for index in 1..100 {
            let wall = f64::from(index) * 0.25;
            let audible = wall - 0.05;
            player.seek(audible, 0.5)?;
            rebase(&mut player, audible, wall);
            assert_eq!(player.sample(wall, None, 0.0).at, 0.5);
            assert!((player.sample(wall + 0.1, None, 0.0).at - 0.6).abs() < 1e-8);
        }
        player.seek(25.0, player.end() - 0.01)?;
        rebase(&mut player, 25.0, 25.1);
        assert!(player.is_playing(25.1));
        rebase(&mut player, 25.2, 25.3);
        assert_eq!(player.sample(25.3, None, 0.0).at, player.end());
        assert!(!player.is_playing(25.3));
        Ok(())
    }
}
