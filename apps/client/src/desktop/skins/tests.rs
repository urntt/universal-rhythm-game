use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use clap::Parser;
use tempfile::tempdir;
use urg_resources::mix::{Part, Problem, Slot};
use urg_urc::PlayfieldKind;

use super::*;
use crate::Options;
use crate::model::Action;
use crate::profile::Issue;

pub(crate) fn open(path: &Path) -> Result<Model> {
    let args = ["urg-player", "--demo", "pez", "--language", "en", "--data-dir"];
    let options = Options::try_parse_from(args.map(std::ffi::OsString::from).into_iter().chain([path.into()]))?;
    let mut model = Model::load(&options)?;
    model.apply(Action::Popup(Popup::Skins), false, None)?;
    finish(&mut model)?;
    Ok(model)
}

pub(crate) fn pack(path: &Path, color: [u8; 4]) -> Result<Vec<u8>> {
    let mut png = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(40, 12, image::Rgba(color)).write_to(&mut png, image::ImageFormat::Png)?;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let info = b"name: Rose\nhitFx: [1, 1]\nholdAtlas: [1, 1]\nholdAtlasMH: [1, 1]\n";
    for (name, data) in [
        ("info.yml", info.as_slice()),
        ("flick.png", png.get_ref().as_slice()),
        ("flick_mh.png", png.get_ref().as_slice()),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(data)?;
    }
    let bytes = zip.finish()?.into_inner();
    fs::write(path, &bytes)?;
    Ok(bytes)
}

pub(crate) fn finish(model: &mut Model) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while model.skins.busy() {
        model.poll_skins();
        anyhow::ensure!(Instant::now() < deadline, "skin job timeout");
        std::thread::yield_now();
    }
    Ok(())
}

pub(crate) fn choose(model: &mut Model, scope: Scope) -> Result<()> {
    let index = model
        .skins
        .selections
        .iter()
        .position(|row| row.scope == scope)
        .context("selection")?;
    model.skin_action(Command::Scope, Some(index));
    Ok(())
}

#[test]
fn installed_skin_survives_restart_corrupt_copy_and_reinstall_without_changing_the_original() -> Result<()> {
    let dir = tempdir()?;
    let input = dir.path().join("user.zip");
    let data = pack(&input, [20, 230, 70, 255])?;
    let mut model = open(dir.path())?;
    model.skins.install(input.clone());
    assert!(model.skins.writing());
    finish(&mut model)?;
    let id = model.skins.last_install().context("installed")?.to_owned();
    let slot = Slot::note(Part::Flick, true);
    choose(&mut model, Scope::Variant(slot))?;
    model.skin_action(Command::Apply, None);
    finish(&mut model)?;
    let texture = model.skins.ready().context("composed")?;
    assert!(texture.sprite(slot).is_ok());
    assert_eq!(texture.sprite(Slot::normal(Part::Flick)), Err(Problem::Missing));
    drop(model);
    let restored = open(dir.path())?;
    assert_eq!(restored.skins.ready().context("restored")?.pixels(), texture.pixels());
    drop(restored);
    let local = dir.path().join("play-skins").join(format!("{id}.pack"));
    fs::write(&local, b"corrupt")?;
    let mut fallback = open(dir.path())?;
    assert!(fallback.skins.has_missing());
    assert_eq!(
        fallback.skins.ready().context("fallback")?.sprite(slot),
        Err(Problem::Uninstalled)
    );
    fallback.skins.install(input.clone());
    finish(&mut fallback)?;
    assert!(!fallback.skins.has_missing());
    assert_eq!(fs::read(&local)?, data);
    assert_eq!(fallback.skins.ready().context("repaired")?.pixels(), texture.pixels());
    fallback.skin_action(Command::Remove, None);
    finish(&mut fallback)?;
    assert!(!local.exists());
    assert_eq!(fs::read(input)?, data);
    let again = open(dir.path())?;
    assert_eq!(
        again.skins.ready().context("removed")?.sprite(slot),
        Err(Problem::Uninstalled)
    );
    Ok(())
}

