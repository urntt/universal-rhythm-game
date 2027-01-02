//! Web Worker entry points. Keep the parsed chart, renderer and timeline on the Rust side.

mod backups;
mod diagnostics;
mod skins;
mod transport;

use std::io::{BufWriter, Cursor, Write};
use std::time::Duration;

use serde_json::{Value, json};
use urg_converter::Options;
use urg_gameplay::demo::Value as Score;
use urg_library::local::{Entry, File, Package};
use urg_playback::Unit;
use urg_renderer::batch::STRIDE;
use urg_urc::PlayfieldKind;
use urg_urc::package::ArchiveFiles;
use urg_urc::source::SourcePolicy;
use urg_wasm::{Chart, Format};
use wasm_bindgen::prelude::*;

use self::transport::{BLOCK, FileSink, Stream};
use crate::exchange::{Inspection, PickedFiles, Request, archive, html_report};
use crate::performance::FrameMeter;
use crate::stage::{Layers, NoteCounter, Stage};
use crate::{Player, Sample};

/// Same-position window for importing numeric v1 marks without a live preview.
#[wasm_bindgen(js_name = bookmarkTolerance)]
pub fn bookmark_tolerance() -> f64 {
    urg_playback::SAME_BOOKMARK
}

/// The files of an unpacked Phira package, gathered one by one and packed into a PEZ (D804).
#[wasm_bindgen]
#[derive(Default)]
pub struct LoosePackage(Vec<(String, Vec<u8>)>);

#[wasm_bindgen]
impl LoosePackage {
    /// Start an empty package.
    #[wasm_bindgen(constructor)]
    pub fn new() -> LoosePackage {
        Self::default()
    }

    /// Whether several selected files, by these newline-separated names, are an unpacked Phira package.
    #[wasm_bindgen(js_name = isLoose)]
    pub fn is_loose(names: &str) -> bool {
        crate::exchange::is_loose_package(names.split('\n'))
    }

    /// Add one selected file.
    pub fn add(&mut self, name: String, bytes: Vec<u8>) {
        self.0.push((name, bytes));
    }

    /// The PEZ of the added files.
    ///
    /// # Errors
    ///
    /// Fails when two files share a name.
    pub fn pack(&self) -> Result<Vec<u8>, JsError> {
        crate::exchange::pack_loose(self.0.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice()))).map_err(error)
    }
}

/// Share compiled code with a short-lived audio worker without sharing player memory.
#[wasm_bindgen(js_name = playerModule)]
pub fn player_module() -> JsValue {
    wasm_bindgen::module()
}

/// Soften a small browser-decoded thumbnail in the worker, using the desktop's filter.
/// Invalid preferences and malformed image data leave the normal picture in place.
#[wasm_bindgen(js_name = softenCover)]
pub fn soften_cover(width: u32, height: u32, bytes: Vec<u8>, mode: &str) -> Option<Vec<u8>> {
    let choice = serde_json::from_value(serde_json::Value::String(mode.to_owned())).ok()?;
    crate::cover::soften(width, height, bytes, choice)
}

/// Mono, floating-point PCM for the same burst as on desktop. Only requested for charts with fireworks.
#[wasm_bindgen(js_name = fireworkSample)]
pub fn firework_sample() -> Vec<f32> {
    crate::accents::FIREWORK.to_vec()
}

/// Mono rising Touch Hold sound, with a loopable tail after the first octave.
#[wasm_bindgen(js_name = riserSample)]
pub fn riser_sample() -> Vec<f32> {
    crate::accents::RISER.to_vec()
}

/// Measure music on a separate worker. Return integrated LUFS, sample peak and the peak-limited gain.
/// An unreadable or unmeasurable track leaves the normal playback level intact.
#[wasm_bindgen(js_name = musicLevel)]
pub fn music_level(bytes: Vec<u8>) -> Option<Vec<f64>> {
    if bytes.len() > crate::choices::CHOICES.preview_audio_bytes {
        return None;
    }
    let level = crate::music_source::scan(bytes.into(), || false, |_, _| {})
        .ok()??
        .level?;
    Some(vec![level.integrated_lufs(), level.sample_peak(), level.gain()])
}

/// Decode a single Ogg Vorbis stream into interleaved little-endian signed PCM for local preview.
/// Reject an incomplete stream or one whose layout differs from the worker's validated page index.
#[wasm_bindgen(js_name = decodeVorbis)]
pub fn decode_vorbis(bytes: Vec<u8>, rate: u32, channels: usize, frames: usize) -> Option<Vec<u8>> {
    crate::vorbis::decode(bytes, rate, channels, frames)
}

