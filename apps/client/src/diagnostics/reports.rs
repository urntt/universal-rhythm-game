//! Report composition never reads a device, the filesystem, the network or the user's environment variables.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use urg_logging::Redactor;
use urg_logging::report::{Kind, MAX_LOG_ENTRIES, Report};

use super::Record;

/// Maximum number of Unicode scalar values in each free-form field.
pub const MAX_TEXT: usize = 4096;

/// Known display backends. Device names and driver strings are not collected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Renderer {
    /// Display backend not initialized or unrecognized.
    #[default]
    Unknown,
    /// Metal.
    Metal,
    /// Vulkan.
    Vulkan,
    /// Direct3D 12.
    Dx12,
    /// Desktop OpenGL.
    Gl,
    /// Browser WebGL 2.
    WebGl2,
    /// Browser Canvas 2D.
    Canvas2d,
}

impl Renderer {
    /// Extract just a known API from a player display label. Discard any additional details.
    pub fn from_label(name: &str) -> Self {
        match name.split(" · ").next() {
            Some("Metal") => Self::Metal,
            Some("Vulkan") => Self::Vulkan,
            Some("Dx12") => Self::Dx12,
            Some("Gl") => Self::Gl,
            Some("WebGL 2") => Self::WebGl2,
            Some("Canvas 2D") => Self::Canvas2d,
            _ => Self::Unknown,
        }
    }
}

/// Minimal optional runtime context. OS and architecture are compile-time targets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Environment {
    /// Display backend selected for this session.
    pub renderer: Renderer,
}

impl Environment {
    fn fields(self) -> BTreeMap<String, String> {
        let host = if cfg!(target_arch = "wasm32") {
            "web"
        } else {
            std::env::consts::OS
        };
        BTreeMap::from([
            ("platform".into(), host.into()),
            ("target".into(), std::env::consts::ARCH.into()),
            ("renderer".into(), format!("{:?}", self.renderer)),
        ])
    }

    /// Export the current runtime alone, without any events, exception data or draft fields.
    pub fn to_text(self) -> String {
        let mut text = format!("URG {}\n[environment]\n", env!("CARGO_PKG_VERSION"));
        for (key, value) in self.fields() {
            text.push_str(&format!("{key}: {value}\n"));
        }
        text
    }
}

/// A draft belongs to the open viewer. Do not store the user's input in the run log.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Draft {
    /// Player's description of the problem.
    pub description: String,
    /// How to reproduce the problem.
    pub steps: String,
    /// Attach the runtime context.
    pub environment: bool,
    /// Attach the most recent matching events.
    pub log: bool,
}

impl Draft {
    /// Whether the free-form fields are within the player limits.
    pub fn valid(&self) -> bool {
        self.description.chars().count() <= MAX_TEXT && self.steps.chars().count() <= MAX_TEXT
    }
}

pub(super) fn attach(report: &mut Report, selected: &[Record]) {
    let start = selected.len().saturating_sub(MAX_LOG_ENTRIES);
    report.log = selected[start..].iter().map(|record| record.entry()).collect();
}

/// Generate a redacted, local report. Supply the chronological output from [`super::select`].
/// Returns `None` for oversized drafts. Export the returned object after preview, without regenerating it.
pub fn diagnostic(now: i64, environment: Environment, selected: &[Record], draft: &Draft) -> Option<Report> {
    if !draft.valid() {
        return None;
    }
    let mut report = Report::new(
        &format!("local-{now}"),
        Kind::Diagnostic,
        now,
        env!("CARGO_PKG_VERSION"),
    );
    if draft.environment {
        report.environment = environment.fields();
    }
    if draft.log {
        attach(&mut report, selected);
    }
    let redactor = Redactor::new();
    report.description = redactor.redact(&draft.description);
    report.steps = redactor.redact(&draft.steps);
    Some(report)
}
