use super::*;
use crate::Options;
use crate::library::Command;
use crate::model::{Action, Model};
use clap::Parser;
use urg_urc::{Resource, ResourceKind};

#[test]
fn the_track_slot_lists_all_media_types_and_keeps_video_details_in_the_full_message() {
    for (language, missing, density, video) in [
        (Language::English, "No art/video", "Note density", "No video decoder"),
        (
            Language::Chinese,
            "缺曲绘和视频",
            "显示音符密度",
            "没有可用的视频解码器",
        ),
    ] {
        let mut issues = MediaIssues::default();
        assert!(issues.preview_labels(language).is_empty());
        issues.video = Some(Issue::Missing);
        assert_eq!(issues.preview_labels(language).len(), 1);
        issues.artwork = Some(anyhow::anyhow!("sensitive file name"));
        issues.waveform = Some(anyhow::anyhow!("sensitive file name"));
        let labels = issues.preview_labels(language);
        assert_eq!(labels.len(), 3);
        assert_eq!(labels[1..], [missing, density]);
        let details = issues.message(language).expect("media detail");
        assert!(details.contains(video) && !details.contains("sensitive"));
        issues.music = Some(anyhow::anyhow!("sensitive file name"));
        let labels = issues.preview_labels(language);
        assert_eq!(labels.len(), 3);
        assert_eq!(labels[1], missing);
        assert!(!labels.contains(&density));
    }
}

#[test]
fn previews_and_the_converter_reuse_selected_media_without_copying_their_bytes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut paths = Vec::new();
    for (name, bytes) in [
        ("bg.png", b"illustration".as_slice()),
        ("maidata.txt", b"&title=Sharing\n&inote_5=(120){4}1,2,E\n"),
        ("track.ogg", b"music"),
        ("pv.mp4", b"movie"),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes)?;
        paths.push(path);
    }
    let input = Input::selected(&paths)?;
    let mut preview = input.read(false)?;
    let converter = input.read(true)?;
    assert_eq!(input.attachments.len(), 3);
    for (name, original) in &input.attachments {
        assert!(Arc::ptr_eq(
            original,
            &preview.shared_file(name).context("preview media")?
        ));
        assert!(Arc::ptr_eq(
            original,
            &converter.shared_file(name).context("converter media")?
        ));
    }
    preview.set_file("track.ogg", b"new music".to_vec())?;
    assert_eq!(converter.file_bytes("track.ogg"), Some(b"music".as_slice()));
    assert_eq!(preview.file_bytes("track.ogg"), Some(b"new music".as_slice()));
    drop(input);
    assert_eq!(converter.file_bytes("pv.mp4"), Some(b"movie".as_slice()));
    Ok(())
}

#[test]
fn superseded_previews_stop_between_parsing_indexing_catalog_media_and_mapping() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("short.txt");
    std::fs::write(&path, b"&title=Quick\n&inote_4=(120){4}1,E\n&inote_5=(120){4}1,2,3,E\n")?;
    let input = Input::selected(&[path])?;
    let requested = || PreviewSource {
        file: input.clone(),
        id: None,
        field: Some(PlayfieldKind::Lines),
        at: Some(0.5),
    };
    // Parsing, creating the view, two individual catalog levels, preparing media, then mapping.
    for stop in 1..=6 {
        let mut source = requested();
        // These would fail if cancellation let the next phase run.
        if stop == 1 {
            source.file.bytes = Arc::from(b"broken".as_slice());
        } else if stop == 2 {
            source.id = Some("unknown".to_owned());
        }
        let mut calls = 0;
        let result = source.prepare(Loading::default(), || {
            calls += 1;
            ensure!(calls < stop, "selection replaced");
            Ok(())
        });
        let error = result.err().context("a cancelled request published a song")?;
        assert_eq!(error.to_string(), "selection replaced");
        assert_eq!(calls, stop);
    }
    let ready = requested().prepare(Loading::default(), || Ok(()))?;
    assert_eq!(ready.title(), "Quick");
    assert_eq!(ready.player.view().field(), PlayfieldKind::Lines);
    assert!(ready.player.view().report().is_some());
    Ok(())
}