#[test]
fn stale_edit_and_damaged_index_preserve_prior_settings_and_never_open_external_paths() -> Result<()> {
    let dir = tempdir()?;
    let mut first = open(dir.path())?;
    let mut stale = open(dir.path())?;
    first.skins.name = "First".into();
    first.skin_action(Command::Copy, None);
    finish(&mut first)?;
    stale.skins.name = "Other".into();
    stale.skin_action(Command::Copy, None);
    finish(&mut stale)?;
    assert_eq!(stale.skins.error, Some(Failure::Storage(Issue::Conflict)));
    assert_eq!(stale.skin_current(), "Global · Initial preset");
    assert_eq!(stale.skins.name, "Other");
    assert_eq!(open(dir.path())?.skin_current(), "Global · First");
    let file = dir.path().join("play-skins/index.json");
    let malicious = br#"{"version":1,"ids":["../chart"],"book":{}}"#;
    fs::write(&file, malicious)?;
    let mut protected = open(dir.path())?;
    assert!(protected.skins.disabled());
    protected.skin_action(Command::Copy, None);
    assert_eq!(fs::read(file)?, malicious);
    assert!(protected.skins.ready().is_none());
    Ok(())
}

#[test]
fn custom_multi_flick_has_three_conflict_choices_and_reaching_a_new_layout_does_not_apply_stale_pixels() -> Result<()> {
    let dir = tempdir()?;
    let mut model = open(dir.path())?;
    let src = dir.path().join("color.zip");
    pack(&src, [203, 120, 4, 255])?;
    model.skins.install(src.clone());
    finish(&mut model)?;
    let slot = Slot::note(Part::Flick, true);
    choose(&mut model, Scope::Variant(slot))?;
    model.skin_action(Command::Apply, None);
    finish(&mut model)?;
    let old = model.skins.ready().context("original")?;
    pack(&src, [5, 210, 220, 255])?;
    model.skins.install(src);
    finish(&mut model)?;
    let id = model.skins.last_install().context("second")?.to_owned();
    for decision in [Decision::Ask, Decision::Keep, Decision::Replace] {
        choose(&mut model, Scope::Part(Part::Flick))?;
        let order = &model.skins.row().context("part")?.available;
        let i = order.iter().position(|key| *key == id).context("available")?;
        model.skin_action(Command::Source, Some(i));
        model.skin_action(Command::Apply, None);
        let pending = model.skins.pending.as_ref().context("conflict")?;
        assert_eq!(pending.conflict.affected, 46);
        assert_eq!(pending.conflict.settings, [Scope::Variant(slot)]);
        model.skin_action(Command::Resolve(decision), None);
        finish(&mut model)?;
        let now = model.skins.ready().context("still ready")?;
        let pixel = |skin: &urg_client::skins::Skin| -> Result<[u8; 4]> {
            let sprite = skin.sprite(slot).map_err(|_| anyhow::anyhow!("multi"))?;
            Ok(skin
                .pixels()
                .context("texture")?
                .get_pixel(sprite.region.x, sprite.region.y)
                .0)
        };
        assert_eq!(pixel(&old)? == pixel(&now)?, decision != Decision::Replace);
    }
    model.skins.target = Some(Assignment::Playfield);
    model.skins.name = "Falling".into();
    model.skin_action(Command::Copy, None);
    finish(&mut model)?;
    choose(&mut model, Scope::Part(Part::Flick))?;
    model.skin_action(Command::Follow, None);
    // Even if the worker has already finished, the event loop has not yet published its result.
    model.apply(Action::Switch(crate::Field::Ring), false, None)?;
    model.wait_for_layout();
    assert_eq!(
        model.song.as_ref().context("song")?.player.view().field(),
        PlayfieldKind::Ring
    );
    finish(&mut model)?;
    assert_eq!(model.skin_current(), "Global · Initial preset");
    assert!(model.skins.ready().context("ring preset")?.sprite(slot).is_ok());
    Ok(())
}