/// Render just one cropped loop at the requested tempo, preserving pitch.
/// The worker sends one or two planar channels and gets the same layout back.
///
/// # Errors
///
/// Rejects mismatched channels, empty input, a zero sample rate or an invalid tempo.
#[wasm_bindgen(js_name = stretchLoop)]
pub fn stretch_loop(left: &[f32], right: &[f32], hz: u32, rate: f64) -> Result<Vec<f32>, JsError> {
    use std::num::NonZeroU32;

    use urg_audio::speed::{Pitch, Speed};
    use urg_audio::stretch::Stretch;

    let stereo = !right.is_empty();
    if left.is_empty() || (stereo && right.len() != left.len()) {
        return Err(JsError::new("invalid loop channels"));
    }
    let hz = NonZeroU32::new(hz).ok_or_else(|| JsError::new("invalid sample rate"))?;
    let speed = Speed {
        rate,
        pitch: Pitch::Keep,
    };
    let mut stretch = Stretch::new(hz, hz, speed)?;
    let right = if stereo { right } else { left };
    let source: Vec<_> = left.iter().zip(right).map(|(&l, &r)| [l, r]).collect();
    let length = ((source.len() as f64 / rate).round() as usize).max(1);
    let mut output = vec![0.0; if stereo { length * 2 } else { length }];
    stretch.render(&source, length, |i, [l, r]| {
        output[i] = l;
        if stereo {
            output[length + i] = r;
        }
    });
    Ok(output)
}

/// Return the shared schedule and assessment without opening a chart or touching player settings.
///
/// # Errors
///
/// Reports malformed or oversized trial input.
#[wasm_bindgen(js_name = assessCalibration)]
pub fn assess_calibration(sound: &str, sight: &str) -> Result<String, JsError> {
    use crate::calibration::{assess, pattern};

    let schedule = pattern();
    let limit = (schedule.max_frames + schedule.max_taps) * 32;
    if sound.len() > limit || sight.len() > limit {
        return Err(JsError::new("calibration trial too large"));
    }
    let result = assess(&serde_json::from_str(sound)?, &serde_json::from_str(sight)?);
    Ok(serde_json::to_string(&json!({
        "pattern": schedule, "result": result,
        "minimumDriftSeconds": urg_playback::sync_check::MIN_DRIFT_SPAN,
    }))?)
}

/// Summarize pairs of host timestamps and picture lead in milliseconds for one playback segment.
///
/// # Errors
///
/// Reports empty, incomplete, unordered, non-finite or oversized input and rates outside the playback speed range.
#[wasm_bindgen(js_name = summarizeSync)]
pub fn summarize_sync(samples: &[f64], rate: f64, offset_ms: i32) -> Result<String, JsError> {
    let (pairs, extra) = samples.as_chunks::<2>();
    if pairs.is_empty() || pairs.len() > crate::choices::CHOICES.sync_samples || !extra.is_empty() {
        return Err(JsError::new("invalid sync history length"));
    }
    let mut history = crate::performance::sync::SyncHistory::default();
    for &[at, lead] in pairs {
        history.observe(at, rate, offset_ms, Some(lead));
    }
    let report = history
        .report()
        .filter(|summary| summary.count == pairs.len())
        .ok_or_else(|| JsError::new("invalid sync readings"))?;
    Ok(serde_json::to_string(&report)?)
}

/// One local file, used only in the player worker.
#[wasm_bindgen]
pub struct WebPlayer {
    player: Player,
    meter: FrameMeter,
    sample_draw: bool,
    notes: NoteCounter,
    package: Option<Package>,
    stage: Stage,
    layers: Layers,
    screen_effects: bool,
    hud: String,
    /// What the page knows of each `extra.json` video it has opened, by its place in the file (D810).
    clips: Vec<Option<crate::videos::Clip>>,
}

fn error(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "Error")]
    type WriteError;

    #[wasm_bindgen(method, structural, setter = strictCode)]
    fn set_strict_code(this: &WriteError, code: &str);
}

fn write_error(issue: crate::exchange::Error) -> JsValue {
    let exception: JsValue = error(&issue).into();
    if let Some(item) = issue.strict_diagnostic() {
        // Preserve the normal exception message for callers that do not localize reports.
        exception.unchecked_ref::<WriteError>().set_strict_code(&item.code);
    }
    exception
}

