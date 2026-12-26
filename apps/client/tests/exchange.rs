//! The desktop and web converters must produce readable files without mutating the input.

use serde_json::{from_value, json};
use urg_client::Player;
use urg_client::exchange::{Error, Inspection, PickedFiles, Request, archive, html_report};
use urg_converter::Target;
use urg_wasm::{Chart, Format};

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

const SONG: &[u8] = b"&title=Pulse\n&inote_4=(120){4}1,2,3,4,E\n&inote_5=(180){4}1-5[4:2],,3h[4:2],,4b,E\n";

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
    assert_eq!(timing.before.offset_seconds, timing.after.offset_seconds);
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
