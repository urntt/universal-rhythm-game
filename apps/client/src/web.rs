//! Web Worker entry points. Keep the parsed chart, renderer and timeline on the Rust side.

use std::io::Cursor;

use serde_json::{Value, json};
use urg_converter::Options;
use urg_converter::html::{ReportPage, render_file};
use urg_gameplay::demo::{Target, Value as Score};
use urg_gameplay::ring::Part;
use urg_playback::Unit;
use urg_renderer::batch::STRIDE;
use urg_urc::PlayfieldKind;
use urg_urc::package::ArchiveFiles;
use urg_wasm::{Chart, Format};
use wasm_bindgen::prelude::*;

use crate::Player;
use crate::exchange::{PickedFiles, Request, archive};
use crate::stage::{Layers, Stage};

/// One local file, used only in the player worker.
#[wasm_bindgen]
pub struct WebPlayer {
    player: Player,
    stage: Stage,
    layers: Layers,
    hud: String,
}

fn error(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

fn field_name(field: PlayfieldKind) -> &'static str {
    match field {
        PlayfieldKind::Ring => "ring",
        PlayfieldKind::Lines => "lines",
    }
}

#[wasm_bindgen]
impl WebPlayer {
    /// Copy one packaged resource, or return undefined when unavailable.
    pub fn resource(&self, name: &str) -> Option<Vec<u8>> {
        self.player.source().file_bytes(name).map(<[u8]>::to_vec)
    }

    /// Select a difficulty, leaving the previous preview intact if preparation fails.
    pub fn select(&mut self, id: &str) -> Result<(), JsError> {
        self.player.select(id).map_err(error)
    }

    /// Change the active layout, preferring the original when available.
    pub fn layout(&mut self, field: &str, settings: &str) -> Result<(), JsError> {
        let options: Options = serde_json::from_str(settings).map_err(error)?;
        let target = urg_wasm::parse_target(field).map_err(error)?;
        self.player.switch_with(target, &options).map_err(error)
    }