fn field_name(field: PlayfieldKind) -> &'static str {
    match field {
        PlayfieldKind::Ring => "ring",
        PlayfieldKind::Lines => "lines",
    }
}

impl WebPlayer {
    // Both library records and chart-specific presets use the sorted sidecar inventory.
    fn inventory(&self) -> Result<Package, JsError> {
        let package = self
            .package
            .clone()
            .ok_or_else(|| JsError::new("missing file inventory"))?;
        Package::new(package.files, package.selector).map_err(error)
    }
}

#[wasm_bindgen]
impl WebPlayer {
    /// Create the same portable record as the desktop host without sending the original bytes back to JS.
    pub fn record(&self, now: f64) -> Result<String, JsError> {
        let source = self.player.source();
        let entry = Entry::opened(
            self.inventory()?,
            source.document(),
            source.format().name(),
            "local",
            self.player.id(),
            backups::timestamp(now)?,
        )
        .map_err(error)?;
        crate::backup::encode_entry(&entry).map_err(error)
    }

    /// Copy one packaged resource, or return undefined when unavailable.
    pub fn resource(&self, name: &str) -> Option<Vec<u8>> {
        self.player.source().file_bytes(name).map(<[u8]>::to_vec)
    }

    /// Read the current difficulty's original music, even after its playback copy was replaced or rejected.
    /// Verify the expected track and analysis budget before allocating a transferable copy.
    #[wasm_bindgen(js_name = musicSource)]
    pub fn music_source(&self, expected: &str) -> Option<Vec<u8>> {
        let source = self.player.source();
        let name = source.media_paths(Some(self.player.id())).ok()?.music?;
        if name != expected {
            return None;
        }
        let bytes = source.file_bytes(name)?;
        (bytes.len() <= crate::choices::CHOICES.preview_audio_bytes).then(|| bytes.to_vec())
    }

    /// Get bounded WebM or MP4 presentation timestamps without copying the packed video back into Wasm.
    /// Unknown or ambiguous layouts leave seeking to the native browser decoder.
    #[wasm_bindgen(js_name = videoTiming)]
    pub fn video_timing(&self, name: &str, limit: u32) -> Option<WebVideoTiming> {
        let bytes = self.player.source().file_bytes(name)?;
        if let Some((frames, period)) = urg_video::webm::presentation_times(bytes, limit as usize) {
            return Some(WebVideoTiming {
                frames,
                period,
                delay: 0.0,
                offset: 0.0,
                end: f64::INFINITY,
                vp9: false,
                at: 0,
                replacement: Vec::new(),
            });
        }
        let timing = urg_video::mp4::video_timing(bytes, limit as usize)?;
        let (at, replacement) = timing.replacement.unwrap_or_default();
        Some(WebVideoTiming {
            frames: timing.frames,
            delay: timing.delay,
            at,
            replacement,
            period: timing.period,
            end: timing.end,
            offset: timing.offset,
            vp9: timing.is_vp9,
        })
    }

    /// Select a difficulty, leaving the previous preview intact if preparation fails.
    pub fn select(&mut self, id: &str) -> Result<(), JsError> {
        self.player.select(id).map_err(error)?;
        self.meter.clear();
        self.sample_draw = false;
        Ok(())
    }

    /// Tell the player what the page knows of the `extra.json` videos (D810): a JSON list with, for each video by
    /// its place in the file, `null` until it can show it, or `[duration, width, height]` with a `null` duration
    /// when the video does not say how long it lasts.
    #[wasm_bindgen(js_name = videoClips)]
    pub fn video_clips(&mut self, clips: &str) -> Result<(), JsError> {
        let list: Vec<Option<(Option<f64>, f64, f64)>> = serde_json::from_str(clips).map_err(error)?;
        self.clips = list
            .into_iter()
            .map(|clip| {
                clip.map(|(duration, width, height)| crate::videos::Clip {
                    duration: duration.filter(|seconds| seconds.is_finite() && *seconds > 0.0),
                    size: [width, height],
                })
            })
            .collect();
        Ok(())
    }

