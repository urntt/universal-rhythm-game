use super::*;
use urg_urc::ChartFormat;

const CHART: &[u8] = b"&title=Song\n&artist=Composer\n&inote_2=(120){4}1,2,E\n&inote_5=(120){4}2,3,E\n";

fn package() -> Package {
    Package::new(
        vec![
            File::describe("notes.txt", CHART),
            File::describe("music.ogg", b"music"),
            File::describe("art/cover.png", b"cover"),
        ],
        None,
    )
    .unwrap()
}

fn opened() -> Entry {
    let doc = urg_format_simai::Simai.import(CHART).unwrap().document;
    assert_eq!(doc.charts.len(), 2);
    Entry::opened(package(), &doc, "simai", "local", &doc.charts[0].id, 1234).unwrap()
}

#[test]
fn picker_order_does_not_change_the_identity_but_roles_names_and_content_do() {
    let package = package();
    let key = package.key().unwrap();
    let mut files = package.files.clone();
    files.swap(1, 2);
    assert_eq!(Package::new(files.clone(), None).unwrap().key().unwrap(), key);
    files.swap(0, 1);
    assert_ne!(Package::new(files, None).unwrap().key().unwrap(), key);
    let mut changed = package.clone();
    changed.files[2].name = "song.ogg".into();
    assert_ne!(changed.key().unwrap(), key);
    changed.files[2] = File::describe("music.ogg", b"other");
    assert_ne!(changed.key().unwrap(), key);
    assert!(!changed.files[2].matches(b"music"));
    assert!(changed.files[2].matches(b"other"));
    assert_ne!(
        Package::new(package.files, Some("5".into())).unwrap().key().unwrap(),
        key
    );
}

#[test]
fn malformed_file_references_cannot_be_used_as_storage_keys() {
    assert!(Package::new(Vec::new(), None).is_err());
    let mut original = package().files;
    for name in [
        "",
        ".",
        "..",
        "a/../b",
        "/root",
        "p//q",
        "C:/foo",
        "a\\b",
        "a\0b",
        "music.ogg",
    ] {
        original[0].name = name.into();
        assert!(Package::new(original.clone(), None).is_err());
    }
    let mut data = package();
    data.files[1].hash = "../bad".to_owned();
    assert!(data.key().is_err());
    let mut data = package();
    data.files[1].bytes = u64::MAX;
    assert!(data.key().is_err());
    assert_eq!(data.bytes(), None);
}

#[test]
fn each_level_recovers_its_own_marks_after_a_json_round_trip() {
    let mut entry = opened();
    let mut first = Bookmarks::new();
    first.add(0.3, "verse").unwrap();
    entry.set_bookmarks(&first);
    entry.selected = entry.ids[1].clone();
    assert!(entry.bookmarks().unwrap().list().is_empty());
    let mut second = Bookmarks::new();
    second.add(0.8, "chorus").unwrap();
    entry.set_bookmarks(&second);
    let json = serde_json::to_string(&entry).unwrap();
    let mut loaded: Entry = serde_json::from_str(&json).unwrap();
    loaded.check().unwrap();
    assert_eq!(loaded.bookmarks().unwrap(), second);
    loaded.set_bookmarks(&Bookmarks::new());
    assert!(loaded.clear_recent());
    loaded.selected = loaded.ids[0].clone();
    assert_eq!(loaded.bookmarks().unwrap(), first);
    loaded.set_bookmarks(&Bookmarks::new());
    assert!(!loaded.clear_recent());
}

#[test]
fn clearing_history_does_not_evict_a_favorite_or_an_original() {
    let mut entry = opened();
    assert!(!entry.managed);
    assert_eq!(entry.last_opened, Some(1234));
    entry.card.favorite = true;
    assert!(entry.clear_recent());
    assert_eq!(entry.last_opened, None);
    entry.card.favorite = false;
    entry.managed = true;
    assert!(entry.clear_recent());
}

#[test]
fn validate_identity_selected_level_and_mark_order_separately() {
    let entry = opened();
    let mut bad = entry.clone();
    bad.card.id.push('0');
    assert!(matches!(bad.check(), Err(Error::Key)));
    let mut bad = entry.clone();
    bad.selected = "missing".into();
    assert!(matches!(bad.check(), Err(Error::Difficulty)));
    let mut bad = entry.clone();
    bad.ids[1] = bad.ids[0].clone();
    assert!(matches!(bad.check(), Err(Error::Difficulty)));
    let mark = |position| Bookmark {
        position,
        label: String::new(),
    };
    for list in [
        vec![mark(f64::NAN)],
        vec![mark(1.0), mark(0.0)],
        vec![mark(0.0), mark(SAME_BOOKMARK)],
    ] {
        let mut bad = entry.clone();
        bad.marks.insert(bad.selected.clone(), list);
        assert!(matches!(bad.check(), Err(Error::Bookmarks)));
    }
    let mut bad = entry;
    bad.marks.insert("absent".into(), vec![mark(0.0)]);
    assert!(matches!(bad.check(), Err(Error::Bookmarks)));
}
