use std::ffi::OsString;

use anyhow::Result;
use clap::Parser;
use tempfile::tempdir;
use urg_audio::speed::Pitch;

use super::*;
use crate::model::{Action, Model, Setting};

fn options(root: &Path, args: &[&str]) -> Result<Options> {
    let mut input = vec![
        OsString::from("urg-player"),
        OsString::from("--data-dir"),
        root.as_os_str().to_owned(),
    ];
    input.extend(args.iter().map(OsString::from));
    Ok(Options::try_parse_from(input)?)
}

fn adjusted(model: &mut Model, setting: Setting) -> Result<()> {
    model.apply(Action::Adjust(setting), false, None)
}

#[test]
fn settings_round_trip_and_startup_overrides_are_session_only() -> Result<()> {
    let temp = tempdir()?;
    let root = temp.path().join("玩家");
    let opts = options(&root, &[])?;
    let mut model = Model::load(&opts)?;
    assert!(!root.exists());
    if model.settings.language != Language::English {
        adjusted(&mut model, Setting::Language)?;
    }
    adjusted(&mut model, Setting::Pitch)?;
    adjusted(&mut model, Setting::FrameRate)?;
    adjusted(&mut model, Setting::Auto)?;
    adjusted(&mut model, Setting::Effects)?;
    adjusted(&mut model, Setting::Vsync)?;
    adjusted(&mut model, Setting::Offset)?;
    model.apply(Action::Adjust(Setting::Guide), false, Some(0.36))?;
    model.apply(Action::Adjust(Setting::Brightness), false, Some(0.47))?;
    assert_eq!(model.settings.brightness, 47.0);
    assert!(model.profile.wake().is_some());
    assert!(!root.join(SETTINGS).exists());
    model.profile.flush().unwrap();
    assert!(model.profile.wake().is_none());
    assert_eq!(model.settings.controls.pitch, Pitch::FollowSpeed);
    assert_eq!(model.settings, Profile::load(&opts).settings());

    let mut override_run = Model::load(&options(&root, &["--language", "zh-CN", "--light", "--no-video"])?)?;
    assert!(!override_run.settings.video);
    assert_eq!(override_run.settings.language, Language::Chinese);
    assert!(override_run.settings.light);
    adjusted(&mut override_run, Setting::Wave)?;
    override_run.profile.flush().unwrap();
    let mut expected = model.settings;
    expected.wave = !expected.wave;
    assert_eq!(Profile::load(&opts).settings(), expected);
    let json = fs::read_to_string(root.join(SETTINGS))?;
    assert!(json.ends_with('\n') && !json.contains('\r'));
    assert!(!json.contains("玩家"));
    Ok(())
}

#[test]
fn temporary_and_snapshot_sessions_do_not_write_a_profile() -> Result<()> {
    let temp = tempdir()?;
    let path = temp.path().join(SETTINGS);
    let original = encode(Settings {
        light: true,
        ..Settings::default()
    })
    .unwrap();
    fs::write(&path, &original)?;
    let mut model = Model::load(&options(temp.path(), &["--snapshot", "check.png"])?)?;
    assert!(model.settings.light);
    assert_eq!(model.profile.status(Language::Chinese), "只读");
    assert!(model.profile.read_only());
    assert_eq!(model.profile.root(), Some(temp.path()));
    adjusted(&mut model, Setting::Hud)?;
    model.profile.flush().unwrap();
    assert_eq!(fs::read(&path)?, original);
    for flags in [vec!["--snapshot", "out.png"], vec!["--temporary"]] {
        let options = Options::try_parse_from(std::iter::once("urg-player").chain(flags))?;
        let profile = Profile::load(&options);
        assert!(profile.root().is_none());
        assert_eq!(profile.status(Language::English), "Session only");
        assert!(profile.wake().is_none());
    }
    assert!(options(temp.path(), &["--temporary"]).is_err());
    assert!(options(temp.path(), &["--portable"]).is_err());
    let portable = Options::try_parse_from(["urg-player", "--portable"])?;
    assert_eq!(
        folder(&portable),
        std::env::current_exe()?.parent().map(|p| p.join("data"))
    );
    Ok(())
}

