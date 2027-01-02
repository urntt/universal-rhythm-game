//! Load only explicitly selected files, including unarchived media. Waveform scans can be superseded.

mod artwork;
#[cfg(test)]
mod tests;

pub use artwork::Artwork;

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use anyhow::{Context, Result, ensure};
use image::ImageReader;
use urg_audio::analysis::Waveform;
use urg_client::audio::{LoadStatus, Loading, Recording, Track};
use urg_client::choices::CHOICES;
use urg_client::cover::Cover;
use urg_client::exchange::PickedFiles;
use urg_client::{DifficultyRequest, Player};
use urg_library::local::EntryTemplate;
use urg_urc::PlayfieldKind;
use urg_urc::source::SourcePolicy;
use urg_wasm::{Chart, Format};

use crate::movie::{Issue, Movie};
use crate::reading::ReadControl;
use crate::{Language, Sample};

const ADX: &[u8] = include_bytes!("../../../../assets/songs/unary/Unary.adx");
const PEZ: &[u8] = include_bytes!("../../../../assets/songs/unary/Unary.pez");
const COVER: &[u8] = include_bytes!("../../../../assets/songs/unary/cover.png");

#[derive(Debug, thiserror::Error)]
#[error("selection exceeds {0} MiB")]
pub struct SelectionLimit(pub u64);

#[derive(Clone)]
pub struct Input {
    pub name: String,
    pub bytes: Arc<[u8]>,
    pub attachments: Vec<(String, Arc<[u8]>)>,
    pub sample: Option<Sample>,
    pub format: Option<Format>,
    pub level: Option<String>,
}

/// A requested view of one file, including an optional position in the written chart.
pub struct PreviewSource {
    pub file: Input,
    pub id: Option<String>,
    pub field: Option<PlayfieldKind>,
    pub at: Option<f64>,
}

impl PreviewSource {
    pub fn new(file: Input, id: Option<String>) -> Self {
        Self {
            file,
            id,
            field: None,
            at: None,
        }
    }

    pub fn prepare(self, loading: Loading, mut check: impl FnMut() -> Result<()>) -> Result<Song> {
        let mut song = Song::open_with(self.file, self.id.as_deref(), false, loading, &mut check)?;
        if let Some(field) = self.field {
            check()?;
            song.switch(field)?;
        }
        Ok(song)
    }
}

impl Input {
    pub fn demo(which: Sample) -> Self {
        let (name, data) = match which {
            Sample::Adx => ("Unary.adx", ADX),
            Sample::Pez => ("Unary.pez", PEZ),
        };
        Self {
            name: name.into(),
            bytes: Arc::from(data),
            attachments: Vec::new(),
            sample: Some(which),
            format: None,
            level: None,
        }
    }

    pub fn selected(paths: &[PathBuf]) -> Result<Self> {
        Self::selected_with(paths, &ReadControl::default())
    }

    pub fn selected_with(paths: &[PathBuf], control: &ReadControl) -> Result<Self> {
        // A folder opens as the files directly in it, as an unpacked Phira package does (D820).
        let expanded;
        let paths = match paths {
            [folder] if folder.is_dir() => {
                expanded = folder_files(folder)?;
                &expanded[..]
            }
            _ => paths,
        };
        let mut remaining = CHOICES.max_open_bytes();
        let limit_message = || SelectionLimit(CHOICES.max_open_mib);
        let mut source = None;
        let mut attachments = Vec::new();
        let names = paths
            .iter()
            .filter_map(|path| path.file_name().and_then(|s| s.to_str()));
        let loose = urg_client::exchange::is_loose_package(names);
        for path in paths {
            control.check()?;
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .context("invalid file name")?
                .to_owned();
            let extension = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let is_chart = CHOICES.extensions.contains(&extension);
            ensure!(path.is_file(), "choose a regular file");
            let file = std::fs::File::open(path)?;
            ensure!(file.metadata()?.len() <= remaining, limit_message());
            let data = control.read(file, remaining)?;
            remaining = remaining.checked_sub(data.len() as u64).with_context(limit_message)?;
            let blob = (name, Arc::from(data));
            if loose {
                attachments.push(blob);
            } else if paths.len() == 1 || is_chart {
                ensure!(source.replace(blob).is_none(), "choose one chart and its media");
            } else {
                attachments.push(blob);
            }
        }
        if loose {
            // The files of an unpacked Phira package open as the package itself (D804).
            let files = attachments
                .iter()
                .map(|(name, bytes): &(String, Arc<[u8]>)| (name.as_str(), &bytes[..]));
            let packed = urg_client::exchange::pack_loose(files)?;
            let folder = paths[0].parent().and_then(|p| p.file_name()).and_then(|s| s.to_str());
            source = Some((format!("{}.pez", folder.unwrap_or("package")), Arc::from(packed)));
            attachments.clear();
        }
        let (name, bytes) = source.context("no chart selected")?;
        Ok(Self {
            name,
            bytes,
            attachments,
            sample: None,
            format: None,
            level: None,
        })
    }