#[test]
fn audio_priority_edits_preserve_distinct_roles_and_survive_a_restart() -> Result<()> {
    let dir = tempdir()?;
    let mut model = open(dir.path())?;
    let src = dir.path().join("sounds.zip");
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let info = b"name: Kit\nhitFx: [1, 1]\nholdAtlas: [1, 1]\nholdAtlasMH: [1, 1]\n";
    let tap = crate::wav::pcm16(8192, 1, std::iter::repeat_n(16384, 1024));
    for (name, bytes) in [
        ("info.yml", info.as_slice()),
        ("click.ogg", &tap),
        ("drag.ogg", b"damaged"),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(bytes)?;
    }
    fs::write(&src, zip.finish()?.into_inner())?;
    model.skins.install(src);
    finish(&mut model)?;
    choose(&mut model, Scope::Whole)?;
    model.skin_action(Command::Apply, None);
    finish(&mut model)?;
    model.skin_action(Command::Show(Tab::Sources), None);
    let totals = &model.skins.sounds;
    assert!(totals[&Sound::Tap].player > 0);
    assert!(totals[&Sound::Drag].builtin > 0);
    assert_eq!(totals[&Sound::Flick].builtin, 49);
    let ready = model.skins.ready().context("ready")?;
    assert!(matches!(ready.sounds.sample(Sound::Flick), Some(Err(Problem::Missing))));
    assert!(matches!(ready.sounds.sample(Sound::Drag), Some(Err(Problem::Invalid))));
    let all = Command::Priority(None);
    let sounds = Command::Priority(Some(Component::HitSounds));
    for (command, value) in [(all, 1), (sounds, 1)] {
        model.skin_action(command, Some(value));
        finish(&mut model)?;
    }
    assert_eq!(model.skin_value(all).as_deref(), Some("Player first"));
    assert_eq!(model.skin_value(sounds).as_deref(), Some("Chart first"));
    drop(model);
    let mut restored = open(dir.path())?;
    assert_eq!(restored.skin_menu(all).context("default")?.1, 1);
    assert_eq!(restored.skin_menu(sounds).context("override")?.1, 1);
    assert_eq!(restored.skins.ready().context("reloaded")?.sounds.prefer, Prefer::Chart);
    restored.skin_action(sounds, Some(0));
    finish(&mut restored)?;
    assert_eq!(restored.skins.ready().context("updated")?.sounds.prefer, Prefer::Player);
    assert_eq!(restored.skin_value(sounds).as_deref(), Some("Follow default"));
    Ok(())
}

#[test]
fn folder_installation_retains_only_needed_files_and_survives_the_source_moving() -> Result<()> {
    let dir = tempdir()?;
    let data = pack(&dir.path().join("source.zip"), [40, 30, 10, 255])?;
    let folder = dir.path().join("Rose");
    fs::create_dir(&folder)?;
    let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
    for name in ["info.yml", "flick.png", "flick_mh.png"] {
        std::io::copy(&mut zip.by_name(name)?, &mut fs::File::create(folder.join(name))?)?;
    }
    fs::write(folder.join("LICENSE"), "CC0")?;
    fs::write(folder.join("draft.txt"), "private")?;
    fs::write(folder.join("unused.png"), "unused")?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(folder.join("flick.png"), folder.join("click.png"))?;
    let profile = dir.path().join("data");
    let mut model = open(&profile)?;
    model.skins.install_folder(folder.clone());
    finish(&mut model)?;
    let id = model.skins.last_install().context("installed")?.to_owned();
    let file = profile.join("play-skins").join(format!("{id}.pack"));
    let copy = zip::ZipArchive::new(fs::File::open(file)?)?;
    let mut entries = copy.file_names().collect::<Vec<_>>();
    entries.sort();
    assert_eq!(entries, ["LICENSE", "flick.png", "flick_mh.png", "info.yml"]);
    model.skin_action(Command::Apply, None);
    finish(&mut model)?;
    let skin = model.skins.ready().context("active")?;
    fs::rename(&folder, dir.path().join("moved"))?;
    let reopened = open(&profile)?;
    assert_eq!(reopened.skins.ready().context("offline")?.pixels(), skin.pixels());
    Ok(())
}

