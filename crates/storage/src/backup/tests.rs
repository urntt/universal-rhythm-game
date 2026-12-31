use proptest::prelude::*;

use super::*;

fn entry(path: &str, category: Category, hash: &str) -> Entry {
    Entry {
        path: path.to_owned(),
        category,
        hash: hash.to_owned(),
        bytes: 100,
    }
}

const SOME: [Category; 3] = [Category::Settings, Category::Scores, Category::Charts];

fn data() -> Vec<Entry> {
    vec![
        entry("settings.json", Category::Settings, "s1"),
        entry("scores.json", Category::Scores, "p1"),
        entry("charts/a.zip", Category::Charts, "a1"),
        entry("replays/1.urr", Category::Recordings, "r1"),
    ]
}

#[test]
fn a_full_backup_copies_every_file_in_the_picked_categories() {
    let plan = plan_backup("one", 5, &data(), &SOME, &[]).unwrap();
    assert_eq!(plan.copy, ["charts/a.zip", "scores.json", "settings.json"]);
    assert_eq!(plan.bytes, 300);
    assert_eq!(plan.manifest.base, None);
    assert_eq!(
        plan.manifest.categories,
        [Category::Settings, Category::Scores, Category::Charts]
    );
    assert!(plan.manifest.removed.is_empty());
}

#[test]
fn an_incremental_backup_copies_what_changed_and_lists_what_went() {
    let full = plan_backup("one", 5, &data(), &SOME, &[]).unwrap().manifest;
    let mut now = data();
    now[1].hash = "p2".to_owned();
    now.remove(2);
    now.push(entry("charts/b.zip", Category::Charts, "b1"));
    let next = plan_backup("two", 6, &now, &SOME, std::slice::from_ref(&full)).unwrap();
    assert_eq!(next.copy, ["charts/b.zip", "scores.json"]);
    assert_eq!(next.manifest.base.as_deref(), Some("one"));
    assert_eq!(next.manifest.removed, ["charts/a.zip"]);
    // Nothing changed since: nothing to copy.
    let chain = [full, next.manifest];
    let again = plan_backup("three", 7, &now, &SOME, &chain).unwrap();
    assert!(again.copy.is_empty() && again.manifest.removed.is_empty());
}

#[test]
fn an_incremental_backup_of_fewer_categories_keeps_the_rest() {
    let full = plan_backup("one", 5, &data(), &SOME, &[]).unwrap().manifest;
    let mut now = data();
    now.retain(|entry| entry.category != Category::Charts);
    now[1].hash = "p2".to_owned();
    let next = plan_backup("two", 6, &now, &[Category::Scores], std::slice::from_ref(&full)).unwrap();
    assert_eq!(next.copy, ["scores.json"]);
    assert!(next.manifest.removed.is_empty(), "charts were not part of this backup");
    let chain = [full, next.manifest];
    let steps = restore(&chain, &SOME, &[]).unwrap();
    let from: Vec<(&str, &str)> = steps
        .iter()
        .map(|step| (step.entry.path.as_str(), step.backup.as_str()))
        .collect();
    assert_eq!(
        from,
        [
            ("charts/a.zip", "one"),
            ("scores.json", "two"),
            ("settings.json", "one")
        ]
    );
    assert_eq!(
        plan_backup("three", 7, &now, &[Category::Recordings], &chain),
        Err(BackupError::NewCategory(Category::Recordings))
    );
}

#[test]
fn restoring_some_categories_keeps_the_rest_of_this_device() {
    let full = plan_backup("one", 5, &data(), &SOME, &[]).unwrap().manifest;
    let local = vec![
        entry("settings.json", Category::Settings, "mine"),
        entry("scores.json", Category::Scores, "p1"),
    ];
    let steps = restore(
        std::slice::from_ref(&full),
        &[Category::Scores, Category::Charts],
        &local,
    )
    .unwrap();
    let paths: Vec<&str> = steps.iter().map(|step| step.entry.path.as_str()).collect();
    // The scores are already the same here, and the settings were not picked.
    assert_eq!(paths, ["charts/a.zip"]);
}

