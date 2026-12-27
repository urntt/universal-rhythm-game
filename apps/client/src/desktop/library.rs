//! Native offline catalog, per-package difficulty selection and original-file storage.

mod browse;
mod store;

use std::thread::{Builder, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use urg_library::local::{Entry, Package};
use urg_playback::{Bookmarks, SAME_BOOKMARK};

pub use browse::{Browser, Command, Filter, Order};
pub(crate) use store::Store;

use crate::Sample;
use crate::profile::Profile;
use crate::song::{Input, Song};

pub enum Event {
    Saved(Box<Entry>),
    Loaded(Input, String),
    Cancelled,
}

struct Job {
    handle: JoinHandle<Result<Event>>,
    writing: bool,
    cancelled: bool,
}

pub struct Library {
    pub entries: Vec<Entry>,
    pub browser: Browser,
    pub issue: bool,
    active: Option<Entry>,
    store: Option<Store>,
    official: Vec<(Sample, Entry)>,
    job: Option<Job>,
    next_open: Option<(Entry, String)>,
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
            store: store.filter(|_| !issue && !profile.read_only()),
            official,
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

    pub fn busy(&self) -> bool {
        self.job.is_some() || self.next_open.is_some()
    }

    pub fn writing(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.writing)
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
        let player = &mut song.player;
        let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
        let source = if self.sample(&package.key()?).is_some() {
            "official"
        } else {
            "local"
        };
        let chart = player.source();
        let mut seed = Entry::opened(
            package,
            chart.document(),
            chart.format().name(),
            source,
            player.id(),
            now,
        )?;
        let result = self.store.as_ref().map(|store| {
            store.change(&seed, |entry| {
                entry.selected.clone_from(&seed.selected);
                entry.last_opened = Some(now);
                Ok(())
            })
        });
        // In-memory visits and locked databases can use the previous view. A missing row in a successful
        // transaction must start from the fresh chart, even when this window has a cached copy.
        let status = match result {
            Some(Ok(saved)) => {
                seed = saved;
                Ok(())
            }
            other => {
                if let Some(saved) = self.entries.iter().find(|e| e.card.id == seed.card.id) {
                    seed.card.added_at = saved.card.added_at;
                    seed.card.favorite = saved.card.favorite;
                    seed.managed = saved.managed;
                    seed.marks.clone_from(&saved.marks);
                    seed.visual_offsets_ms.clone_from(&saved.visual_offsets_ms);
                }
                other.transpose().map(|_| ())
            }
        };
        *player.bookmarks_mut() = seed.bookmarks()?;
        self.active = Some(seed.clone());
        self.insert(seed);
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

    pub fn mark(&mut self, position: f64, remove: bool) -> Result<Bookmarks> {
        let saved = self.change_level(|entry| {
            let mut marks = entry.bookmarks()?;
            if remove {
                marks.remove_near(position, SAME_BOOKMARK);
            } else {
                marks.add(position, "")?;
            }
            entry.set_bookmarks(&marks);
            Ok(())
        })?;
        Ok(saved.bookmarks()?)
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
            self.spawn(true, move || Ok(Event::Saved(Box::new(store.collect(&entry, &input)?))))?;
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

    pub fn saved(&mut self, mut entry: Entry) {
        // Collection starts only on unmanaged previews. An intervening local edit that saw the managed
        // flag already read a transaction at least as recent as the collection. Preserve its newer fields.
        if let Some(current) = self.entries.iter().find(|e| e.card.id == entry.card.id)
            && current.managed
        {
            entry.selected.clone_from(&current.selected);
            entry.last_opened = current.last_opened;
            entry.marks.clone_from(&current.marks);
            entry.visual_offsets_ms.clone_from(&current.visual_offsets_ms);
        }
        self.accept(entry);
    }

    pub fn clear_recent(&mut self) -> Result<()> {
        ensure!(!self.busy(), "library busy");
        let kept = if let Some(store) = &self.store {
            store.clear_recent()?
        } else {
            let mut kept = self.entries.clone();
            kept.retain_mut(Entry::clear_recent);
            kept
        };
        if let Some(active) = &mut self.active {
            active.last_opened = None;
        }
        self.browser.blur();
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

    pub fn reopen(&mut self, card: usize, level: usize) -> Result<()> {
        let (entry, id) = self.pick(card, level)?;
        let entry = entry.clone();
        self.cancel_open();
        if self.job.is_some() {
            // Keep only the newest request while the worker releases the previous files.
            // A concurrent save can reorder the cards, so retain the entry and difficulty, not their indexes.
            self.next_open = Some((entry, id));
            return Ok(());
        }
        self.read_original(entry, id)
    }

    fn read_original(&mut self, entry: Entry, id: String) -> Result<()> {
        let store = self.store.clone().context("cannot read originals")?;
        self.spawn(false, move || Ok(Event::Loaded(store.reopen(&entry)?, id)))
    }

    fn spawn(&mut self, writing: bool, work: impl FnOnce() -> Result<Event> + Send + 'static) -> Result<()> {
        ensure!(!self.busy(), "library busy");
        let handle = Builder::new().name("urg-library".into()).spawn(work)?;
        self.job = Some(Job {
            handle,
            writing,
            cancelled: false,
        });
        Ok(())
    }

    pub fn cancel_open(&mut self) {
        self.next_open = None;
        if let Some(job) = &mut self.job
            && !job.writing
        {
            job.cancelled = true;
        }
    }

    pub fn poll(&mut self) -> Option<Result<Event>> {
        // Deliver the outcome of a write before starting any queued read.
        if self.job.is_none()
            && let Some((entry, id)) = self.next_open.take()
            && let Err(error) = self.read_original(entry, id)
        {
            return Some(Err(error));
        }
        if !self.job.as_ref()?.handle.is_finished() {
            return None;
        }
        let job = self.job.take()?;
        let result = job
            .handle
            .join()
            .map_err(|_| anyhow::anyhow!("library worker failed"))
            .and_then(|r| r);
        Some(if job.cancelled { Ok(Event::Cancelled) } else { result })
    }
}

#[cfg(test)]
mod tests;
