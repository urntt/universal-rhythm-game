//! Exercise the same asynchronous handoffs, paths and readback used by the window.

mod downloads;

use super::*;
use crate::Options;
use crate::model::{Action, Model, Page};
use crate::ui::Ui;
use clap::Parser;
use std::fs;
use urg_client::exchange::Restoration;
use urg_converter::Strategy;

fn wait(studio: &mut Studio) -> Result<()> {
    studio.finish()?;
    if let Some(error) = &studio.error {
        bail!("{error}");
    }
    Ok(())
}

fn preview(model: &mut Model, kind: Preview) -> Result<()> {
    use std::time::{Duration, Instant};

    model.apply(Action::Convert(Command::Preview(kind)), false, None)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while model.library.busy() {
        model.poll();
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    ensure!(model.page == Page::Player, "preview failed: {:?}", model.notice);
    Ok(())
}

fn app(demo: &str) -> Result<Model> {
    let options = Options::try_parse_from(["urg-player", "--convert", "--demo", demo, "--language", "en"])?;
    let mut model = Model::new(&options)?;
    assert!(model.song.is_none());
    assert_eq!(model.page, Page::Convert);
    assert_eq!(model.studio.task(), Some(Task::Reading));
    wait(&mut model.studio)?;
    Ok(model)
}

#[test]
fn presentation_export_reopens_the_written_field_and_saves_verified_bytes_without_replacement() -> Result<()> {
    let mut model = app("adx")?;
    let studio = &mut model.studio;
    studio.change(Choice::Policy, true, None)?;
    studio.change(Choice::Original, false, None)?;
    studio.run()?;
    assert!(studio.change(Choice::Encoding, false, None).is_err());
    assert!(studio.select(Input::demo(Sample::Pez), None).is_err());
    wait(studio)?;
    let out = studio.product.clone().context("output")?;
    assert_eq!(out.report.entries.len(), 332);
    assert_eq!(out.file.name, "URG-Unary.pez");
    let check = &out.comparisons()[0];
    assert_eq!(check.chart, "remaster");
    assert_eq!(check.timing.after.judged, 1770);
    assert_eq!(check.timing.after.fake, 234);
    assert_eq!(check.field, Target::Lines);
    let destination = tempfile::tempdir()?;
    for kind in [FileKind::Chart, FileKind::Json, FileKind::Html] {
        let path = destination.path().join(kind.name(&out));
        studio.save(kind, path.clone())?;
        assert!(studio.writing());
        wait(studio)?;
        let bytes = fs::read(&path)?;
        match kind {
            FileKind::Chart => assert_eq!(bytes.as_slice(), &*out.file.bytes),
            FileKind::Json => {
                let saved: serde_json::Value = serde_json::from_slice(&bytes)?;
                assert_eq!(saved, serde_json::to_value(&out.report)?);
            }
            FileKind::Html => assert!(std::str::from_utf8(&bytes)?.contains("adx")),
        }
        fs::write(&path, b"keep this file")?;
        studio.save(kind, path.clone())?;
        assert!(wait(studio).is_err());
        assert_eq!(fs::read(path)?, b"keep this file");
    }
    let extracted = destination.path().join("unpacked");
    studio.unpack(Side::Output, extracted.clone())?;
    wait(studio)?;
    assert!(matches!(studio.done, Some(Done::Extracted(5))));
    assert!(extracted.join("urg-source.json").is_file());
    studio.unpack(Side::Input, extracted)?;
    assert!(wait(studio).is_err());
    assert_eq!(fs::read_dir(destination.path())?.count(), 4);
    let at = studio.preview(Preview::Start)?.at.context("start")?;
    preview(&mut model, Preview::Start)?;
    let song = model.song.as_ref().context("preview")?;
    assert_eq!(song.player.view().field(), Target::Lines);
    assert_eq!(song.player.sample(0.0, None, 0.0).at, at);
    assert_eq!(song.player.source().document().charts.len(), 1);
    model.apply(Action::Page(Page::Convert), false, None)?;
    assert!(model.studio.product.is_some());
    model.apply(Action::Convert(Command::Current), false, None)?;
    wait(&mut model.studio)?;
    assert!(model.studio.product.is_none());
    let written = model.studio.loaded.as_ref().context("exported chart")?;
    assert_eq!(written.source.inspection.restoration, None);
    assert_eq!(written.form.dest, Destination::File(Format::Adx));
    model.studio.change(Choice::Restore, false, None)?;
    wait(&mut model.studio)?;
    let original = model.studio.loaded.as_ref().context("original")?;
    assert!(original.source.chart.chart(Some("remaster"))?.ring.is_some());
    assert_eq!(original.source.inspection.restoration, Some(Restoration::Restored));
    assert_eq!(original.form.dest, Destination::File(Format::Pez));

    let mut ui = Ui::default();
    ui.render(&mut model, [1440.0, 900.0])?;
    assert!(
        ui.scene
            .words
            .iter()
            .any(|word| word.value == "Restored the embedded original.")
    );

    // Pack the selected original. Neither the readback nor the live preview should inherit the restore policy.
    let studio = &mut model.studio;
    studio.change(Choice::Destination, false, None)?;
    studio.change(Choice::Destination, false, None)?;
    studio.run()?;
    wait(studio)?;
    let packed = studio.product.as_ref().context("URC")?.file.read(false)?;
    assert!(packed.chart(Some("remaster"))?.ring.is_some());
    assert!(packed.missing_resources().is_empty());
    assert_eq!(
        model.song.as_ref().context("preview")?.player.view().field(),
        Target::Lines
    );

    studio.change(Choice::Reader, true, None)?;
    assert!(!studio.restore && studio.product.is_none());
    assert!(wait(studio).is_err());
    studio.change(Choice::Reader, false, None)?;
    wait(studio)?;
    assert_eq!(
        studio.loaded.as_ref().context("reopened")?.form.dest,
        Destination::File(Format::Adx)
    );
    Ok(())
}

#[test]
fn restoring_a_package_without_an_original_makes_the_fallback_visible() -> Result<()> {
    let mut model = app("pez")?;
    let mut ui = Ui::default();
    for enabled in [true, false] {
        model.studio.change(Choice::Restore, false, None)?;
        wait(&mut model.studio)?;
        ui.render(&mut model, [1440.0, 900.0])?;
        let reported = ui
            .scene
            .words
            .iter()
            .any(|word| word.value.contains("No readable original found."));
        assert_eq!(reported, enabled);
        let loaded = model.studio.loaded.as_ref().context("loaded")?;
        assert_eq!(loaded.form.dest, Destination::File(Format::Adx));
    }
    Ok(())
}

#[test]
fn a_damaged_original_is_distinct_from_an_absent_one_in_both_languages() -> Result<()> {
    use std::io::{Cursor, Write};

    let dir = tempfile::tempdir()?;
    let package = dir.path().join("source.adx");
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("Song/maidata.txt", options)?;
    zip.write_all(b"&title=Written\n&inote_5=(120){4}1,2,3,E\n")?;
    zip.start_file("Song/urg-source.json", options)?;
    let original = b"stored original";
    zip.write_all(original)?;
    let mut bytes = zip.finish()?.into_inner();
    let at = bytes
        .windows(original.len())
        .position(|v| v == original)
        .context("original")?;
    bytes[at] ^= 1;
    fs::write(&package, bytes)?;
    let mut model = app("pez")?;
    model.open_and_wait(&[package])?;
    wait(&mut model.studio)?;
    model.studio.change(Choice::Restore, false, None)?;
    wait(&mut model.studio)?;
    let loaded = model.studio.loaded.as_ref().context("loaded")?;
    assert_eq!(loaded.source.inspection.restoration, Some(Restoration::Invalid));
    assert_eq!(loaded.source.chart.document().metadata.title, "Written");
    let mut ui = Ui::default();
    for (language, message) in [
        (
            crate::Language::English,
            "Invalid embedded original. Using the exported chart.",
        ),
        (crate::Language::Chinese, "包内原谱无效，已读取成品。"),
    ] {
        model.settings.language = language;
        ui.render(&mut model, [1440.0, 900.0])?;
        let visible = ui
            .scene
            .words
            .iter()
            .map(|word| word.value.as_str())
            .collect::<Vec<_>>();
        assert!(visible.join(" ").contains(message), "{visible:?}");
    }
    Ok(())
}

#[test]
fn switching_strategy_resets_both_mappings_and_keeps_export_choices() -> Result<()> {
    let mut model = app("adx")?;
    let studio = &mut model.studio;
    studio.change(Choice::Advanced, false, None)?;
    studio.change(Choice::Difficulty, false, None)?;
    studio.change(Choice::Original, false, None)?;
    studio.change(Choice::Encoding, false, None)?;
    studio.change(Choice::Breaks, false, None)?;
    studio.change(Choice::Destination, false, None)?;
    studio.change(Choice::Width, false, None)?;
    studio.change(Choice::Flicks, true, None)?;
    studio.change(Choice::Destination, true, None)?;
    let before = studio.loaded.as_ref().context("input")?.form.clone();
    assert_eq!(before.lane_width()?, Some(100.0));
    assert_ne!(before.rules.breaks, urg_converter::Options::default().breaks);

    studio.change(Choice::Policy, true, None)?;
    let after = &studio.loaded.as_ref().context("input")?.form;
    assert_eq!(after.rules, urg_converter::Options::from(Strategy::Presentation));
    assert_eq!(after.lane_width()?, None);
    assert_eq!(after.dest, before.dest);
    assert_eq!(after.index, before.index);
    assert_eq!(after.encoding, before.encoding);
    assert!(after.keep && after.advanced);
    Ok(())
}

#[test]
fn strict_failure_clears_the_old_file_and_form_changes_cannot_publish_stale_results() -> Result<()> {
    let mut model = app("pez")?;
    let studio = &mut model.studio;
    studio.change(Choice::Policy, false, None)?;
    studio.change(Choice::Policy, false, None)?;
    studio.change(Choice::Original, false, None)?;
    let f = &studio.loaded.as_ref().context("input")?.form;
    assert_eq!(f.rules.strategy, Strategy::Gameplay);
    studio.run()?;
    wait(studio)?;
    assert_eq!(studio.count(Section::Mapping), 25);
    studio.browse(Section::Mapping, true)?;
    assert_eq!(studio.index(Section::Mapping), 24);
    let out = studio.product.as_ref().context("ADX")?;
    assert_eq!(out.comparisons()[0].timing.after.judged, 932);
    studio.change(Choice::Advanced, false, None)?;
    assert!(studio.product.is_some());
    studio.change(Choice::Policy, true, None)?;
    assert!(studio.product.is_none());
    studio.run()?;
    assert!(wait(studio).is_err());
    assert!(studio.preview(Preview::File).is_err());
    assert!(studio.loaded.is_some());
    studio.change(Choice::Destination, false, None)?;
    studio.run()?;
    wait(studio)?;
    let out = studio.product.as_ref().context("URC")?;
    assert_eq!(out.file.name, "URG-Unary.urc");
    assert!(out.target.is_none());
    assert!(out.packed);
    assert!(out.file.read(false)?.missing_resources().is_empty());
    Ok(())
}

#[test]
fn strict_export_explains_the_failure_without_hiding_the_original_beats() -> Result<()> {
    let mut model = app("pez")?;
    let pec = b"150\nbp 0 120\nbp 64 0.00012\nbp 64.000001 120\nn1 0 65 0 1 0\n";
    let chart = urg_wasm::Chart::read(pec, Some(urg_wasm::Format::Pec))?;
    let request: urg_client::exchange::Request =
        serde_json::from_str(r#"{"to":"pec","options":{"strategy":"strict"}}"#)?;
    let Err(issue) = request.write(&chart) else {
        bail!("strict export accepted colliding tempo keys");
    };
    model.studio.error = Some(issue.into());
    for (language, heading) in [
        (crate::Language::Chinese, "严格转换已停止"),
        (crate::Language::English, "Strict conversion stopped"),
    ] {
        model.settings.language = language;
        let mut ui = Ui::default();
        ui.render(&mut model, [1440.0, 1080.0])?;
        let rows = ui
            .scene
            .words
            .iter()
            .map(|text| text.value.as_str())
            .collect::<String>();
        assert!(rows.contains(heading), "{rows}");
        assert!(rows.contains("pec.export.phira_beat_collision"));
        assert!(rows.contains("64.000001"));
        assert_eq!(rows.contains("不同拍位"), language == crate::Language::Chinese);
    }
    Ok(())
}

#[test]
fn pgr_readback_shows_removed_fakes_and_nonzero_sub_microsecond_shifts() -> Result<()> {
    let mut model = app("adx")?;
    let studio = &mut model.studio;
    studio.change(Choice::Policy, true, None)?;
    studio.change(Choice::Encoding, true, None)?;
    studio.run()?;
    wait(studio)?;
    let timing = studio.product.as_ref().context("PEZ")?.comparisons()[0].timing;
    assert_eq!((timing.before.fake, timing.after.fake), (234, 0));
    let largest = timing.starts.context("starts")?;
    assert!(largest.delta_seconds != 0.0 && largest.delta_seconds.abs() < 1e-6);
    let mut ui = Ui::default();
    ui.render(&mut model, [1440.0, 1080.0])?;
    let rows = ui
        .scene
        .words
        .iter()
        .map(|text| text.value.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let number = format!("{:+.9}", largest.delta_seconds * 1000.0);
    assert!(rows.contains(number.trim_end_matches('0')), "{rows}");
    assert!(rows.contains("Max start shift"), "{rows}");
    assert!(rows.contains("Max end shift"), "{rows}");
    assert!(rows.contains(&format!("ms · #{}", largest.rank)), "{rows}");
    assert!(rows.contains("Fake 234 → 0"), "{rows}");
    assert!(rows.contains("Judged 1770 → 1770"), "{rows}");
    Ok(())
}

#[test]
fn conversion_labels_distinguish_one_chart_and_one_extracted_file() -> Result<()> {
    let mut model = app("pez")?;
    model.studio.done = Some(Done::Extracted(1));
    let mut ui = Ui::default();
    ui.render(&mut model, [1440.0, 1080.0])?;
    let rows: Vec<_> = ui.scene.words.iter().map(|text| text.value.as_str()).collect();
    assert!(rows.iter().any(|line| line.starts_with("1 chart ")), "{rows:?}");
    assert!(rows.contains(&"Extracted 1 file"), "{rows:?}");
    Ok(())
}

#[test]
fn loose_charts_convert_unpack_and_reopen_without_inheriting_the_previous_preview() -> Result<()> {
    let options = Options::try_parse_from(["urg-player", "--convert", "--language", "en"])?;
    let mut model = Model::new(&options)?;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/samples");
    let destination = tempfile::tempdir()?;
    for (file, format, judged, fake) in [
        ("simai/features/maidata.txt", Format::Pez, 124, 1),
        ("majsimai/features/maidata.txt", Format::Pez, 157, 1),
        ("ma2/features/chart.ma2", Format::Pez, 51, 2),
        ("rpe/features/chart.json", Format::Adx, 7, 0),
        ("pgr/features/chart.json", Format::Adx, 5, 0),
        ("pec/features/chart.pec", Format::Adx, 5, 0),
        ("pbc/features/chart.pbc", Format::Adx, 1, 0),
    ] {
        model.open_and_wait(&[root.join(file)])?;
        assert!(model.studio.product.is_none());
        let studio = &mut model.studio;
        wait(studio)?;
        let loaded = studio.loaded.as_ref().context("input")?;
        assert_eq!(loaded.form.dest, Destination::File(format), "{file}");
        let missing = &loaded.source.inspection.missing;
        if file.starts_with("rpe/") {
            assert_eq!(missing.len(), 2);
            for name in ["music.ogg", "illustration.png"] {
                assert!(missing.iter().any(|item| item.path == name));
            }
        } else if file.starts_with("pbc/") {
            // One line names an image the sample leaves out, so the conversion would carry it along (D821).
            assert_eq!(
                missing.iter().map(|item| item.path.as_str()).collect::<Vec<_>>(),
                ["line2.png"]
            );
        } else {
            assert!(missing.is_empty(), "{file}");
        }
        studio.run()?;
        wait(studio)?;
        let output = studio.product.clone().context("output")?;
        let [check] = output.comparisons() else {
            bail!("expected one timing comparison for {file}");
        };
        let timing = check.timing;
        assert_eq!((timing.after.judged, timing.after.fake), (judged, fake), "{file}");
        let mut expected = timing.before;
        if file == "simai/features/maidata.txt" {
            assert_eq!(expected.offset_seconds, 0.5);
            assert_eq!(expected.first_start_seconds, Some(0.5));
            expected.offset_seconds = 0.0;
        }
        assert_eq!(expected, timing.after, "{file}");
        assert_eq!(timing.starts.context("starts")?.delta_seconds, 0.0, "{file}");
        assert_eq!(timing.ends.context("ends")?.delta_seconds, 0.0, "{file}");
        studio.unpack(Side::Output, destination.path().join(file))?;
        wait(studio)?;
        assert!(matches!(studio.done, Some(Done::Extracted(n)) if n > 0));
        preview(&mut model, Preview::File)?;
        let song = model.song.as_ref().context("preview")?;
        assert_eq!(song.player.source().format(), format);
        assert_eq!(song.player.id(), check.written);
        assert_eq!(song.player.view().field(), check.field);
        assert!(song.player.view().report().is_none());
        assert!(song.audio.is_none() && song.cover.is_none() && song.movie.is_none());
        model.apply(Action::Page(Page::Convert), false, None)?;
    }
    Ok(())
}

#[test]
fn timing_rows_open_the_written_native_layout_during_pre_roll() -> Result<()> {
    let options = Options::try_parse_from(["urg-player", "--convert", "--language", "en"])?;
    let mut model = Model::new(&options)?;
    let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/samples/majsimai/features/maidata.txt");
    model.studio.select(Input::selected(&[sample])?, None)?;
    wait(&mut model.studio)?;
    let form = &mut model.studio.loaded.as_mut().context("input")?.form;
    form.dest = Destination::Archive;
    form.field = Some(Target::Lines);
    model.studio.run()?;
    wait(&mut model.studio)?;
    assert_eq!(model.studio.count(Section::Timing), 2);
    for (field, kind) in [(Target::Lines, Preview::Start), (Target::Ring, Preview::End)] {
        model.studio.browse(Section::Timing, false)?;
        preview(&mut model, kind)?;
        let player = &model.song.as_ref().context("preview")?.player;
        assert_eq!(player.id(), "master");
        assert_eq!(player.view().field(), field);
        assert!(player.view().report().is_none());
        assert_eq!(player.sample(0.0, None, 0.0).at, -0.25);
        model.apply(Action::Page(Page::Convert), false, None)?;
    }
    Ok(())
}

#[test]
fn single_and_multi_chart_writers_never_inherit_hidden_options() -> Result<()> {
    let mut model = app("adx")?;
    let studio = &mut model.studio;
    let loaded = studio.loaded.as_mut().context("loaded")?;
    let form = &mut loaded.form;
    let source = &loaded.source.inspection;
    form.keep = true;
    form.all = true;
    form.field = Some(Target::Ring);
    form.encoding = Format::Pbc;
    for &dest in Destination::ALL {
        form.dest = dest;
        let request = form.request(source)?;
        assert_eq!(request.chart.is_none(), dest.multiple());
        assert_eq!(request.keep_source, dest.keep_source());
        assert_eq!(request.pez_format.is_some(), dest == Destination::File(Format::Pez));
        if dest == Destination::File(Format::Pez) {
            assert_eq!(request.chart.as_deref(), Some("remaster"));
            assert_eq!(request.field, Some(Target::Lines));
            assert_eq!(request.pez_format.as_deref(), Some("pbc"));
        }
    }
    form.dest = Destination::Archive;
    form.field = None;
    studio.run()?;
    wait(studio)?;
    let out = studio.product.as_ref().context("URC")?;
    assert_eq!(out.comparisons().len(), 5);
    assert!(out.file.read(false)?.missing_resources().is_empty());
    assert!(!studio.restore);
    Ok(())
}

#[test]
fn damaged_adx_music_can_be_replaced_when_reopening_the_package() -> Result<()> {
    use std::io::{Cursor, Write};

    let dir = tempfile::tempdir()?;
    let package = dir.path().join("song.adx");
    let music = dir.path().join("track.ogg");
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("Song/maidata.txt", options)?;
    zip.write_all(b"&title=Test\n&inote_5=(120){4}1,2,3,E\n")?;
    zip.start_file("Song/track.ogg", options)?;
    zip.write_all(b"stored music")?;
    let mut bytes = zip.finish()?.into_inner();
    let offset = bytes
        .windows(b"stored music".len())
        .position(|part| part == b"stored music")
        .context("music in archive")?;
    bytes[offset] ^= 1;
    fs::write(&package, bytes)?;
    fs::write(&music, b"new music")?;

    let mut model = app("adx")?;
    let studio = &mut model.studio;
    studio.run()?;
    wait(studio)?;
    assert!(studio.product.is_some());
    studio.select(Input::selected(std::slice::from_ref(&package))?, None)?;
    wait(studio)?;
    let inspection = &studio.loaded.as_ref().context("loaded")?.source.inspection;
    assert!(inspection.missing.is_empty());
    assert!(
        inspection
            .read
            .iter()
            .any(|issue| issue.code == "wasm.unreadable_resource")
    );
    studio.run()?;
    let error = wait(studio).expect_err("damaged package");
    assert!(error.to_string().contains("track.ogg"));
    assert!(studio.product.is_none());

    model.settings.language = crate::Language::Chinese;
    let mut ui = Ui::default();
    ui.render(&mut model, [1440.0, 900.0])?;
    assert!(ui.scene.words.iter().any(|word| word.value.contains("同名替换文件")));
    let studio = &mut model.studio;
    studio.select(Input::selected(&[music, package])?, None)?;
    wait(studio)?;
    studio.run()?;
    wait(studio)?;
    let chart = studio.product.as_ref().context("new output")?.file.read(false)?;
    let path = chart.media_paths(None)?.music.context("music path")?;
    assert_eq!(chart.file_bytes(path), Some(b"new music".as_slice()));
    Ok(())
}

#[test]
fn named_pez_without_info_opens_in_the_player_and_converter() -> Result<()> {
    use std::io::Write;

    let dir = tempfile::tempdir()?;
    let package = dir.path().join("song.PEZ");
    let mut zip = zip::ZipWriter::new(fs::File::create(&package)?);
    zip.start_file("Song/chart.json", zip::write::SimpleFileOptions::default())?;
    let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/samples/rpe/features/chart.json");
    zip.write_all(&fs::read(sample)?)?;
    zip.finish()?;

    let paths = &[package];
    let mut player = Model::new(&Options::try_parse_from(["urg-player", "--temporary"])?)?;
    player.open_and_wait(paths)?;
    assert_eq!(
        player.song.as_ref().context("song")?.player.source().format(),
        Format::Pez
    );

    let mut model = app("adx")?;
    model.open_and_wait(paths)?;
    wait(&mut model.studio)?;
    let loaded = model.studio.loaded.as_ref().context("loaded")?;
    assert_eq!(loaded.source.chart.format(), Format::Pez);
    let mut input = Input::selected(paths)?;
    assert_eq!(input.read(true)?.format(), Format::Pez);
    input.format = Some(Format::Urc);
    assert!(input.read(false).is_err());
    Ok(())
}

#[test]
fn a_missing_pez_resource_cannot_replace_another_file_with_the_same_name() -> Result<()> {
    use std::io::{Cursor, Write};

    let dir = tempfile::tempdir()?;
    let package = dir.path().join("song.pez");
    let music = dir.path().join("mix.ogg");
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("info.yml", options)?;
    zip.write_all(b"name: Test\nmusic: a/mix.ogg\nillustration: b/mix.ogg\n")?;
    zip.start_file("chart.json", options)?;
    let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/samples/rpe/features/chart.json");
    zip.write_all(&fs::read(sample)?)?;
    zip.start_file("b/mix.ogg", options)?;
    zip.write_all(b"existing")?;
    fs::write(&package, zip.finish()?.into_inner())?;
    fs::write(&music, b"new music")?;
    let mut model = app("pez")?;
    model.open_and_wait(&[music, package.clone()])?;
    assert!(wait(&mut model.studio).is_err());
    let mut ui = Ui::default();
    for (language, hint) in [
        (crate::Language::English, "more than one path"),
        (crate::Language::Chinese, "多个路径"),
    ] {
        model.settings.language = language;
        ui.render(&mut model, [1440.0, 900.0])?;
        assert!(ui.scene.words.iter().any(|word| word.value.contains(hint)));
    }
    model.open_and_wait(&[package])?;
    wait(&mut model.studio)?;
    let source = &model.studio.loaded.as_ref().context("reopened")?.source;
    assert_eq!(source.inspection.missing[0].path, "a/mix.ogg");
    assert_eq!(source.chart.file_bytes("b/mix.ogg"), Some(b"existing".as_slice()));
    Ok(())
}

#[test]
fn an_unreadable_first_adx_level_still_allows_selecting_and_saving_another_song() -> Result<()> {
    let root = tempfile::tempdir()?;
    let source = root.path().join("collection.adx");
    adx_collection(&source)?;
    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--temporary", "--convert"])?)?;
    model.open_and_wait(std::slice::from_ref(&source))?;
    assert!(wait(&mut model.studio).is_err());
    assert_eq!(model.studio.level_folder(), Some("."));
    level_control(&mut model)?;
    model.apply(Action::Convert(Command::Change(Choice::Level)), false, None)?;
    wait(&mut model.studio)?;
    assert_eq!(
        model.studio.input.as_ref().context("input")?.level.as_deref(),
        Some("A/")
    );
    let output = root.path().join("selected.urc");
    for _ in 0..2 {
        model.apply(Action::Convert(Command::Change(Choice::Destination)), false, None)?;
    }
    model.apply(Action::Convert(Command::Run), false, None)?;
    wait(&mut model.studio)?;
    model.studio.save(FileKind::Chart, output.clone())?;
    wait(&mut model.studio)?;
    let saved = Input::selected(std::slice::from_ref(&output))?.read(false)?;
    assert_eq!(saved.document().metadata.title, "First");
    assert_eq!(saved.chart(None)?.id, "advanced");
    let music = saved.media_paths(None)?.music.context("level music")?;
    assert_eq!(saved.file_bytes(music), Some(b"first track".as_slice()));
    if let Some(cli) = std::env::var_os("URG_TEST_CLI") {
        use urg_urc::package::ArchiveFiles;

        ensure!(
            std::path::Path::new(&cli).is_absolute(),
            "URG_TEST_CLI requires an absolute path"
        );
        let reference = root.path().join("reference.urc");
        let result = std::process::Command::new(cli)
            .current_dir(root.path())
            .arg("convert")
            .arg(&source)
            .args([
                "--as-written",
                "--level",
                "A",
                "--chart",
                "advanced",
                "--to",
                "urc",
                "-o",
            ])
            .arg(&reference)
            .output()?;
        ensure!(
            result.status.success(),
            "CLI: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let mut desktop = ArchiveFiles::open(fs::File::open(&output)?, urg_wasm::LIMITS)?;
        let mut expected = ArchiveFiles::open(fs::File::open(reference)?, urg_wasm::LIMITS)?;
        let mut names = desktop.names();
        let mut other = expected.names();
        names.sort();
        other.sort();
        assert_eq!(names, other);
        for name in names {
            assert_eq!(desktop.read(&name)?, expected.read(&name)?, "{name}");
        }
    }
    let extracted = root.path().join("unpacked");
    model.studio.unpack(Side::Input, extracted.clone())?;
    wait(&mut model.studio)?;
    assert_eq!(fs::read(extracted.join("maidata.txt"))?, b"not a chart");
    assert_eq!(fs::read(extracted.join("C/track.ogg"))?, b"last track");
    Ok(())
}

#[test]
fn a_failed_level_change_can_continue_or_go_back_without_reusing_the_old_output() -> Result<()> {
    let root = tempfile::tempdir()?;
    let source = root.path().join("collection.adx");
    adx_collection(&source)?;
    let mut input = Input::selected(&[source])?;
    input.level = Some("A".into());
    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--temporary", "--convert"])?)?;
    model.studio.select(input, None)?;
    wait(&mut model.studio)?;
    model.studio.run()?;
    wait(&mut model.studio)?;
    assert!(model.studio.product.is_some());
    for (reverse, expected) in [(false, "C/"), (true, "A/")] {
        model.apply(Action::Convert(Command::Change(Choice::Level)), reverse, None)?;
        assert!(wait(&mut model.studio).is_err());
        assert!(model.studio.loaded.is_none() && model.studio.product.is_none());
        assert!(model.studio.preview(Preview::File).is_err());
        assert_eq!(model.studio.level_folder(), Some("B/"));
        level_control(&mut model)?;
        model.apply(Action::Convert(Command::Change(Choice::Level)), reverse, None)?;
        wait(&mut model.studio)?;
        let loaded = model.studio.loaded.as_ref().context("recovered chart")?;
        assert_eq!(loaded.source.inspection.info.package_level.as_deref(), Some(expected));
    }
    // The top-level selector is an empty string. Switching readers must not carry a failed ADX directory over.
    model.studio.change(Choice::Level, true, None)?;
    assert!(wait(&mut model.studio).is_err());
    assert_eq!(model.studio.level_folder(), Some("."));
    model.studio.change(Choice::Reader, false, None)?;
    assert!(wait(&mut model.studio).is_err());
    assert_eq!(model.studio.level_folder(), None);
    model.studio.change(Choice::Reader, false, None)?;
    assert!(wait(&mut model.studio).is_err());
    assert_eq!(model.studio.level_folder(), Some("."));
    model.apply(Action::Convert(Command::Demo(Sample::Pez)), false, None)?;
    wait(&mut model.studio)?;
    let mut ui = Ui::default();
    ui.render(&mut model, [1440.0, 900.0])?;
    assert!(
        ui.hits
            .iter()
            .all(|hit| hit.action != Action::Convert(Command::Change(Choice::Level)))
    );
    Ok(())
}

fn level_control(model: &mut Model) -> Result<()> {
    let mut ui = Ui::default();
    ui.render(model, [1440.0, 900.0])?;
    let action = Action::Convert(Command::Change(Choice::Level));
    assert!(ui.hits.iter().any(|hit| hit.action == action), "missing level picker");
    Ok(())
}

fn adx_collection(path: &std::path::Path) -> Result<()> {
    use std::io::Write;

    let mut zip = zip::ZipWriter::new(fs::File::create(path)?);
    for (name, bytes) in [
        ("maidata.txt", b"not a chart".as_slice()),
        ("A/MAIDATA.TXT", b"&title=First\n&inote_3=(120){4}1,E\n"),
        ("A/track.ogg", b"first track"),
        ("B/maidata.txt", b"also not a chart"),
        ("C/maidata.txt", b"&title=Last\n&inote_5=(120){4}2,E\n"),
        ("C/track.ogg", b"last track"),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(bytes)?;
    }
    zip.finish()?;
    Ok(())
}

#[test]
fn failed_reader_still_allows_reinterpretation_and_extraction() -> Result<()> {
    let mut model = app("adx")?;
    let studio = &mut model.studio;
    studio.change(Choice::Reader, false, None)?;
    assert!(wait(studio).is_err());
    assert!(studio.loaded.is_none());
    assert!(studio.has_package());
    studio.change(Choice::Reader, true, None)?;
    wait(studio)?;
    assert!(studio.loaded.is_some());
    let mut ui = Ui::default();
    ui.render(&mut model, [1280.0, 800.0])?;
    assert!(ui.hits.iter().any(|hit| hit.action == Action::Convert(Command::Run)));
    model.apply(Action::Convert(Command::Run), false, None)?;
    wait(&mut model.studio)?;
    ui.render(&mut model, [390.0, 844.0])?;
    assert!(model.studio.scroll > 0.0);
    assert!(
        ui.hits
            .iter()
            .any(|hit| hit.action == Action::Convert(Command::Preview(Preview::File)))
    );
    Ok(())
}

#[test]
fn all_readers_and_writers_keep_identifiers_and_capabilities_in_sync() -> Result<()> {
    for &dest in Destination::ALL {
        assert_eq!(Destination::parse(dest.id())?, dest);
        assert!(form::READERS.contains(&Some(dest.format())));
        assert_eq!(dest.native(), dest.target(None).is_none());
        assert_eq!(
            dest.target(Some(Target::Ring)),
            dest.target(None).or(Some(Target::Ring))
        );
        assert!(!dest.suffix().is_empty());
    }
    for &reader in form::READERS.iter().flatten() {
        assert!(Destination::ALL.contains(&Destination::File(reader)));
    }
    Ok(())
}

#[test]
fn both_keyboard_and_pointer_can_reach_all_output_controls_in_a_scrolled_narrow_window() -> Result<()> {
    let mut model = app("adx")?;
    model.studio.change(Choice::Advanced, false, None)?;
    model.studio.run()?;
    wait(&mut model.studio)?;
    let mut ui = Ui::default();
    model.studio.reveal_output = false;
    let mut visited = Vec::new();
    let mut order = Vec::new();
    ui.render(&mut model, [320.0, 280.0])?;
    for _ in 0..128 {
        ui.tab(false);
        ui.render(&mut model, [320.0, 280.0])?;
        let action = ui.focus.context("tab target")?;
        if Some(&action) == order.first() {
            break;
        }
        assert!(!order.contains(&action), "duplicate tab stop {action:?}");
        order.push(action);
        let hit = ui.hits.iter().find(|h| h.action == action).context("hit")?;
        let center = [hit.area.cx(), hit.area.cy()];
        assert_eq!(ui.hit(center).map(|h| h.action), Some(action));
        if let Action::Convert(command) = action {
            visited.push(command);
        }
    }
    assert_eq!(ui.focus.as_ref(), order.first());
    for &action in order.iter().rev() {
        ui.tab(true);
        ui.render(&mut model, [320.0, 280.0])?;
        assert_eq!(ui.focus, Some(action));
        assert!(ui.hits.iter().any(|h| h.action == action));
    }
    for command in [
        Command::Demo(Sample::Adx),
        Command::Change(Choice::Policy),
        Command::Change(Choice::Slides),
        Command::Run,
        Command::Preview(Preview::Start),
        Command::Save(FileKind::Chart),
        Command::Save(FileKind::Json),
        Command::Save(FileKind::Html),
        Command::Unpack(Side::Output),
        Command::Browse(Section::Encoding),
        Command::Browse(Section::Mapping),
    ] {
        assert!(visited.contains(&command), "cannot reach {command:?}");
    }
    Ok(())
}

#[test]
fn lane_width_text_is_checked_only_for_a_ring_destination() -> Result<()> {
    let model = app("pez")?;
    let loaded = model.studio.loaded.as_ref().context("loaded")?;
    let source = &loaded.source.inspection;
    let mut form = loaded.form.clone();
    for (text, width) in [
        ("", None),
        ("150", Some(150.0)),
        ("142.75", Some(142.75)),
        ("1.4275e+2", Some(142.75)),
        ("0.0001", Some(0.0001)),
    ] {
        form.width = text.to_owned();
        assert_eq!(form.request(source)?.options.lane_width, width);
    }
    for text in [
        "1e", "1e-999", "1e999", "0", "-1", "NaN", "inf", "0x10", "1,5", "1 2", " ",
    ] {
        form.width = text.to_owned();
        for &dest in Destination::ALL {
            form.dest = dest;
            for field in [None, Some(Target::Ring), Some(Target::Lines)] {
                form.field = field;
                let request = form.request(source);
                if form.target() == Some(Target::Ring) {
                    assert!(request.is_err(), "{text} in {dest:?}");
                } else {
                    assert_eq!(request?.options.lane_width, None);
                }
            }
        }
        assert_eq!(form.width, text);
    }
    Ok(())
}

#[test]
fn exact_width_survives_format_changes_but_presets_and_strategy_replace_it() -> Result<()> {
    let mut model = app("pez")?;
    let studio = &mut model.studio;
    studio.change(Choice::Advanced, false, None)?;
    studio.focus_width();
    assert_eq!(studio.edit_width(Edit::Insert("142.75")), Change::Modified);
    studio.change(Choice::Destination, true, None)?;
    studio.focus_width();
    assert!(studio.width_editor.is_none());
    studio.change(Choice::Destination, false, None)?;
    let value =
        |studio: &Studio| -> Result<Option<f64>> { Ok(studio.loaded.as_ref().context("form")?.form.lane_width()?) };
    assert_eq!(value(studio)?, Some(142.75));
    studio.change(Choice::Width, false, None)?;
    assert_eq!(value(studio)?, Some(100.0));
    studio.change(Choice::Width, true, None)?;
    assert_eq!(value(studio)?, None);
    studio.change(Choice::Width, true, None)?;
    assert_eq!(value(studio)?, Some(200.0));
    studio.focus_width();
    studio.edit_width(Edit::SelectAll);
    studio.edit_width(Edit::Insert("1e"));
    studio.change(Choice::Policy, true, None)?;
    assert_eq!(value(studio)?, None);
    Ok(())
}
