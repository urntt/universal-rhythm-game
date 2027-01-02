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

#[test]
fn output_groups_keep_explicit_zero_and_inherit_global_only_after_reset() -> Result<()> {
    use urg_client::choices::{CHOICES, OutputGroup};

    let root = tempdir()?;
    let opts = options(root.path(), &["--language", "en"])?;
    let mut model = Model::load(&opts)?;
    assert_eq!(model.settings.outputs.group, OutputGroup::Global);
    let adjust = Action::Adjust(Setting::Offset);
    model.apply(adjust, false, Some(0.45))?;
    let base = model.settings.offset_ms;
    assert_eq!(base, -50);
    for (target, at) in CHOICES.calibration_targets.iter().skip(1).zip([0.5, 0.4, 0.75, 1.0]) {
        adjusted(&mut model, Setting::CalibrationTarget)?;
        assert_eq!(model.output_group_name(), target.en);
        assert_eq!(model.settings.outputs.current(), None);
        assert_eq!(model.visual_offset_ms(), base);
        model.apply(adjust, false, Some(at))?;
        assert_eq!(model.settings.offset_ms, base);
        assert_eq!(model.settings.outputs.current(), Some(crate::model::offset_at(at)));
    }
    model.profile.flush().unwrap();
    let mut next = Model::load(&opts)?;
    assert_eq!(next.settings.outputs, model.settings.outputs);
    for expected in [500, 250, -100, 0] {
        assert_eq!(next.visual_offset_ms(), expected);
        next.apply(Action::Adjust(Setting::CalibrationTarget), true, None)?;
    }
    assert_eq!(next.visual_offset_ms(), base);
    next.apply(Action::ResetOutputOffset, false, None)?;
    assert_eq!(next.visual_offset_ms(), base);
    next.apply(adjust, false, Some(0.54))?;
    adjusted(&mut next, Setting::CalibrationTarget)?;
    assert_eq!(next.visual_offset_ms(), 0);
    next.apply(Action::ResetOutputOffset, false, None)?;
    assert_eq!(next.visual_offset_ms(), 40);
    next.profile.flush().unwrap();
    assert_eq!(Model::load(&opts)?.visual_offset_ms(), 40);
    Ok(())
}

#[test]
fn old_and_out_of_range_output_settings_are_distinguished() {
    let before = Settings::default();
    let packed = encode(before).unwrap();
    assert!(!String::from_utf8_lossy(&packed).contains("outputs"));
    assert_eq!(decode(&packed), Ok(before));
    for malformed in [
        serde_json::json!({"group":"unknown"}),
        serde_json::json!({"speakers":-501}),
        serde_json::json!({"interface":i32::MIN}),
        serde_json::json!({"wired":1.5}),
    ] {
        let mut raw: serde_json::Value = serde_json::from_slice(&packed).unwrap();
        raw["settings"]["outputs"] = malformed;
        assert!(matches!(
            decode(&serde_json::to_vec(&raw).unwrap()),
            Err(Issue::Invalid)
        ));
    }
}

#[test]
fn device_selection_survives_restart_without_storing_a_name_or_id() -> Result<()> {
    use crate::model::Page;
    use urg_client::audio::{Endpoint, OutputKey};

    let scratch = tempdir()?;
    let root = scratch.path();
    let opts = options(root, &["--language", "en"])?;
    let mut state = Model::load(&opts)?;
    let device = Some(OutputKey::from_identifier("host:secret-speakers"));
    state.page = Page::Outputs;
    state.outputs.scanned = true;
    state.outputs.devices.push(Endpoint {
        key: device,
        name: "Personal speakers".into(),
        is_default: false,
    });
    state.apply(Action::SelectOutput(device), false, None)?;
    assert_eq!(state.page, Page::Settings);
    assert_eq!(state.output_label(), "Personal speakers");
    state.profile.flush().unwrap();
    let text = fs::read_to_string(root.join(SETTINGS))?;
    assert!(text.contains("preferred_output") && !text.contains("speakers"));
    let mut next = Model::load(&opts)?;
    assert_eq!(next.settings.preferred_output, device);
    assert_eq!(next.output_label(), "Selected device");
    next.page = Page::Outputs;
    next.outputs.scanned = true;
    assert_eq!(next.output_label(), "Disconnected");
    assert!(next.apply(Action::SelectOutput(device), false, None).is_err());
    assert_eq!(next.settings.preferred_output, device);
    let safe = Model::load(&options(root, &["--safe-mode"])?)?;
    assert_eq!(safe.settings.preferred_output, None);
    assert_eq!(fs::read_to_string(root.join(SETTINGS))?, text);
    next.apply(Action::SelectOutput(None), false, None)?;
    next.profile.flush().unwrap();
    assert!(!fs::read_to_string(root.join(SETTINGS))?.contains("preferred_output"));
    assert_eq!(Model::load(&opts)?.settings.preferred_output, None);
    Ok(())
}

