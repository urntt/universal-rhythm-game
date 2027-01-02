//! Session overrides, validated local settings and a single coalescing writer.

pub mod devices;
pub mod offsets;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fs2::FileExt;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use urg_client::audio::OutputKey;
use urg_storage::dirs::Kind;

use crate::model::Settings;
use crate::{Language, Options};

const SETTINGS: &str = "settings.json";
const VERSION: u32 = 1;
pub(super) const LIMIT: u64 = 64 * 1024;
const DEBOUNCE: Duration = Duration::from_millis(350);
const WRITER_POLL: Duration = Duration::from_millis(50);

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preferences {
    version: u32,
    settings: Settings,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    device_audio: BTreeMap<OutputKey, devices::Tuning>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Issue {
    Unavailable,
    Read,
    Invalid,
    Conflict,
    Write,
}

impl Issue {
    pub fn message(self, language: Language) -> &'static str {
        match (self, language) {
            (Self::Unavailable, Language::Chinese) => "没有本地数据目录，本次设置仅临时有效",
            (Self::Read, Language::Chinese) => "无法读取设置，请检查权限。已保留原文件",
            (Self::Invalid, Language::Chinese) => "设置损坏或版本不兼容，原文件已保留，本次使用默认设置",
            (Self::Conflict, Language::Chinese) => "其他窗口已修改设置，请重启以加载最新版本",
            (Self::Write, Language::Chinese) => "设置未保存，请检查目录权限或剩余空间",
            (Self::Unavailable, _) => "No local data folder. Settings are temporary.",
            (Self::Read, _) => "Cannot read settings. Check permissions. The file was left untouched.",
            (Self::Invalid, _) => "Invalid or incompatible settings. Using defaults and keeping the original.",
            (Self::Conflict, _) => "Settings changed elsewhere. Restart to load the latest version.",
            (Self::Write, _) => "Settings were not saved. Check folder permissions or free space.",
        }
    }
}

pub fn folder(options: &Options) -> Option<PathBuf> {
    if options.portable {
        return Some(std::env::current_exe().ok()?.parent()?.join(Kind::Data.portable_name()));
    }
    if let Some(root) = &options.data_dir {
        return std::path::absolute(root).ok();
    }
    Some(dirs::data_local_dir()?.join("UniversalRhythmGame"))
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: VERSION,
            settings: Settings::default(),
            device_audio: BTreeMap::new(),
        }
    }
}

impl Preferences {
    fn validate(&self) -> Result<(), Issue> {
        if self.version != VERSION
            || !self.settings.valid()
            || self.device_audio.len() > devices::MAX_RECORDS
            || self.device_audio.values().any(|value| !value.valid())
        {
            return Err(Issue::Invalid);
        }
        Ok(())
    }

    fn encode(&self) -> Result<Vec<u8>, Issue> {
        self.validate()?;
        let mut bytes = Vec::new();
        let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
        let mut out = serde_json::Serializer::with_formatter(&mut bytes, formatter);
        self.serialize(&mut out).map_err(|_| Issue::Write)?;
        // Indentation of 256 nested device records alone can exhaust the file budget.
        // Preserve the readable form when it fits, without sacrificing valid devices to whitespace.
        if bytes.len() as u64 >= LIMIT {
            bytes.clear();
            serde_json::to_writer(&mut bytes, self).map_err(|_| Issue::Write)?;
        }
        bytes.push(b'\n');
        if bytes.len() as u64 > LIMIT {
            return Err(Issue::Invalid);
        }
        Ok(bytes)
    }

    fn decode(bytes: &[u8]) -> Result<Self, Issue> {
        if bytes.len() as u64 > LIMIT {
            return Err(Issue::Invalid);
        }
        let mut parsed: Self = serde_json::from_slice(bytes).map_err(|_| Issue::Invalid)?;
        parsed.validate()?;
        // Drop the HUD placements off the panel, as the web player does when it reads its preferences (D819).
        parsed.settings.hud_layout = parsed.settings.hud_layout.checked();
        Ok(parsed)
    }
}