    /// Change the active layout, preferring the original when available.
    pub fn layout(&mut self, field: &str, settings: &str) -> Result<(), JsError> {
        #[derive(serde::Deserialize)]
        struct Layout {
            #[serde(flatten)]
            options: Options,
            flicks: Option<urg_library::local::RingFlicks>,
            drags: Option<urg_library::local::RingDrags>,
            slide_style: Option<urg_library::local::SlideStyle>,
            path_flick: Option<urg_library::local::PathFlick>,
            #[serde(default)]
            ring: crate::RingPreview,
            #[serde(default)]
            mods: crate::NoteMods,
        }
        let mut layout: Layout = serde_json::from_str(settings).map_err(error)?;
        let gestures = crate::map_ring_gestures(&mut layout.options, layout.flicks, layout.drags);
        let slides = layout.slide_style.map_or(crate::SlidePreview::Independent, |style| {
            crate::SlidePreview::resolve(style, layout.path_flick.unwrap_or(urg_library::local::PathFlick::None))
        });
        let target = urg_wasm::parse_target(field).map_err(error)?;
        // Keep the options for later difficulties and switches, as the desktop player does (D800).
        self.player.set_layout(crate::PreviewLayout {
            mapping: layout.options,
            slides,
            gestures,
            ring: layout.ring,
            mods: layout.mods,
        });
        self.player.switch(target).map_err(error)
    }

