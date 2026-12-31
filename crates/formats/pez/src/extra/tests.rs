use super::*;

const SAMPLE: &str = r#"{
    "bpm": [{"time": [0, 0, 1], "bpm": 120}, {"time": [8, 0, 1], "bpm": 60}],
    "effects": [
        {"start": [2, 0, 1], "end": [4, 0, 1], "shader": "grayscale", "global": true, "vars": {"factor": 0.5}},
        {"start": [0, 0, 1], "end": [12, 0, 1], "shader": "vignette",
         "vars": {"color": [255, 255, 255, 64], "extend": [
            {"startTime": [2, 0, 1], "endTime": [4, 0, 1], "easingType": 1, "start": 0.0, "end": 0.4},
            {"startTime": [6, 0, 1], "endTime": [10, 0, 1], "easingType": 1, "start": 0.2, "end": 0.0}
         ]}},
        {"start": [1, 1, 2], "end": [9, 0, 1], "shader": "/shaders/wave.glsl", "vars": {"center": [0.5, 0.25]}}
    ],
    "videos": [{"path": "intro.mp4", "time": [4, 0, 1]}]
}"#;

fn float(value: Option<Uniform>) -> f32 {
    match value {
        Some(Uniform::Float(value)) => value,
        other => panic!("expected a number, got {other:?}"),
    }
}

#[test]
fn beats_are_seconds_along_the_files_own_tempo() {
    let extra = parse(SAMPLE.as_bytes()).unwrap();
    let [gray, vignette, custom] = &extra.effects[..] else {
        panic!("three effects")
    };
    assert_eq!((gray.start, gray.end), (1.0, 2.0));
    assert!(gray.global && !vignette.global);
    // Beat 8 is at 4 s, then each beat takes a second.
    assert_eq!((vignette.start, vignette.end), (0.0, 8.0));
    assert_eq!((custom.start, custom.end), (0.75, 5.0));
    assert_eq!(custom.shader, Shader::Custom("shaders/wave.glsl".into()));
    assert_eq!(extra.shader_files(), ["shaders/wave.glsl"]);
    assert_eq!(
        extra.videos,
        [Video {
            path: "intro.mp4".into(),
            start: 2.0,
            scale: VideoScale::CropCenter,
            alpha: None,
            dim: None,
            attach: None,
        }]
    );
    assert_eq!((extra.videos[0].alpha_at(3.0), extra.videos[0].dim_at(3.0)), (1.0, 0.0));
}

#[test]
fn uniforms_take_defaults_hold_between_events_and_follow_their_easing() {
    let extra = parse(SAMPLE.as_bytes()).unwrap();
    let vignette = &extra.effects[1];
    let extend = &vignette.vars["extend"];
    // Before the first event, its start; during it, the curve; between events and after the last, the last end.
    assert_eq!(float(extend.at(0.5)), 0.0);
    assert!((float(extend.at(1.5)) - 0.2).abs() < 1e-6);
    assert!((float(extend.at(2.5)) - 0.4).abs() < 1e-6);
    assert!((float(extend.at(3.0)) - 0.2).abs() < 1e-6);
    assert!((float(extend.at(4.5)) - 0.1).abs() < 1e-6);
    assert_eq!(float(extend.at(100.0)), 0.0);
    let active = extra.active(1.5);
    let names: Vec<_> = active.iter().map(|active| active.effect.shader.clone()).collect();
    assert_eq!(
        names,
        [
            Shader::Preset(Preset::Grayscale),
            Shader::Preset(Preset::Vignette),
            Shader::Custom("shaders/wave.glsl".into())
        ]
    );
    let uniforms = &active[1].uniforms;
    assert!(
        uniforms.contains(&("radius", Uniform::Float(15.0))),
        "the default fills the gap"
    );
    assert!(uniforms.contains(&("color", Uniform::Color([1.0, 1.0, 1.0, 64.0 / 255.0]))));
    assert_eq!(active[2].uniforms, [("center", Uniform::Vec2([0.5, 0.25]))]);
    // An effect is not drawn at its end.
    assert_eq!(extra.active(2.0).len(), 2);
    assert!(extra.active(8.0).is_empty());
}

