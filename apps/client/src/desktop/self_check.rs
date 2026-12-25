//! Exercise the installed player's normal decode, preview and conversion paths without touching a profile.

use std::io::{self, Write};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use urg_client::Player;
use urg_client::exchange::Request;
use urg_client::stage::{Layers, Stage};
use urg_core::diagnostics::has_errors;
use urg_library::local::Entry;
use urg_urc::PlayfieldKind::{Lines, Ring};
use urg_wasm::{Chart, Format};

use crate::Sample;
use crate::library::official_entries;
use crate::song::{Input, Song, sample_cover};

pub(super) fn run() -> Result<()> {
    let result = check()?;
    writeln!(io::stdout().lock(), "{result}")?;
    Ok(())
}

fn check() -> Result<Value> {
    let entries = official_entries()?;
    for required in [Sample::Adx, Sample::Pez] {
        ensure!(
            entries.iter().filter(|(sample, _)| *sample == required).count() == 1,
            "missing or duplicated built-in package: {required:?}"
        );
    }
    let cover = sample_cover()?;
    let mut packages = Vec::new();
    for (sample, entry) in entries {
        let input = Input::demo(sample);
        let song = Song::open(input, Some(&entry.selected), true)
            .with_context(|| format!("cannot open built-in {}", entry.card.format))?;
        if let Some(error) = &song.error {
            anyhow::bail!("could not decode the built-in media: {error}");
        }
        let image = song.cover.as_deref().context("missing cover")?;
        if sample == Sample::Pez {
            ensure!(image == &*cover, "the library cover differs from Unary.pez");
        }
        let seconds = song.waveform.as_ref().context("missing audio")?.duration();
        ensure!(seconds.is_finite() && seconds > 0.0, "empty audio");
        packages.push(check_package(song, &entry, seconds)?);
    }
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "packages": packages,
    }))
}

fn check_package(mut song: Song, entry: &Entry, seconds: f64) -> Result<Value> {
    let source = song.player.source();
    let source_format = source.format();
    let mut actual = Entry::opened(
        song.input.package()?,
        source.document(),
        source.format().name(),
        "official",
        song.player.id(),
        0,
    )?;
    actual.last_opened = None;
    ensure!(actual == *entry, "built-in catalog does not match its package");
    ensure!(source.missing_resources().is_empty(), "missing built-in media");
    ensure!(!has_errors(&source.validate()), "invalid built-in chart");
    let mut levels = Vec::new();
    for id in &entry.ids {
        song.player.select(id)?;
        levels.push(check_views(&mut song.player).with_context(|| format!("checking difficulty {id}"))?);
    }

    let to = match source_format {
        Format::Adx => "pez",
        Format::Pez => "adx",
        _ => anyhow::bail!("unsupported official package"),
    };
    let output = Request {
        to: to.into(),
        chart: Some(entry.selected.clone()),
        field: None,
        options: Default::default(),
        keep_source: false,
        pez_format: None,
    }
    .write(song.player.source())?;
    let check = output.readback?;
    let [converted] = check.charts.as_slice() else {
        anyhow::bail!("expected one playfield in the exported package");
    };
    ensure!(!has_errors(&check.diagnostics), "invalid converted chart");
    let written = Chart::read_as_written(&output.bytes, Some(output.format), None, true)?;
    check_media(song.player.source(), &entry.selected, &written, &converted.written)?;
    let timing = converted.timing;
    ensure!(
        timing.after.judged > 0 && timing.before.judged == timing.after.judged,
        "export lost notes"
    );
    ensure!(
        output.report.summary.source_objects > 0,
        "expected a cross-mode conversion"
    );
    Ok(json!({
        "format": entry.card.format, "audio_seconds": seconds, "levels": levels,
        "export": {"from": entry.selected, "to": to, "judged": timing.after.judged, "fake": timing.after.fake},
    }))
}

fn check_media(before: &Chart, id: &str, after: &Chart, written: &str) -> Result<()> {
    let source = before.media_paths(Some(id))?;
    let output = after.media_paths(Some(written))?;
    for (name, from, to) in [
        ("music", source.music, output.music),
        ("cover", source.illustration, output.illustration),
    ] {
        let original = from
            .and_then(|path| before.file_bytes(path))
            .with_context(|| format!("missing {name}"))?;
        let copy = to.and_then(|path| after.file_bytes(path));
        ensure!(copy == Some(original), "export lost or changed the {name}");
    }
    Ok(())
}

fn check_views(player: &mut Player) -> Result<Value> {
    let mut stage = Stage::default();
    let size = [1280.0, 720.0];
    player.seek(0.0, f64::midpoint(player.start(), player.end()))?;
    let at = player.sample(0.0, None, 0.0).visual;
    let original = player.view().field();
    stage
        .draw(player, at, size, Layers::default())
        .context("missing auto play")?;
    let direct = stage.clone();
    let mut views = Vec::new();
    for field in [Ring, Lines] {
        player.switch(field)?;
        ensure!(
            player.sample(0.0, None, 0.0).visual == at,
            "position changed while switching"
        );
        let state = stage
            .draw(player, at, size, Layers::default())
            .context("missing auto play")?;
        let count = stage.batch.instances();
        ensure!(count > 0 && !stage.batch.is_truncated(), "empty or truncated scene");
        ensure!(stage.batch.data().iter().all(|x| x.is_finite()), "invalid scene");
        ensure!(state.combo > 0, "no auto play judgments");
        views.push(json!({"field": field, "combo": state.combo, "shapes": count}));
    }
    player.switch(original)?;
    stage
        .draw(player, at, size, Layers::default())
        .context("missing original view")?;
    ensure!(stage == direct, "switching back changed the original scene");
    Ok(json!({"id": player.id(), "views": views}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Options;
    use clap::Parser;

    #[test]
    fn the_self_check_is_exclusive_even_with_a_profile_override() {
        assert!(Options::try_parse_from(["urg-player", "--self-check"]).is_ok());
        for other in [
            "--convert",
            "--temporary",
            "--demo=adx",
            "--data-dir=profile",
            "--snapshot=demo.png",
            "x.pez",
        ] {
            assert!(Options::try_parse_from(["urg-player", "--self-check", other]).is_err());
        }
    }

    #[test]
    fn installed_content_can_preview_and_convert_in_both_directions() -> Result<()> {
        let report = check()?;
        let packages = report["packages"].as_array().context("packages")?;
        assert_eq!(packages.len(), 2);
        for (from, to, levels) in [("adx", "pez", 5), ("pez", "adx", 1)] {
            let entry = packages.iter().find(|item| item["format"] == from).context("source")?;
            assert_eq!(entry["levels"].as_array().context("levels")?.len(), levels);
            assert_eq!(entry["export"]["to"], to);
            assert!(entry["audio_seconds"].as_f64().context("music")? > 160.0);
        }
        Ok(())
    }
}
