//! The desktop and web converters must produce readable files without mutating the input.

use serde_json::{from_value, json};
use urg_client::Player;
use urg_client::exchange::{Error, Inspection, PickedFiles, Request, archive, html_report, retry_levels};
use urg_converter::Target;
use urg_wasm::{Chart, Format};

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

const SONG: &[u8] = b"&title=Pulse\n&inote_4=(120){4}1,2,3,4,E\n&inote_5=(180){4}1-5[4:2],,3h[4:2],,4b,E\n";

#[test]
fn failed_adx_reads_offer_only_real_alternate_levels_for_the_selected_reader() -> Result {
    let mut entries = vec![("maidata.txt", b"broken".as_slice()), ("__MACOSX/maidata.txt", SONG)];
    let package = |files: &[(&str, &[u8])]| {
        let mut data = std::io::Cursor::new(Vec::new());
        urg_urc::package::write_entries(files.iter().copied(), &mut data).map(|_| data.into_inner())
    };
    let single = package(&entries)?;
    assert!(retry_levels(&single, "single.adx", None, None).is_none());
    assert!(retry_levels(b"PK\x03\x04", "broken.adx", Some(Format::Adx), None).is_none());
    entries.push(("Group/B/MAIDATA.TXT", SONG));
    let bytes = package(&entries)?;
    assert!(Chart::read_as_written(&bytes, None, None, true).is_err());
    let pick = |level| retry_levels(&bytes, "songs.zip", None, level);
    let first = pick(None).ok_or("missing default ADX folder")?;
    assert_eq!(first.levels, ["", "Group/B/"]);
    assert_eq!(first.root, "");
    assert_eq!(pick(Some("")), Some(first));
    let other = pick(Some("Group/B")).ok_or("missing nested ADX folder")?;
    assert_eq!(other.root, "Group/B/");
    let chart = Chart::read_as_written(&bytes, None, Some(&other.root), true)?;
    assert_eq!(chart.package(), Some(&other));
    assert_eq!(pick(Some("Group/B/")), Some(other));
    assert_eq!(pick(Some("missing")), None);
    assert!(retry_levels(&bytes, "songs.adx", Some(Format::Pez), None).is_none());

    // Automatic detection respects an explicit URC marker. A manual ADX choice can override it.
    entries.push(("urc.json", b"{}"));
    let mixed = package(&entries)?;
    assert!(retry_levels(&mixed, "songs.adx", None, None).is_none());
    assert!(retry_levels(&mixed, "songs.adx", Some(Format::Adx), None).is_some());
    Ok(())
}

#[test]
fn conversion_verifies_the_written_pez_when_it_holds_a_restorable_original() -> Result {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/songs/unary/Unary.adx");
    let input = Chart::read(&std::fs::read(path)?, None)?;
    let request: Request = from_value(json!({
        "to": "pez", "chart": "remaster", "keep_source": true, "options": { "strategy": "presentation" },
    }))?;
    let output = request.write(&input)?;
    assert_eq!(output.report.summary.source_objects, 1022);
    let report = html_report(input.format(), output.target, &output.report).expect("playfield report");
    assert!(report.contains("adx") && report.contains("1022"));
    let inspection = Inspection::new(&input);
    assert!(inspection.missing.is_empty());
    assert_eq!(inspection.info.charts.len(), 5);
    let json = serde_json::to_value(&inspection)?;
    assert_eq!(json["info"]["title"], "Unary");
    assert!(json.get("restoration").is_none());
    assert!(json["validation"].is_array() && json["read"].is_array());
    let checked = output.readback?;
    assert_eq!(checked.charts.len(), 1);
    assert_eq!(checked.charts[0].chart, "remaster");
    let timing = checked.charts[0].timing;
    assert_eq!(timing.after.judged, 1770);
    assert_eq!(timing.after.fake, 234);
    assert_eq!(timing.before.judged, timing.after.judged);
    let player = Player::read(&output.bytes, Some(output.format), None)?;
    assert_eq!(player.view().field(), Target::Lines);
    let project = Chart::read(&output.bytes, None)?;
    assert_eq!(
        serde_json::to_value(Inspection::new(&project))?["restoration"],
        "restored"
    );
    assert!(project.chart(Some("remaster"))?.ring.is_some());
    assert_eq!(input.info().charts.len(), 5);
    assert!(input.chart(Some("remaster"))?.lines.is_none());
    let mut files = archive(output.bytes)?;
    assert!(files.names().contains(&"urg-source.json".to_owned()));
    assert!(files.read("urg-source.json")?.len() > 1024);
    Ok(())
}

