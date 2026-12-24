//! Files leave the in-memory conversion only at the user's chosen destination.

use std::io::{Cursor, Write};
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use tempfile::NamedTempFile;
use urg_client::exchange::{Output, html_report};
use urg_urc::package::ArchiveFiles;
use urg_wasm::{Format, LIMITS};

use super::{Destination, Product, Source};
use crate::song::Input;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Chart,
    Json,
    Html,
}

impl FileKind {
    pub fn name(self, product: &Product) -> String {
        let suffix = match self {
            Self::Chart => "",
            Self::Json => ".report.json",
            Self::Html => ".report.html",
        };
        format!("{}{suffix}", product.file.name)
    }
}

fn suggested(title: &str, dest: Destination) -> String {
    // Keep file suggestions to one normal path component on all platforms.
    // The fixed prefix also avoids reserved Windows device names.
    let clean = title
        .trim()
        .chars()
        .take(48)
        .map(|ch| {
            if ch.is_alphanumeric() || matches!(ch, '-' | ' ' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect::<String>();
    let name = if clean.is_empty() { "chart" } else { &clean };
    format!("URG-{name}.{}", dest.suffix())
}

impl Product {
    pub fn new(source: &Source, dest: Destination, output: Output) -> Self {
        let file = Input {
            name: suggested(&source.inspection.info.title, dest),
            bytes: Arc::from(output.bytes),
            format: Some(output.format),
            level: None,
            attachments: Vec::new(),
            sample: None,
        };
        Self {
            file,
            packed: dest == Destination::Archive || dest.keep_source(),
            source: source.chart.format(),
            report: output.report,
            readback: output.readback,
            target: output.target,
        }
    }

    pub fn save(&self, kind: FileKind, path: &Path) -> Result<()> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        ensure!(!path.try_exists()?, "file already exists");
        let mut temp = NamedTempFile::new_in(parent)?;
        match kind {
            FileKind::Chart => temp.write_all(&self.file.bytes)?,
            FileKind::Json => {
                let mut writer = std::io::BufWriter::new(&mut temp);
                serde_json::to_writer_pretty(&mut writer, &self.report)?;
                writer.write_all(b"\n")?;
                writer.flush()?;
            }
            FileKind::Html => {
                let html = html_report(self.source, self.target, &self.report).context("no playfield report")?;
                temp.write_all(html.as_bytes())?;
            }
        }
        temp.as_file().sync_all()?;
        temp.persist_noclobber(path).map_err(|e| e.error)?;
        Ok(())
    }
}

pub fn unpack(input: &Input, path: &Path) -> Result<usize> {
    let reader = Cursor::new(input.bytes.clone());
    let files = ArchiveFiles::open(reader, LIMITS)?;
    Ok(files.extract_to(path)?.len())
}

pub fn is_package(format: Format) -> bool {
    matches!(format, Format::Adx | Format::Pez)
}
