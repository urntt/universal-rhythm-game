//! The viewer owns a bounded snapshot. Interactive searches and exports never reread storage.

use serde_json::json;
use urg_logging::report::MAX_LOG_ENTRIES;
use urg_logging::retention::DAY;
use wasm_bindgen::prelude::*;

use crate::diagnostics::{
    CAPACITIES, DAYS, Draft, Environment, Event, Filter, LEVELS, MAX_RECORDS, MAX_TEXT, Policy, RECORD_BYTES, Record,
    Renderer, diagnostic, log_text, modules, select,
};

const PAGE: usize = 40;
const CHUNK: usize = 4096;
const END_OF_YEAR_9999: i64 = 253_402_300_799_999;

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
    })
    .to_string()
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
        if !(0.0..=END_OF_YEAR_9999 as f64).contains(&now) || now.fract() != 0.0 || draft.len() > MAX_TEXT * 13 {
            return Err(JsError::new("invalid diagnostic report"));
        }
        let draft: Draft = serde_json::from_str(draft)?;
        let runtime = Environment {
            renderer: Renderer::from_label(label),
        };
        diagnostic(now as i64, runtime, &self.selected, &draft)
            .map(|report| report.to_text())
            .ok_or_else(|| JsError::new("large diagnostic report"))
    }
}