    pub fn read(&self, restore: bool) -> Result<Chart> {
        let policy = if restore {
            SourcePolicy::Restore
        } else {
            SourcePolicy::AsWritten
        };
        let mut chart = Chart::read_file(
            &self.bytes,
            Some(&self.name),
            self.format,
            self.level.as_deref(),
            policy,
            true,
        )?;
        let mut picked = PickedFiles::default();
        // Assign loose resources in the same stable order before and after collection.
        let mut sidecars: Vec<_> = self.attachments.iter().collect();
        sidecars.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, bytes) in sidecars {
            picked.attach_shared(&mut chart, name, bytes.clone())?;
        }
        Ok(chart)
    }
}

pub fn sample_cover() -> Result<Arc<Cover>> {
    decode_cover(COVER)
}

fn decode_cover(data: &[u8]) -> Result<Arc<Cover>> {
    let mut input = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    input.limits(limits);
    let image = input.decode()?;
    ensure!(image.width() > 0 && image.height() > 0, "empty artwork");
    let image = if image.width().max(image.height()) > 2048 {
        image.thumbnail(2048, 2048)
    } else {
        image
    };
    Ok(Arc::new(Cover::new(image.into_rgba8())))
}

struct Scan {
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<Option<Waveform>>>,
}

impl Scan {
    fn start(music: Arc<Recording>) -> Result<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        let stopped = cancel.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new().name("urg-waveform".into()).spawn(move || {
            let result = music.scan(|| stopped.load(Ordering::Relaxed));
            // Dropping the song closes this receiver and supersedes the scan.
            let _ = tx.send(result);
        })?;
        Ok(Self { cancel, rx })
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

// A song owns its failures just like its decoded media. Keep the underlying
// errors for installation checks, but never display backend text or file names.
#[derive(Default)]
pub(super) struct MediaIssues {
    music: Option<anyhow::Error>,
    artwork: Option<anyhow::Error>,
    waveform: Option<anyhow::Error>,
    pub video: Option<Issue>,
    /// Some of the chart's own hit sounds can't be decoded, so their notes use the fallback (D851).
    pub hitsounds: bool,
}

impl MediaIssues {
    pub fn check(&self) -> Result<()> {
        if let Some(error) = self.music.as_ref().or(self.artwork.as_ref()).or(self.waveform.as_ref()) {
            anyhow::bail!("could not decode the built-in media: {error:#}");
        }
        if let Some(issue) = self.video {
            anyhow::bail!("{}", issue.message(Language::English));
        }
        Ok(())
    }

    pub fn background_failures(&self) -> (bool, bool) {
        (self.artwork.is_some(), self.waveform.is_some())
    }

    // Three rows fit the track slot even at the minimum window size. Keep the detailed
    // video error and recovery advice available on the diagnostics page.
    pub fn preview_labels(&self, language: Language) -> Vec<&'static str> {
        let text = |zh, en| if language == Language::Chinese { zh } else { en };
        let mut labels = Vec::with_capacity(3);
        if self.music.is_some() {
            labels.push(text("音乐不可用", "No music"));
        } else if self.waveform.is_some() {
            labels.push(text("波形不可用", "No waveform"));
        }
        match (self.artwork.is_some(), self.video.is_some()) {
            (true, true) => labels.push(text("缺曲绘和视频", "No art/video")),
            (true, false) => labels.push(text("曲绘不可用", "No artwork")),
            (false, true) => labels.push(text("视频不可用", "No video")),
            _ => {}
        }
        if self.music.is_some() {
            labels.push(text("仍可看谱", "Chart ready"));
        } else if self.waveform.is_some() {
            labels.push(text("显示音符密度", "Note density"));
        }
        labels
    }