#[test]
fn bad_files_are_kept_even_after_the_user_adjusts_controls() -> Result<()> {
    let temp = tempdir()?;
    let path = temp.path().join(SETTINGS);
    let opts = options(temp.path(), &[])?;
    for bytes in [
        b"not json".to_vec(),
        br#"{"version":999,"settings":{}}"#.to_vec(),
        br#"{"version":1,"settings":{"future":true}}"#.to_vec(),
        br#"{"version":1,"settings":{"controls":{"music":4}}}"#.to_vec(),
        br#"{"version":1,"settings":{"unit":99}}"#.to_vec(),
        br#"{"version":1,"settings":{"offset_ms":501}}"#.to_vec(),
        br#"{"version":1,"settings":{"rate":0}}"#.to_vec(),
        br#"{"version":1,"settings":{"scroll":1e99}}"#.to_vec(),
        br#"{"version":1,"settings":{"fps":60000}}"#.to_vec(),
        vec![b' '; LIMIT as usize + 1],
    ] {
        fs::write(&path, &bytes)?;
        let mut profile = Profile::load(&opts);
        assert_eq!(profile.issue(), Some(Issue::Invalid));
        let before = profile.settings();
        profile.update(before, Settings { light: true, ..before }, Instant::now());
        assert!(profile.wake().is_none());
        profile.flush().unwrap();
        assert_eq!(fs::read(&path)?, bytes);
    }
    let settings = Settings {
        rate: f64::NAN,
        ..Settings::default()
    };
    assert_eq!(encode(settings), Err(Issue::Invalid));
    assert_eq!(decode(br#"{"version":1,"settings":{}}"#).unwrap(), Settings::default());
    Ok(())
}

#[test]
fn two_writers_never_clobber_the_first_change() -> Result<()> {
    let temp = tempdir()?;
    let opts = options(temp.path(), &[])?;
    for _ in 0..2 {
        let mut first = Profile::load(&opts);
        let mut second = Profile::load(&opts);
        let now = Instant::now();
        let old = first.settings();
        let changed = Settings {
            monitor: !old.monitor,
            ..old
        };
        first.update(old, changed, now);
        first.flush().unwrap();
        second.update(old, Settings { light: true, ..old }, now);
        assert_eq!(second.flush(), Err(Issue::Conflict));
        assert_eq!(second.issue(), Some(Issue::Conflict));
        assert_eq!(Profile::load(&opts).settings(), changed);
    }
    Ok(())
}

#[test]
fn dragging_coalesces_writes_and_close_waits_for_the_latest_change() -> Result<()> {
    let temp = tempdir()?;
    let opts = options(temp.path(), &[])?;
    let mut profile = Profile::load(&opts);
    let now = Instant::now();
    let mut current = profile.settings();
    for offset_ms in 1..50 {
        let next = Settings { offset_ms, ..current };
        profile.update(current, next, now + Duration::from_millis(offset_ms as u64));
        current = next;
    }
    assert!(!profile.poll(now + DEBOUNCE).unwrap());
    assert!(profile.writer.is_none());
    assert!(!profile.poll(now + DEBOUNCE * 2).unwrap());
    assert!(profile.writer.is_some());
    let final_value = Settings {
        offset_ms: 500,
        ..current
    };
    profile.update(current, final_value, now + DEBOUNCE * 3);
    profile.flush().unwrap();
    assert!(profile.wake().is_none());
    assert_eq!(Profile::load(&opts).settings(), final_value);
    Ok(())
}

#[test]
fn unreadable_paths_and_write_failures_disable_overwrites() -> Result<()> {
    let temp = tempdir()?;
    let opts = options(temp.path(), &[])?;
    let mut profile = Profile::load(&opts);
    let old = profile.settings();
    profile.update(old, Settings { light: true, ..old }, Instant::now());
    fs::create_dir(temp.path().join(".settings.lock"))?;
    assert_eq!(profile.flush(), Err(Issue::Write));
    assert_eq!(profile.issue(), Some(Issue::Write));
    assert!(profile.wake().is_none());
    fs::create_dir(temp.path().join(SETTINGS))?;
    assert_eq!(Profile::load(&opts).issue(), Some(Issue::Read));
    Ok(())
}

#[test]
fn existing_profiles_get_video_defaults_and_reject_invalid_brightness() -> Result<()> {
    let mut stored: serde_json::Value = serde_json::from_slice(&encode(Settings::default()).unwrap())?;
    let settings = stored["settings"].as_object_mut().unwrap();
    settings.remove("video");
    settings.remove("brightness");
    let legacy = decode(&serde_json::to_vec(&stored)?).unwrap();
    assert_eq!(legacy, Settings::default());
    for brightness in [-0.1, 100.01] {
        stored["settings"]["brightness"] = brightness.into();
        assert_eq!(decode(&serde_json::to_vec(&stored)?), Err(Issue::Invalid));
    }
    Ok(())
}

#[test]
fn compatibility_and_renderer_overrides_do_not_leak_into_settings() -> Result<()> {
    use crate::gpu::Backend;

    let temp = tempdir()?;
    let root = temp.path();
    let opts = options(root, &["--renderer", "d3d12", "--compatibility"])?;
    let mut model = Model::load(&opts)?;
    let previous = model.settings.layers;
    assert_eq!(model.settings.renderer, Backend::D3d12);
    assert!(model.settings.compatibility);
    assert!(!model.settings.video_enabled());
    let active = model.settings.active_layers();
    assert!(!active.contacts && !active.effects);
    adjusted(&mut model, Setting::Theme)?;
    assert_eq!(model.profile.flush(), Ok(()));
    let original = Profile::load(&opts).settings();
    assert!(!original.compatibility);
    assert_eq!(original.renderer, Backend::Auto);
    assert!(original.light);
    assert_eq!(original.layers, previous);
    adjusted(&mut model, Setting::Compatibility)?;
    assert_eq!(model.settings.active_layers(), previous);
    assert!(model.settings.video_enabled());
    adjusted(&mut model, Setting::Compatibility)?;
    adjusted(&mut model, Setting::Renderer)?;
    assert_eq!(model.profile.flush(), Ok(()));
    let saved = Profile::load(&opts).settings();
    assert!(saved.compatibility);
    assert_eq!(saved.layers, previous);
    assert!(saved.video);
    assert_eq!(saved.renderer, model.settings.renderer);
    Ok(())
}

#[test]
fn safe_mode_isolates_preference_edits_and_can_test_individual_features() -> Result<()> {
    use crate::gpu::Backend;
    use urg_platform::graphics::VSync;

    let scratch = tempdir()?;
    let root = scratch.path();
    let original = Settings {
        renderer: Backend::Metal,
        vsync: urg_client::backup::VerticalSync(VSync::Fast),
        compatibility: true,
        ..Settings::default()
    };
    let bytes = encode(original).unwrap();
    fs::write(root.join(SETTINGS), &bytes)?;
    let mut session = Model::load(&options(root, &["--safe-mode", "--settings"])?)?;
    assert!(session.profile.safe_mode());
    assert_eq!(session.settings.renderer, Backend::Auto);
    assert_eq!(session.settings.vsync.0, VSync::On);
    assert!(!session.settings.compatibility);
    assert!(!session.settings.video);
    assert!(!session.settings.layers.contacts);
    assert!(!session.settings.layers.effects);
    adjusted(&mut session, Setting::Trails)?;
    assert!(session.settings.active_layers().contacts);
    assert!(!session.settings.active_layers().effects);
    adjusted(&mut session, Setting::Theme)?;
    adjusted(&mut session, Setting::Renderer)?;
    assert_ne!(session.settings.renderer, Backend::Auto);
    assert_eq!(session.profile.wake(), None);
    assert_eq!(session.profile.flush(), Ok(()));
    assert_eq!(session.profile.settings(), original);
    assert_eq!(
        session.profile.restore(original, session.settings),
        Err(Issue::Unavailable)
    );
    assert_eq!(fs::read(root.join(SETTINGS))?, bytes);
    let explicit = Model::load(&options(root, &["--safe-mode", "--renderer", "vulkan"])?)?;
    assert_eq!(explicit.settings.renderer, Backend::Vulkan);
    assert_eq!(Model::load(&options(root, &[])?)?.settings, original);
    Ok(())
}