pub(crate) fn grade_skin(color: [u8; 4]) -> Result<std::sync::Arc<urg_client::skins::Skin>> {
    use std::collections::BTreeMap;
    use urg_resources::mix::Mix;
    use urg_resources::pack::Pack;

    let mut png = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(40, 10, image::Rgba(color)).write_to(&mut png, image::ImageFormat::Png)?;
    let images = ["perfect", "cPerfect", "break_2600"]
        .map(|name| (format!("JudgeTextSkins/judge_text_{name}.png"), png.get_ref().clone()));
    let pack = Pack::from_files(images.into())?;
    let packs = BTreeMap::from([("rose".to_owned(), pack)]);
    Ok(std::sync::Arc::new(urg_client::skins::Skin::build(
        &Mix::whole("rose"),
        &packs,
    )?))
}

#[test]
fn compact_and_regular_combo_replace_the_text_without_hiding_the_earned_grade() -> Result<()> {
    use crate::scene::Layer;
    use urg_library::local::GradePosition;
    let options = Options::try_parse_from(["urg-player", "--demo", "adx", "--at", "68.25", "--language", "en"])?;
    let mut model = Model::new(&options)?;
    model.settings.ring_grade = GradePosition::Combo;
    let mut ui = crate::ui::Ui::default();
    for (size, floor) in [([320.0, 589.0], false), ([1280.0, 720.0], true)] {
        model.skins.store.ready = Some(grade_skin([224, 110, 32, 255])?);
        ui.render(&mut model, size)?;
        let grade = ui.scene.stage.combo_grade.as_ref().context("shown grade")?;
        let text = grade.text.clone();
        assert!(grade.art.is_some());
        assert_eq!(ui.scene.floor_grade.len(), usize::from(floor));
        assert_eq!(
            ui.scene.layers.iter().any(|layer| matches!(layer, Layer::Grade(..))),
            !floor
        );
        assert!(ui.scene.floor.iter().all(|(label, ..)| label.text != text));
        assert!(ui.scene.words.iter().all(|label| label.value != text));
        model.skins.store.ready = None;
        ui.render(&mut model, size)?;
        assert!(ui.scene.floor_grade.is_empty());
        assert!(!ui.scene.layers.iter().any(|layer| matches!(layer, Layer::Grade(..))));
        assert!(
            ui.scene.floor.iter().any(|(label, ..)| label.text == text)
                || ui.scene.words.iter().any(|label| label.value == text)
        );
    }
    Ok(())
}

#[test]
fn choosing_grade_text_or_points_recounts_breaks_without_reopening_the_song() -> Result<()> {
    use urg_library::local::{BreakLabel, GradePosition};
    let options = Options::try_parse_from(["urg-player", "--demo", "adx", "--language", "en"])?;
    let mut model = Model::new(&options)?;
    model.settings.ring_grade = GradePosition::Combo;
    model.settings.break_label = BreakLabel::Score;
    model.update_skin_rows();
    let count = |model: &Model, part| {
        model
            .skins
            .selections
            .iter()
            .find(|row| row.scope == Scope::Part(part))
            .map_or(0, |row| row.count)
    };
    let points = count(&model, Part::Break2600);
    let labels = count(&model, Part::JudgementText);
    assert!(points > 0 && labels > 0);
    model.settings.break_label = BreakLabel::Grade;
    model.update_skin_rows();
    assert_eq!(count(&model, Part::Break2600), 0);
    assert_eq!(count(&model, Part::JudgementText), labels + points);
    let targets = count(&model, Part::HitEffect);
    model.settings.ring_grade = GradePosition::Hidden;
    model.update_skin_rows();
    assert_eq!(count(&model, Part::JudgementText), 0);
    assert_eq!(count(&model, Part::HitEffect), targets);
    Ok(())
}