    /// Current song, timing marks and display data. Never includes file bytes.
    pub fn describe(&self) -> Result<String, JsError> {
        let player = &self.player;
        let source = player.source();
        let document = source.document();
        let charts: Vec<_> = document
            .charts
            .iter()
            .enumerate()
            .map(|(index, chart)| {
                json!({
                    "id": chart.id,
                    "badge": crate::hud::Badge::of(chart, index),
                    "name": chart.name,
                    "level": chart.level,
                    "designer": chart.designer,
                    "ring": chart.ring.is_some(),
                    "lines": chart.lines.is_some(),
                })
            })
            .collect();
        let field = player.view().field();
        let start = player.start();
        let end = player.end();
        let (tempo, bars) = self.grid();
        let preview = player.view();
        let bucket = (end / 1024.0).max(0.01);
        let sounds: Vec<_> = preview
            .cues()
            .into_iter()
            // The app's own sound, then the package's own by its place in `hitsounds`, or -1 (D816).
            .map(|cue| {
                [
                    cue.start,
                    cue.judged,
                    f64::from(cue.sound.code()),
                    cue.custom.map_or(-1.0, |i| i as f64),
                    f64::from(cue.group as u8),
                ]
            })
            .collect();
        let media = source.media_paths(Some(player.id())).map_err(error)?;
        let music = media
            .music
            .and_then(|path| source.file_bytes(path))
            .and_then(urg_video::mp4::web_timing)
            .unwrap_or_default();
        let problems: Vec<_> = source.diagnostics().iter().map(|issue| &issue.code).collect();
        Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "bookmarkTolerance": urg_playback::SAME_BOOKMARK,
            "stride": STRIDE,
            "title": document.metadata.title,
            "artist": document.metadata.artist,
            "format": source.format().name(),
            "charts": charts,
            "id": player.id(),
            "field": field_name(field),
            "impactMs": crate::stage::Stage::original_impact(None, preview.is_ring()) * 1000.0,
            "gradeMs": crate::grades::LABEL_SECONDS * 1000.0,
            // The falling view's canvas, which the layout editor outlines as the desktop does (D819).
            "canvas": match preview.scene() {
                crate::Scene::Lines(scene) => Some(<[f64; 2]>::from(scene.canvas_size())),
                crate::Scene::Ring { .. } => None,
            },
            "mapping": preview.report().map(|report| &report.summary),
            "media": media,
            "musicEnd": music.end,
            "aacEdit": music.aac,
            "problems": problems,
            "start": start, "end": end, "tempo": tempo,
            "bars": bars,
            "bucket": bucket, "density": preview.notes().density(bucket),
            "lineTextureSize": preview.line_textures().pixels().map(|pixels| pixels.dimensions()),
            "sounds": sounds,
            "fireworkTimes": preview.firework_times(),
            "fireworkRate": crate::accents::RATE,
            "touchHolds": &*preview.touch_holds(),
            "riserRate": crate::accents::RISER_RATE,
            "sustain": crate::accents::SUSTAIN,
            "release": crate::accents::RELEASE,
            "hitsounds": preview.hitsounds(),
            "backgroundDim": player.background_dim(),
            "screenPrograms": screen_programs(player),
            // The files of the `extra.json` videos the shown chart plays (D810), by their place in the file.
            "videos": preview.videos().map_or_else(Vec::new, |videos| {
                videos.list().iter().map(|video| video.path.as_str()).collect()
            }),
        })
        .to_string())
    }

    /// Apply a command at the host's monotonic time and return the position and corrected video time.
    /// Both the timestamp and the optional visual offset are in wall seconds.
    pub fn control(&mut self, command: &str, now: f64, a: f64, b: f64, offset: Option<f64>) -> Result<String, JsError> {
        if !now.is_finite() {
            return Err(JsError::new("invalid clock"));
        }
        let player = &mut self.player;
        let previous_end = player.end();
        match command {
            "play" => player.play(now),
            "resume" => {
                if !(player.start() < a && a < player.end()) || player.transport().loop_range().is_some() {
                    return Err(JsError::new("invalid resume position"));
                }
                player.seek(now, a).map_err(error)?;
                player.play(now);
            }
            "pause" => {
                self.meter.clear();
                self.sample_draw = false;
                player.pause(now);
            }
            "seek" => player.seek(now, a).map_err(error)?,
            "rate" => player.set_rate(now, a).map_err(error)?,
            "audio" => player.set_audio_length(now, (a > 0.0).then_some(a)).map_err(error)?,
            "scroll" => player.set_scroll_rate(a).map_err(error)?,
            "ringSpeeds" => player.set_ring_speeds([a, b]).map_err(error)?,
            "auto" => player.set_auto(a != 0.0),
            "effects" => self.layers.effects = a != 0.0,
            "screenEffects" => self.screen_effects = a != 0.0,
            "contacts" => self.layers.contacts = a != 0.0,
            "loop" => player.set_loop(now, Some((a, b))).map_err(error)?,
            "beginLoop" => player.begin_loop(now, a, b).map_err(error)?,
            "clearLoop" => player.set_loop(now, None).map_err(error)?,
            "seconds" | "beats" | "measures" | "frames" => {
                let unit = match command {
                    "beats" => Unit::Beats,
                    "measures" => Unit::Measures,
                    "frames" => Unit::Frames {
                        per_second: (b as u32).max(1),
                    },
                    _ => Unit::Seconds,
                };
                player.step(now, unit, a as i32).map_err(error)?;
            }
            "state" => {}
            _ => return Err(JsError::new("unknown transport command")),
        }
        let sample = self.player.sample(now, None, offset.unwrap_or_default());
        let mut status = self.status(now, sample);
        // Metadata can extend the timeline long after the initial description. Only
        // send the potentially large grid when the playable extent actually changes.
        if command == "audio" && self.player.end() != previous_end {
            let (tempo, bars) = self.grid();
            status["grid"] = json!({ "bars": bars, "tempo": tempo });
        }
        Ok(status.to_string())
    }

    /// Record a frame already submitted by the browser and return a JSON snapshot when due.
    /// Both inputs use milliseconds from the main thread's monotonic clock. Omit them
    /// to clear the history. Invalid timestamps also start a fresh session. A
    /// returned snapshot requests a note count on the next draw only.
    pub fn record_frame(&mut self, at_ms: Option<f64>, work_ms: Option<f64>) -> Option<String> {
        self.sample_draw = false;
        let duration = |ms: f64| Duration::try_from_secs_f64(ms / 1000.0).ok();
        let (Some(at), Some(work)) = (at_ms.and_then(duration), work_ms.and_then(duration)) else {
            self.meter.clear();
            return None;
        };
        let report = self.meter.submit(at, work)?;
        self.sample_draw = true;
        Some(json!(report).to_string())
    }

    /// Update the resolved per-chart grade settings without changing layout or playback.
    #[wasm_bindgen(js_name = gradeStyle)]
    pub fn grade_style(&mut self, settings: &str) -> Result<(), JsError> {
        self.stage.grade_style = serde_json::from_str(settings).map_err(error)?;
        Ok(())
    }

    /// Produce the instance data and retain the corresponding HUD and line labels.
    pub fn draw(
        &mut self,
        now: f64,
        audible: Option<f64>,
        width: f64,
        height: f64,
        laps: Option<f64>,
        offset: Option<f64>,
    ) -> Vec<f32> {
        let media = audible.map(|time| (laps.unwrap_or_default() as u64, time));
        let sample = self.player.sample(now, media, offset.unwrap_or_default());
        let observe = std::mem::take(&mut self.sample_draw);
        let demo = self.stage.draw_with_notes(
            &self.player,
            sample.visual,
            [width, height],
            self.layers,
            observe.then_some(&mut self.notes),
        );
        let location = self.player.timeline().locate(sample.at);
        let labels: Vec<_> = self
            .stage
            .labels
            .iter()
            .enumerate()
            .map(|(index, label)| {
                json!({
                    "grade": index >= self.stage.line_labels,
                    "text": label.text,
                    "x":label.center.0, "y":label.center.1,
                    "angle": label.angle, "size":label.size, "scale":label.scale,
                    "color":label.color, "opacity":label.opacity,
                })
            })
            .collect();
        let mut hud = self.status(now, sample);
        hud["at"] = json!(sample.at);
        hud["resync"] = json!(sample.resync);
        hud["measure"] = json!(location.measure);
        hud["beat"] = json!(location.beat_in_measure);
        hud["combo"] = json!(demo.map(|d| d.combo));
        hud["progress"] = json!(demo.map(|d| d.progress));
        if let Some(state) = demo {
            let style = self.stage.grade_style;
            hud["readings"] = json!({
                "scores": style.scores(state),
                "colors": style.score_colors(state),
                "center": style.center(state),
                "ready": style.center_ready(state),
            });
        }
        hud["last"] = json!(demo.and_then(|d| d.last.map(|hit| hit.at)));
        hud["score"] = json!(demo.map(|d| match d.score {
            Score::Achievement(value) => value,
            Score::Points(value) => f64::from(value),
        }));
        hud["fixed"] = json!(self.stage.fixed_instances);
        hud["inset"] = json!(self.stage.inset);
        if observe {
            hud["visibleNotes"] = json!(self.notes.count());
            hud["visualClipped"] = json!(sample.visual_clipped);
        }
        hud["screen"] = self.screen_passes(sample.visual);
        hud["truncated"] = json!(self.stage.batch.is_truncated());
        hud["labels"] = Value::Array(labels);
        hud["grade"] = json!(self.stage.combo_grade);
        // Parts of the HUD that lines carry (D808), moved by stage pixels of this frame.
        let view = self.player.view();
        let lines = view.lines_with_aspect([width, height], self.stage.grade_style.line_aspect);
        let carried: Vec<_> = crate::attach::carried_on(&self.player, lines.as_deref(), sample.visual, [width, height])
            .into_iter()
            .map(|part| {
                json!({
                    "element": part.element, "offset": part.offset, "angle": part.angle, "scale": part.scale,
                    "opacity": part.opacity, "color": part.color,
                })
            })
            .collect();
        hud["carried"] = Value::Array(carried);
        // Where each `extra.json` video is drawn, in the stage's pixels (D810).
        hud["canvas"] = json!(lines.as_deref().map(|scene| scene.canvas_size()));
        let videos: Vec<_> = match (view.videos(), lines.as_deref()) {
            (Some(videos), Some(scene)) => videos
                .place_with_indicator(
                    scene,
                    sample.visual,
                    [width, height],
                    &self.clips,
                    self.stage.line_tint(self.player.is_auto()),
                )
                .into_iter()
                .map(|placed| {
                    json!({
                        "index": placed.index, "elapsed": placed.elapsed, "center": placed.center,
                        "half": placed.half, "angle": placed.angle, "uv": placed.uv_scale,
                        "opacity": placed.opacity, "color": placed.color,
                    })
                })
                .collect(),
            _ => Vec::new(),
        };
        hud["videos"] = Value::Array(videos);
        self.hud = hud.to_string();
        self.stage.batch.data().to_vec()
    }

    /// Display state for the last frame, sampled together with the drawing data.
    pub fn hud(&self) -> String {
        self.hud.clone()
    }
}

