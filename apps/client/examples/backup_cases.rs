//! Exchange real ZIP files with the deployed browser worker. Use a fresh directory for each run.

use std::error::Error;
use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use urg_client::backup::{Chain, Export, Original, PlaySkins, Preferences, Selection, VerticalSync};
use urg_client::skins::{Book, Profile};
use urg_library::local::Entry;
use urg_platform::graphics::VSync;
use urg_playback::Bookmark;
use urg_resources::mix::Mix;

#[derive(Deserialize)]
struct Vector {
    preferences: Preferences,
}

fn skin_exchange(dir: &Path, write: bool) -> Result<(), Box<dyn Error>> {
    let mut image = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(16, 8, image::Rgba([10, 20, 30, 255]))
        .write_to(&mut image, image::ImageFormat::Png)?;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("info.yml", zip::write::SimpleFileOptions::default())?;
    zip.write_all(b"name: Ice\nhitFx: [1, 1]\nholdAtlas: [1, 1]\nholdAtlasMH: [1, 1]\n")?;
    zip.start_file("flick.png", zip::write::SimpleFileOptions::default())?;
    zip.write_all(image.get_ref())?;
    let data = zip.finish()?.into_inner();
    let file = urg_library::local::File::describe("ice.zip", &data);
    let mut book = Book::default();
    book.presets.insert(
        "Ice".into(),
        Profile {
            mix: Mix::whole(&file.hash),
            note_size: if write { 115 } else { 135 },
            ..Profile::default()
        },
    );
    book.assignments.global = Some("Ice".into());
    let selected = Selection {
        presets: true,
        packs: true,
        ..Selection::default()
    };
    let skins = PlaySkins {
        presets: Some(book),
        packs: Some(vec![Original {
            hash: file.hash.clone(),
            bytes: file.bytes,
        }]),
    };
    let full = dir.join("skin-native.zip");
    if write {
        let plan = Export::plan_with_skins(1_700_000_000_000, selected, None, &[], &[], &skins)?;
        let mut writer = plan.begin(File::create_new(full)?)?;
        writer.append(&data)?;
        writer.finish()?.sync_all()?;
    } else {
        for input in [
            vec![File::open(dir.join("skin-web.zip"))?],
            vec![File::open(dir.join("skin-delta.zip"))?, File::open(full)?],
        ] {
            let mut chain = Chain::open(input)?;
            assert_eq!(chain.snapshot(selected)?.skins, skins);
            assert_eq!(chain.pack(&file.hash)?, data);
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().ok_or("expected write or check")?;
    let dir = PathBuf::from(args.next().ok_or("expected a test output directory")?);
    let mut records: Vec<Entry> = serde_json::from_str(include_str!("../official.json"))?;
    let mut entry = records.drain(..).next().ok_or("missing sample")?;
    let original = fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/songs/unary/Unary.adx"))?;
    assert!(entry.package.files[0].matches(&original));
    entry.managed = true;
    entry.card.favorite = true;
    entry.set_visual_offset_ms(-18)?;
    let mut levels = urg_library::local::HitLevels::default();
    levels.set(urg_library::local::HitGroup::Break, Some(0))?;
    entry.edit_overrides(|prefs| {
        prefs.touch_line = Some(false);
        prefs.ring_flicks = Some(urg_library::local::RingFlicks::BreakEx);
        prefs.path_flick = Some(urg_library::local::PathFlick::End);
        prefs.ring_grade = Some(urg_library::local::GradePosition::Hidden);
        prefs.hold_label = Some(urg_library::local::HoldLabel::Both);
        prefs.note_filter = Some(urg_library::local::RingFilter::BelowCp);
        prefs.fast_late = Some(urg_library::local::RingFilter::Off);
        prefs.outer_distance = Some(0);
        prefs.appear_rate = Some(0.337);
        prefs.slide_fade_ms = Some(-149);
        prefs.brightness = Some(31.5);
        prefs.music_offset = Some(-16);
        prefs.normalize_music = Some(false);
        prefs.hit_levels = levels;
        prefs.skip_video = Some(true);
    })?;
    entry.marks.insert(
        entry.selected.clone(),
        vec![Bookmark {
            position: 68.25,
            label: "副歌".into(),
        }],
    );
    let Vector { mut preferences } = serde_json::from_str(include_str!("../tests/backup-vector.json"))?;
    preferences.compatibility = None;
    preferences.vsync = Some(VerticalSync(VSync::Off));
    let native = dir.join("native.zip");
    if mode == "write" {
        let plan = Export::plan(
            1_700_000_000_000,
            Selection::STANDARD,
            Some(&preferences),
            &[entry],
            &[],
        )?;
        fs::create_dir(&dir)?;
        skin_exchange(&dir, true)?;
        let mut writer = plan.begin(File::create_new(native)?)?;
        writer.append(&original)?;
        writer.finish()?.sync_all()?;
        return Ok(());
    }
    if mode != "check" {
        return Err("expected write or check".into());
    }
    skin_exchange(&dir, false)?;
    preferences.offset = 22;
    entry.set_visual_offset_ms(33)?;
    let turn = urg_library::local::RingRotation::try_from(-5)?;
    levels.set(urg_library::local::HitGroup::Tap, Some(125))?;
    entry.edit_overrides(|prefs| {
        prefs.scroll = Some(1.5);
        prefs.ring_drags = Some(urg_library::local::RingDrags::Tap);
        prefs.slide_style = Some(urg_library::local::SlideStyle::Original);
        prefs.drag_flick = Some(urg_library::local::DragFlick::Head);
        prefs.line_grade = Some(urg_library::local::GradePosition::Combo);
        prefs.break_label = Some(urg_library::local::BreakLabel::Grade);
        prefs.line_filter = Some(urg_library::local::LineFilter::BelowGood);
        prefs.line_fade = Some(urg_library::local::LineFade::FadeOut);
        prefs.area_feedback = Some(urg_library::local::AreaFeedback::All);
        prefs.touch_radius = Some(urg_library::local::TouchRadius::All);
        prefs.sensor_style = Some(urg_library::local::SensorStyle::Brightness);
        prefs.ring_primary = Some(urg_library::local::RingMeter::FromBase);
        prefs.ring_secondary = Some(urg_library::local::RingMeter::SssBorder);
        prefs.ring_center = Some(urg_library::local::RingMeter::DxLoss);
        prefs.slide_spacing = Some(urg_library::local::SlideSpacing::Continuous);
        prefs.line_indicator = Some(urg_library::local::LineIndicator::Judgment);
        prefs.ring_rotation = Some(turn);
        prefs.ring_mirror = Some(urg_library::local::Mirror::Horizontal);
        prefs.break_flick = Some(false);
        prefs.all_break = Some(false);
        prefs.all_ex = Some(false);
        prefs.all_touch = Some(false);
        prefs.line_mirror = Some(urg_library::local::Mirror::Both);
        prefs.line_aspect = Some(urg_library::local::LineAspect::Ratio4x3);
        prefs.cover_blur = Some(urg_library::local::CoverBlur::Strong);
        prefs.break_filter = Some(urg_library::local::RingFilter::Miss);
        prefs.inner_distance = Some(37);
        prefs.appear_rate = Some(0.001);
        prefs.slide_fade_ms = Some(5000);
        prefs.brightness = Some(0.0);
        prefs.music_offset = Some(25);
        prefs.normalize_music = Some(true);
        prefs.hit_levels = levels;
        prefs.skip_video = Some(false);
        prefs.ring_feedback.hit_duration = Some(100);
        prefs.line_feedback.particles = Some(false);
        prefs.perfect_label = Some(urg_library::local::PerfectLabel::Critical);
    })?;
    entry.visual_offsets_ms.insert("advanced".into(), -5);
    preferences.compatibility = Some(true);
    preferences.vsync = None;
    entry
        .marks
        .get_mut(&entry.selected)
        .ok_or("missing marks")?
        .push(Bookmark {
            position: 72.0,
            label: "Bridge".into(),
        });
    let expected = [entry];
    for inputs in [
        vec![File::open(dir.join("web.zip"))?],
        vec![File::open(dir.join("delta.zip"))?, File::open(&native)?],
    ] {
        let depth = inputs.len();
        let mut chain = Chain::open(inputs)?;
        assert_eq!(chain.manifests().len(), depth);
        let snapshot = chain.snapshot(Selection::STANDARD)?;
        assert_eq!(snapshot.preferences.as_ref(), Some(&preferences));
        assert_eq!(snapshot.entries.as_deref(), Some(expected.as_slice()));
        assert_eq!(snapshot.originals.len(), 1);
        assert_eq!(chain.original(&snapshot.originals[0].hash)?, original);
    }
    println!("Verified browser full backup and browser increment on native ZIP");
    Ok(())
}
