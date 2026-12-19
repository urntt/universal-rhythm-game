use proptest::prelude::*;

use super::*;

#[test]
fn writers_require_portable_file_paths_and_readers_recognize_folder_markers() {
    for (bad, reason) in [
        ("", PathError::Empty),
        ("a\0b", PathError::Null),
        (r"a\b", PathError::Backslash),
        ("/a", PathError::Absolute),
        ("C:root", PathError::Absolute),
        ("art/D:/note", PathError::Colon),
        ("art/name:part", PathError::Colon),
        ("a//b", PathError::Component),
        ("./a", PathError::Component),
        ("a/../b", PathError::Component),
        ("a/", PathError::Component),
    ] {
        assert_eq!(check_path(bad), Err(reason), "{bad:?}");
        assert_eq!(reason.to_string(), reason.reason());
    }
    for bad in [r"..\a", r"a\..\b", r"\abs", r"C:\a", r"a\C:\b", r"dir\\", "first\0last"] {
        assert!(read_name(bad).is_err(), "{bad:?}");
    }
    assert!(matches!(read_name("曲名/音符.png"), Ok(Cow::Borrowed(_))));
    assert_eq!(read_name("art\\").unwrap(), "art/");
    assert_eq!(read_name(r"音符\a.ogg").unwrap(), "音符/a.ogg");
}

#[test]
fn long_ancestry_does_not_need_one_copy_of_each_prefix() {
    let file = "a/".repeat(30_000) + "b";
    assert_eq!(first_conflict([file.as_str(), "A"]), Some((file.as_str(), "A")));
    assert_eq!(first_conflict(["A", &file]), Some(("A", file.as_str())));
    assert_eq!(first_conflict(["a", "a.png", "a.b/image", "a2/file"]), None);
    assert_eq!(first_conflict(["Art", "ART-", "art.", "ART/1"]), Some(("Art", "ART/1")));
    assert_eq!(first_conflict(["art/影", "art/光", "Art"]), Some(("art/光", "Art")));
}

fn collides(a: &str, b: &str) -> bool {
    let a = a.to_lowercase();
    let b = b.to_lowercase();
    a == b || a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/"))
}

proptest! {
    #[test]
    fn ordered_lookup_agrees_with_pairwise_comparison(
        paths in prop::collection::vec(
            prop::collection::vec(prop::sample::select(vec!["a", "A", "a-b", "a.", "b", "ça", "ÇA", "音", "图"]), 1..5),
            0..32,
        )
    ) {
        let names: Vec<_> = paths.into_iter().map(|p| p.join("/")).collect();
        let actual = first_conflict(names.iter().map(String::as_str));
        let expected = names.iter().enumerate()
            .find(|(index, candidate)| names[..*index].iter().any(|file| collides(file, candidate)));
        prop_assert_eq!(actual.map(|(_, new)| new), expected.map(|(_, new)| new.as_str()));
        if let (Some((first, second)), Some((index, _))) = (actual, expected) {
            prop_assert!(names[..index].iter().any(|file| file == first));
            prop_assert!(collides(first, second));
        }
    }
}