#[test]
fn changing_difficulty_keeps_the_pending_audio_scan_and_illustration() -> Result<()> {
    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--demo", "adx"])?)?;
    let song = model.song.as_mut().context("demo")?;
    let audio = song.audio.clone().context("music")?;
    let catalog = song.catalog.clone();
    let cover = song.pending_cover.clone().context("illustration")?;
    let scan = song.scan.as_ref().context("waveform")?.cancel.clone();
    song.pending_loop = Some(1.0);
    song.player.play(1.0);
    assert!(
        song.difficulty("invalid")
            .prepare(Loading::default(), || Ok(()))
            .is_err()
    );
    assert!(song.player.is_playing(1.125));
    assert!(!scan.load(Ordering::Relaxed));

    model.apply(Action::Difficulty, false, None)?;
    model.wait_for_difficulty()?;
    let song = model.song.as_ref().context("new difficulty")?;
    assert_eq!(song.player.id(), "basic");
    assert!(Arc::ptr_eq(&catalog, &song.catalog));
    assert!(Arc::ptr_eq(&audio, song.audio.as_ref().context("same music")?));
    assert!(Arc::ptr_eq(&cover, song.pending_cover.as_ref().context("same cover")?));
    assert!(!scan.load(Ordering::Relaxed));
    assert!(Arc::ptr_eq(&scan, &song.scan.as_ref().context("same worker")?.cancel));
    assert!(!song.player.is_playing(2.0));
    assert!(song.pending_loop.is_none());
    assert_eq!(model.library.active().context("recent")?.selected, "basic");
    Ok(())
}

#[test]
fn completing_a_difficulty_uses_artwork_and_audio_prepared_since_the_request() -> Result<()> {
    use crate::model::Setting;
    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--demo", "adx"])?)?;
    model.apply(Action::Difficulty, false, None)?;
    let cover = Arc::new(urg_client::cover::Cover::new(image::RgbaImage::new(2, 2)));
    let song = model.song.as_mut().context("old song")?;
    song.cover = Some(cover.clone());
    song.pending_cover = None;
    model.apply(Action::Adjust(Setting::MusicLoading), false, None)?;
    let song = model.song.as_ref().context("live song")?;
    let audio = song.audio.clone().context("new loading")?;
    let scan = song.scan.as_ref().context("waveform")?.cancel.clone();
    model.wait_for_difficulty()?;
    let song = model.song.as_ref().context("result")?;
    assert!(Arc::ptr_eq(&audio, song.audio.as_ref().context("shared music")?));
    assert!(Arc::ptr_eq(&scan, &song.scan.as_ref().context("same scan")?.cancel));
    assert!(Arc::ptr_eq(&cover, song.cover.as_ref().context("completed")?));
    assert!(song.pending_cover.is_none());
    Ok(())
}