/// The web text of each package shader of the shown chart (D802), or the reason the player refused it, in the
/// order the passes name them.
fn screen_programs(player: &Player) -> Value {
    let Some(screen) = player.view().screen() else {
        return Value::Array(Vec::new());
    };
    let programs = screen.programs().iter().map(|(path, program)| match program {
        Ok(program) => json!({ "path": path, "web": program.web }),
        Err(reason) => json!({ "path": path, "refused": reason.to_string() }),
    });
    Value::Array(programs.collect())
}

impl WebPlayer {
    /// The screen effects to draw over this frame (D796): the chart time and each pass as its preset's place in
    /// `Preset::ALL` followed by its packed parameters, or null.
    fn screen_passes(&self, visual: f64) -> Value {
        let rainbow = self.stage.grade_style.feedback.rainbow.unwrap_or(false);
        let Some(frame) = self.player.screen_frame(visual, self.screen_effects, rainbow) else {
            return Value::Null;
        };
        let passes: Vec<Value> = frame
            .passes
            .iter()
            .map(|pass| match pass {
                crate::screen::Pass::Custom { program, values } => json!(["custom", program, values]),
                _ => json!(pass.packed()),
            })
            .collect();
        json!({ "time": frame.time, "passes": passes, "global": frame.global })
    }

