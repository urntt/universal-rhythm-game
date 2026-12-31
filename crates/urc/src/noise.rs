//! Noise areas: parts of the screen that stop a finger from judging notes while they are active (D830).
//!
//! Phigros 4.0 official charts list them as `blockAreaList`. URC keeps them in the chart's [`NAMESPACE`] extension
//! so that a writer that can express them, such as an official chart or the file Phira Pro reads next to an RPE
//! chart in a package, writes them, and any other writer leaves them out. Times are audio times, the seconds into
//! the song's audio, so a writer that moves the chart's beat 0 keeps them in place.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use urg_core::Diagnostic;

use crate::{Chart, Extensions};

/// The chart extension that holds the noise areas.
pub const NAMESPACE: &str = "noise";
/// The version of the [`NAMESPACE`] extension's data.
pub const VERSION: u32 = 1;
/// The key of the list in an official chart and in the file Phira Pro reads next to an RPE chart.
pub const LIST_KEY: &str = "blockAreaList";

/// A rectangle of the canvas that blocks fingers while it is active.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NoiseArea {
    /// The horizontal center, in canvas units from the canvas center, right positive.
    pub x: f64,
    /// The vertical center, in canvas units from the canvas center, up positive.
    pub y: f64,
    /// The width in canvas units.
    pub width: f64,
    /// The height in canvas units.
    pub height: f64,
    /// When the area starts to fade in, as an audio time in seconds.
    pub appear: f64,
    /// When the area starts to block, as an audio time in seconds.
    pub enable: f64,
    /// When the area stops blocking, as an audio time in seconds.
    pub disable: f64,
    /// When the area is gone, as an audio time in seconds.
    pub disappear: f64,
}

/// Returns the noise areas of `chart`, or nothing when it has none or their data cannot be read.
pub fn areas(chart: &Chart) -> Vec<NoiseArea> {
    chart
        .extensions
        .object(NAMESPACE)
        .and_then(|data| data.get("areas"))
        .and_then(|areas| serde_json::from_value(areas.clone()).ok())
        .unwrap_or_default()
}

/// Replaces the noise areas in a chart's `extensions`, removing the extension when `areas` is empty.
pub fn set_areas(extensions: &mut Extensions, areas: &[NoiseArea]) {
    if areas.is_empty() {
        extensions.0.remove(NAMESPACE);
        return;
    }
    let mut data = Map::new();
    data.insert("areas".into(), json!(areas));
    extensions.insert_object(NAMESPACE, VERSION, data);
}

/// The warning a writer that has no place for noise areas adds when `chart` has some: code
/// `{prefix}.export.noise_areas`, naming the format as `format`.
pub fn left_out(chart: &Chart, prefix: &str, format: &str) -> Option<Diagnostic> {
    let count = areas(chart).len();
    (count > 0).then(|| {
        Diagnostic::warning(
            format!("{prefix}.export.noise_areas"),
            format!(
                "{count} noise area(s) were left out, since a {format} chart has no place for them; write an official \
                 chart, or a Phira package with an RPE chart, to keep them"
            ),
        )
    })
}

/// Writes `areas` as an official chart's `blockAreaList`, for a canvas of `width` by `height` units whose beat 0
/// is at `offset` seconds into the audio. Corners are shares of the screen from its bottom-left corner, as Phigros
/// writes them, and times are seconds of the chart's clock, which starts at beat 0.
pub fn official_list(areas: &[NoiseArea], width: f64, height: f64, offset: f64) -> Vec<Value> {
    let corner = |x: f64, y: f64| json!({ "x": x / width + 0.5, "y": y / height + 0.5 });
    areas
        .iter()
        .map(|area| {
            json!({
                "bottomLeftPercentage": corner(area.x - area.width / 2.0, area.y - area.height / 2.0),
                "topRightPercentage": corner(area.x + area.width / 2.0, area.y + area.height / 2.0),
                "appearTime": area.appear - offset,
                "enableTime": area.enable - offset,
                "disableTime": area.disable - offset,
                "disappearTime": area.disappear - offset,
                "isSubtract": false,
                "rotateEvents": [],
                "moveEvents": [],
                "scaleEvents": [],
            })
        })
        .collect()
}

/// What [`read_official_list`] could not keep of an official chart's `blockAreaList`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListLosses {
    /// Entries that are not a rectangle with four finite times, which are left out.
    pub unreadable: usize,
    /// Areas that move, turn, grow or take away from the others, which are kept where they start.
    pub animated: usize,
}