#[test]
fn selecting_different_media_in_the_same_package_does_not_inherit_a_decoded_track_or_cover() -> Result<()> {
    let input = Input::demo(Sample::Adx);
    let source = input.read(false)?;
    let mut document = source.document().clone();
    let paths = source.media_paths(Some("remaster"))?;
    let music_path = paths.music.context("music")?;
    let cover_path = paths.illustration.context("cover")?;
    let first = document.charts.iter_mut().find(|c| c.id == "basic").context("basic")?;
    first.music = Some("alternate-music".into());
    first.illustration = Some("alternate-image".into());
    for (id, kind, path) in [
        ("alternate-music", ResourceKind::Music, music_path),
        ("alternate-image", ResourceKind::Illustration, cover_path),
    ] {
        document.resources.push(Resource {
            id: id.into(),
            kind,
            path: format!("alternate/{path}"),
            rights: None,
            extensions: Default::default(),
        });
    }
    let mut chart = Chart::from_document(document);
    for path in [music_path, cover_path] {
        chart.set_file(path, source.file_bytes(path).context("original")?.to_vec())?;
        chart.set_file(&format!("alternate/{path}"), b"bad media".to_vec())?;
    }
    let player = Player::open(chart, Some("remaster"))?;
    let mut first = Song::from_player(input, player, false, Loading::default(), || Ok(()))?;
    first.cover = Some(Arc::new(urg_client::cover::Cover::new(image::RgbaImage::new(2, 2))));
    first.pending_cover = None;
    first.waveform = Some(Waveform::new(&[0.5; 512], 2, 8192));
    let mut other = first.difficulty("basic").prepare(Loading::default(), || Ok(()))?;
    other.reuse_media(&first)?;
    other.start_scan(Some(&mut first));
    assert!(other.cover.is_none());
    assert_eq!(other.pending_cover.as_deref(), Some(b"bad media".as_slice()));
    assert!(other.audio.is_none() && !other.has_music_at(0.0));
    assert!(other.issues.music.is_some());
    assert!(other.waveform.is_none() && other.scan.is_none());
    assert!(first.waveform.is_some() && first.audio.is_some() && first.cover.is_some());
    Ok(())
}

#[test]
fn local_library_selection_reuses_only_the_active_package() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let chart = dir.path().join("maidata.txt");
    let track = dir.path().join("track.ogg");
    std::fs::write(&chart, b"&inote_2=(120){4}1,2,E\n&inote_6=(120){4}3,4,E\n")?;
    let sample = Input::demo(Sample::Adx).read(false)?;
    let path = sample.media_paths(Some("remaster"))?.music.context("track")?;
    std::fs::write(&track, sample.file_bytes(path).context("song file")?)?;
    let mut model = Model::new(&Options::try_parse_from(["urg-player"])?)?;
    model.open_and_wait(&[chart, track])?;
    let local = model.library.active().context("local card")?.card.id.clone();
    let card = model
        .library
        .entries
        .iter()
        .position(|entry| entry.card.id == local)
        .context("index")?;
    let audio = model.song.as_ref().context("song")?.audio.clone().context("music")?;
    model.apply(Action::Browse(Command::Pick(card, 1)), false, None)?;
    model.wait_for_difficulty()?;
    let song = model.song.as_ref().context("picked")?;
    assert_eq!(song.player.id(), "remaster");
    assert_eq!(song.player.transport().position(0.0).position, 0.0);
    assert!(Arc::ptr_eq(&audio, song.audio.as_ref().context("shared")?));
    let official = model
        .library
        .entries
        .iter()
        .position(|entry| model.library.sample(&entry.card.id) == Some(Sample::Adx))
        .context("official sample")?;
    model.apply(Action::Browse(Command::Pick(official, 4)), false, None)?;
    model.wait_for_difficulty()?;
    let song = model.song.as_ref().context("official song")?;
    assert_eq!(song.player.transport().position(0.0).position, 0.0);
    assert!(!Arc::ptr_eq(&audio, song.audio.as_ref().context("separate")?));
    assert_ne!(model.library.active().context("demo card")?.card.id, local);
    Ok(())
}

