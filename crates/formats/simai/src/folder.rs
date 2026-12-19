//! The files Simai players expect next to `maidata.txt`.
//!
//! A Simai song is a folder: `maidata.txt` with the charts, `track.*` with the audio, and optionally `bg.*` with
//! the cover and `pv.*` with a video. MajdataPlay and AstroDX both read this layout, and an AstroDX `.adx`
//! package is a zip archive of such folders. The functions here only look at file names, so callers can use them
//! for folders on disk and for archives alike.

use std::collections::BTreeMap;
use std::path::Path;

use urg_core::Diagnostic;
use urg_urc::{Document, Resource, ResourceKind};

/// The file that holds the charts.
pub const CHART_FILE: &str = "maidata.txt";

/// Picks the chart file among the file names in one song folder.
///
/// [`CHART_FILE`] itself wins; otherwise the first name in sorted order that differs from it only in ASCII case is
/// used. MajdataPlay finds the chart file this way, because Windows and Android shared storage ignore case and
/// charts are often shared as `Maidata.txt` or `MAIDATA.TXT`.
pub fn chart_file<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    names
        .into_iter()
        .filter(|name| name.eq_ignore_ascii_case(CHART_FILE))
        .min_by_key(|name| (*name != CHART_FILE, *name))
}

/// The file stem, resource ID and kind of each file next to [`CHART_FILE`], in the order they are looked for.
pub const RESOURCES: [(&str, &str, ResourceKind); 3] = [
    ("track", "music", ResourceKind::Music),
    ("bg", "illustration", ResourceKind::Illustration),
    ("pv", "video", ResourceKind::Video),
];

/// Whether a single file name matches a Simai media stem such as `track`.
/// Both folder imports and files supplied individually by a web page follow the ASCII case rule.
pub fn matches_resource(name: &str, stem: &str) -> bool {
    !name.contains(['/', '\\'])
        && name
            .rsplit_once('.')
            .is_some_and(|(base, ext)| !ext.is_empty() && base.eq_ignore_ascii_case(stem))
}

/// Adds the audio, cover and video among `names` to `document` and links them to every chart.
///
/// `names` are the file names in the song folder, without folders. For each kind, a name whose stem matches and
/// that has an extension is used, as MajdataPlay does without regard to ASCII case: the first in sorted order among
/// those whose stem matches exactly, otherwise the first among the others. A missing `track.*` gives the warning
/// `simai.missing_music`.
pub fn attach_resources(document: &mut Document, names: &[String], diagnostics: &mut Vec<Diagnostic>) {
    for (stem, id, kind) in RESOURCES {
        let matching = names
            .iter()
            .filter(|name| matches_resource(name, stem))
            .min_by_key(|name| (!name.starts_with(stem), *name));
        let Some(name) = matching else {
            if kind == ResourceKind::Music {
                diagnostics.push(Diagnostic::warning(
                    "simai.missing_music",
                    format!("no {stem}.* audio file next to {CHART_FILE}"),
                ));
            }
            continue;
        };
        document.resources.push(Resource {
            rights: None,
            id: id.into(),
            kind,
            path: name.clone(),
            extensions: Default::default(),
        });
        for chart in &mut document.charts {
            let slot = match kind {
                ResourceKind::Music => &mut chart.music,
                ResourceKind::Illustration => &mut chart.illustration,
                _ => &mut chart.video,
            };
            *slot = Some(id.into());
        }
    }
}