#[test]
fn inspecting_an_embedded_original_distinguishes_a_changed_chart_from_a_broken_or_missing_copy() -> Result {
    let input = Chart::read(SONG, None)?;
    let request: Request = from_value(json!({ "to": "pez", "chart": "master", "keep_source": true }))?;
    let output = request.write(&input)?;
    let mut files = archive(output.bytes)?;
    let chart = files.read("chart.json")?;
    let info = files.read("info.yml")?;
    let original = files.read("urg-source.json")?;
    for (copy, edit, status) in [
        (Some(original.as_slice()), false, Some("restored")),
        (Some(original.as_slice()), true, Some("outdated")),
        (Some(b"?".as_slice()), false, Some("invalid")),
        (None, false, None),
    ] {
        let mut written = chart.clone();
        if edit {
            written.push(b'\n');
        }
        let mut entries = vec![("chart.json", written.as_slice()), ("info.yml", &info)];
        if let Some(copy) = copy {
            entries.push(("urg-source.json", copy));
        }
        let mut data = std::io::Cursor::new(Vec::new());
        urg_urc::package::write_entries(entries, &mut data)?;
        let as_written = Chart::read_as_written(data.get_ref(), None, None, true)?;
        assert!(
            serde_json::to_value(Inspection::new(&as_written))?
                .get("restoration")
                .is_none()
        );
        let selected = Chart::read(data.get_ref(), None)?;
        let inspected = serde_json::to_value(Inspection::new(&selected))?;
        assert_eq!(inspected["restoration"].as_str(), status);
        assert_eq!(selected.info().charts[0].ring.is_some(), status == Some("restored"));
    }
    Ok(())
}

#[test]
fn unreadable_embedded_original_keeps_the_written_chart_and_warns_only_when_requested() -> Result {
    let rpe = include_bytes!("../../../tests/samples/rpe/features/chart.json");
    let source = "Song/urg-source.json";
    for (path, bytes) in [("Song/maidata.txt", SONG), ("Song/chart.json", rpe.as_slice())] {
        let mut entries = vec![(path, bytes), (source, b"original".as_slice())];
        if path.ends_with(".json") {
            entries.push(("Song/info.yml", b"chart: chart.json\nmusic: media/song.ogg\n"));
        }
        let mut data = std::io::Cursor::new(Vec::new());
        urg_urc::package::write_entries(entries, &mut data)?;
        let mut data = data.into_inner();
        let header = data
            .windows(source.len())
            .rposition(|v| v == source.as_bytes())
            .ok_or("source")?
            - 46;
        assert_eq!(&data[header..header + 4], b"PK\x01\x02");
        data[header + 16] ^= 1;
        assert!(archive(data.clone())?.read(source).is_err());
        let written = Chart::read_as_written(&data, None, None, true)?;
        let selected = Chart::read(&data, None)?;
        assert_eq!(selected.document(), written.document());
        assert_eq!(selected.missing_resources(), written.missing_resources());
        let checked = serde_json::to_value(Inspection::new(&selected))?;
        assert_eq!(checked["restoration"], "invalid");
        assert_eq!(selected.diagnostics().len(), written.diagnostics().len() + 1);
        let warning = selected
            .diagnostics()
            .iter()
            .find(|d| d.code == "urc.source.invalid")
            .ok_or("warning")?;
        let issue = serde_json::to_value(warning)?;
        assert_eq!(issue["severity"], "warning");
        assert_eq!(issue["location"]["path"], "urg-source.json");
        assert!(written.diagnostics().iter().all(|d| !d.code.starts_with("urc.source.")));
        let packed = from_value::<Request>(json!({ "to": "urc-archive" }))?.write(&selected)?;
        assert!(packed.readback.is_ok());
        assert!(packed.report.diagnostics.iter().any(|d| d.code == "urc.source.invalid"));
    }
    Ok(())
}

