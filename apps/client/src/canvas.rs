//! Project native falling charts in the current stage, without modifying the source or a mapped layout.

use std::borrow::Cow;
use std::sync::Mutex;

use urg_renderer::lines::LineScene;
use urg_wasm::{Chart, Format};

const DEFAULT_RATIO: f64 = 16.0 / 9.0;
const MAX_RATIO: f64 = 32.0;

#[derive(Clone, Copy)]
struct Limit {
    ratio: f64,
    fixed: bool,
}

impl Limit {
    fn read(source: &Chart) -> Option<Self> {
        let info = source.document().metadata.extensions.object("pez");
        if source.format() != Format::Pez && info.is_none() {
            return None;
        }
        let ratio = info
            .and_then(|i| i.get("aspectRatio")?.as_f64())
            .filter(|r| (1.0 / MAX_RATIO..=MAX_RATIO).contains(r))
            .unwrap_or(DEFAULT_RATIO);
        let fixed = info.and_then(|i| i.get("forceAspectRatio")?.as_bool()).unwrap_or(false);
        Some(Self { ratio, fixed })
    }

    // Phira 0.8.3, prpr/src/core/resource.rs: outside forced mode the chart specifies an upper bound.
    fn fit(self, [width, height]: [f64; 2]) -> Option<f64> {
        if ![width, height].iter().all(|n| n.is_finite() && *n > 0.0) {
            return None;
        }
        Some(if self.fixed {
            self.ratio
        } else {
            self.ratio.min(width / height).max(1.0 / MAX_RATIO)
        })
    }
}

#[derive(Default)]
pub(crate) struct Canvas {
    limit: Option<Limit>,
    last: Mutex<Option<(f64, LineScene)>>,
}

impl Canvas {
    pub(crate) fn new(source: &Chart) -> Self {
        Self {
            limit: Limit::read(source),
            ..Self::default()
        }
    }

    pub(crate) fn project<'a>(&self, scene: &'a LineScene, size: [f64; 2]) -> Cow<'a, LineScene> {
        let Some(ratio) = self.limit.and_then(|limit| limit.fit(size)) else {
            return Cow::Borrowed(scene);
        };
        // Reuse painted lines across frames, video placement and HUD queries. Each view has exactly one source
        // scene. Cache only the last projection so dragging a panel cannot retain a series of resampled drawings.
        let mut last = self.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((key, projected)) = last.as_ref()
            && *key == ratio
        {
            return Cow::Owned(projected.clone());
        }
        let projected = scene.clone().with_aspect_ratio(ratio);
        *last = Some((ratio, projected.clone()));
        Cow::Owned(projected)
    }
}
