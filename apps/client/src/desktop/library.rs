//! Native offline catalog, per-package difficulty selection and original-file storage.

mod browse;
mod jobs;
mod store;

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use urg_library::local::{Entry, Package};
use urg_playback::{Bookmarks, SAME_BOOKMARK};

pub use browse::{Browser, Command, FILTERS, Filter, ORDERS, Order};
pub use jobs::{Event, Task};
use jobs::{Job, Request};
pub(crate) use store::Store;

use crate::Sample;
use crate::profile::Profile;
use crate::song::{Input, Song};
use crate::worker::Wake;

pub struct Library {
    pub entries: Vec<Entry>,
    pub browser: Browser,
    pub issue: bool,
    active: Option<Entry>,
    visit_time: Option<i64>,
    store: Option<Store>,
    official: Vec<(Sample, Entry)>,
    pub wake: Wake,
    job: Option<Job>,
    next_open: Option<Request>,
}

fn set_progress(entry: &mut Entry, id: &str, position: Option<f64>) {
    if let Some(at) = position {
        entry.resume_seconds.insert(id.to_owned(), at);
    } else {
        entry.resume_seconds.remove(id);
    }
}

pub(crate) fn official_entries() -> Result<Vec<(Sample, Entry)>> {
    let entries: Vec<Entry> = serde_json::from_str(include_str!("../../official.json"))?;
    let mut official = Vec::new();
    for entry in entries {
        entry.check()?;
        let sample = match entry.card.format.as_str() {
            "adx" => Sample::Adx,
            "pez" => Sample::Pez,
            _ => anyhow::bail!("unsupported built-in sample"),
        };
        official.push((sample, entry));
    }
    Ok(official)
}

impl Library {
    pub fn load(profile: &Profile) -> Result<Self> {
        let official = official_entries()?;
        let store = profile.root().map(Store::new);
        let loaded = store.as_ref().map(Store::load).transpose();
        let issue = loaded.is_err();
        let mut library = Self {
            entries: Vec::new(),
            browser: Browser::default(),
            issue,
            active: None,
            visit_time: None,
            store: store.filter(|_| !issue && !profile.read_only()),
            official,
            wake: Wake::default(),
            job: None,
            next_open: None,
        };
        library.replace(loaded.ok().flatten().unwrap_or_default());
        Ok(library)
    }

    pub fn sample(&self, key: &str) -> Option<Sample> {
        self.official
            .iter()
            .find(|(_, seed)| seed.card.id == key)
            .map(|(sample, _)| *sample)
    }

    /// Search guarantees at least one visible difficulty per match.
    pub fn preferred_level(&self, hit: &urg_library::Hit) -> usize {
        let entry = &self.entries[hit.card];
        hit.levels
            .iter()
            .copied()
            .find(|&i| entry.ids[i] == entry.selected)
            .unwrap_or(hit.levels[0])
    }

    pub fn active(&self) -> Option<&Entry> {
        self.active.as_ref()
    }

    /// Find the original keyboard selection among the current search results.
    pub fn focus_target(&self, package: &str, difficulty: &str) -> Command {
        let Some(hit) = self
            .browser
            .hits
            .iter()
            .find(|hit| self.entries[hit.card].card.id == package)
        else {
            return Command::Search;
        };
        let level = hit
            .levels
            .iter()
            .copied()
            .find(|&i| self.entries[hit.card].ids[i] == difficulty)
            .unwrap_or_else(|| self.preferred_level(hit));
        Command::Pick(hit.card, level)
    }

    pub fn favorite(&self) -> bool {
        self.active.as_ref().is_some_and(|entry| entry.card.favorite)
    }

    pub fn temporary(&self) -> bool {
        self.store.is_none()
    }

    pub fn backend(&self) -> Option<Store> {
        self.store.clone()
    }

    pub fn restored(&mut self, entries: Vec<Entry>, song: Option<&mut Song>) -> Result<()> {
        self.replace(entries);
        if let Some(active) = &mut self.active
            && let Some(entry) = self.entries.iter().find(|entry| entry.card.id == active.card.id)
        {
            let selected = active.selected.clone();
            active.clone_from(entry);
            active.selected = selected;
            if let Some(song) = song {
                *song.player.bookmarks_mut() = active.bookmarks()?;
            }
        }
        Ok(())
    }