    /// Current song, timing marks and display data. Never includes file bytes.
    pub fn describe(&self) -> Result<String, JsError> {
        let player = &self.player;
        let source = player.source();
        let document = source.document();
        let charts: Vec<_> = document
            .charts
            .iter()
            .map(|chart| {
                json!({
                    "id": chart.id,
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
        let tempo: Vec<_> = player
            .timeline()
            .tempo_marks(f64::MIN, end)
            .iter()
            .map(|mark| [mark.at, mark.bpm.to_f64()])
            .collect();
        let preview = player.view();
        let bucket = (end / 1024.0).max(0.01);
        let parts = preview.demo().hits();
        let mut sounds: Vec<_> = parts
            .iter()
            .map(|hit| {
                let is_path = matches!(
                    hit.target,
                    Target::Ring {
                        part: Part::Path(_),
                        ..
                    }
                );
                [hit.start, hit.at, if is_path { 1.0 } else { 0.0 }]
            })
            .collect();
        sounds.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let media = source.media_paths(Some(player.id())).map_err(error)?;
        let problems: Vec<_> = source.diagnostics().iter().map(|issue| &issue.code).collect();
        Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "stride": STRIDE,
            "title": document.metadata.title,
            "artist": document.metadata.artist,
            "format": source.format().name(),
            "charts": charts,
            "id": player.id(),
            "field": field_name(field),
            "mapping": preview.report().map(|report| &report.summary),
            "media": media,
            "problems": problems,
            "start": start, "end": end, "tempo": tempo,
            "bars": player.timeline().measure_lines(start, end),
            "bucket": bucket, "density": preview.notes().density(bucket),
            "sounds": sounds,
        })
        .to_string())
    }

    /// Apply a transport command at the host's monotonic timestamp, in seconds.
    pub fn control(&mut self, command: &str, now: f64, a: f64, b: f64) -> Result<String, JsError> {
        if !now.is_finite() {
            return Err(JsError::new("invalid clock"));
        }
        let player = &mut self.player;
        match command {
            "play" => player.play(now),
            "pause" => player.pause(now),
            "seek" => player.seek(now, a).map_err(error)?,
            "rate" => player.set_rate(now, a).map_err(error)?,
            "audio" => player.set_audio_length(now, (a > 0.0).then_some(a)).map_err(error)?,
            "scroll" => player.set_scroll_rate(a).map_err(error)?,
            "auto" => player.set_auto(a != 0.0),
            "effects" => self.layers.effects = a != 0.0,
            "contacts" => self.layers.contacts = a != 0.0,
            "loop" => player.set_loop(now, Some((a, b))).map_err(error)?,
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
        Ok(self.status(now).to_string())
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
        let demo = self
            .stage
            .draw(&self.player, sample.visual, [width, height], self.layers);
        let location = self.player.timeline().locate(sample.at);
        let labels: Vec<_> = self
            .stage
            .labels
            .iter()
            .map(|label| {
                json!({
                    "text": label.text,
                    "x":label.center.0, "y":label.center.1,
                    "angle": label.angle, "size":label.size, "scale":label.scale,
                    "color":label.color, "opacity":label.opacity,
                })
            })
            .collect();
        let mut hud = self.status(now);
        hud["at"] = json!(sample.at);
        hud["visual"] = json!(sample.visual);
        hud["resync"] = json!(sample.resync);
        hud["measure"] = json!(location.measure);
        hud["beat"] = json!(location.beat_in_measure);
        hud["combo"] = json!(demo.map(|d| d.combo));
        hud["last"] = json!(demo.and_then(|d| d.last.map(|hit| hit.at)));
        hud["score"] = json!(demo.map(|d| match d.score {
            Score::Achievement(value) => value,
            Score::Points(value) => f64::from(value),
        }));
        hud["truncated"] = json!(self.stage.batch.is_truncated());
        hud["labels"] = Value::Array(labels);
        self.hud = hud.to_string();
        self.stage.batch.data().to_vec()
    }

    /// Display state for the last frame, sampled together with the drawing data.
    pub fn hud(&self) -> String {
        self.hud.clone()
    }
}

impl WebPlayer {
    fn status(&self, now: f64) -> Value {
        let player = &self.player;
        let transport = player.transport();
        let head = transport.position(now);
        json!({
            "position":head.position,
            "playing":player.is_playing(now),
            "laps":head.laps,
            "ended":head.has_ended,
            "rate":transport.rate(),
            "scroll":player.scroll_rate(),
            "auto":player.is_auto(),
            "effects":self.layers.effects,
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
}

#[wasm_bindgen]
impl WebDocument {
    /// The player always reads as written. The converter can opt into restoring the embedded original.
    #[wasm_bindgen(constructor)]
    pub fn new(
        bytes: &[u8],
        format: Option<String>,
        level: Option<String>,
        restore: bool,
    ) -> Result<WebDocument, JsError> {
        let format = format.as_deref().map(Format::parse).transpose().map_err(error)?;
        let chart = if restore {
            Chart::read_level(bytes, format, level.as_deref())
        } else {
            Chart::read_as_written(bytes, format, level.as_deref(), true)
        }
        .map_err(error)?;
        Ok(Self {
            chart,
            picked: PickedFiles::default(),
        })
    }

    /// Resolve and attach an explicitly selected file.
    pub fn attach(&mut self, name: &str, bytes: Vec<u8>) -> Result<(), JsError> {
        self.picked.attach(&mut self.chart, name, bytes).map_err(error)
    }

    /// Transfer the chart to the live preview.
    pub fn preview(self, id: Option<String>) -> Result<WebPlayer, JsError> {
        Ok(WebPlayer {
            player: Player::open(self.chart, id.as_deref()).map_err(error)?,
            stage: Stage::default(),
            layers: Layers::default(),
            hud: String::new(),
        })
    }

    /// Describe and validate the document after all selected resources have been attached.
    pub fn inspect(&self) -> String {
        let chart = &self.chart;
        json!({
            "info": chart.info(),
            "read": chart.diagnostics(),
            "validation": chart.validate(),
            "missing": chart.missing_resources(),
            "credits": chart.credits_text(),
        })
        .to_string()
    }

    /// Convert, encode and verify an independent copy. No filesystem or network access is required.
    pub fn write(&self, settings: &str) -> Result<WebOutput, JsError> {
        let request: Request = serde_json::from_str(settings).map_err(error)?;
        let output = request.write(&self.chart).map_err(error)?;
        let check = match &output.readback {
            Ok(checked) => json!(checked),
            Err(problem) => json!({ "error": problem.to_string() }),
        };
        let html = output.target.map(|target| {
            render_file(
                &output.report,
                &ReportPage {
                    source: self.chart.format().name(),
                    target,
                },
            )
        });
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

    /// Decompress one named entry with checksum and size checks.
    pub fn read(&mut self, name: &str) -> Result<Vec<u8>, JsError> {
        self.entries.read(name).map_err(error)
    }
}
