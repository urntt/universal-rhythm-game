//! Load only explicitly selected files, including unarchived media. Waveform scans can be superseded.

mod artwork;

pub use artwork::Artwork;

use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use anyhow::{Context, Result, ensure};
use image::{ImageReader, RgbaImage};
use urg_audio::analysis::Waveform;
use urg_client::Player;
use urg_client::audio::Track;
use urg_client::choices::CHOICES;
use urg_client::exchange::PickedFiles;
use urg_urc::PlayfieldKind;
use urg_wasm::{Chart, Format};

use crate::movie::Movie;
use crate::{Field, Sample};

const ADX: &[u8] = include_bytes!("../../../../assets/songs/unary/Unary.adx");
const PEZ: &[u8] = include_bytes!("../../../../assets/songs/unary/Unary.pez");
const COVER: &[u8] = include_bytes!("../../../../assets/songs/unary/cover.png");

#[derive(Clone)]
pub struct Input {
    pub name: String,
    pub bytes: Arc<[u8]>,
    pub attachments: Vec<(String, Arc<[u8]>)>,
    pub sample: Option<Sample>,
    pub format: Option<Format>,
    pub level: Option<String>,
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
        let mut remaining = CHOICES.max_open_bytes();
        let limit_message = || format!("selection exceeds {} MiB", CHOICES.max_open_mib);
        let mut source = None;
        let mut attachments = Vec::new();
        for path in paths {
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
            let mut data = Vec::new();
            file.take(remaining + 1).read_to_end(&mut data)?;
            remaining = remaining.checked_sub(data.len() as u64).with_context(limit_message)?;
            let blob = (name, Arc::from(data));
            if paths.len() == 1 || is_chart {
                ensure!(source.replace(blob).is_none(), "choose one chart and its media");
            } else {
                attachments.push(blob);
            }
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
        let mut chart = if restore {
            Chart::read_level(&self.bytes, self.format, self.level.as_deref())?
        } else {
            Chart::read_as_written(&self.bytes, self.format, self.level.as_deref(), true)?
        };
        let mut picked = PickedFiles::default();
        // Assign loose resources in the same stable order before and after collection.
        let mut sidecars: Vec<_> = self.attachments.iter().collect();
        sidecars.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, bytes) in sidecars {
            picked.attach(&mut chart, name, bytes.to_vec())?;
        }
        Ok(chart)
    }
}

pub fn sample_cover() -> Result<Arc<RgbaImage>> {
    decode_cover(COVER)
}

fn decode_cover(data: &[u8]) -> Result<Arc<RgbaImage>> {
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
    Ok(Arc::new(image.into_rgba8()))
}

struct Scan {
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<Option<Waveform>>>,
}

impl Scan {
    fn start(music: Arc<[u8]>) -> Result<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        let stopped = cancel.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new().name("urg-waveform".into()).spawn(move || {
            let result = Track::waveform(music, || stopped.load(Ordering::Relaxed));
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

pub struct Song {
    pub input: Input,
    pub player: Player,
    pub cover: Option<Arc<RgbaImage>>,
    pending_cover: Option<Arc<[u8]>>,
    pub movie: Option<Movie>,
    pub audio: Option<Arc<[u8]>>,
    pub waveform: Option<Waveform>,
    pub pending_loop: Option<f64>,
    pub density: Vec<u32>,
    pub bucket: f64,
    pub error: Option<String>,
    scan: Option<Scan>,
}

impl Song {
    pub fn open(input: Input, id: Option<&str>, sync: bool) -> Result<Self> {
        let chart = input.read(false)?;
        let mut player = Player::open(chart, id)?;
        let paths = player.source().media_paths(Some(player.id()))?;
        let mut error = None;
        // Snapshots and the installation check need a complete picture before their only frame.
        let mut pending_cover = paths.illustration.and_then(|p| player.source().shared_file(p));
        let mut cover = None;
        if sync && let Some(data) = pending_cover.take() {
            match decode_cover(&data) {
                Ok(image) => cover = Some(image),
                Err(e) => error = Some(e.to_string()),
            }
        }
        let movie = paths
            .video
            .and_then(|p| player.source().shared_file(p))
            .map(|bytes| Movie::new(bytes, sync));
        let mut audio = paths.music.and_then(|p| player.source().shared_file(p));
        let mut scan = None;
        let mut waveform = None;
        if let Some(bytes) = &audio {
            match Track::open(bytes.clone()) {
                Ok(track) => {
                    player.set_audio_length(0.0, track.duration())?;
                    if sync {
                        match Track::waveform(bytes.clone(), || false) {
                            Ok(w) => waveform = w,
                            Err(e) => error = Some(e.to_string()),
                        }
                    } else {
                        match Scan::start(bytes.clone()) {
                            Ok(task) => scan = Some(task),
                            Err(e) => error = Some(e.to_string()),
                        }
                    }
                }
                Err(e) => {
                    error = Some(e.to_string());
                    audio = None;
                }
            }
        }
        let bucket = (player.end() / 2048.0).max(0.01);
        let density = player.view().notes().density(bucket);
        Ok(Self {
            input,
            player,
            cover,
            pending_cover,
            movie,
            audio,
            waveform,
            pending_loop: None,
            density,
            bucket,
            error,
            scan,
        })
    }

    pub fn poll(&mut self, playing: bool) -> bool {
        // Playback already has a scheduled frame. A paused seek needs one extra redraw.
        let changed = self.movie.as_ref().is_some_and(Movie::poll) && !playing;
        let Some(scan) = &self.scan else { return changed };
        match scan.rx.try_recv() {
            Ok(Ok(wave)) => self.waveform = wave,
            Ok(Err(e)) => self.error = Some(e.to_string()),
            Err(mpsc::TryRecvError::Empty) => return changed,
            Err(mpsc::TryRecvError::Disconnected) => self.error = Some("waveform scan stopped".into()),
        }
        self.scan = None;
        true
    }

    pub fn scanning(&self) -> bool {
        self.scan.is_some() || self.pending_cover.is_some() || self.movie.as_ref().is_some_and(Movie::pending)
    }

    pub fn has_cover_slot(&self) -> bool {
        self.cover.is_some() || self.pending_cover.is_some()
    }

    pub fn switch(&mut self, field: Field) -> Result<()> {
        self.player.switch(match field {
            Field::Ring => PlayfieldKind::Ring,
            Field::Lines => PlayfieldKind::Lines,
        })?;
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
        let level = format!("{}  {}", chart.name, chart.level);
        if level.trim().is_empty() {
            id.to_owned()
        } else {
            level.trim().to_owned()
        }
    }
}