#[test]
fn changing_loading_preserves_a_loop_and_only_replaces_incompatible_preloads() -> Result<()> {
    use crate::model::Setting;
    use urg_audio::loading::Strategy;

    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--demo", "adx"])?)?;
    let song = model.song.as_mut().context("demo")?;
    let pending = song.scan.as_ref().context("waveform")?.cancel.clone();
    let now = model.clock();
    let song = model.song.as_mut().context("demo")?;
    song.player.seek(now, 68.25)?;
    song.player.set_loop(now, Some((67.0, 87.0)))?;
    song.player.play(now);
    let loading = Action::Adjust(Setting::MusicLoading);
    let cache = Action::Adjust(Setting::MusicCache);
    model.apply(loading, false, None)?;
    model.apply(cache, false, None)?;
    assert!(model.is_playing());
    assert!(!pending.load(Ordering::Relaxed));
    model.apply(loading, false, None)?;
    assert!(!model.is_playing());
    let song = model.song.as_mut().context("demo")?;
    let head = song.player.transport().position(0.0);
    assert!((68.25..87.0).contains(&head.position));
    let range = song.player.transport().loop_range().context("active loop")?;
    assert_eq!((range.start(), range.end()), (67.0, 87.0));
    assert_eq!(song.track()?.context("chunks")?.strategy(), Strategy::Chunks);
    assert!(!pending.load(Ordering::Relaxed));

    // The waveform has finished by the time the user asks for a full preload.
    song.scan = None;
    song.waveform = Some(Waveform::new(&[0.5; 512], 2, 8192));
    model.apply(cache, true, None)?;
    model.apply(loading, false, None)?;
    let song = model.song.as_ref().context("demo")?;
    let scan = song.scan.as_ref().context("preload")?.cancel.clone();
    assert!(song.waveform.is_some());
    model.apply(cache, true, None)?;
    let song = model.song.as_ref().context("demo")?;
    assert!(scan.load(Ordering::Relaxed));
    assert!(song.scan.is_none());
    assert_eq!(song.waveform.as_ref().context("original peaks")?.duration(), 0.03125);
    assert_eq!(song.track()?.context("stream")?.strategy(), Strategy::Stream);
    assert_eq!(song.audio.as_ref().context("music")?.status(), LoadStatus::TooLarge);
    assert_eq!(song.player.transport().position(0.0).position, head.position);
    model.apply(Action::Difficulty, false, None)?;
    model.wait_for_difficulty()?;
    let changed = model.song.as_ref().context("difficulty")?;
    assert_eq!(changed.audio.as_ref().context("music")?.status(), LoadStatus::TooLarge);
    assert!(changed.waveform.is_some() && changed.scan.is_none());
    assert_eq!(model.settings.music_loading.strategy, Some(Strategy::Decode));
    Ok(())
}

#[test]
fn picking_another_level_from_the_library_preserves_ready_media() -> Result<()> {
    let mut model = Model::new(&Options::try_parse_from(["urg-player", "--demo", "adx"])?)?;
    let song = model.song.as_mut().context("demo")?;
    let cover = Arc::new(urg_client::cover::Cover::new(image::RgbaImage::new(2, 2)));
    song.cover = Some(cover.clone());
    song.pending_cover = None;
    song.scan = None;
    song.waveform = Some(Waveform::new(&[0.5; 512], 2, 8192));
    let index = model
        .library
        .entries
        .iter()
        .position(|entry| entry.ids.iter().any(|id| id == "basic"))
        .context("ADX library card")?;
    let choose = |level| Action::Browse(Command::Pick(index, level));
    model.apply(choose(0), false, None)?;
    model.wait_for_difficulty()?;
    let song = model.song.as_ref().context("selected song")?;
    assert_eq!(song.player.id(), "basic");
    assert!(Arc::ptr_eq(&cover, song.cover.as_ref().context("decoded cover")?));
    assert!(song.pending_cover.is_none() && song.scan.is_none());
    assert_eq!(song.waveform.as_ref().context("prepared waveform")?.duration(), 0.03125);
    model.apply(choose(4), false, None)?;
    model.wait_for_difficulty()?;
    let song = model.song.as_ref().context("featured song")?;
    assert_eq!(song.player.id(), "remaster");
    assert_eq!(song.player.transport().position(0.0).position, 0.0);
    assert!(Arc::ptr_eq(&cover, song.cover.as_ref().context("same artwork")?));
    Ok(())
}