#[test]
fn broken_chains_are_refused() {
    let full = plan_backup("one", 5, &data(), &SOME, &[]).unwrap().manifest;
    let next = plan_backup("two", 6, &data(), &SOME, std::slice::from_ref(&full))
        .unwrap()
        .manifest;
    assert_eq!(restore(&[], &SOME, &[]), Err(BackupError::EmptyChain));
    assert_eq!(
        restore(std::slice::from_ref(&next), &SOME, &[]),
        Err(BackupError::NotFull("two".to_owned()))
    );
    assert_eq!(
        restore(&[full.clone(), full.clone()], &SOME, &[]),
        Err(BackupError::FullInChain("one".to_owned()))
    );
    let mut stray = next.clone();
    stray.base = Some("zero".to_owned());
    assert!(matches!(
        restore(&[full, stray], &SOME, &[]),
        Err(BackupError::BrokenChain { .. })
    ));
    let twice = [data()[0].clone(), data()[0].clone()];
    assert_eq!(
        plan_backup("one", 5, &twice, &SOME, &[]),
        Err(BackupError::DuplicatePath("settings.json".to_owned()))
    );
}

#[test]
fn automatic_backups_fall_due_on_time() {
    assert!(is_due(None, 1000, 0));
    assert!(!is_due(Some(500), 1000, 1499));
    assert!(is_due(Some(500), 1000, 1500));
    assert!(is_due(Some(500), 1000, 100), "a clock set back");
}

#[test]
fn manifests_round_trip_through_json() {
    let plan = plan_backup("one", 5, &data(), &SOME, &[]).unwrap();
    let json = serde_json::to_string(&plan.manifest).unwrap();
    assert!(json.contains("\"category\":\"charts\""));
    assert_eq!(serde_json::from_str::<Manifest>(&json).unwrap(), plan.manifest);
}

fn files() -> impl Strategy<Value = Vec<Entry>> {
    proptest::collection::btree_map(0u8..12, (0..Category::ALL.len(), 0u8..3), 0..12).prop_map(|map| {
        map.into_iter()
            .map(|(path, (category, hash))| entry(&format!("f{path}"), Category::ALL[category], &format!("h{hash}")))
            .collect()
    })
}

proptest! {
    /// After any run of backups, restoring every category to an empty folder gives the data as it was at the last
    /// backup.
    #[test]
    fn a_chain_restores_the_last_state(versions in proptest::collection::vec(files(), 1..6)) {
        let mut chain: Vec<Manifest> = Vec::new();
        for (index, files) in versions.iter().enumerate() {
            let plan = plan_backup(&format!("b{index}"), index as i64, files, &Category::ALL, &chain).unwrap();
            chain.push(plan.manifest);
        }
        let steps = restore(&chain, &Category::ALL, &[]).unwrap();
        let restored: Vec<Entry> = steps.into_iter().map(|step| step.entry).collect();
        let mut last = versions.last().unwrap().clone();
        last.sort_by(|a, b| a.path.cmp(&b.path));
        prop_assert_eq!(restored, last);
    }
}

#[test]
fn plan_refuses_overflow_before_publishing_a_wrong_size() {
    let mut files = data();
    files[0].bytes = u64::MAX;
    assert!(plan_backup("one", 1, &files, &SOME, &[]).is_err());
    let plan = plan_backup("one", 1, &files, &[Category::Settings], &[]).unwrap();
    assert_eq!(plan.bytes, u64::MAX);
}

#[test]
fn the_origin_of_a_restored_file_must_be_unambiguous() {
    let full = plan_backup("one", 1, &data(), &SOME, &[]).unwrap().manifest;
    let chain = std::slice::from_ref(&full);
    assert!(plan_backup("one", 2, &data(), &SOME, chain).is_err());
    let mut next = plan_backup("two", 2, &data(), &SOME, chain).unwrap().manifest;
    next.id.clone_from(&full.id);
    assert!(restore(&[full, next], &SOME, &[]).is_err());
}

#[test]
fn a_partial_increment_cannot_replace_an_unselected_category() {
    let full = plan_backup("one", 1, &data(), &SOME, &[]).unwrap().manifest;
    let chain = std::slice::from_ref(&full);
    let replace = entry("scores.json", Category::Settings, "changed");
    assert!(plan_backup("two", 2, &[replace], &[Category::Settings], chain).is_err());
}