    pub fn message(&self, language: Language) -> Option<String> {
        let text = |zh, en| if language == Language::Chinese { zh } else { en };
        let mut parts = Vec::new();
        if self.music.is_some() {
            parts.push(text(
                "音乐不可用，仍可看谱。",
                "Music unavailable. Chart preview still works.",
            ));
        } else if self.waveform.is_some() {
            parts.push(text(
                "波形不可用，保留音符密度。",
                "Waveform unavailable. Note density is still shown.",
            ));
        }
        if self.artwork.is_some() {
            parts.push(text("曲绘不可用。", "Artwork unavailable."));
        }
        if let Some(issue) = self.video {
            parts.push(issue.message(language));
        }
        if self.hitsounds {
            parts.push(text(
                "谱面的部分打击音无法播放，改用皮肤或内置音。",
                "Some of the chart's hit sounds can't play. Using skin or built-in sounds.",
            ));
        }
        (!parts.is_empty()).then(|| parts.join(text("", " ")))
    }
}

/// A completed background scan never changes the level in the middle of a take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MusicLevel {
    Analyzing,
    Unavailable,
    OnPause,
    Ready(urg_audio::loudness::TrackLevel),
}

pub struct Song {
    pub input: Input,
    pub player: Player,
    pub catalog: Arc<EntryTemplate>,
    pub cover: Option<Arc<Cover>>,
    pending_cover: Option<Arc<[u8]>>,
    pub movie: Option<Movie>,
    /// The package's `extra.json` videos, in the file's order (D810).
    pub extras: Vec<ExtraVideo>,
    pub audio: Option<Arc<Recording>>,
    pub waveform: Option<Waveform>,
    pub pending_loop: Option<f64>,
    pub density: Vec<u32>,
    pub bucket: f64,
    pub measures: Vec<f64>,
    pub tempo_changes: Vec<f64>,
    pub issues: MediaIssues,
    scan: Option<Scan>,
    level_on_pause: bool,
}

/// A video of the package's `extra.json` (D810), decoded on its own clock.
pub struct ExtraVideo {
    pub movie: Option<Movie>,
    /// How long it lasts, as its file says.
    pub duration: Option<f64>,
}

/// Capture only immutable inputs. Ready artwork and audio scans can still change before installation.
pub struct DifficultySource {
    input: Input,
    request: DifficultyRequest,
    catalog: Arc<EntryTemplate>,
    audio: Option<Arc<Recording>>,
}

impl DifficultySource {
    pub fn prepare(self, loading: Loading, mut check: impl FnMut() -> Result<()>) -> Result<Song> {
        check()?;
        let player = self.request.prepare()?;
        check()?;
        Song::prepare(self.input, player, false, self.catalog, self.audio, loading)
    }
}

impl Song {
    pub fn open(input: Input, id: Option<&str>, sync: bool, loading: Loading) -> Result<Self> {
        Self::open_with(input, id, sync, loading, || Ok(()))
    }

    fn open_with(
        input: Input,
        id: Option<&str>,
        sync: bool,
        loading: Loading,
        mut check: impl FnMut() -> Result<()>,
    ) -> Result<Self> {
        // Never start another expensive phase for a selection that was replaced during the last one.
        check()?;
        let chart = input.read(false)?;
        check()?;
        let player = Player::open(chart, id)?;
        Self::from_player(input, player, sync, loading, check)
    }

    pub fn difficulty(&self, id: &str) -> DifficultySource {
        DifficultySource {
            input: self.input.clone(),
            request: self.player.begin_difficulty(id),
            catalog: self.catalog.clone(),
            audio: self.audio.clone(),
        }
    }

    fn from_player(
        input: Input,
        player: Player,
        sync: bool,
        loading: Loading,
        mut check: impl FnMut() -> Result<()>,
    ) -> Result<Self> {
        // Only immutable level summaries can be shared. Visit times, marks and favorite
        // state are resolved when the window accepts this selection.
        let catalog = Arc::new(EntryTemplate::try_new(
            player.source().document(),
            player.source().format().name(),
            &mut check,
        )?);
        check()?;
        Self::prepare(input, player, sync, catalog, None, loading)
    }