    fn grid(&self) -> (Vec<[f64; 2]>, Vec<f64>) {
        let player = &self.player;
        let end = player.end();
        let timeline = player.timeline();
        let tempo = timeline
            .tempo_marks(f64::MIN, end)
            .into_iter()
            .map(|mark| [mark.at, mark.bpm.to_f64()])
            .collect();
        (tempo, timeline.measure_lines(player.start(), end))
    }

    fn status(&self, now: f64, sample: Sample) -> Value {
        let player = &self.player;
        let transport = player.transport();
        let head = transport.position(now);
        json!({
            "position":head.position,
            "visual":sample.visual,
            "visualWait":sample.visual_wait,
            "visualEnd":sample.visual_end,
            "playing":player.is_playing(now),
            "laps":head.laps,
            "ended":head.has_ended,
            "rate":transport.rate(),
            "scroll":player.scroll_rate(),
            "ringSpeeds":player.ring_speeds(),
            "auto":player.is_auto(),
            "effects":self.layers.effects,
            "screenEffects":self.screen_effects,
            "contacts":self.layers.contacts,
            "loop":transport.loop_range().map(|r| [r.start(), r.end()]),
            "end":player.end(),
        })
    }
}

/// A single parsed source with explicitly selected sidecar files.
#[wasm_bindgen]
pub struct WebDocument {
    chart: Chart,
    picked: PickedFiles,
    package: Option<Package>,
}

#[wasm_bindgen]
impl WebDocument {
    /// List other selectable ADX folders after a failed import, without opening their charts or media.
    #[wasm_bindgen(js_name = retryLevels)]
    pub fn retry_levels(bytes: &[u8], name: &str, format: Option<String>, level: Option<String>) -> Option<String> {
        let format = format.as_deref().map(Format::parse).transpose().ok()?;
        let package = crate::exchange::retry_levels(bytes, name, format, level.as_deref())?;
        Some(json!({ "root": package.root, "levels": package.levels }).to_string())
    }

    /// The player always reads as written. The converter can opt into restoring the embedded original.
    /// Set `catalog` to false to use a file name for detection without hashing the input for the library.
    #[wasm_bindgen(constructor)]
    pub fn new(
        bytes: &[u8],
        format: Option<String>,
        level: Option<String>,
        restore: bool,
        name: Option<String>,
        catalog: Option<bool>,
    ) -> Result<WebDocument, JsError> {
        let format = format.as_deref().map(Format::parse).transpose().map_err(error)?;
        let policy = if restore {
            SourcePolicy::Restore
        } else {
            SourcePolicy::AsWritten
        };
        let chart = Chart::read_file(bytes, name.as_deref(), format, level.as_deref(), policy, true).map_err(error)?;
        Ok(Self {
            chart,
            picked: PickedFiles::default(),
            package: name.filter(|_| catalog.unwrap_or(true)).map(|name| Package {
                files: vec![File::describe(&name, bytes)],
                selector: level,
            }),
        })
    }

    /// Resolve and attach an explicitly selected file.
    pub fn attach(&mut self, name: &str, bytes: Vec<u8>) -> Result<(), JsError> {
        let file = self.package.as_ref().map(|_| File::describe(name, &bytes));
        self.picked.attach(&mut self.chart, name, bytes).map_err(error)?;
        if let (Some(package), Some(file)) = (&mut self.package, file) {
            package.files.push(file);
        }
        Ok(())
    }

    /// Transfer the chart to the live preview.
    pub fn preview(self, id: Option<String>) -> Result<WebPlayer, JsError> {
        Ok(WebPlayer {
            player: Player::open(self.chart, id.as_deref()).map_err(error)?,
            meter: FrameMeter::default(),
            sample_draw: false,
            notes: NoteCounter::default(),
            package: self.package,
            stage: Stage::default(),
            layers: Layers::default(),
            screen_effects: true,
            hud: String::new(),
            clips: Vec::new(),
        })
    }