#[test]
fn pack_and_unpack_preserve_the_selected_difficulty_and_the_exact_sidecar() -> Result {
    let mut chart = Chart::read(SONG, None)?;
    let mut files = PickedFiles::default();
    files.attach(&mut chart, "track.ogg", b"first".to_vec())?;
    assert!(matches!(
        files.attach(&mut chart, "track.ogg", Vec::new()),
        Err(Error::Duplicate(_))
    ));
    assert!(files.attach(&mut chart, "../track.ogg", Vec::new()).is_err());
    let request: Request = from_value(json!({"to":"urc-archive", "chart":"master", "field":"lines"}))?;
    let output = request.write(&chart)?;
    let checked = output.readback?;
    assert_eq!(checked.charts.len(), 2);
    assert!(
        checked
            .charts
            .iter()
            .all(|c| c.chart == "master" && c.written == "master")
    );
    let mut files = archive(output.bytes)?;
    let document = Chart::read(&files.read("urc.json")?, None)?;
    assert_eq!(document.info().charts.len(), 1);
    let path = document.media_paths(None)?.music.expect("the original media");
    assert_eq!(files.read(path)?, b"first");
    assert!(archive(b"not a zip".to_vec()).is_err());
    Ok(())
}

fn media_package(music: bool, damaged: Option<&[u8]>) -> std::result::Result<Vec<u8>, Box<dyn std::error::Error>> {
    use std::io::{Cursor, Write};

    let chart = Chart::read(include_bytes!("../../../tests/samples/rpe/features/chart.json"), None)?;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("urc.json", options)?;
    zip.write_all(&chart.export(Format::Urc, None)?.0)?;
    zip.start_file("illustration.png", options)?;
    zip.write_all(b"selected artwork")?;
    zip.start_file("notes.txt", options)?;
    zip.write_all(b"unrelated material")?;
    if music {
        zip.start_file("music.ogg", options)?;
        zip.write_all(b"selected music")?;
    }
    let mut bytes = zip.finish()?.into_inner();
    if let Some(data) = damaged {
        let at = bytes.windows(data.len()).position(|b| b == data).expect("stored media");
        bytes[at] ^= 1;
    }
    Ok(bytes)
}

#[test]
fn omitted_pez_media_can_be_supplied_without_changing_an_unrepaired_export() -> Result {
    let info = "music: audio/mix.ogg\nillustration: artwork/cover.png\nunlockVideo: intro/start.mp4\n";
    let mut source = pez_with_media(info, &[])?;
    let pack = from_value::<Request>(json!({ "to": "urc-archive" }))?;
    assert_eq!(archive(pack.write(&source)?.bytes)?.names(), ["urc.json"]);
    assert!(source.info().resources.is_empty());
    let missing = Inspection::new(&source).missing;
    let paths: Vec<_> = missing.iter().map(|item| item.path.as_str()).collect();
    assert_eq!(paths, ["audio/mix.ogg", "artwork/cover.png", "intro/start.mp4"]);

    let mut picker = PickedFiles::default();
    picker.attach(&mut source, "mix.ogg", b"new music".to_vec())?;
    assert_eq!(source.media_paths(None)?.music, Some("audio/mix.ogg"));
    let partial = Inspection::new(&source);
    assert_eq!(partial.missing.len(), 2);
    assert_eq!(
        partial
            .read
            .iter()
            .filter(|item| item.code == "pez.missing_resource")
            .count(),
        2
    );
    picker.attach(&mut source, "cover.png", b"new cover".to_vec())?;
    picker.attach(&mut source, "start.mp4", b"new intro".to_vec())?;
    assert!(Inspection::new(&source).missing.is_empty());
    assert!(
        source
            .diagnostics()
            .iter()
            .all(|item| item.code != "pez.missing_resource")
    );
    let paths = source.media_paths(None)?;
    assert_eq!(paths.illustration, Some("artwork/cover.png"));
    assert_eq!(paths.video, None, "the unlock video is not a background movie");

    let output = from_value::<Request>(json!({ "to": "pez" }))?.write(&source)?;
    let saved = Chart::read_as_written(&output.bytes, Some(Format::Pez), None, true)?;
    assert!(saved.missing_resources().is_empty());
    assert_eq!(saved.file_bytes("audio/mix.ogg"), Some(b"new music".as_slice()));
    assert_eq!(saved.file_bytes("artwork/cover.png"), Some(b"new cover".as_slice()));
    assert_eq!(saved.file_bytes("intro/start.mp4"), Some(b"new intro".as_slice()));
    assert_eq!(saved.media_paths(None)?.video, None);
    Ok(())
}