    fn replace(&mut self, mut entries: Vec<Entry>) {
        for (_, seed) in &self.official {
            if !entries.iter().any(|entry| entry.card.id == seed.card.id) {
                entries.push(seed.clone());
            }
        }
        self.entries = entries;
        self.browser.refresh(&self.entries);
    }

    fn insert(&mut self, entry: Entry) {
        if let Some(saved) = self.entries.iter_mut().find(|e| e.card.id == entry.card.id) {
            *saved = entry;
        } else {
            self.entries.push(entry);
        }
        self.browser.refresh(&self.entries);
    }

    pub fn identify(&self, input: &Input) -> Result<Package> {
        if let Some(which) = input.sample
            && let Some((_, seed)) = self.official.iter().find(|(sample, _)| *sample == which)
        {
            return Ok(seed.package.clone());
        }
        input.package()
    }

    pub fn preferred(&self, package: &Package) -> Option<&str> {
        self.entries
            .iter()
            .find(|entry| entry.package == *package)
            .map(|entry| entry.selected.as_str())
    }

    fn edit(&self, seed: &Entry, update: impl FnOnce(&mut Entry) -> Result<()>) -> Result<Entry> {
        if let Some(store) = &self.store {
            return store.edit(seed, update);
        }
        let mut copy = seed.clone();
        update(&mut copy)?;
        copy.check()?;
        Ok(copy)
    }

    /// Update history only after successfully creating the player, preserving other windows' edits.
    pub fn visit(&mut self, song: &mut Song, package: Package) -> Result<()> {
        self.cancel_open();
        self.browser.blur();
        self.active = None;
        self.visit_time = None;
        let player = &mut song.player;
        let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
        let source = if self.sample(&package.key()?).is_some() {
            "official"
        } else {
            "local"
        };
        let mut seed = song.catalog.opened(package, source, player.id(), now)?;
        let status = self.record_visit(&mut seed);
        *player.bookmarks_mut() = seed.bookmarks()?;
        if status.is_ok() {
            self.visit_time = seed.last_opened;
        }
        self.active = Some(seed.clone());
        self.insert(seed);
        status
    }

    fn record_visit(&self, seed: &mut Entry) -> Result<()> {
        let cached = || self.entries.iter().find(|e| e.card.id == seed.card.id).cloned();
        let (previous, status) = if let Some(store) = &self.store {
            let result = store.change(seed, |entry| {
                entry.selected.clone_from(&seed.selected);
                entry.last_opened = seed.last_opened;
                Ok(())
            });
            match result {
                Ok(saved) => {
                    *seed = saved;
                    return Ok(());
                }
                // A failed visit must still report the write error. Prefer the last committed row
                // to stale window state, including a confirmed removal by a different window.
                Err(write) => match store.lookup(&seed.card.id) {
                    Ok(saved) => (saved, Err(write)),
                    Err(read) => (cached(), Err(write.context(format!("library refresh failed: {read}")))),
                },
            }
        } else {
            (cached(), Ok(()))
        };
        if let Some(saved) = previous {
            seed.card.added_at = saved.card.added_at;
            seed.card.favorite = saved.card.favorite;
            seed.managed = saved.managed;
            seed.marks = saved.marks;
            seed.visual_offsets_ms = saved.visual_offsets_ms;
            seed.resume_seconds = saved.resume_seconds;
            seed.view_overrides = saved.view_overrides;
        }
        status
    }

    fn change_level(&mut self, update: impl FnOnce(&mut Entry) -> Result<()>) -> Result<&Entry> {
        let seed = self.active.as_ref().context("no active library entry")?;
        let selected = seed.selected.clone();
        let mut saved = self.edit(seed, |entry| {
            // Another window can select a different difficulty between opening this one and making an edit.
            let previous = std::mem::replace(&mut entry.selected, seed.selected.clone());
            update(entry)?;
            entry.selected = previous;
            Ok(())
        })?;
        self.insert(saved.clone());
        saved.selected = selected;
        Ok(self.active.insert(saved))
    }

    pub fn mark(&mut self, position: f64, visible: &Bookmarks) -> Result<Bookmarks> {
        let saved = self.change_level(|entry| {
            let mut marks = entry.bookmarks()?;
            // Select against the displayed list. A different window may already have removed
            // this bookmark or added a named one while we still showed an empty spot.
            if let Some(mark) = visible.get_near(position, SAME_BOOKMARK) {
                marks.remove_near(mark.position, 0.0);
            } else if marks.get_near(position, SAME_BOOKMARK).is_none() {
                marks.add(position, "")?;
            }
            entry.set_bookmarks(&marks);
            Ok(())
        })?;
        Ok(saved.bookmarks()?)
    }