    fn prepare(
        input: Input,
        mut player: Player,
        sync: bool,
        catalog: Arc<EntryTemplate>,
        previous_audio: Option<Arc<Recording>>,
        loading: Loading,
    ) -> Result<Self> {
        let paths = player.source().media_paths(Some(player.id()))?;
        let mut issues = MediaIssues {
            hitsounds: !player.view().unplayable_hitsounds().is_empty(),
            ..MediaIssues::default()
        };
        // Snapshots and the installation check need a complete picture before their only frame.
        let mut pending_cover = paths.illustration.and_then(|p| player.source().shared_file(p));
        if paths.illustration.is_some() && pending_cover.is_none() {
            issues.artwork = Some(anyhow::anyhow!("missing artwork"));
        }
        let mut cover = None;
        if sync && let Some(data) = pending_cover.take() {
            match decode_cover(&data) {
                Ok(image) => cover = Some(image),
                Err(e) => issues.artwork = Some(e),
            }
        }
        let movie = paths
            .video
            .and_then(|p| player.source().shared_file(p))
            .map(|bytes| Movie::new(bytes, sync));
        if paths.video.is_some() && movie.is_none() {
            issues.video = Some(Issue::Absent);
        }
        // A video the package lacks is drawn as nothing; the import already warned of it.
        let extras = player.view().videos().map_or_else(Vec::new, |videos| {
            videos
                .list()
                .iter()
                .map(|video| {
                    let bytes = player.source().shared_file(&video.path);
                    ExtraVideo {
                        duration: bytes.as_deref().and_then(urg_client::video_duration),
                        movie: bytes.map(|bytes| Movie::new(bytes, sync)),
                    }
                })
                .collect()
        });
        let mut audio = None;
        let mut waveform = None;
        if let Some(bytes) = paths.music.and_then(|p| player.source().shared_file(p)) {
            let recording = match previous_audio.filter(|music| music.uses(&bytes)) {
                Some(music) => Ok(music),
                None => Recording::open(bytes, loading).map(Arc::new),
            };
            match recording {
                Ok(music) => {
                    player.set_audio_length(0.0, music.duration())?;
                    if sync {
                        match music.scan(|| false) {
                            Ok(w) => waveform = w,
                            Err(e) => issues.waveform = Some(e),
                        }
                    }
                    audio = Some(music);
                }
                Err(e) => issues.music = Some(e),
            }
        } else {
            issues.music = Some(anyhow::anyhow!("missing audio"));
        }
        let bucket = (player.end() / 2048.0).max(0.01);
        let density = player.view().notes().density(bucket);
        let measures = player.timeline().measure_lines(player.start(), player.end());
        let tempo_changes = player
            .timeline()
            .tempo_marks(f64::MIN, player.end())
            .windows(2)
            .filter(|pair| pair[0].bpm != pair[1].bpm)
            .map(|pair| pair[1].at)
            .collect();
        Ok(Self {
            input,
            player,
            catalog,
            cover,
            pending_cover,
            movie,
            extras,
            audio,
            waveform,
            pending_loop: None,
            density,
            bucket,
            measures,
            tempo_changes,
            issues,
            scan: None,
            level_on_pause: false,
        })
    }

    // Only the same immutable package can identify artwork by path. Check at installation so a
    // decode or a change to music loading that finished during preparation is not discarded.
    pub fn reuse_media(&mut self, previous: &Self) -> Result<()> {
        if !std::ptr::eq(self.player.source(), previous.player.source()) {
            return Ok(());
        }
        let paths = self.player.source().media_paths(Some(self.player.id()))?;
        if let Some(image) = &previous.cover
            && self.pending_cover.is_some()
            && previous
                .player
                .source()
                .media_paths(Some(previous.player.id()))?
                .illustration
                == paths.illustration
        {
            self.cover = Some(image.clone());
            self.pending_cover = None;
        }
        if let Some(music) = &previous.audio
            && let Some(bytes) = paths.music.and_then(|p| self.player.source().shared_file(p))
            && music.uses(&bytes)
        {
            self.audio = Some(music.clone());
        }
        Ok(())
    }

    // Return whether the current playback instance owns an obsolete buffer.
    pub fn set_loading(&mut self, loading: Loading) -> bool {
        let Some(music) = &self.audio else { return false };
        let before = music.status();
        let updated = Arc::new(music.with_loading(loading));
        let after = updated.status();
        self.audio = Some(updated);

        // A waveform-only worker can finish unchanged. Retire an obsolete
        // full preload, but keep the previous waveform visible when possible.
        if before == LoadStatus::Preparing || after == LoadStatus::Preparing {
            self.scan = None;
            if self.waveform.is_none() || after == LoadStatus::Preparing {
                self.start_scan(None);
            }
        }
        let uses_buffer = |state| matches!(state, LoadStatus::Preparing | LoadStatus::Cached | LoadStatus::Ready);
        (uses_buffer(before) || uses_buffer(after)) && !(before == LoadStatus::Ready && after == LoadStatus::Ready)
    }