    /// Describe and validate the document after all selected resources have been attached.
    pub fn inspect(&self) -> String {
        json!(Inspection::new(&self.chart)).to_string()
    }

    /// Convert, encode and verify an independent copy. No filesystem or network access is required.
    pub fn write(&self, settings: &str) -> Result<WebOutput, JsValue> {
        let request: Request = serde_json::from_str(settings).map_err(error)?;
        let output = request.write(&self.chart).map_err(write_error)?;
        let check = match &output.readback {
            Ok(checked) => json!(checked),
            Err(problem) => json!({ "error": problem.to_string() }),
        };
        let html = html_report(self.chart.format(), output.target, &output.report);
        let details = json!({
            "format": output.format.name(),
            "report": output.report,
            "check": check,
        })
        .to_string();
        Ok(WebOutput {
            bytes: output.bytes,
            details,
            html,
        })
    }
}

/// Picture times and the relation between the movie and media clocks.
#[wasm_bindgen]
pub struct WebVideoTiming {
    frames: Vec<f64>,
    replacement: Vec<u8>,
    /// Byte offset of the optional timing patch in the disposable preview copy. Zero if unchanged.
    #[wasm_bindgen(readonly)]
    pub at: usize,
    /// Initial wait handled by the song clock, in seconds.
    #[wasm_bindgen(readonly)]
    pub delay: f64,
    /// WebM default frame duration or shortest MP4 sample interval, in seconds.
    #[wasm_bindgen(readonly)]
    pub period: f64,
    /// End of the visible edit in movie seconds, or infinity without a cut.
    #[wasm_bindgen(readonly)]
    pub end: f64,
    /// Seconds to add to a movie timestamp to obtain the media timestamp.
    #[wasm_bindgen(readonly)]
    pub offset: f64,
    /// True for an MP4 with a single VP9 sample description.
    #[wasm_bindgen(readonly)]
    pub vp9: bool,
}

#[wasm_bindgen]
impl WebVideoTiming {
    /// Take the same-length timing patch for a delayed or reordered preview.
    pub fn replacement(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.replacement)
    }

    /// Consume the index, transferring sorted picture times relative to the preview start.
    pub fn frames(self) -> Vec<f64> {
        self.frames
    }
}

/// Results for transfer out of a worker in a single operation.
#[wasm_bindgen]
pub struct WebOutput {
    bytes: Vec<u8>,
    details: String,
    html: Option<String>,
}

#[wasm_bindgen]
impl WebOutput {
    /// The file report and timing comparison for the serialized result.
    pub fn details(&self) -> String {
        self.details.clone()
    }

    /// Self-contained mapping report, when a target playfield was selected.
    pub fn html(&self) -> Option<String> {
        self.html.clone()
    }

    /// Consume the result and return the file ready for saving.
    pub fn take(self) -> Vec<u8> {
        self.bytes
    }
}

/// Original entries, independent of the imported document and any embedded source.
#[wasm_bindgen]
pub struct WebArchive {
    entries: ArchiveFiles<Cursor<Vec<u8>>>,
}

#[wasm_bindgen]
impl WebArchive {
    /// Validate the directory before offering files for extraction.
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: Vec<u8>) -> Result<WebArchive, JsError> {
        Ok(Self {
            entries: archive(bytes).map_err(error)?,
        })
    }

    /// All safe paths, including unreferenced attachments, in archive order.
    pub fn names(&self) -> Vec<String> {
        self.entries.names()
    }

    /// Return JSON pairs of file names and uncompressed lengths only after every entry passes verification.
    pub fn verify(&mut self) -> Result<String, JsError> {
        Ok(serde_json::to_string(&self.entries.verify().map_err(error)?)?)
    }

    /// Decompress one file in bounded blocks. The worker must discard its buffer on any error.
    #[wasm_bindgen(js_name = copyTo)]
    pub fn copy_to(&mut self, name: &str, sink: FileSink) -> Result<(), JsError> {
        let mut writer = BufWriter::with_capacity(BLOCK, Stream::new(sink, 0));
        let result = self
            .entries
            .copy_to(name, &mut writer)
            .map_err(error)
            .and_then(|()| writer.flush().map_err(error));
        // A failed checksum or host write must not trigger another callback when the buffer is dropped.
        drop(writer.into_parts());
        result
    }

    /// Decompress one named entry with checksum and size checks.
    pub fn read(&mut self, name: &str) -> Result<Vec<u8>, JsError> {
        self.entries.read(name).map_err(error)
    }
}