/// Reads an official chart's `blockAreaList`, written as [`official_list`] writes it, for a canvas of `width` by
/// `height` units whose beat 0 is at `offset` seconds into the audio. URC areas stand still, so an area's motion,
/// turning, scaling and `isSubtract` are left out and counted in the losses.
pub fn read_official_list(list: &[Value], width: f64, height: f64, offset: f64) -> (Vec<NoiseArea>, ListLosses) {
    let mut losses = ListLosses::default();
    let mut areas = Vec::with_capacity(list.len());
    for item in list {
        let number = |key: &str| item.get(key).and_then(Value::as_f64).filter(|value| value.is_finite());
        let corner = |key: &str| {
            let corner = item.get(key)?;
            let share = |axis: &str| {
                corner
                    .get(axis)
                    .and_then(Value::as_f64)
                    .filter(|value| value.is_finite())
            };
            Some(((share("x")? - 0.5) * width, (share("y")? - 0.5) * height))
        };
        let times = ["appearTime", "enableTime", "disableTime", "disappearTime"].map(number);
        let (Some((left, bottom)), Some((right, top)), [Some(appear), Some(enable), Some(disable), Some(disappear)]) =
            (corner("bottomLeftPercentage"), corner("topRightPercentage"), times)
        else {
            losses.unreadable += 1;
            continue;
        };
        let moves = ["rotateEvents", "moveEvents", "scaleEvents"].iter().any(|key| {
            item.get(*key)
                .and_then(Value::as_array)
                .is_some_and(|events| !events.is_empty())
        });
        if moves || item.get("isSubtract").and_then(Value::as_bool) == Some(true) {
            losses.animated += 1;
        }
        areas.push(NoiseArea {
            x: f64::midpoint(left, right),
            y: f64::midpoint(bottom, top),
            width: (right - left).abs(),
            height: (top - bottom).abs(),
            appear: appear + offset,
            enable: enable + offset,
            disable: disable + offset,
            disappear: disappear + offset,
        });
    }
    (areas, losses)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> NoiseArea {
        NoiseArea {
            x: -67.5,
            y: -300.0,
            width: 135.0,
            height: 90.0,
            appear: 1.0,
            enable: 2.0,
            disable: 2.5,
            disappear: 2.5,
        }
    }

    #[test]
    fn areas_round_trip_through_the_extension_and_an_empty_list_removes_it() {
        let mut chart: Chart = serde_json::from_value(json!({
            "id": "easy", "name": "Easy", "level": "1", "designer": "",
            "timing": { "offset": "0", "tempo": [{ "beat": "0", "bpm": "120" }] }
        }))
        .unwrap();
        assert!(areas(&chart).is_empty());
        set_areas(&mut chart.extensions, &[area()]);
        assert_eq!(areas(&chart), [area()]);
        set_areas(&mut chart.extensions, &[]);
        assert!(chart.extensions.get(NAMESPACE).is_none());
    }

    #[test]
    fn the_official_list_uses_screen_shares_and_the_chart_clock() {
        let list = official_list(&[area()], 1350.0, 900.0, 0.5);
        let item = &list[0];
        let close = |value: &Value, expected: f64| assert!((value.as_f64().unwrap() - expected).abs() < 1e-12);
        close(&item["bottomLeftPercentage"]["x"], 0.4);
        close(&item["bottomLeftPercentage"]["y"], (-345.0 / 900.0) + 0.5);
        close(&item["topRightPercentage"]["x"], 0.5);
        close(&item["topRightPercentage"]["y"], (-255.0 / 900.0) + 0.5);
        let (read, losses) = read_official_list(&list, 1350.0, 900.0, 0.5);
        assert_eq!(losses, ListLosses::default());
        let [read] = read.as_slice() else {
            panic!("one area: {read:?}")
        };
        for (got, expected) in [
            (read.x, -67.5),
            (read.y, -300.0),
            (read.width, 135.0),
            (read.height, 90.0),
            (read.appear, 1.0),
            (read.enable, 2.0),
            (read.disable, 2.5),
            (read.disappear, 2.5),
        ] {
            assert!((got - expected).abs() < 1e-9, "{read:?}");
        }
        assert_eq!(item["enableTime"], json!(1.5));
        assert_eq!(item["disappearTime"], json!(2.0));
    }

    #[test]
    fn an_official_area_that_moves_is_kept_where_it_starts_and_a_broken_one_is_left_out() {
        let mut moving = official_list(&[area()], 1350.0, 900.0, 0.0).remove(0);
        moving["moveEvents"] = json!([{ "startTime": 0, "endTime": 1 }]);
        let mut subtracting = official_list(&[area()], 1350.0, 900.0, 0.0).remove(0);
        subtracting["isSubtract"] = json!(true);
        let mut broken = official_list(&[area()], 1350.0, 900.0, 0.0).remove(0);
        broken["enableTime"] = json!("soon");
        let (read, losses) = read_official_list(&[moving, subtracting, broken, json!(3)], 1350.0, 900.0, 0.0);
        assert_eq!(read.len(), 2);
        assert_eq!(
            losses,
            ListLosses {
                unreadable: 2,
                animated: 2
            }
        );
    }
}