#[test]
fn device_tuning_follows_the_actual_endpoint_through_writes_conflicts_and_safe_mode() -> Result<()> {
    use devices::{Buffer, Tuning};
    let temp = tempdir()?;
    let root = temp.path();
    let opts = options(root, &[])?;
    let mut profile = Profile::load(&opts);
    let headphones = OutputKey::from_identifier("host:private-headphones");
    let speakers = OutputKey::from_identifier("host:private-speakers");
    let preset = Tuning {
        audio_ms: 150,
        hitsound_ms: -32,
        voices: 24,
        channels: urg_audio::devices::ChannelMix {
            mono: true,
            pairs: [80, 0, 25, 50],
        },
        sample_rate: Some(44100),
        buffer: Some(Buffer::Fixed(441)),
    };
    let backup = Tuning {
        audio_ms: -20,
        ..Tuning::default()
    };
    let now = Instant::now();
    assert_eq!(profile.set_tuning(headphones, preset, now), Ok(true));
    assert_eq!(profile.set_tuning(headphones, preset, now), Ok(false));
    assert_eq!(profile.poll(now + DEBOUNCE), Ok(false));
    assert!(profile.writer.is_some());
    assert_eq!(profile.set_tuning(speakers, backup, now), Ok(true));
    let old = profile.settings();
    profile.update(
        old,
        Settings {
            preferred_output: Some(headphones),
            ..old
        },
        now,
    );
    profile.flush().unwrap();
    let text = fs::read_to_string(root.join(SETTINGS))?;
    assert!(!text.contains("private") && !text.contains("headphones"));
    let mut first = Profile::load(&opts);
    assert_eq!(first.settings().preferred_output, Some(headphones));
    assert_eq!(first.tuning(Some(headphones)), preset);
    assert_eq!(first.tuning(Some(speakers)), backup);
    assert_eq!(first.tuning(None), Tuning::default());
    let selected = first.tuning(Some(headphones)).profile().check()?;
    assert_eq!(
        (selected.audio_offset, selected.hitsound_offset, selected.max_voices),
        (0.15, -0.032, 24)
    );
    assert_eq!((selected.sample_rate, selected.buffer_frames), (Some(44100), Some(441)));
    let saved: serde_json::Value = serde_json::from_str(&text)?;
    let legacy = &saved["device_audio"][String::from(speakers)];
    assert_eq!(
        legacy,
        &serde_json::json!({"audio_ms": -20, "hitsound_ms": 0, "voices": 64})
    );
    let mut safe = Model::load(&options(root, &["--safe-mode"])?)?;
    assert_eq!(safe.profile.tuning(Some(headphones)), Tuning::default());
    assert_eq!(safe.profile.tuning(Some(speakers)), Tuning::default());
    assert_eq!(safe.profile.set_tuning(headphones, backup, now), Ok(true));
    safe.profile.flush().unwrap();
    assert_eq!(fs::read_to_string(root.join(SETTINGS))?, text);

    let mut stale = Profile::load(&opts);
    first.set_tuning(headphones, Tuning::default(), now).unwrap();
    first.flush().unwrap();
    stale.set_tuning(speakers, preset, now).unwrap();
    assert_eq!(stale.flush(), Err(Issue::Conflict));
    let reloaded = Profile::load(&opts);
    assert_eq!(reloaded.device_keys().collect::<Vec<_>>(), [speakers]);
    assert_eq!(reloaded.tuning(Some(speakers)), backup);
    Ok(())
}

