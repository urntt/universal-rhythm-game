//! Play-skin preparation stays in the player worker. Pixels cross the boundary only when the mix changes.

use std::sync::Arc;

use serde_json::json;
use urg_resources::mix::{Scope, Slot};
use urg_resources::pack::Folder;
use wasm_bindgen::prelude::*;

use super::{WebPlayer, error};
use crate::skins::{Assignment, Book, Catalog, Context, Edit, EditError, ImportError, Profile, Skin};

fn folder_error(issue: urg_resources::pack::Error) -> JsError {
    match issue {
        urg_resources::pack::Error::Archive(urg_resources::urs::PackError::TooLarge) => error("skin-size"),
        _ => error("skin-folder"),
    }
}

/// Collect only the files requested by the shared folder reader, one asynchronous Blob at a time.
#[wasm_bindgen]
pub struct WebSkinFolder(Folder);

#[wasm_bindgen]
impl WebSkinFolder {
    /// Read the folder's display name, relative paths and declared sizes without reading any media.
    #[wasm_bindgen(constructor)]
    pub fn new(label: &str, names: &str) -> Result<WebSkinFolder, JsError> {
        let listing: Vec<(String, u64)> = serde_json::from_str(names).map_err(|_| error("skin-folder"))?;
        Ok(Self(Folder::new(label, listing).map_err(folder_error)?))
    }

    /// Original picker index to load next.
    pub fn next_file(&self) -> Option<usize> {
        self.0.next_file()
    }

    /// Supply the exact bytes of the requested file.
    pub fn append(&mut self, bytes: &[u8]) -> Result<(), JsError> {
        self.0.append(bytes).map_err(folder_error)
    }

    /// Complete the local copy for regular installation and offline backups.
    pub fn finish(self) -> Result<Vec<u8>, JsError> {
        self.0.finish().map_err(folder_error)
    }
}

/// Media installations for one web worker, reusable across layout and difficulty changes.
#[wasm_bindgen]
#[derive(Default)]
pub struct WebSkins {
    catalog: Catalog,
    cached: Option<(Profile, Arc<Skin>)>,
}

#[wasm_bindgen]
impl WebSkins {
    /// Start with no selected media.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Verify an original. Return only stable error codes, never archive paths or YAML contents.
    pub fn install(&mut self, bytes: &[u8]) -> Result<String, JsError> {
        let count = self.catalog.entries().count();
        let entry = self.catalog.install(bytes).map_err(|issue| {
            error(match issue {
                ImportError::Pack(_) => "skin-invalid",
                ImportError::Empty => "skin-empty",
                ImportError::TooLarge | ImportError::Atlas(_) => "skin-size",
            })
        })?;
        if self.catalog.entries().count() != count {
            self.cached = None;
        }
        serde_json::to_string(&entry).map_err(error)
    }

    /// Uninstall bytes without rewriting any presets.
    pub fn remove(&mut self, id: &str) {
        self.catalog.remove(id);
        self.cached = None;
    }
}

