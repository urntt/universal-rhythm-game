use super::*;
use crate::{Player, Scene};

/// An RPE chart at 120 BPM on its 1350 by 900 canvas, with line 0 moved, turned and scaled by `events`.
fn player(events: &str) -> Player {
    let json = format!(
        r#"{{"META": {{"RPEVersion": 150, "offset": 0}}, "BPMList": [{{"bpm": 120, "startTime": [0, 0, 1]}}],
        "judgeLineList": [{{"notes": [], {events}}}, {{"notes": [{{"type": 1, "startTime": [4, 0, 1],
        "endTime": [4, 0, 1], "positionX": 0, "above": 1, "isFake": 0, "speed": 1, "size": 1, "yOffset": 0,
        "visibleTime": 999, "alpha": 255}}]}}]}}"#
    );
    Player::read(json.as_bytes(), None, None).unwrap()
}

fn scene(player: &Player) -> &LineScene {
    match player.view().scene() {
        Scene::Lines(scene) => scene,
        Scene::Ring { .. } => panic!("a falling chart"),
    }
}

fn videos(json: &str) -> Videos {
    let parsed = extra::parse(json.as_bytes()).unwrap();
    Videos {
        list: parsed.videos,
        offset: 0.0,
    }
}

fn close(a: [f64; 2], b: [f64; 2]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
}

const STILL: &str = r#""eventLayers": [{"alphaEvents": [{"start": 255, "end": 255, "startTime": [0, 0, 1],
    "endTime": [0, 0, 1]}]}]"#;

#[test]
fn a_video_fills_the_charts_area_from_its_start_to_its_end_as_its_scale_says() {
    let player = player(STILL);
    let videos = videos(
        r#"{"bpm": 120, "videos": [
            {"path": "a.mp4", "time": [2, 0, 1], "dim": 0.25, "alpha": 0.5},
            {"path": "b.mp4", "scale": "inside"},
            {"path": "c.mp4", "scale": "fit"}]}"#,
    );
    // The chart's 3:2 canvas on a 1200 by 600 stage is 900 by 600, in the middle.
    let size = [1200.0, 600.0];
    let square = Some(Clip {
        duration: Some(4.0),
        size: [100.0, 100.0],
    });
    let placed = videos.place(scene(&player), 2.0, size, &[square, square, square]);
    assert_eq!(placed.len(), 3);
    let [crop, inside, fit] = &placed[..] else { panic!() };
    assert_eq!((crop.index, crop.elapsed), (0, 1.0), "beat 2 is at 1 s");
    assert!(close(crop.center, [600.0, 300.0]) && close(crop.half, [450.0, 300.0]));
    assert!(
        close(crop.uv_scale, [1.0, 2.0 / 3.0]),
        "a square picture is cut at its top and bottom"
    );
    assert_eq!((crop.opacity, crop.color), (0.5, [0.75; 3]));
    assert!(
        close(inside.half, [300.0, 300.0]) && close(inside.uv_scale, [1.0, 1.0]),
        "{inside:?}"
    );
    assert!(close(fit.half, [450.0, 300.0]) && close(fit.uv_scale, [1.0, 1.0]));
    // Before its start, after its end and before the host has opened it, a video is not drawn.
    assert!(videos.place(scene(&player), 0.5, size, &[square]).is_empty());
    assert_eq!(videos.place(scene(&player), 5.5, size, &[square, square]).len(), 0);
    assert_eq!(videos.place(scene(&player), 5.5, size, &[None, None, None]).len(), 0);
    let endless = Some(Clip {
        duration: None,
        size: [100.0, 100.0],
    });
    assert_eq!(videos.place(scene(&player), 100.0, size, &[endless]).len(), 1);
}

#[test]
fn an_attached_video_moves_turns_against_and_scales_with_its_line_and_takes_its_color() {
    let events = r#""eventLayers": [{"moveXEvents": [{"start": 135, "end": 135, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}], "moveYEvents": [{"start": 90, "end": 90, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}], "rotateEvents": [{"start": 90, "end": 90, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}]}], "extended": {"scaleXEvents": [{"start": -0.5, "end": -0.5, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}], "scaleYEvents": [{"start": 0.5, "end": 0.5, "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}], "colorEvents": [{"start": [255, 0, 0], "end": [255, 0, 0], "startTime": [0, 0, 1],
        "endTime": [0, 0, 1]}]}"#;
    let player = player(events);
    let videos = videos(
        r#"{"bpm": 120, "videos": [
            {"path": "a.mp4", "scale": "fit", "attach": {"line": 0, "scaleXMode": 1, "scaleYMode": 2}},
            {"path": "b.mp4", "scale": "fit", "attach": {"line": 0, "rotationFactor": 0, "positionYFactor": 0}},
            {"path": "c.mp4", "attach": {"line": 7}}]}"#,
    );
    let clip = Some(Clip {
        duration: None,
        size: [90.0, 60.0],
    });
    // A 1350 by 900 stage shows the canvas one to one, so the line is 135 right of the middle and 90 up.
    let placed = videos.place(scene(&player), 1.0, [1350.0, 900.0], &[clip, clip, clip]);
    assert_eq!(placed.len(), 2, "a line the chart does not have leaves its video out");
    let [scaled, still] = &placed[..] else { panic!() };
    // Mode 1 halves the width from the left edge, mode 2 cuts the height to half about the middle, and both
    // mirror for a negative scale; then the video turns a quarter counterclockwise about the line.
    assert!(close(scaled.half, [337.5, 225.0]), "{scaled:?}");
    assert!(close(scaled.uv_scale, [-1.0, 0.5]), "{scaled:?}");
    assert_eq!(scaled.angle, -90.0);
    // Its middle lies 337.5 left of the line before the turn, and 337.5 below it after.
    assert!(
        close(scaled.center, [675.0 + 135.0, 450.0 - 90.0 + 337.5]),
        "{:?}",
        scaled.center
    );
    assert_eq!(scaled.color, [1.0, 0.0, 0.0]);
    assert!(
        close(still.center, [675.0 + 135.0, 450.0]) && still.angle == 0.0,
        "{still:?}"
    );
    assert!(close(still.half, [675.0, 450.0]));
}

#[test]
fn an_uncolored_line_supplies_both_tint_and_alpha_only_to_attached_videos() {
    let chart = player(STILL);
    let videos = videos(
        r#"{"bpm": 120, "videos": [
        {"path": "a.mp4", "alpha": 0.5, "dim": 0.25, "attach": {"line": 0}},
        {"path": "b.mp4", "alpha": 0.5, "dim": 0.25}]}"#,
    );
    let clip = Some(Clip {
        duration: None,
        size: [90.0, 60.0],
    });
    let placements = videos.place_with_indicator(scene(&chart), 1.0, [900.0, 600.0], &[clip, clip], [255, 0, 255, 102]);
    assert_eq!(placements.len(), 2);
    assert_eq!(placements[0].color, [0.75, 0.0, 0.75]);
    assert!((placements[0].opacity - 0.2).abs() < 1e-6);
    assert_eq!((placements[1].color, placements[1].opacity), ([0.75; 3], 0.5));
}