    // Transfer the worker only after all fallible selection and transport changes.
    // A rejected difficulty must leave the live song's scan and waveform intact.
    pub fn start_scan(&mut self, previous: Option<&mut Self>) {
        let Some(music) = &self.audio else { return };
        if let Some(song) = previous
            && song.audio.as_ref().is_some_and(|old| Arc::ptr_eq(old, music))
            && (song.scan.is_some() || song.waveform.is_some())
        {
            self.waveform = song.waveform.take();
            self.scan = song.scan.take();
            self.level_on_pause = song.level_on_pause;
            return;
        }
        match Scan::start(music.clone()) {
            Ok(task) => self.scan = Some(task),
            Err(error) => {
                music.unavailable();
                if self.waveform.is_none() {
                    self.issues.waveform = Some(error);
                }
            }
        }
    }

    pub fn music_level(&self) -> MusicLevel {
        if self.waveform.is_none() && self.scan.is_some() {
            return MusicLevel::Analyzing;
        }
        match self.audio.as_ref().and_then(|track| track.level()) {
            Some(_) if self.level_on_pause => MusicLevel::OnPause,
            Some(level) => MusicLevel::Ready(level),
            None => MusicLevel::Unavailable,
        }
    }

    pub fn poll(&mut self, playing: bool) -> bool {
        let publish = !playing && self.level_on_pause;
        if publish {
            self.level_on_pause = false;
        }
        // Playback already has a scheduled frame. A paused seek needs one extra redraw.
        // Poll every video: polling clears each one's news.
        let mut extras = false;
        for movie in self.extras.iter().filter_map(|extra| extra.movie.as_ref()) {
            extras |= movie.poll();
        }
        let changed = (self.movie.as_ref().is_some_and(Movie::poll) || extras || publish) && !playing;
        let Some(scan) = &self.scan else { return changed };
        match scan.rx.try_recv() {
            Ok(Ok(Some(wave))) => {
                if self.waveform.is_none() && playing {
                    self.level_on_pause = self.audio.as_ref().is_some_and(|track| track.level().is_some());
                }
                self.waveform = Some(wave);
                self.issues.waveform = None;
            }
            Ok(Ok(None)) => {}
            Ok(Err(e)) => {
                if self.waveform.is_none() {
                    self.issues.waveform = Some(e);
                }
            }
            Err(mpsc::TryRecvError::Empty) => return changed,
            Err(mpsc::TryRecvError::Disconnected) => {
                if let Some(music) = &self.audio {
                    music.unavailable();
                }
                if self.waveform.is_none() {
                    self.issues.waveform = Some(anyhow::anyhow!("waveform scan stopped"));
                }
            }
        }
        self.scan = None;
        true
    }

    pub fn scanning(&self) -> bool {
        self.scan.is_some()
            || self.pending_cover.is_some()
            || self.movie.as_ref().is_some_and(Movie::pending)
            || self
                .extras
                .iter()
                .filter_map(|extra| extra.movie.as_ref())
                .any(Movie::pending)
    }

    pub fn track(&self) -> Result<Option<Track>> {
        self.audio.as_ref().map(Recording::track).transpose()
    }

    pub fn has_music_at(&self, position: f64) -> bool {
        position >= 0.0
            && self
                .audio
                .as_ref()
                .is_some_and(|music| music.duration().is_none_or(|end| position < end))
    }

    pub fn has_cover_slot(&self) -> bool {
        self.cover.is_some() || self.pending_cover.is_some()
    }

    pub fn switch(&mut self, field: PlayfieldKind) -> Result<()> {
        self.player.switch(field)?;
        self.density = self.player.view().notes().density(self.bucket);
        Ok(())
    }

    pub fn title(&self) -> &str {
        let title = &self.player.source().document().metadata.title;
        if title.is_empty() { &self.input.name } else { title }
    }

    pub fn level(&self) -> String {
        let id = self.player.id();
        let Ok(chart) = self.player.source().chart(Some(id)) else {
            return id.to_owned();
        };
        Self::level_name(chart)
    }

    pub fn level_name(chart: &urg_urc::Chart) -> String {
        let level = format!("{}  {}", chart.name, chart.level);
        if level.trim().is_empty() {
            chart.id.clone()
        } else {
            level.trim().to_owned()
        }
    }
}

/// The regular files directly in `folder`, by name, leaving out hidden ones such as `.DS_Store` (D820).
fn folder_files(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let hidden = entry.file_name().to_str().is_none_or(|name| name.starts_with('.'));
        if !hidden && entry.file_type()?.is_file() {
            files.push(entry.path());
        }
    }
    files.sort();
    ensure!(!files.is_empty(), "the folder has no files");
    Ok(files)
}