/// The names a document's resources get in a Simai song folder, by resource ID.
///
/// The first audio, cover and video in document order become `track`, `bg` and `pv` with their own extension, so
/// players find them. A song folder has room for one of each, so later ones and resources of other kinds keep
/// their own paths; each extra audio, cover or video gives the warning `simai.extra_resource`.
pub fn file_names(document: &Document, diagnostics: &mut Vec<Diagnostic>) -> BTreeMap<String, String> {
    let mut taken = [false; RESOURCES.len()];
    let mut names = BTreeMap::new();
    for resource in &document.resources {
        let slot = RESOURCES.iter().position(|(_, _, kind)| *kind == resource.kind);
        let name = match slot {
            Some(slot) if !taken[slot] => {
                taken[slot] = true;
                let stem = RESOURCES[slot].0;
                match Path::new(&resource.path).extension() {
                    Some(ext) => format!("{stem}.{}", ext.to_string_lossy()),
                    None => stem.to_owned(),
                }
            }
            Some(slot) => {
                diagnostics.push(Diagnostic::warning(
                    "simai.extra_resource",
                    format!(
                        "a Simai song has one {}.* file; resource `{}` keeps its path {}",
                        RESOURCES[slot].0, resource.id, resource.path
                    ),
                ));
                resource.path.clone()
            }
            None => resource.path.clone(),
        };
        names.insert(resource.id.clone(), name);
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Simai;
    use urg_urc::ChartFormat;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn media_names_are_single_files_with_an_extension() {
        for valid in ["Track.OGG", "track.mp3", "TRACK.wav"] {
            assert!(matches_resource(valid, "track"));
        }
        for invalid in [
            "track",
            "track.",
            "track.ogg.bak",
            "nested/Track.ogg",
            "track.iso/file",
            r"track.iso\file",
        ] {
            assert!(!matches_resource(invalid, "track"));
        }
    }

    #[test]
    fn the_chart_file_and_resources_are_found_in_any_case() {
        assert_eq!(
            chart_file(["MAIDATA.TXT", "maidata.txt", "Maidata.txt"]),
            Some("maidata.txt")
        );
        assert_eq!(
            chart_file(["track.mp3", "Maidata.TXT", "MAIDATA.txt"]),
            Some("MAIDATA.txt")
        );
        assert_eq!(chart_file(["track.mp3", "maidata.txt.bak", "notmaidata.txt"]), None);
        let mut document = Simai.import(b"&inote_5=(120)1,E\n").expect("reads").document;
        let mut diagnostics = Vec::new();
        attach_resources(
            &mut document,
            &names(&["BG.JPG", "Track.MP3", "bg.png", "PV.mp4", "trackless.mp3"]),
            &mut diagnostics,
        );
        assert!(diagnostics.is_empty());
        let paths: Vec<&str> = document.resources.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, ["Track.MP3", "bg.png", "PV.mp4"]);
    }

    #[test]
    fn attaches_track_cover_and_video_to_every_chart() {
        let mut document = Simai
            .import(b"&inote_4=(120)1,E\n&inote_5=(120)2,E\n")
            .expect("reads")
            .document;
        let mut diagnostics = Vec::new();
        attach_resources(
            &mut document,
            &names(&["track.ogg", "track.mp3", "bg.png", "pv.mp4", "track", "notes.txt"]),
            &mut diagnostics,
        );
        assert!(diagnostics.is_empty());
        let paths: Vec<&str> = document.resources.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, ["track.mp3", "bg.png", "pv.mp4"]);
        for chart in &document.charts {
            assert_eq!(chart.music.as_deref(), Some("music"));
            assert_eq!(chart.illustration.as_deref(), Some("illustration"));
            assert_eq!(chart.video.as_deref(), Some("video"));
        }
    }

    #[test]
    fn a_missing_track_is_a_warning() {
        let mut document = Simai.import(b"&inote_5=(120)1,E\n").expect("reads").document;
        let mut diagnostics = Vec::new();
        attach_resources(&mut document, &names(&["bg.jpg"]), &mut diagnostics);
        assert_eq!(diagnostics[0].code, "simai.missing_music");
        assert_eq!(document.charts[0].music, None);
        assert_eq!(document.charts[0].illustration.as_deref(), Some("illustration"));
    }

    #[test]
    fn resources_are_renamed_by_kind() {
        let resource = |id: &str, kind, path: &str| Resource {
            rights: None,
            id: id.into(),
            kind,
            path: path.into(),
            extensions: Default::default(),
        };
        let mut document = Simai.import(b"&inote_5=(120)1,E\n").expect("reads").document;
        document.resources = vec![
            resource("a", ResourceKind::Music, "audio/song.OGG"),
            resource("b", ResourceKind::Illustration, "cover"),
            resource("c", ResourceKind::Video, "a.mp4"),
            resource("d", ResourceKind::Other, "keep/me.bin"),
            resource("e", ResourceKind::Music, "second.mp3"),
        ];
        let mut diagnostics = Vec::new();
        let names = file_names(&document, &mut diagnostics);
        let names: Vec<&str> = names.values().map(String::as_str).collect();
        assert_eq!(names, ["track.OGG", "bg", "pv.mp4", "keep/me.bin", "second.mp3"]);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, "simai.extra_resource");
    }
}