#[test]
fn a_clamped_easing_uses_only_its_part_of_the_curve() {
    let easing = Easing {
        curve: EasingCurve::QuadIn,
        left: 0.5,
        right: 1.0,
    };
    assert_eq!(easing.apply(0.0), 0.0);
    assert_eq!(easing.apply(1.0), 1.0);
    // The second half of t²: (0.75² - 0.25) / 0.75.
    assert!((easing.apply(0.5) - (0.5625 - 0.25) / 0.75).abs() < 1e-12);
}

#[test]
fn every_preset_is_named_as_phira_names_it() {
    for preset in Preset::ALL {
        assert_eq!(Preset::from_name(preset.name()), Some(preset));
        assert!(!preset.defaults().is_empty());
    }
    assert_eq!(Preset::from_name("Grayscale"), None);
}

#[test]
fn unreadable_files_are_refused_with_a_reason() {
    for (json, reason) in [
        ("[", "not JSON"),
        ("{}", "`bpm` is missing"),
        (r#"{"bpm": 0}"#, "positive"),
        (
            r#"{"bpm": 120, "effects": [{"start": [0, 0, 1], "end": [1, 0, 1], "shader": "blur"}]}"#,
            "blur",
        ),
        (
            r#"{"bpm": 120, "effects": [{"start": [0, 0], "end": [1, 0, 1], "shader": "pixel"}]}"#,
            "beat",
        ),
        (
            r#"{"bpm": 120, "effects": [{"start": [0, 0, 1], "end": [1, 0, 1], "shader": "pixel",
               "vars": {"size": "big"}}]}"#,
            "size",
        ),
    ] {
        let error = parse(json.as_bytes()).unwrap_err().to_string();
        assert!(error.contains(reason), "{json}: {error}");
    }
    let one = parse(br#"{"bpm": 150}"#).unwrap();
    assert!(one.effects.is_empty() && one.videos.is_empty());
}

#[test]
fn videos_read_their_scale_fades_and_line_and_hold_a_default_until_their_first_event() {
    let extra = parse(
        br#"{"bpm": 120, "videos": [
            {"path": "a.mp4", "scale": "inside", "alpha": [{"startTime": [2, 0, 1], "endTime": [4, 0, 1],
             "start": 0.0, "end": 1.0, "easingType": 1}], "dim": 0.25,
             "attach": {"line": 3, "rotationFactor": -1, "scaleXMode": 2}},
            {"path": "b.mp4", "alpha": [{"startTime": [0, 0, 1], "endTime": [2, 0, 1], "start": 0.5, "end": 1.0}]},
            {"path": "c.mp4", "scale": "stretch"}
        ]}"#,
    )
    .unwrap();
    assert_eq!(extra.videos.len(), 2, "an unknown scale leaves its video out");
    let [a, b] = &extra.videos[..] else {
        panic!("two videos")
    };
    assert_eq!(a.scale, VideoScale::Inside);
    // The default 1 holds until beat 2, at 1 s, then the event fades it in from 0.
    assert_eq!(a.alpha_at(0.5), 1.0);
    assert_eq!(a.alpha_at(1.0), 0.0);
    assert!((a.alpha_at(1.5) - 0.5).abs() < 1e-6);
    assert_eq!(a.dim_at(10.0), 0.25);
    let attach = a.attach.unwrap();
    assert_eq!(
        (attach.line, attach.rotation_factor, attach.position_x_factor),
        (3, -1.0, 1.0)
    );
    assert_eq!((attach.scale_x_mode, attach.scale_y_mode), (2, 0));
    // An event from beat 0 has no default before it.
    assert_eq!(b.alpha_at(-1.0), 0.5);
    assert_eq!(b.attach, None);
}
