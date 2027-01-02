//! Resolve a note's own recording independently of the play skin's Tap, Drag and Flick sounds.

use std::collections::BTreeMap;
use std::sync::Arc;

use urg_resources::conversion::Part;
use urg_resources::mix::{Mix, Problem, Scope, Slot};
use urg_resources::pack::Pack;
use urg_resources::skin::{Prefer, Source};

use crate::Sound;

/// Sound roles with independent play-skin slots. Slide paths retain the player's own cue.
pub const SKIN_SOUNDS: [(Sound, Part); 3] = [
    (Sound::Tap, Part::TapSound),
    (Sound::Drag, Part::DragSound),
    (Sound::Flick, Part::FlickSound),
];

/// A selected local recording, with its own gain before the user's hit-sound volume.
#[derive(Clone, Debug)]
pub struct HitSample {
    /// Stable ID of the local recording's pack.
    pub id: String,
    /// The unmodified encoded audio file.
    pub bytes: Arc<[u8]>,
    /// Intrinsic gain in the inclusive range zero to one.
    pub gain: f64,
    /// Decoded off the audio thread on desktop. Browser decoding is asynchronous in the host.
    #[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
    pub clip: crate::audio::Clip,
}

impl HitSample {
    fn new(id: &str, pack: &Pack, slot: Slot) -> Result<Self, Problem> {
        let (asset, bytes) = pack.shared_asset(slot)?;
        let gain = asset.look.opacity;
        if bytes.is_empty() || !(0.0..=1.0).contains(&gain) {
            return Err(Problem::Invalid);
        }
        Ok(Self {
            id: id.to_owned(),
            bytes: bytes.clone(),
            gain,
            #[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
            clip: crate::audio::Clip::decode_with_gain(bytes.clone(), gain as f32).map_err(|_| Problem::Invalid)?,
        })
    }
}

/// One composition. An unselected recording and a missing or undecodable selection are distinct.
#[derive(Clone, Debug, Default)]
pub struct HitSounds {
    /// Priority applies per note. A missing preferred recording never silences the other one.
    pub prefer: Prefer,
    samples: BTreeMap<Sound, Result<HitSample, Problem>>,
}

impl HitSounds {
    pub(super) fn collect(mix: &Mix, packs: &BTreeMap<String, Pack>) -> Self {
        let mut samples = BTreeMap::new();
        for (role, part) in SKIN_SOUNDS {
            let slot = Slot::normal(part);
            if let Some(id) = mix.selected(Scope::Variant(slot)) {
                let result = packs
                    .get(id)
                    .ok_or(Problem::Uninstalled)
                    .and_then(|pack| HitSample::new(id, pack, slot));
                samples.insert(role, result);
            }
        }
        Self {
            samples,
            ..Self::default()
        }
    }

    /// Return a recording or the specific fallback reason for a selected role.
    pub fn sample(&self, role: Sound) -> Option<Result<&HitSample, Problem>> {
        self.samples
            .get(&role)
            .map(|result| result.as_ref().map_err(|&problem| problem))
    }

    /// Which source supplies this cue after checking its actual chart recording and the chosen pack.
    pub fn source(&self, role: Sound, chart_plays: bool) -> Source {
        if chart_plays && self.prefer == Prefer::Chart {
            Source::Chart
        } else if self.sample(role).is_some_and(|sample| sample.is_ok()) {
            Source::Player
        } else if chart_plays {
            Source::Chart
        } else {
            Source::Default
        }
    }

    /// Whether the scheduled samples can be left untouched when only an image or preset name changed.
    pub fn same_bank(&self, other: &Self) -> bool {
        let mut any = false;
        for (role, _) in SKIN_SOUNDS {
            let a = self.sample(role).and_then(Result::ok);
            let b = other.sample(role).and_then(Result::ok);
            if a.map(|s| &s.id) != b.map(|s| &s.id) {
                return false;
            }
            any |= a.is_some();
        }
        !any || self.prefer == other.prefer
    }
}