#[cfg(test)]
pub fn encode(settings: Settings) -> Result<Vec<u8>, Issue> {
    Preferences {
        settings,
        ..Preferences::default()
    }
    .encode()
}

#[cfg(test)]
pub fn decode(bytes: &[u8]) -> Result<Settings, Issue> {
    Ok(Preferences::decode(bytes)?.settings)
}

pub(super) fn read(path: &Path) -> Result<Option<Vec<u8>>, Issue> {
    match path.symlink_metadata() {
        Ok(meta) if !meta.is_file() => return Err(Issue::Read),
        Ok(meta) if meta.len() > LIMIT => return Err(Issue::Invalid),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Issue::Read),
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| Issue::Read)?;
    Ok(Some(bytes))
}

// Keep the lock separate: atomic replacement would otherwise discard the lock with the old file.
pub(super) fn claim(root: &Path, name: &str) -> Result<File, Issue> {
    fs::create_dir_all(root).map_err(|_| Issue::Write)?;
    let path = root.join(name);
    match path.symlink_metadata() {
        Ok(meta) if !meta.is_file() => return Err(Issue::Write),
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(Issue::Write),
        _ => {}
    }
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|_| Issue::Write)?;
    FileExt::try_lock_exclusive(&lock).map_err(|error| {
        if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() {
            Issue::Conflict
        } else {
            Issue::Write
        }
    })?;
    Ok(lock)
}

pub(super) fn replace(root: &Path, name: &str, previous: Option<&[u8]>, bytes: &[u8]) -> Result<(), Issue> {
    let path = root.join(name);
    if read(&path)?.as_deref() != previous {
        return Err(Issue::Conflict);
    }
    let mut temp = NamedTempFile::new_in(root).map_err(|_| Issue::Write)?;
    temp.write_all(bytes)
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|_| Issue::Write)?;
    if previous.is_some() {
        temp.persist(&path).map_err(|_| Issue::Write)?;
    } else {
        temp.persist_noclobber(&path).map_err(|_| Issue::Write)?;
    }
    Ok(())
}

fn save(root: &Path, previous: Option<&[u8]>, preferences: &Preferences) -> Result<Vec<u8>, Issue> {
    let bytes = preferences.encode()?;
    let _lock = claim(root, ".settings.lock")?;
    replace(root, SETTINGS, previous, &bytes)?;
    Ok(bytes)
}

#[derive(Default)]
pub struct Profile {
    root: Option<PathBuf>,
    read_only: bool,
    safe_mode: bool,
    original: Option<Vec<u8>>,
    saved: Preferences,
    issue: Option<Issue>,
    due: Option<Instant>,
    writer: Option<JoinHandle<Result<Vec<u8>, Issue>>>,
}

impl Profile {
    pub fn temporary() -> Self {
        Self::default()
    }