fn pez_with_media(info: &str, existing: &[&str]) -> std::result::Result<Chart, Box<dyn std::error::Error>> {
    use std::io::{Cursor, Write};

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("Song/info.yml", options)?;
    writeln!(zip, "name: Example\nchart: chart.json\n{info}")?;
    zip.start_file("Song/chart.json", options)?;
    zip.write_all(include_bytes!("../../../tests/samples/rpe/features/chart.json"))?;
    for name in existing {
        zip.start_file(format!("Song/{name}"), options)?;
        zip.write_all(b"existing")?;
    }
    Ok(Chart::read(&zip.finish()?.into_inner(), None)?)
}

#[test]
fn shared_sidecars_resolve_missing_files_and_obey_the_same_duplicate_set_as_owned_bytes() -> Result {
    use std::sync::Arc;

    let mut chart = pez_with_media(
        "music: music/clip.bin\nillustration: cover/clip.bin",
        &["cover/clip.bin"],
    )?;
    let bytes: Arc<[u8]> = Arc::from(b"selected".as_slice());
    let mut picker = PickedFiles::default();
    assert!(matches!(
        picker.attach_shared(&mut chart, "clip.bin", bytes.clone()),
        Err(Error::Ambiguous(_))
    ));
    assert!(picker.attach_shared(&mut chart, "../clip.bin", bytes.clone()).is_err());
    picker.attach_shared(&mut chart, "music/clip.bin", bytes.clone())?;
    assert!(chart.missing_resources().is_empty());
    assert!(matches!(
        picker.attach(&mut chart, "music/clip.bin", vec![]),
        Err(Error::Duplicate(_))
    ));
    picker.attach(&mut chart, "cover/clip.bin", b"new cover".to_vec())?;
    assert!(matches!(
        picker.attach_shared(&mut chart, "cover/clip.bin", bytes.clone()),
        Err(Error::Duplicate(_))
    ));
    assert!(Arc::ptr_eq(
        &bytes,
        &chart.shared_file("music/clip.bin").expect("linked music")
    ));
    assert_eq!(chart.file_bytes("cover/clip.bin"), Some(b"new cover".as_slice()));
    let output: Request = from_value(json!({"to": "urc-archive"}))?;
    let mut packed = archive(output.write(&chart)?.bytes)?;
    assert_eq!(packed.read("music/clip.bin")?, b"selected");
    assert_eq!(packed.read("cover/clip.bin")?, b"new cover");
    Ok(())
}

#[test]
fn one_attachment_restores_shared_pez_paths_in_one_edit() -> Result {
    let mut source = pez_with_media("music: media/shared.bin\nillustration: media/shared.bin", &[])?;
    PickedFiles::default().attach(&mut source, "shared.bin", vec![1, 2, 3])?;
    let media = source.media_paths(None)?;
    assert_eq!(media.music, Some("media/shared.bin"));
    assert_eq!(media.illustration, media.music);
    assert_eq!(source.document().resources.len(), 2);
    let mut packed = archive(
        from_value::<Request>(json!({ "to": "urc-archive" }))?
            .write(&source)?
            .bytes,
    )?;
    assert_eq!(packed.names(), ["urc.json", "media/shared.bin"]);
    assert_eq!(packed.read("media/shared.bin")?, [1, 2, 3]);
    assert!(source.undo().is_some());
    assert!(source.document().resources.is_empty());
    assert!(source.redo().is_some());
    assert!(source.missing_resources().is_empty());
    assert_eq!(source.file_bytes("media/shared.bin"), Some([1, 2, 3].as_slice()));
    Ok(())
}