#[wasm_bindgen]
impl WebPlayer {
    /// Apply a candidate only after all selected images are ready. Asking about a conflict does not
    /// change the current stage, audio, clock or stored preferences.
    #[wasm_bindgen(js_name = playSkin)]
    pub fn play_skin(&mut self, library: &mut WebSkins, saved: &str, edit: Option<String>) -> Result<String, JsError> {
        let key = self.inventory().ok().and_then(|p| p.key().ok());
        let view = self.player.view();
        let context = Context::new(view.field(), key.as_deref(), self.player.id());
        let mut book: Book = serde_json::from_str(saved).map_err(|_| error("skin-settings"))?;
        if let Some(action) = edit {
            let edit: Edit = serde_json::from_str(&action).map_err(|_| error("skin-settings"))?;
            match book.edited(&context, view.skin_counts(), edit) {
                Ok(next) => book = next,
                Err(EditError::Conflicts(conflict)) => return Ok(json!({ "conflict": conflict }).to_string()),
                Err(EditError::Name) => return Err(error("skin-name")),
                Err(_) => return Err(error("skin-settings")),
            }
        }
        let profile = book.profile(&context);
        let skin = match &library.cached {
            Some((saved, skin)) if *saved == profile => skin.clone(),
            _ => {
                let skin = library.catalog.prepare(&profile).map_err(|_| error("skin-size"))?;
                library.cached = Some((profile.clone(), skin.clone()));
                skin
            }
        };
        let changed = self
            .stage
            .skin
            .as_ref()
            .is_none_or(|previous| !Arc::ptr_eq(previous, &skin));
        let (name, target) = book.current(&context);
        let lines = view.line_textures().usage(Some(&skin));
        let counts: Vec<_> = view
            .skin_counts()
            .totals()
            .iter()
            .filter(|(slot, _)| !slot.part.is_sound())
            .map(|(slot, count)| {
                let count = if *slot == crate::skins::LineTextures::SLOT {
                    lines.builtin
                } else {
                    *count
                };
                json!({
                    "slot": slot, "count": count,
                    "id": profile.mix.selected(Scope::Variant(*slot)),
                    "problem": skin.sprite(*slot).err(),
                    "replacement": skin.replacement(*slot),
                })
            })
            .collect();
        let size = skin.pixels().map(|image| image.dimensions());
        let sounds: Vec<_> = crate::skins::SKIN_SOUNDS
            .into_iter()
            .map(|(role, part)| {
                let slot = Slot::normal(part);
                let sample = skin.sounds.sample(role);
                json!({
                    "id": profile.mix.selected(Scope::Variant(slot)),
                    "slot": slot, "code": role.code(), "problem": sample.and_then(Result::err),
                    "gain": sample.and_then(Result::ok).map(|s| s.gain),
                })
            })
            .collect();
        let status = json!({
            "book": book,
            "profile": profile,
            "name": name,
            "target": target,
            "assigned": {
                "global": book.assigned(&context, Assignment::Global).unwrap_or_default(),
                "playfield": book.assigned(&context, Assignment::Playfield),
                "chart": book.assigned(&context, Assignment::Chart),
            },
            "canAssignChart": context.chart.is_some(),
            "packs": library.catalog.entries().collect::<Vec<_>>(),
            "selections": library.catalog.selections(&profile, view.skin_counts()),
            "counts": counts,
            "lines": lines,
            "sounds": sounds,
            "soundPriority": skin.sounds.prefer,
            "impactMs": crate::stage::Stage::original_impact(Some(&skin), view.is_ring()) * 1000.0,
            "size": size,
            "changed": changed,
        });
        self.stage.skin = Some(skin);
        Ok(status.to_string())
    }

    /// The chart atlas is independent of saved skin preferences and can be reused across skin edits.
    #[wasm_bindgen(js_name = linePixels)]
    pub fn line_pixels(&self) -> Option<Vec<u8>> {
        Some(self.player.view().line_textures().pixels()?.as_raw().clone())
    }

    /// One tightly packed, unpremultiplied RGBA8 sheet.
    #[wasm_bindgen(js_name = skinPixels)]
    pub fn skin_pixels(&self) -> Option<Vec<u8>> {
        Some(self.stage.skin.as_ref()?.pixels()?.as_raw().clone())
    }

    /// Transfer only a selected skin recording. The chart's recording remains a separate fallback.
    #[wasm_bindgen(js_name = skinSound)]
    pub fn skin_sound(&self, code: u16) -> Option<Vec<u8>> {
        let (role, _) = crate::skins::SKIN_SOUNDS
            .into_iter()
            .find(|(role, _)| role.code() == code)?;
        let sample = self.stage.skin.as_ref()?.sounds.sample(role)?.ok()?;
        Some(sample.bytes.to_vec())
    }
}