#[test]
fn low_latency_is_a_rate_independent_local_buffer_choice() -> Result<()> {
    use devices::{Buffer, Tuning};
    let root = tempdir()?;
    let opts = options(root.path(), &[])?;
    let key = OutputKey::from_identifier("short");
    let mut profile = Profile::load(&opts);
    let tuning = Tuning {
        buffer: Some(Buffer::LowLatency),
        ..Tuning::default()
    };
    assert_eq!(profile.set_tuning(key, tuning, Instant::now()), Ok(true));
    profile.flush().unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(root.path().join(SETTINGS))?)?;
    assert_eq!(saved["device_audio"][String::from(key)]["buffer_frames"], "low");
    let loaded = Profile::load(&opts);
    let requested = loaded.tuning(Some(key)).profile();
    assert!(requested.is_low_latency);
    assert_eq!(requested.buffer_frames, None);
    assert_eq!(requested.sample_rate, None);
    assert!(!loaded.tuning(None).profile().is_low_latency);
    let manual: Tuning = serde_json::from_str(r#"{"buffer_frames":128}"#)?;
    assert_eq!(manual.buffer, Some(Buffer::Fixed(128)));
    assert!(!manual.profile().is_low_latency);
    assert_eq!(serde_json::to_value(manual)?["buffer_frames"], 128);
    for invalid in [r#""exclusive""#, r#""128""#, "-1", "true", "[]"] {
        let text = format!(r#"{{"buffer_frames":{invalid}}}"#);
        assert!(serde_json::from_str::<Tuning>(&text).is_err(), "{text}");
    }
    Ok(())
}

#[test]
fn music_loading_is_local_validated_and_reversible_in_safe_mode() -> Result<()> {
    use urg_audio::loading::Strategy;

    let temp = tempdir()?;
    let root = temp.path();
    let opts = options(root, &[])?;
    let path = root.join(SETTINGS);
    let legacy = br#"{"version":1,"settings":{}}"#;
    fs::write(&path, legacy)?;
    let mut normal = Model::load(&opts)?;
    let initial = normal.settings.music_loading;
    assert_eq!(initial.strategy, None);
    assert_eq!(initial.cache_mib, 64);
    assert!(normal.profile.issue().is_none());
    normal.apply(Action::Adjust(Setting::MusicLoading), true, None)?;
    for expected in [128, 256, 8, 16, 32] {
        adjusted(&mut normal, Setting::MusicCache)?;
        assert_eq!(normal.settings.music_loading.cache_mib, expected);
    }
    normal.profile.flush().unwrap();
    let saved = fs::read(&path)?;
    let selected = normal.settings.music_loading;
    assert_eq!(selected.strategy, Some(Strategy::Decode));
    assert_eq!(Profile::load(&opts).settings().music_loading, selected);
    let mut safe = Model::load(&options(root, &["--safe-mode"])?)?;
    assert_eq!(safe.settings.music_loading, initial);
    adjusted(&mut safe, Setting::MusicLoading)?;
    assert_eq!(safe.settings.music_loading.strategy, Some(Strategy::Stream));
    safe.profile.flush().unwrap();
    assert_eq!(fs::read(&path)?, saved);

    for bad in [
        serde_json::json!({"strategy":"not-a-mode"}),
        serde_json::json!({"cache_mib": 0}),
        serde_json::json!({"cache_mib": 48}),
        serde_json::json!({"cache_mib": u64::MAX}),
        serde_json::json!({"cache_bytes": 8}),
    ] {
        let mut raw: serde_json::Value = serde_json::from_slice(&saved)?;
        raw["settings"]["music_loading"] = bad;
        let invalid = serde_json::to_vec(&raw)?;
        fs::write(&path, &invalid)?;
        let mut read = Model::load(&opts)?;
        assert_eq!(read.profile.issue(), Some(Issue::Invalid));
        assert_eq!(read.settings.music_loading, initial);
        adjusted(&mut read, Setting::MusicCache)?;
        read.profile.flush().unwrap();
        assert_eq!(fs::read(&path)?, invalid);
    }
    Ok(())
}

#[test]
fn bounded_device_settings_fit_the_profile_and_invalid_edits_leave_it_untouched() {
    use devices::{Buffer, MAX_RECORDS, Tuning};
    use urg_audio::devices::{BUFFER_FRAMES, MAX_VOICES};
    use urg_client::audio::MAX_SAMPLE_RATE;
    use urg_client::choices::CHOICES;

    let mut profile = Profile::temporary();
    let now = Instant::now();
    let key = |i: usize| OutputKey::from_identifier(&format!("host:{i}"));
    let valid = Tuning {
        audio_ms: -CHOICES.offset_limit_ms,
        hitsound_ms: -CHOICES.offset_limit_ms,
        voices: MAX_VOICES,
        channels: urg_audio::devices::ChannelMix {
            mono: false,
            pairs: [100; 4],
        },
        sample_rate: Some(MAX_SAMPLE_RATE),
        buffer: Some(Buffer::Fixed(*BUFFER_FRAMES.end())),
    };
    profile.saved.settings.preferred_output = Some(key(0));
    profile.saved.settings.music_loading.strategy = Some(urg_audio::loading::Strategy::Decode);
    profile.saved.settings.music_loading.cache_mib = 256;
    for _ in &CHOICES.calibration_targets {
        profile.saved.settings.set_output_offset(-CHOICES.offset_limit_ms);
        profile.saved.settings.outputs.advance(false);
    }
    for i in 0..MAX_RECORDS {
        assert_eq!(profile.set_tuning(key(i), valid, now), Ok(true));
    }
    profile.saved.settings.note_filter = urg_library::local::RingFilter::BelowPerfect;
    profile.saved.settings.break_fast_late = urg_library::local::RingFilter::BelowPerfect;
    let bytes = profile.saved.encode().unwrap();
    assert!(bytes.len() as u64 <= LIMIT);
    assert_eq!(bytes.last(), Some(&b'\n'));
    let loaded = Preferences::decode(&bytes).unwrap();
    assert_eq!(loaded.settings, profile.saved.settings);
    assert_eq!(loaded.device_audio.len(), MAX_RECORDS);
    assert_eq!(loaded.device_audio, profile.saved.device_audio);
    let mut low = loaded.clone();
    for value in low.device_audio.values_mut() {
        value.buffer = Some(Buffer::LowLatency);
    }
    let adaptive = low.encode().unwrap();
    assert!(adaptive.len() <= bytes.len());
    assert_eq!(Preferences::decode(&adaptive).unwrap().device_audio, low.device_audio);
    assert_eq!(profile.set_tuning(key(MAX_RECORDS), valid, now), Err(Issue::Invalid));
    for bad in [
        Tuning {
            audio_ms: CHOICES.offset_limit_ms + 1,
            ..valid
        },
        Tuning {
            hitsound_ms: i32::MIN,
            ..valid
        },
        Tuning {
            sample_rate: Some(0),
            ..valid
        },
        Tuning {
            sample_rate: Some(MAX_SAMPLE_RATE + 1),
            ..valid
        },
        Tuning {
            buffer: Some(Buffer::Fixed(*BUFFER_FRAMES.start() - 1)),
            ..valid
        },
        Tuning {
            buffer: Some(Buffer::Fixed(*BUFFER_FRAMES.end() + 1)),
            ..valid
        },
        Tuning {
            channels: urg_audio::devices::ChannelMix {
                mono: true,
                pairs: [100, 0, 0, 101],
            },
            ..valid
        },
        Tuning { voices: 0, ..valid },
        Tuning {
            voices: MAX_VOICES + 1,
            ..valid
        },
    ] {
        assert_eq!(profile.set_tuning(key(0), bad, now), Err(Issue::Invalid));
        let mut invalid = serde_json::to_value(&loaded).unwrap();
        invalid["device_audio"][String::from(key(0))] = serde_json::to_value(bad).unwrap();
        assert_eq!(decode(&serde_json::to_vec(&invalid).unwrap()), Err(Issue::Invalid));
    }
    assert_eq!(profile.saved.encode().unwrap(), bytes);
    assert_eq!(profile.set_tuning(key(0), Tuning::default(), now), Ok(true));
    assert_eq!(profile.set_tuning(key(MAX_RECORDS), valid, now), Ok(true));
    assert!(profile.wake().is_none());
}

#[test]
fn hud_placements_off_the_panel_are_dropped_when_the_settings_are_read() -> Result<()> {
    use urg_client::hud::Part;
    let bytes = encode(Settings::default()).map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    let mut json: serde_json::Value = serde_json::from_slice(&bytes)?;
    json["settings"]["hud_layout"] = serde_json::json!({"score": [5.0, 0.5], "combo": [0.25, 0.75]});
    let settings = decode(&serde_json::to_vec(&json)?).map_err(|issue| anyhow::anyhow!("{issue:?}"))?;
    let layout = settings.hud_layout;
    assert!(
        !layout.is_moved(Part::Score),
        "a hand-edited score at 5 times the width is left in place"
    );
    assert!(layout.is_moved(Part::Combo));
    Ok(())
}