#[test]
fn pez_media_selection_checks_omitted_and_present_paths_together() -> Result {
    let mut source = pez_with_media("music: a/data.bin\nillustration: b/data.bin", &["b/data.bin"])?;
    let mut picker = PickedFiles::default();
    assert!(matches!(
        picker.attach(&mut source, "data.bin", b"music".to_vec()),
        Err(Error::Ambiguous(_))
    ));
    assert_eq!(source.file_bytes("b/data.bin"), Some(b"existing".as_slice()));
    picker.attach(&mut source, "a/data.bin", b"music".to_vec())?;
    assert_eq!(source.media_paths(None)?.music, Some("a/data.bin"));
    assert!(source.missing_resources().is_empty());
    assert!(matches!(
        picker.attach(&mut source, "a/data.bin", vec![]),
        Err(Error::Duplicate(_))
    ));

    let mut unsafe_paths = pez_with_media("music: ../mix.ogg\nillustration: /cover.png", &[])?;
    assert!(unsafe_paths.missing_resources().is_empty());
    for name in ["mix.ogg", "../mix.ogg", "cover.png", "/cover.png"] {
        assert!(picker.attach(&mut unsafe_paths, name, vec![]).is_err());
    }
    let mut defaults = pez_with_media("", &[])?;
    assert_eq!(defaults.missing_resources().len(), 1);
    assert!(defaults.set_file("background.png", vec![]).is_err());
    defaults.set_file("song.mp3", vec![4, 5])?;
    assert_eq!(defaults.media_paths(None)?.music, Some("song.mp3"));
    assert!(defaults.missing_resources().is_empty());
    Ok(())
}

#[test]
fn a_damaged_reference_allows_preview_and_plain_charts_but_blocks_packaging() -> Result {
    let bytes = media_package(true, Some(b"selected music"))?;
    let mut source = Chart::read(&bytes, None)?;
    let player = Player::read(&bytes, None, None)?;
    assert_eq!(
        player.source().file_bytes("illustration.png"),
        Some(&b"selected artwork"[..])
    );
    assert!(player.source().file_bytes("music.ogg").is_none());
    for to in ["urc-archive", "adx", "pez"] {
        let request: Request = from_value(json!({ "to": to }))?;
        let error = request.write(&source).err().expect("no incomplete output");
        assert!(error.to_string().contains("music.ogg"), "{to}: {error}");
    }
    for to in ["urc", "rpe", "simai", "pec"] {
        let output = from_value::<Request>(json!({ "to": to }))?.write(&source)?;
        assert!(output.readback.is_ok(), "{to}");
        assert!(
            output
                .report
                .diagnostics
                .iter()
                .any(|item| item.code == "wasm.unreadable_resource"),
            "{to}"
        );
    }
    let check = Inspection::new(&source);
    assert!(check.missing.is_empty());
    let issue = check
        .read
        .iter()
        .find(|d| d.code == "wasm.unreadable_resource")
        .expect("read failure");
    assert_eq!(issue.severity, urg_core::Severity::Error);
    assert_eq!(issue.location, Some(urg_core::Location::Path("music.ogg".into())));
    PickedFiles::default().attach(&mut source, "music.ogg", b"replacement".to_vec())?;
    let fixed = Inspection::new(&source);
    assert!(fixed.read.iter().all(|item| item.code != "wasm.unreadable_resource"));
    let output = from_value::<Request>(json!({ "to": "urc-archive" }))?.write(&source)?;
    assert!(
        output
            .report
            .diagnostics
            .iter()
            .all(|item| item.code != "wasm.unreadable_resource")
    );
    let mut saved = archive(output.bytes)?;
    assert_eq!(saved.read("music.ogg")?, b"replacement");
    assert_eq!(saved.read("illustration.png")?, b"selected artwork");
    Ok(())
}

#[test]
fn absent_and_unreferenced_files_do_not_block_repacking() -> Result {
    let pack: Request = from_value(json!({ "to": "urc-archive" }))?;
    let mut missing = Chart::read(&media_package(false, None)?, None)?;
    let check = Inspection::new(&missing);
    assert_eq!(check.missing.len(), 1);
    assert_eq!(check.missing[0].path, "music.ogg");
    assert!(check.read.iter().any(|d| d.code == "wasm.missing_resource"));
    assert!(pack.write(&missing)?.readback.is_ok());
    missing.set_file("music.ogg", b"music".to_vec())?;
    assert!(
        Inspection::new(&missing)
            .read
            .iter()
            .all(|d| d.code != "wasm.missing_resource")
    );

    let input = Chart::read(&media_package(true, Some(b"unrelated material"))?, None)?;
    assert!(Inspection::new(&input).missing.is_empty());
    let mut output = archive(pack.write(&input)?.bytes)?;
    assert_eq!(output.read("music.ogg")?, b"selected music");
    assert!(!output.names().contains(&"notes.txt".to_owned()));
    Ok(())
}

