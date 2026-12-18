use serde_json::json;
use urg_core::Rational;
use urg_urc::line::{JudgeLine, LinePlayfield};
use urg_urc::{Chart, Document, Resource, ResourceKind};

use super::*;
use crate::Project;

fn resource(id: &str, kind: ResourceKind, path: &str) -> Resource {
    Resource {
        id: id.into(),
        kind,
        path: path.into(),
        rights: None,
        extensions: Default::default(),
    }
}

fn textured(id: u64, texture: &str) -> JudgeLine {
    let mut line: JudgeLine = serde_json::from_value(json!({ "id": id })).unwrap();
    line.texture = Some(texture.into());
    line
}

/// A project whose `master` chart uses `song` and `cover`.
fn project() -> Document {
    let mut document = Document::new();
    document
        .resources
        .push(resource("song", ResourceKind::Music, "song.ogg"));
    document
        .resources
        .push(resource("cover", ResourceKind::Illustration, "cover.png"));
    let mut chart = Chart::new("master", Rational::from(120));
    chart.music = Some("song".into());
    chart.illustration = Some("cover".into());
    document.charts.push(chart);
    document
}

/// Another project, with a chart `expert` that uses `song` (another file than the project's), `jacket` and a line
/// texture at a path the project's resources use.
fn other() -> Document {
    let mut document = Document::new();
    document
        .resources
        .push(resource("song", ResourceKind::Music, "song.ogg"));
    document
        .resources
        .push(resource("jacket", ResourceKind::Illustration, "art/jacket.png"));
    let mut chart = Chart::new("expert", Rational::from(150));
    chart.music = Some("song".into());
    chart.illustration = Some("jacket".into());
    chart.lines = Some(LinePlayfield {
        line_length: urg_urc::line::DEFAULT_LINE_LENGTH,
        canvas_width: 1920.0,
        canvas_height: 1080.0,
        lines: vec![
            textured(0, "cover.png"),
            textured(1, "cover.png"),
            textured(2, "beam.png"),
        ],
    });
    document.charts.push(chart);
    document
}

#[test]
fn a_copied_difficulty_uses_the_projects_resources() {
    let document = project();
    let copy = import(&document, &document, "master", None, Files::Shared).unwrap();
    assert_eq!(copy.chart, "master-2");
    assert!(copy.files.is_empty());
    assert_eq!(copy.edits.len(), 1);
    assert_eq!(
        copy.resources,
        [("song", "song"), ("cover", "cover")].map(|(from, to)| Renamed {
            from: from.into(),
            to: to.into()
        })
    );
    let mut project = Project::new(document.clone());
    project.apply("Copy", copy.edits).unwrap();
    let added = project.document().chart("master-2").unwrap();
    let mut expected = document.chart("master").unwrap().clone();
    expected.id = "master-2".into();
    assert_eq!(*added, expected);
    assert_eq!(project.document().resources, document.resources);
}

#[test]
fn a_shared_folder_matches_resources_by_kind_and_path() {
    let mut document = project();
    document
        .resources
        .push(resource("art", ResourceKind::Illustration, "art/jacket.png"));
    let mut source = other();
    source.charts[0].lines = None;
    // `song.ogg` is a music file in both; `art/jacket.png` is the project's `art`.
    let plan = import(&document, &source, "expert", None, Files::Shared).unwrap();
    assert_eq!(plan.chart, "expert");
    assert!(plan.files.is_empty());
    let Edit::AddChart(chart) = &plan.edits[0] else {
        panic!("expected only the chart: {:?}", plan.edits);
    };
    assert_eq!(chart.music.as_deref(), Some("song"));
    assert_eq!(chart.illustration.as_deref(), Some("art"));

    // A file the project does not list is added with its own path, under a free ID.
    source.resources[0] = resource("song", ResourceKind::Music, "other.ogg");
    let plan = import(&document, &source, "expert", None, Files::Shared).unwrap();
    assert_eq!(
        plan.edits[0],
        Edit::SetResource(resource("song-2", ResourceKind::Music, "other.ogg"))
    );
    assert!(plan.files.is_empty());
}