    pub fn load(options: &Options) -> Self {
        let snapshot = options.snapshot.is_some();
        if options.temporary || (snapshot && options.data_dir.is_none() && !options.portable) {
            return Self::temporary();
        }
        let Some(root) = folder(options) else {
            return Self {
                issue: Some(Issue::Unavailable),
                ..Self::default()
            };
        };
        let mut profile = Self {
            root: Some(root.clone()),
            read_only: snapshot,
            ..Self::default()
        };
        match read(&root.join(SETTINGS)) {
            Ok(Some(bytes)) => match Preferences::decode(&bytes) {
                Ok(settings) => {
                    profile.original = Some(bytes);
                    profile.saved = settings;
                }
                Err(issue) => profile.issue = Some(issue),
            },
            Ok(None) => {}
            Err(issue) => profile.issue = Some(issue),
        }
        profile
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn protect_settings(&mut self) {
        self.safe_mode = true;
        self.saved.device_audio.clear();
    }

    pub fn safe_mode(&self) -> bool {
        self.safe_mode
    }

    pub fn live_renderer(&self) -> bool {
        self.safe_mode || self.root.is_none()
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    pub fn settings(&self) -> Settings {
        self.saved.settings
    }

    pub fn issue(&self) -> Option<Issue> {
        self.issue
    }

    pub fn status(&self, lang: Language) -> &'static str {
        let (zh, en) = if self.issue.is_some() {
            ("未保存", "Unsaved")
        } else if self.safe_mode {
            ("本次有效", "Session only")
        } else if self.read_only {
            ("只读", "Read-only")
        } else if self.root.is_none() {
            ("临时", "Session only")
        } else if self.due.is_some() || self.writer.is_some() {
            ("保存中…", "Saving…")
        } else {
            ("本地", "Local")
        };
        if lang == Language::Chinese { zh } else { en }
    }

    pub fn update(&mut self, before: Settings, mut next: Settings, now: Instant) {
        if self.safe_mode {
            return;
        }
        // Session overrides last until the user changes that particular control.
        if before.language == next.language {
            next.language = self.saved.settings.language;
        }
        if before.light == next.light {
            next.light = self.saved.settings.light;
        }
        if before.video == next.video {
            next.video = self.saved.settings.video;
        }
        if before.renderer == next.renderer {
            next.renderer = self.saved.settings.renderer;
        }
        if before.compatibility == next.compatibility {
            next.compatibility = self.saved.settings.compatibility;
        }
        if self.saved.settings != next && self.writable() {
            self.saved.settings = next;
            self.due = Some(now + DEBOUNCE);
        }
    }

    fn writable(&self) -> bool {
        self.root.is_some() && !self.read_only && !self.safe_mode && self.issue.is_none()
    }

    pub fn wake(&self) -> Option<Instant> {
        if self.writer.is_some() {
            Some(Instant::now() + WRITER_POLL)
        } else {
            self.due
        }
    }

    fn complete(&mut self, result: Result<Vec<u8>, Issue>) -> Result<(), Issue> {
        match result {
            Ok(bytes) => {
                self.original = Some(bytes);
                Ok(())
            }
            Err(issue) => {
                self.issue = Some(issue);
                self.due = None;
                Err(issue)
            }
        }
    }

    fn join(&mut self) -> Result<(), Issue> {
        if let Some(writer) = self.writer.take() {
            self.complete(writer.join().unwrap_or(Err(Issue::Write)))?;
        }
        Ok(())
    }

    pub fn poll(&mut self, now: Instant) -> Result<bool, Issue> {
        let finished = self.writer.as_ref().is_some_and(JoinHandle::is_finished);
        if finished {
            self.join()?;
        }
        if self.writer.is_none()
            && self.due.is_some_and(|due| due <= now)
            && let Some(root) = self.root.clone()
        {
            self.due = None;
            let previous = self.original.take();
            let settings = self.saved.clone();
            match thread::Builder::new()
                .name("urg-settings".into())
                .spawn(move || save(&root, previous.as_deref(), &settings))
            {
                Ok(writer) => self.writer = Some(writer),
                Err(_) => self.complete(Err(Issue::Write))?,
            }
        }
        Ok(finished)
    }

    pub fn verify(&self) -> Result<(), Issue> {
        if let Some(issue) = self.issue {
            return Err(issue);
        }
        let root = self.root.as_deref().ok_or(Issue::Unavailable)?;
        if read(&root.join(SETTINGS))? != self.original {
            return Err(Issue::Conflict);
        }
        Ok(())
    }

    pub fn restore(&mut self, expected: Settings, next: Settings) -> Result<(), Issue> {
        self.flush()?;
        if let Some(issue) = self.issue {
            return Err(issue);
        }
        if self.read_only || self.safe_mode {
            return Err(Issue::Unavailable);
        }
        if self.saved.settings != expected {
            return Err(Issue::Conflict);
        }
        let root = self.root.as_deref().ok_or(Issue::Unavailable)?;
        // A restore can replace portable choices but must keep this machine's endpoints.
        let mut updated = self.saved.clone();
        updated.settings = next;
        let original = save(root, self.original.as_deref(), &updated)?;
        self.saved = updated;
        self.original = Some(original);
        Ok(())
    }

    pub fn flush(&mut self) -> Result<(), Issue> {
        self.join()?;
        if self.due.take().is_some()
            && let Some(root) = &self.root
        {
            self.complete(save(root, self.original.as_deref(), &self.saved))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