#[test]
fn a_file_picker_never_guesses_between_two_resources_with_the_same_name() -> Result {
    let mut base = Chart::read(SONG, None)?;
    base.set_file("track.mp3", vec![1])?;
    let mut document = base.document().clone();
    document.resources[0].path = "A/track.mp3".into();
    let mut picked = PickedFiles::default();
    let mut chart = Chart::from_document(document.clone());
    picked.attach(&mut chart, "track.mp3", vec![42])?;
    assert_eq!(chart.file_bytes("A/track.mp3"), Some(&[42][..]));
    assert!(matches!(
        picked.attach(&mut chart, "A/track.mp3", vec![3]),
        Err(Error::Duplicate(_))
    ));
    let mut second = document.resources[0].clone();
    second.id = "second".into();
    second.path = "B/track.mp3".into();
    document.resources.push(second);
    let mut chart = Chart::from_document(document);
    let mut picked = PickedFiles::default();
    assert!(matches!(
        picked.attach(&mut chart, "track.mp3", vec![3]),
        Err(Error::Ambiguous(_))
    ));
    picked.attach(&mut chart, "B/track.mp3", vec![7])?;
    assert_eq!(chart.file_paths(), ["B/track.mp3"]);
    Ok(())
}

#[test]
fn invalid_or_lossy_requests_leave_the_input_available_for_another_export() -> Result {
    let input = Chart::read(SONG, None)?;
    for params in [
        json!({"to":"rpe"}),
        json!({"to":"rpe", "chart":"master", "options":{"strategy":"strict"}}),
        json!({"to":"adx", "field":"lines"}),
        json!({"to":"adx", "pez_format":"pbc"}),
        json!({"to":"urc-archive", "keep_source":true}),
        json!({"to":"pez", "chart":"master", "pez_format":"invalid"}),
        json!({"to":"urc", "chart":"nonexistent"}),
        json!({"to":"nothing"}),
    ] {
        let request: Request = from_value(params.clone())?;
        assert!(request.write(&input).is_err(), "accepted {params}");
    }
    for to in ["simai", "adx", "urc", "urc-archive"] {
        let request: Request = from_value(json!({"to":to}))?;
        let output = request.write(&input)?;
        let checked = output.readback?;
        assert_eq!(checked.charts.len(), 2);
        assert_eq!(checked.charts[0].timing.after.judged, 4);
        assert_eq!(checked.charts[1].timing.after.judged, 3);
    }
    for format in ["rpe", "pbc", "pec", "pgr"] {
        let request: Request = from_value(json!({"to":"pez", "chart":"expert", "pez_format":format}))?;
        let output = request.write(&input)?;
        assert_eq!(output.readback?.charts[0].timing.after.judged, 4);
        assert_eq!(output.format, Format::Pez);
    }
    assert_eq!(input.document().charts.len(), 2);
    Ok(())
}

#[test]
fn strict_gui_export_checks_encoder_precision_and_cannot_reuse_the_last_success() -> Result {
    let input = Chart::read(b"&first=0.1235\n&inote_2=(120){4}1,2,E\n", Some(Format::Simai))?;
    let mut request: Request = from_value(json!({"to":"pez", "options":{"strategy":"strict"}}))?;
    let output = request.write(&input)?;
    let check = output.readback?;
    let timing = check.charts[0].timing;
    // The exported grid starts 124 ms earlier, preserving the exact half-millisecond
    // remainder as well as both attacks. The original stays on its own grid.
    assert_eq!(timing.before.offset_seconds, 0.1235);
    assert_eq!(timing.after.offset_seconds, -0.0005);
    assert_eq!(timing.after.first_start_seconds, Some(0.1235));
    assert_eq!(timing.after.last_end_seconds, Some(0.6235));
    assert_eq!(timing.starts.expect("two attacks").delta_seconds, 0.0);
    assert_eq!(timing.ends.expect("two releases").delta_seconds, 0.0);
    request.to = "rpe".to_owned();
    assert!(request.write(&input).is_err());
    request.to = "urc-archive".to_owned();
    let archive = request.write(&input)?;
    assert!(html_report(input.format(), archive.target, &archive.report).is_none());
    let restored = Chart::read_as_written(&archive.bytes, Some(Format::Urc), None, true)?;
    assert_eq!(
        restored.document().charts[0].timing.offset,
        input.document().charts[0].timing.offset
    );
    Ok(())
}