#[test]
fn a_separate_project_copies_every_file_the_chart_uses() {
    let document = project();
    let plan = import(&document, &other(), "expert", None, Files::Separate).unwrap();
    assert_eq!(
        plan.files,
        [
            ("song.ogg", "imported/expert/song.ogg"),
            ("art/jacket.png", "art/jacket.png"),
            ("cover.png", "imported/expert/cover.png"),
            ("beam.png", "beam.png"),
        ]
        .map(|(from, to)| FileCopy {
            from: from.into(),
            to: to.into()
        })
    );
    assert_eq!(
        plan.edits[..2],
        [
            Edit::SetResource(resource("song-2", ResourceKind::Music, "imported/expert/song.ogg")),
            Edit::SetResource(resource("jacket", ResourceKind::Illustration, "art/jacket.png")),
        ]
    );
    let mut project = Project::new(document);
    project.apply("Import", plan.edits).unwrap();
    let chart = project.document().chart("expert").unwrap();
    assert_eq!(chart.music.as_deref(), Some("song-2"));
    let textures: Vec<_> = chart
        .lines
        .as_ref()
        .unwrap()
        .lines
        .iter()
        .map(|line| line.texture.as_deref())
        .collect();
    assert_eq!(
        textures,
        [
            Some("imported/expert/cover.png"),
            Some("imported/expert/cover.png"),
            Some("beam.png")
        ]
    );
    assert_eq!(
        project.document().chart("master").unwrap().music.as_deref(),
        Some("song")
    );
}

#[test]
fn taken_copy_paths_are_numbered() {
    let mut document = project();
    document
        .resources
        .push(resource("old", ResourceKind::Other, "imported/expert/song.ogg"));
    let plan = import(&document, &other(), "expert", Some("hard"), Files::Separate).unwrap();
    assert_eq!(plan.chart, "hard");
    assert_eq!(plan.files[0].to, "imported/hard/song.ogg");
    document
        .resources
        .push(resource("older", ResourceKind::Other, "imported/hard/song.ogg"));
    let plan = import(&document, &other(), "expert", Some("hard"), Files::Separate).unwrap();
    assert_eq!(plan.files[0].to, "imported/hard/song-2.ogg");
}

#[test]
fn a_path_that_differs_only_in_case_is_taken_too() {
    // Windows and macOS keep `Song.OGG` and `song.ogg` as one file, so copying one over the other would lose it.
    let mut document = project();
    for resource in &mut document.resources {
        resource.path = resource.path.to_uppercase();
    }
    let plan = import(&document, &other(), "expert", None, Files::Separate).unwrap();
    assert_eq!(plan.files[0].to, "imported/expert/song.ogg");
    document
        .resources
        .push(resource("older", ResourceKind::Other, "IMPORTED/EXPERT/SONG.OGG"));
    let plan = import(&document, &other(), "expert", None, Files::Separate).unwrap();
    assert_eq!(plan.files[0].to, "imported/expert/song-2.ogg");
}

#[test]
fn a_resource_named_twice_is_brought_once() {
    let mut source = other();
    source.resources.push(resource("both", ResourceKind::Other, "both.dat"));
    source.charts[0].illustration = Some("both".into());
    source.charts[0].video = Some("both".into());
    let plan = import(&Document::new(), &source, "expert", None, Files::Separate).unwrap();
    let added = plan
        .edits
        .iter()
        .filter(|edit| matches!(edit, Edit::SetResource(_)))
        .count();
    assert_eq!(added, 2);
    assert_eq!(plan.resources.len(), 2);
}

#[test]
fn imports_that_cannot_be_planned_say_why() {
    let document = project();
    assert_eq!(
        import(&document, &document, "missing", None, Files::Shared),
        Err(ImportError::ChartNotFound("missing".into()))
    );
    assert_eq!(
        import(&document, &document, "master", Some(""), Files::Shared),
        Err(ImportError::EmptyId)
    );
    let mut broken = project();
    broken.resources.clear();
    assert_eq!(
        import(&document, &broken, "master", None, Files::Shared),
        Err(ImportError::ResourceNotFound {
            chart: "master".into(),
            resource: "song".into()
        })
    );
}

#[test]
fn an_extracted_chart_takes_only_what_it_uses() {
    let mut source = other();
    source.metadata.title = "Song".into();
    source.resources.push(resource("unused", ResourceKind::Video, "pv.mp4"));
    source.extensions.insert("source.data", 1, json!(1));
    let mut second = Chart::new("basic", Rational::from(150));
    second.video = Some("unused".into());
    source.charts.push(second);

    let (document, files) = extract(&source, "expert").unwrap();
    assert_eq!(document.metadata.title, "Song");
    assert!(document.extensions.is_empty());
    assert_eq!(document.charts, source.charts[..1]);
    assert_eq!(document.resources, source.resources[..2]);
    let paths: Vec<_> = files
        .iter()
        .map(|copy| (copy.from.as_str(), copy.to.as_str()))
        .collect();
    assert_eq!(
        paths,
        [
            ("song.ogg", "song.ogg"),
            ("art/jacket.png", "art/jacket.png"),
            ("cover.png", "cover.png"),
            ("beam.png", "beam.png")
        ]
    );
    assert_eq!(
        extract(&source, "missing"),
        Err(ImportError::ChartNotFound("missing".into()))
    );
}
