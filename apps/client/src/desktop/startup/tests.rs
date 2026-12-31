//! Exercise the on-disk session boundary without a dialog, including two windows sharing one profile.

use anyhow::{Context, Result};
use clap::Parser;
use std::fs;
use tempfile::tempdir;

use super::*;

fn options(root: &Path) -> Result<Options> {
    let mut request = Options::try_parse_from(["urg-player", "--language", "en"])?;
    request.data_dir = Some(root.to_owned());
    Ok(request)
}

fn begin(options: &mut Options) -> Session {
    Session::begin(&Profile::load(options), options, |_, _| panic!("unexpected prompt")).unwrap()
}

fn history(root: &Path) -> Result<Launches> {
    Ok(Archive::decode(&fs::read(root.join(FILE))?).unwrap().history)
}

#[test]
fn an_interrupted_first_frame_is_distinct_from_losing_the_window_after_startup() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let mut request = options(root)?;
    {
        let mut first = begin(&mut request);
        first.reach(Stage::Window);
        first.reach(Stage::Renderer);
        first.reach(Stage::FirstFrame);
    }
    let mut second = Session::begin(&Profile::load(&request), &mut request, |check, language| {
        assert_eq!(language, Language::English);
        assert!(check.offer_safe_mode);
        assert_eq!(check.failed_starts_in_a_row, 1);
        assert!(prompt::message(check, language).contains("first frame"));
        assert!(prompt::message(check, Language::Chinese).contains("显示第一帧"));
        Some(true)
    })
    .context("safe launch")?;
    assert!(request.safe_mode);
    assert!(second.ready());
    assert!(!second.ready());
    second.reach(Stage::Renderer);
    drop(second);
    let mut third = begin(&mut options(root)?);
    assert!(third.interrupted);
    assert!(third.ready());
    third.finish();
    let mut fourth = begin(&mut options(root)?);
    assert!(!fourth.interrupted);
    fourth.finish();
    let stored = history(root)?;
    assert_eq!(stored.runs.len(), 4);
    assert!(!stored.runs[0].is_ready);
    assert!(stored.runs[1].safe_mode.is_some());
    assert_eq!(stored.runs[1].stage.as_deref(), Some("loading"));
    assert!(stored.runs[2].is_ready && stored.runs[2].is_clean_exit);
    assert!(!stored.runs[3].is_ready && stored.runs[3].is_clean_exit);
    Ok(())
}

#[test]
fn cancelling_does_not_consume_a_failure_and_secondary_windows_do_not_take_over() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let mut request = options(root)?;
    let mut primary = begin(&mut request);
    primary.reach(Stage::Renderer);
    let recorded = fs::read(root.join(FILE))?;
    let mut secondary = begin(&mut request);
    assert!(secondary.journal.is_none() && !secondary.unavailable);
    secondary.ready();
    secondary.finish();
    drop(primary);
    assert!(Session::begin(&Profile::load(&request), &mut request, |_, _| None).is_none());
    assert_eq!(fs::read(root.join(FILE))?, recorded);

    let mut safe = options(root)?;
    safe.safe_mode = true;
    safe.renderer = Some(Backend::Metal);
    let mut launch = begin(&mut safe);
    launch.reach(Stage::Window);
    let mut prefs = Settings::default();
    launch.trial(Setting::Video, prefs);
    launch.trial(Setting::Trails, prefs);
    prefs.video = false;
    launch.trial(Setting::Video, prefs);
    drop(launch);
    let mut normal = Session::begin(&Profile::load(&request), &mut request, |check, lang| {
        assert_eq!(check.failed_starts_in_a_row, 2);
        assert_eq!(check.suspect.as_ref().map(|item| item.id.as_str()), Some("contacts"));
        assert!(prompt::message(check, lang).contains("touch trails"));
        Some(false)
    })
    .context("normal launch")?;
    assert!(!request.safe_mode);
    normal.finish();
    assert_eq!(history(root)?.runs.len(), 3);
    Ok(())
}

#[test]
fn snapshots_and_temporary_previews_never_create_or_read_a_lease() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let mut snap = options(root)?;
    snap.snapshot = Some(root.join("snapshot.png"));
    let mut temporary = options(root)?;
    temporary.temporary = true;
    for opts in [&mut snap, &mut temporary] {
        let mut session = begin(opts);
        assert!(session.journal.is_none());
        session.ready();
        session.finish();
    }
    assert_eq!(fs::read_dir(root)?.count(), 0);
    fs::write(root.join(FILE), b"unrecognized")?;
    assert!(!begin(&mut snap).unavailable);
    assert!(!begin(&mut temporary).unavailable);
    assert!(!root.join(LOCK).exists());
    Ok(())
}

#[test]
fn unknown_metadata_or_external_replacement_is_never_overwritten() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let mut request = options(root)?;
    let mut session = begin(&mut request);
    let path = root.join(FILE);
    let original = fs::read(&path)?;
    let mut extended: serde_json::Value = serde_json::from_slice(&original)?;
    extended["history"]["runs"][0]["future"] = true.into();
    fs::write(&path, b"other process")?;
    session.ready();
    assert!(session.unavailable);
    session.finish();
    assert_eq!(fs::read(&path)?, b"other process");
    for invalid in [
        serde_json::to_vec(&extended)?,
        vec![b'X'; 65537],
        br#"{"version":1,"history":{}}"#.to_vec(),
        br#"{"version":13,"history":{"runs":[]}}"#.to_vec(),
        br#"{"notes":"private"}"#.to_vec(),
    ] {
        fs::write(&path, &invalid)?;
        let mut invalid_session = begin(&mut request);
        assert!(invalid_session.unavailable);
        invalid_session.finish();
        assert_eq!(fs::read(&path)?, invalid);
    }
    Ok(())
}

#[test]
fn user_input_errors_are_clean_exits_and_only_the_latest_launches_remain() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let mut request = options(root)?;
    request.view = Some(crate::Field::Lines);
    assert!(crate::run(request).is_err());
    assert!(history(root)?.runs[0].is_clean_exit);
    for _ in 0..KEPT_RUNS + 2 {
        let mut session = begin(&mut options(root)?);
        session.ready();
        session.finish();
    }
    let kept = history(root)?;
    assert_eq!(kept.runs.len(), KEPT_RUNS);
    assert!(kept.runs.iter().all(|r| r.is_clean_exit && r.is_ready));
    assert!(!fs::read_to_string(root.join(FILE))?.contains(root.to_string_lossy().as_ref()));
    Ok(())
}
