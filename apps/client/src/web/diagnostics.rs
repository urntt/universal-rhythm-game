//! The viewer owns a bounded snapshot. Interactive searches and exports never reread storage.

use serde_json::json;
use urg_logging::report::MAX_LOG_ENTRIES;
use urg_logging::retention::DAY;
use wasm_bindgen::prelude::*;

use crate::diagnostics::{
    CAPACITIES, CRASH_BYTES, CRASH_PAGE, Crash, DAYS, Draft, END_OF_YEAR_9999, Environment, Event, Filter, LEVELS,
    MAX_FRAMES, MAX_RECORDS, MAX_TEXT, Policy, RECORD_BYTES, Record, Renderer, WEB_SOURCES, diagnostic, log_text,
    modules, select, timestamp,
};

const PAGE: usize = 40;
const CHUNK: usize = 4096;

/// Expose recording rules to the browser without keeping a second copy of the event table in JS.
#[wasm_bindgen(js_name = logOptions)]
pub fn log_options() -> String {
    let events: Vec<_> = Event::ALL
        .iter()
        .map(|&name| json!({ "name": name, "level": name.description().0 }))
        .collect();
    json!({
        "defaults": Policy::default(),
        "levels": LEVELS,
        "modules": modules(),
        "days": DAYS,
        "capacities": CAPACITIES,
        "dayMs": DAY,
        "events": events,
        "recordBytes": RECORD_BYTES,
        "maxRecords": MAX_RECORDS,
        "maxText": MAX_TEXT,
        "maxAttached": MAX_LOG_ENTRIES,
        "chunk": CHUNK,
        "page": PAGE,
        "version": env!("CARGO_PKG_VERSION"),
        "crashPage": CRASH_PAGE,
        "crashBytes": CRASH_BYTES,
        "maxFrames": MAX_FRAMES,
        "sources": WEB_SOURCES,
        "latest": END_OF_YEAR_9999,
    })
    .to_string()
}

/// Export just the currently active display API and build target.
#[wasm_bindgen(js_name = logEnvironment)]
pub fn log_environment(label: &str) -> String {
    Environment {
        renderer: Renderer::from_label(label),
    }
    .to_text()
}

fn draft(now: f64, text: &str) -> Result<Draft, JsError> {
    if !(0.0..=END_OF_YEAR_9999 as f64).contains(&now) || now.fract() != 0.0 || text.len() > MAX_TEXT * 13 {
        return Err(JsError::new("invalid diagnostic report"));
    }
    Ok(serde_json::from_str(text)?)
}

fn crash(at: f64, record: &str) -> Result<Crash, JsError> {
    Crash::decode(record)
        .filter(|saved| saved.web() && saved.at() as f64 == at)
        .ok_or_else(|| JsError::new("invalid crash report"))
}

/// One browser log snapshot. Drop the worker to release this state.
#[wasm_bindgen]
pub struct WebLogs {
    records: Vec<Record>,
    selected: Vec<Record>,
}

#[wasm_bindgen]
impl WebLogs {
    /// Start an empty view.
    #[wasm_bindgen(js_name = empty)]
    pub fn empty() -> Self {
        Self {
            records: Vec::new(),
            selected: Vec::new(),
        }
    }

    /// Append one bounded batch of records before searching. Reject the whole batch on error.
    ///
    /// # Errors
    ///
    /// Returns an error for an oversized snapshot, unknown event, unexpected data or unsafe time.
    pub fn append(&mut self, batch: &str) -> Result<(), JsError> {
        if batch.len() > CHUNK * RECORD_BYTES {
            return Err(JsError::new("large log batch"));
        }
        let records: Vec<Record> = serde_json::from_str(batch)?;
        if records.len() > CHUNK
            || records.len() + self.records.len() > MAX_RECORDS
            || records.iter().any(|r| !(0..=END_OF_YEAR_9999).contains(&r.at))
        {
            return Err(JsError::new("invalid log snapshot"));
        }
        self.records.extend(records);
        self.selected.clear();
        Ok(())
    }

    /// Select matching records and return the newest page.
    ///
    /// # Errors
    ///
    /// Returns an error on a malformed or oversized filter.
    pub fn search(&mut self, filter: &str) -> Result<String, JsError> {
        if filter.len() > 8192 {
            return Err(JsError::new("large log filter"));
        }
        let filter: Filter = serde_json::from_str(filter)?;
        self.selected = select(&self.records, &filter);
        Ok(self.page(0))
    }

    /// Read a single page, newest first. An empty page is valid.
    pub fn page(&self, offset: usize) -> String {
        let visible: Vec<_> = self.selected.iter().rev().skip(offset).take(PAGE).copied().collect();
        json!({
            "total": self.records.len(),
            "count": self.selected.len(),
            "text": log_text(&visible),
            "offset": offset
        })
        .to_string()
    }

    /// Export the complete log or selection in chronological order.
    pub fn text(&self, all: bool) -> String {
        if all {
            log_text(&select(&self.records, &Filter::default()))
        } else {
            log_text(&self.selected)
        }
    }

    /// Return the exact local text to preview, copy or download.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid date, malformed draft or oversized input.
    pub fn report(&self, now: f64, label: &str, draft: &str) -> Result<String, JsError> {
        let draft = self::draft(now, draft)?;
        let runtime = Environment {
            renderer: Renderer::from_label(label),
        };
        diagnostic(now as i64, runtime, &self.selected, &draft)
            .map(|report| report.to_text())
            .ok_or_else(|| JsError::new("large diagnostic report"))
    }

    /// Preview one validated crash and count matches eligible for a separate report.
    ///
    /// # Errors
    /// Rejects invalid records or timestamps that differ from the storage key.
    #[wasm_bindgen(js_name = crashPreview)]
    pub fn crash_preview(&self, at: f64, text: &str, environment: bool, stack: bool) -> Result<String, JsError> {
        let saved = crash(at, text)?;
        let count = self.selected.partition_point(|r| r.at <= saved.at());
        Ok(json!({
            "text": saved.report(environment, stack).to_text(),
            "timestamp": timestamp(saved.at()),
            "hasStack": saved.has_stack(),
            "count": count.min(MAX_LOG_ENTRIES)
        })
        .to_string())
    }

    /// Annotate a saved crash without changing the stored version.
    ///
    /// # Errors
    /// Rejects invalid crashes, timestamps and drafts.
    #[wasm_bindgen(js_name = crashReport)]
    pub fn crash_report(&self, at: f64, text: &str, now: f64, draft: &str, stack: bool) -> Result<String, JsError> {
        let saved = crash(at, text)?;
        let draft = self::draft(now, draft)?;
        saved
            .diagnostic(now as i64, &self.selected, &draft, stack)
            .map(|report| report.to_text())
            .ok_or_else(|| JsError::new("large diagnostic report"))
    }
}
