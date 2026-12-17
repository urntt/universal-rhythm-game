use super::*;

const SAMPLE: &str = "\
name: Sample pack
author: \"Someone\"
description: A pack for tests
hitFx: [5, 6]
holdAtlas: [50, 50]
holdAtlasMH: [50, 110]
";

fn sample() -> Info {
    Info::parse(SAMPLE.as_bytes()).unwrap()
}

#[test]
fn parse_fills_documented_defaults() {
    let info = sample();
    assert_eq!(info.name, "Sample pack");
    assert_eq!(info.author, "Someone");
    assert_eq!(info.hit_fx, [5, 6]);
    assert_eq!(info.hold_atlas_mh, [50, 110]);
    assert_eq!(info.hit_fx_duration, DEFAULT_HIT_FX_DURATION);
    assert_eq!(info.hit_fx_scale, 1.0);
    assert!(!info.hit_fx_rotate);
    assert!(info.hit_fx_tinted);
    assert!(!info.hide_particles && !info.hold_keep_head && !info.hold_repeat && !info.hold_compact);
    assert_eq!(info.color_perfect, None);
    assert_eq!(info.perfect_color(), Tint::from_argb(0xe1ff_ec9f));
    assert_eq!(info.good_color(), Tint::from_argb(0xebb4_e1ff));
}

#[test]
fn parse_reads_every_optional_key() {
    let text = format!(
        "{SAMPLE}hitFxDuration: 0.3\nhitFxScale: 1.5\nhitFxRotate: true\nhitFxTinted: false\nhideParticles: true\n\
         holdKeepHead: true\nholdRepeat: true\nholdCompact: true\ncolorPerfect: 0xffffffff\ncolorGood: '#80112233'\n\
         somethingNew: 3\n"
    );
    let info = Info::parse(text.as_bytes()).unwrap();
    assert_eq!(info.hit_fx_duration, 0.3);
    assert_eq!(info.hit_fx_scale, 1.5);
    assert!(info.hit_fx_rotate && !info.hit_fx_tinted && info.hide_particles);
    assert!(info.hold_keep_head && info.hold_repeat && info.hold_compact);
    assert_eq!(info.perfect_color(), Tint::from_argb(0xffff_ffff));
    assert_eq!(
        info.good_color(),
        Tint {
            color: Rgb::new(0x11, 0x22, 0x33),
            alpha: 0x80
        }
    );
}

#[test]
fn parse_leaves_missing_text_empty() {
    let info = Info::parse(b"hitFx: [1, 1]\nholdAtlas: [0, 0]\nholdAtlasMH: [0, 0]\n").unwrap();
    assert_eq!(
        (info.name.as_str(), info.author.as_str(), info.description.as_str()),
        ("", "", "")
    );
}

#[test]
fn parse_rejects_packs_that_cannot_be_drawn() {
    assert!(matches!(Info::parse(b"name: x\n"), Err(PackError::Info(_))));
    assert!(matches!(Info::parse(b": : :"), Err(PackError::Info(_))));
    let bad = |extra: &str| Info::parse(format!("{SAMPLE}{extra}\n").as_bytes()).unwrap_err();
    assert!(matches!(
        bad("hitFxDuration: 0"),
        PackError::Setting {
            key: "hitFxDuration",
            ..
        }
    ));
    assert!(matches!(
        bad("hitFxScale: -1"),
        PackError::Setting { key: "hitFxScale", .. }
    ));
    let empty_grid = Info::parse(b"hitFx: [0, 3]\nholdAtlas: [1, 1]\nholdAtlasMH: [1, 1]\n").unwrap_err();
    assert!(matches!(empty_grid, PackError::Setting { key: "hitFx", .. }));
    assert!(matches!(bad("colorPerfect: purple"), PackError::Info(_)));
}

#[test]
fn tint_reads_and_writes_phira_notation() {
    assert_eq!(Tint::from_text("0xe1ffec9f"), Some(Tint::from_argb(0xe1ff_ec9f)));
    assert_eq!(Tint::from_text("#FFEC9F"), Some(Tint::from_argb(0xffff_ec9f)));
    assert_eq!(Tint::from_text("0x123"), None);
    assert_eq!(Tint::from_text("0x+1234567"), None);
    assert_eq!(Tint::from_text("ffec9f"), None);
    let tint = Tint::from_argb(0x0a0b_0c0d);
    assert_eq!(tint.to_string(), "0x0a0b0c0d");
    let json = serde_json::to_string(&tint).unwrap();
    assert_eq!(json, "\"0x0a0b0c0d\"");
    assert_eq!(serde_json::from_str::<Tint>(&json).unwrap(), tint);
    assert_eq!(serde_json::from_str::<Tint>("168496141").unwrap(), tint);
    assert!(serde_json::from_str::<Tint>("4294967296").is_err());
}