#[test]
fn reject_removals_and_replacements_outside_a_manifests_scope() {
    let full = plan_backup("one", 1, &data(), &SOME, &[]).unwrap().manifest;
    let chain = std::slice::from_ref(&full);
    let plan = plan_backup("two", 2, &data(), &[Category::Scores], chain).unwrap();
    let invalid = |next| restore(&[full.clone(), next], &SOME, &[]).is_err();
    let mut next = plan.manifest.clone();
    next.removed.push("settings.json".to_owned());
    assert!(invalid(next));
    let mut next = plan.manifest.clone();
    next.files.push(entry("settings.json", Category::Scores, "other"));
    assert!(invalid(next));
    let mut next = plan.manifest.clone();
    next.files.push(entry("scores.json", Category::Settings, "other"));
    assert!(invalid(next));
    let mut next = plan.manifest.clone();
    next.categories.push(Category::Library);
    assert!(invalid(next));
    let mut next = plan.manifest;
    next.files.push(entry("scores.json", Category::Scores, "new"));
    next.removed.push("scores.json".to_owned());
    assert!(invalid(next));
}

#[test]
fn unsafe_or_colliding_relative_names_never_reach_a_restore_step() {
    for path in ["/absolute", "../escape", r"folder\file", "C:/chart", "a//b", "A/./c"] {
        let file = entry(path, Category::Settings, "s");
        assert!(plan_backup("one", 1, &[file], &SOME, &[]).is_err(), "{path}");
    }
    let mut full = plan_backup("one", 1, &data(), &SOME, &[]).unwrap().manifest;
    full.files[0].path = "../outside".to_owned();
    assert!(restore(&[full], &SOME, &[]).is_err());
    let first = entry("charts", Category::Settings, "s");
    let other = entry("CHARTS/inner", Category::Charts, "c");
    assert!(plan_backup("one", 1, &[first, other], &SOME, &[]).is_err());
}

#[test]
fn partial_restore_preserves_local_files_not_in_the_backup() {
    let full = plan_backup("one", 1, &data(), &SOME, &[]).unwrap().manifest;
    let external = entry("scores.json", Category::Settings, "other");
    let alias = entry("SCORES.JSON/sub", Category::Settings, "other");
    let chain = std::slice::from_ref(&full);
    assert_eq!(
        restore(chain, &[Category::Scores], &[external]),
        Err(BackupError::Category)
    );
    assert_eq!(
        restore(chain, &[Category::Scores], &[alias]),
        Err(BackupError::Conflict)
    );
    let mut inconsistent = data();
    inconsistent[1].bytes += 1;
    let steps = restore(chain, &SOME, &inconsistent).unwrap();
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].entry.path, "scores.json");
    assert_eq!(
        plan_backup("two", 2, &inconsistent, &SOME, chain).unwrap().copy,
        ["scores.json"]
    );
}

#[test]
fn validate_loaded_manifests_before_selecting_a_subset() {
    let mut full = plan_backup("one", 1, &data(), &SOME, &[]).unwrap().manifest;
    assert_eq!(plan_backup(" ", 1, &data(), &SOME, &[]), Err(BackupError::Identity));
    full.removed.push("missing".into());
    assert_eq!(
        restore(std::slice::from_ref(&full), &[], &[]),
        Err(BackupError::Removal)
    );
    full.removed.clear();
    full.files[0].bytes = u64::MAX;
    assert_eq!(restore(&[full], &[], &[]), Err(BackupError::Size));
}

#[test]
fn an_increment_may_move_a_file_if_both_categories_are_selected() {
    let full = plan_backup("one", 1, &data(), &SOME, &[]).unwrap().manifest;
    let mut current = data();
    current[1].category = Category::Settings;
    let both = [Category::Scores, Category::Settings];
    let delta = plan_backup("two", 2, &current, &both, std::slice::from_ref(&full)).unwrap();
    assert_eq!(delta.copy, ["scores.json"]);
    let chain = [full, delta.manifest];
    let steps = restore(&chain, &[Category::Settings], &[]).unwrap();
    assert_eq!(steps[0].backup, "two");
    assert_eq!(steps[1].backup, "one");
    assert!(restore(&chain, &[Category::Scores], &[]).unwrap().is_empty());
}