    pub fn overrides(&self) -> urg_library::local::ViewOverrides {
        self.active().map(Entry::overrides).unwrap_or_default()
    }

    pub fn edit_overrides(&mut self, edit: impl FnOnce(&mut urg_library::local::ViewOverrides)) -> Result<()> {
        self.change_level(|entry| Ok(entry.edit_overrides(edit)?))?;
        Ok(())
    }

    pub fn checkpoint(&mut self, at: Option<f64>) -> Result<()> {
        let (Some(active), Some(visit)) = (&self.active, self.visit_time) else {
            return Ok(());
        };
        if active.resume_seconds.get(&active.selected).copied() == at {
            return Ok(());
        }
        let saved = if let Some(store) = &self.store {
            let Some(entry) = store.checkpoint(active, visit, at)? else {
                self.visit_time = None;
                if let Some(active) = &mut self.active {
                    active.resume_seconds.clear();
                }
                return Ok(());
            };
            entry
        } else {
            let mut entry = active.clone();
            set_progress(&mut entry, &active.selected, at);
            entry.check()?;
            entry
        };
        self.accept(saved);
        Ok(())
    }

    pub fn chart_offset(&self) -> i32 {
        self.active.as_ref().map_or(0, Entry::visual_offset_ms)
    }

    pub fn set_chart_offset(&mut self, ms: i32) -> Result<()> {
        self.change_level(|entry| Ok(entry.set_visual_offset_ms(ms)?))?;
        Ok(())
    }

    pub fn toggle(&mut self, input: &Input) -> Result<()> {
        ensure!(!self.busy(), "library busy");
        let seed = self.active.as_ref().context("no active library entry")?;
        let favorite = !seed.card.favorite;
        if favorite && !seed.managed && self.sample(&seed.card.id).is_none() {
            let store = self
                .store
                .clone()
                .context("a data folder is required to retain originals")?;
            let input = input.clone();
            let entry = seed.clone();
            self.spawn(Task::Save, move |_| {
                Ok(Event::Originals(Box::new(store.store_originals(entry, &input)?)))
            })?;
        } else {
            let saved = self.edit(seed, |entry| {
                entry.card.favorite = favorite;
                Ok(())
            })?;
            self.accept(saved);
        }
        Ok(())
    }

    fn accept(&mut self, entry: Entry) {
        if let Some(active) = self.active.as_mut().filter(|a| a.card.id == entry.card.id) {
            let selected = active.selected.clone();
            active.clone_from(&entry);
            active.selected = selected;
        }
        self.insert(entry);
    }

    pub fn collected(&mut self, originals: store::StoredOriginals) -> Result<()> {
        // A bookmark or offset may have changed while the worker was publishing the files.
        // Commit against the latest row without competing for the same window's SQLite write lock.
        self.accept(originals.collect()?);
        Ok(())
    }

    pub fn clear_recent(&mut self) -> Result<()> {
        // A failed attempt must be confirmed again, even if the busy worker finishes on the next event.
        self.browser.blur();
        ensure!(!self.busy(), "library busy");
        let kept = if let Some(store) = &self.store {
            store.clear_recent()?
        } else {
            let mut kept = self.entries.clone();
            kept.retain_mut(Entry::clear_recent);
            kept
        };
        self.visit_time = None;
        if let Some(active) = &mut self.active {
            active.clear_recent();
        }
        self.browser.scroll = 0.0;
        self.replace(kept);
        Ok(())
    }

    pub fn needs_files(&self, card: usize) -> bool {
        self.entries.get(card).is_some_and(|e| {
            !e.managed
                && self.sample(&e.card.id).is_none()
                && self.active.as_ref().is_none_or(|active| active.card.id != e.card.id)
        })
    }

    pub fn pick(&self, card: usize, level: usize) -> Result<(&Entry, String)> {
        let entry = self.entries.get(card).context("unknown library item")?;
        let id = entry.ids.get(level).context("unknown difficulty")?;
        Ok((entry, id.clone()))
    }
}

#[cfg(test)]
mod tests;