#[test]
fn info_round_trips_through_json() {
    let mut info = sample();
    info.color_good = Some(Tint::from_argb(0x1234_5678));
    let json = serde_json::to_value(&info).unwrap();
    assert_eq!(json["holdAtlasMH"], serde_json::json!([50, 110]));
    assert!(json.get("colorPerfect").is_none());
    assert_eq!(serde_json::from_value::<Info>(json).unwrap(), info);
}

#[test]
fn hold_parts_put_tail_on_top_and_head_at_the_bottom() {
    let info = sample();
    let normal = info.hold_parts(400, false).unwrap();
    assert_eq!(normal.tail, Rows { start: 0, end: 50 });
    assert_eq!(normal.body, Rows { start: 50, end: 350 });
    assert_eq!(normal.head, Rows { start: 350, end: 400 });
    let simultaneous = info.hold_parts(400, true).unwrap();
    assert_eq!(simultaneous.head, Rows { start: 290, end: 400 });
    assert_eq!(info.hold_parts(160, true).unwrap().body, Rows { start: 50, end: 50 });
    assert_eq!(
        info.hold_parts(159, true),
        Err(PackError::HoldTooShort {
            height: 159,
            tail: 50,
            head: 110
        })
    );
    let mut huge = info;
    huge.hold_atlas = [u32::MAX, 1];
    assert!(huge.hold_parts(u32::MAX, false).is_err());
}

#[test]
fn hit_fx_frames_run_along_rows_through_the_duration() {
    let info = sample();
    let first = info.hit_fx_frame(0.0, 500, 600).unwrap();
    assert_eq!(
        first,
        Frame {
            index: 0,
            x: 0,
            y: 0,
            width: 100,
            height: 100
        }
    );
    // 30 frames in 0.5 seconds: frame 7 is in the second row, third column.
    let seventh = info.hit_fx_frame(7.5 / 60.0, 500, 600).unwrap();
    assert_eq!((seventh.index, seventh.x, seventh.y), (7, 200, 100));
    let last = info.hit_fx_frame(0.499_999, 500, 600).unwrap();
    assert_eq!((last.index, last.x, last.y), (29, 400, 500));
    assert_eq!(info.hit_fx_frame(0.5, 500, 600), None);
    assert_eq!(info.hit_fx_frame(-0.01, 500, 600), None);
    assert_eq!(info.hit_fx_frame(f64::NAN, 500, 600), None);
    // Leftover pixels are dropped.
    assert_eq!(info.hit_fx_frame(0.0, 503, 604).unwrap().width, 100);
}

#[test]
fn missing_lists_absent_images_only() {
    let mut files: Vec<&str> = NOTE_IMAGES.to_vec();
    files.push(HIT_FX_IMAGE);
    assert!(missing(files.iter().copied()).is_empty());
    assert_eq!(missing(["click.png", "click.ogg", ENDING_MUSIC]).len(), 8);
    assert_eq!(
        missing(NOTE_IMAGES.iter().copied().filter(|name| !name.contains("_mh"))),
        [
            "click_mh.png",
            "drag_mh.png",
            "flick_mh.png",
            "hold_mh.png",
            HIT_FX_IMAGE
        ]
    );
}

#[test]
fn provides_maps_files_to_skin_components() {
    let mut info = sample();
    assert!(provides(&info, [ENDING_MUSIC, INFO_FILE]).provides.is_empty());
    let pack = provides(&info, ["drag.png", HIT_FX_IMAGE, "flick.ogg"]);
    assert_eq!(
        pack.provides.into_iter().collect::<Vec<_>>(),
        [Component::Notes, Component::Effects, Component::HitSounds]
    );
    info.color_perfect = Some(Tint::from_argb(0xffff_ffff));
    assert!(provides(&info, []).provides.contains(&Component::JudgementAreas));
}

#[test]
fn parts_follow_the_files_for_converting() {
    use crate::conversion::Part;
    let parts = parts(["click.png", "hold_mh.png", "hit_fx.png", "flick.ogg", "ending.ogg"]);
    assert_eq!(
        parts.into_iter().collect::<Vec<_>>(),
        [Part::Tap, Part::Simultaneous, Part::HitEffect, Part::FlickSound]
    );
}
