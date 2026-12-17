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
    proptest::collection::btree_map(0u8..12, (0usize..7, 0u8..3), 0..12).prop_map(|map| {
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
