//! Ring resource layouts. The host supplies media decoders, never a directory to resolve against.

use std::sync::OnceLock;

use serde::Deserialize;

use super::{Asset, BTreeMap, Error, Format, Look, Pack, Part, Problem, Slot};
use crate::mix::Variant;

pub(super) const MANIFEST: &str = "skin.json";

// (role, AstroDX property, MajdataPlay folder and filename stem)
const NOTES: &[(Part, &str, &str)] = &[
    (Part::Tap, "tap", "TapSkins/tap"),
    (Part::Hold, "hold", "HoldSkins/hold"),
    (Part::Touch, "touch", "TouchSkins/touch"),
    (Part::Slide, "star", "StarSkins/star"),
    (Part::SlidePath, "arrow", "SlideSkins/slide"),
];

const VARIANTS: &[(Variant, &str)] = &[
    (Variant::Normal, ""),
    (Variant::Simultaneous, "_each"),
    (Variant::Break, "_break"),
    (Variant::Ex, "_ex"),
    (Variant::Mine, "_mine"),
    (Variant::BreakMine, "_break_mine"),
];

// Variants with a format-specific name. Each pair of duplicate paths reuses the same
// bytes but can be replaced separately in a user mix.
const MAJDATA_STATES: &[(Part, Variant, &str)] = &[
    (Part::TouchArrival, Variant::Normal, "TouchSkins/touch_just.png"),
    (Part::TouchSecond, Variant::Normal, "TouchSkins/touch_border_2.png"),
    (Part::TouchThird, Variant::Normal, "TouchSkins/touch_border_3.png"),
    (
        Part::TouchSecond,
        Variant::Simultaneous,
        "TouchSkins/touch_border_2_each.png",
    ),
    (
        Part::TouchThird,
        Variant::Simultaneous,
        "TouchSkins/touch_border_3_each.png",
    ),
    (Part::TouchSecond, Variant::Break, "TouchSkins/touch_break_border_2.png"),
    (Part::TouchThird, Variant::Break, "TouchSkins/touch_break_border_3.png"),
    (Part::TouchSecond, Variant::Mine, "TouchSkins/touch_mine_border_2.png"),
    // The dev branch loads the repeated suffix. Prefer it if both spellings exist.
    (Part::TouchThird, Variant::Mine, "TouchSkins/touch_mine_border_3.png"),
    (
        Part::TouchThird,
        Variant::Mine,
        "TouchSkins/touch_mine_border_3_mine.png",
    ),
    (
        Part::TouchSecond,
        Variant::BreakMine,
        "TouchSkins/touch_break_mine_border_2.png",
    ),
    (
        Part::TouchThird,
        Variant::BreakMine,
        "TouchSkins/touch_break_mine_border_3.png",
    ),
    (Part::TouchPoint, Variant::Normal, "TouchSkins/touch_point.png"),
    (
        Part::TouchPoint,
        Variant::Simultaneous,
        "TouchSkins/touch_point_each.png",
    ),
    (Part::TouchPoint, Variant::Break, "TouchSkins/touch_break_point.png"),
    (Part::TouchPoint, Variant::Mine, "TouchSkins/touch_point_mine.png"),
    (
        Part::TouchPoint,
        Variant::BreakMine,
        "TouchSkins/touch_break_point_mine.png",
    ),
    (Part::Slide, Variant::Double, "StarSkins/star_double.png"),
    (Part::Slide, Variant::DoubleEach, "StarSkins/star_each_double.png"),
    (Part::Slide, Variant::DoubleBreak, "StarSkins/star_break_double.png"),
    (Part::Slide, Variant::DoubleMine, "StarSkins/star_double_mine.png"),
    (
        Part::Slide,
        Variant::DoubleBreakMine,
        "StarSkins/star_break_double_mine.png",
    ),
    (Part::Slide, Variant::DoubleEx, "StarSkins/star_ex_double.png"),
    (Part::Slide, Variant::DoubleBreakEx, "StarSkins/star_ex_double.png"),
    (Part::Hold, Variant::Active, "HoldSkins/hold_on.png"),
    (Part::Hold, Variant::ActiveEach, "HoldSkins/hold_each_on.png"),
    (Part::Hold, Variant::ActiveBreak, "HoldSkins/hold_break_on.png"),
    (Part::Hold, Variant::ActiveMine, "HoldSkins/hold_mine_on.png"),
    (Part::Hold, Variant::ActiveBreakMine, "HoldSkins/hold_break_mine_on.png"),
    (Part::Hold, Variant::Released, "HoldSkins/hold_off.png"),
];

const ASTRO_STATES: &[(Part, Variant, &str)] = &[
    (Part::TouchArrival, Variant::Normal, "touch_hit"),
    (Part::TouchSecond, Variant::Normal, "touch_stack"),
    (Part::TouchThird, Variant::Normal, "touch_stack"),
    (Part::TouchHoldBorder, Variant::Normal, "touch_hold_bg"),
    (Part::TouchHoldBorder, Variant::Break, "touch_hold_break_bg"),
    (Part::TouchHoldBorder, Variant::Mine, "touch_hold_mine_bg"),
    (Part::Hold, Variant::Active, "hold_active"),
    (Part::Hold, Variant::ActiveEach, "hold_each_active"),
    (Part::Hold, Variant::ActiveBreak, "hold_break_active"),
    (Part::Hold, Variant::ActiveMine, "hold_mine_active"),
];

fn states(entries: &[(Part, Variant, &str)]) -> impl Iterator<Item = (Slot, String)> {
    entries
        .iter()
        .map(|&(part, variant, name)| (Slot { part, variant }, name.to_owned()))
}

const GRADES: &[(Variant, &str)] = &[
    (Variant::CriticalPerfect, "judge_text_cPerfect"),
    (Variant::Perfect, "judge_text_perfect"),
    (Variant::Great, "judge_text_great"),
    (Variant::Good, "judge_text_good"),
    (Variant::Miss, "judge_text_miss"),
    (Variant::Fast, "fast"),
    (Variant::Late, "late"),
    (Variant::CriticalPerfectFast, "judge_text_cPerfect_fast"),
    (Variant::CriticalPerfectLate, "judge_text_cPerfect_late"),
    (Variant::PerfectFast, "judge_text_perfect_fast"),
    (Variant::PerfectLate, "judge_text_perfect_late"),
    (Variant::GreatFast, "judge_text_great_fast"),
    (Variant::GreatLate, "judge_text_great_late"),
    (Variant::GoodFast, "judge_text_good_fast"),
    (Variant::GoodLate, "judge_text_good_late"),
    (Variant::CriticalPerfectShine, "judge_text_cPerfect_break"),
    (Variant::PerfectShine, "judge_text_perfect_break"),
];

fn break_scores() -> impl Iterator<Item = (Slot, String)> {
    Part::BREAK_SCORES.into_iter().flat_map(|(points, part)| {
        let normal = (Variant::Normal, "");
        let timing = [(Variant::Fast, "_fast"), (Variant::Late, "_late")];
        std::iter::once(normal)
            .chain(timing.into_iter().filter(move |_| points != 0))
            .chain((part == Part::Break2600).then_some((Variant::Shine, "_shine")))
            .map(move |(variant, suffix)| {
                (
                    Slot { part, variant },
                    format!("JudgeTextSkins/judge_text_break_{points}{suffix}.png"),
                )
            })
    })
}

fn notes() -> impl Iterator<Item = (Slot, &'static str, &'static str, &'static str)> {
    NOTES.iter().flat_map(|&(part, astro, maj)| {
        VARIANTS.iter().filter_map(move |&(variant, suffix)| {
            if variant == Variant::Ex && matches!(part, Part::Touch | Part::SlidePath) {
                return None;
            }
            Some((Slot { part, variant }, astro, maj, suffix))
        })
    })
}

// Both formats count clockwise from the upper right. The player places the first corner at
// the top of its diamond, so a mix can replace one quadrant without rotating the playfield.
fn touch_holds(astro: bool) -> impl Iterator<Item = (Slot, String)> {
    let parts = Part::TOUCH_HOLD_CORNERS.into_iter().zip(["tr", "br", "bl", "tl"]);
    VARIANTS.iter().flat_map(move |&(variant, suffix)| {
        let valid = matches!(
            variant,
            Variant::Normal | Variant::Break | Variant::Mine | Variant::BreakMine
        ) && !(astro && variant == Variant::BreakMine);
        let border = (!astro && valid).then(|| {
            (
                Slot {
                    part: Part::TouchHoldBorder,
                    variant,
                },
                format!("TouchHoldSkins/touchhold{suffix}_border.png"),
            )
        });
        let corners = parts
            .clone()
            .enumerate()
            .filter(move |_| valid)
            .map(move |(i, (part, key))| {
                let path = match (astro, variant) {
                    (false, _) => format!("TouchHoldSkins/touchhold{suffix}_{i}.png"),
                    (true, Variant::Normal) => format!("touch_hold_{key}"),
                    (true, _) => format!("touch_hold{suffix}"),
                };
                (Slot { part, variant }, path)
            });
        corners.chain(border)
    })
}

fn majdata_names() -> impl Iterator<Item = (Slot, String)> {
    let notes = notes().flat_map(|(slot, _, stem, suffix)| {
        // MajdataPlay uses a shared EX mask. Break EX may be mixed independently in URG,
        // but both selections reference the same pixels in an unmodified install.
        let extra = (slot.variant == Variant::Ex).then_some(Slot {
            variant: Variant::BreakEx,
            ..slot
        });
        std::iter::once(slot)
            .chain(extra)
            .map(move |slot| (slot, format!("{stem}{suffix}.png")))
    });
    let fans = VARIANTS
        .iter()
        .filter(|(variant, _)| *variant != Variant::Ex)
        .flat_map(|&(variant, suffix)| {
            Part::FAN_BANDS
                .into_iter()
                .enumerate()
                .map(move |(index, part)| (Slot { part, variant }, format!("WifiSkins/wifi{suffix}_{index}.png")))
        });
    let grades = GRADES.iter().map(|&(variant, name)| {
        let slot = Slot {
            part: Part::JudgementText,
            variant,
        };
        (slot, format!("JudgeTextSkins/{name}.png"))
    });
    notes
        .chain(states(MAJDATA_STATES))
        .chain(touch_holds(false))
        .chain(fans)
        .chain(grades)
        .chain(break_scores())
        .chain([(Slot::normal(Part::Ring), String::from("outline.png"))])
}

pub(super) fn majdata_root(path: &str) -> Option<&str> {
    let root = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    if path.starts_with("__MACOSX/") || root.matches('/').count() > 1 {
        return None;
    }
    let (prefix, name) = path.split_at(path.find('/').map_or(0, |i| i + 1));
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    for expected in NAMES.get_or_init(|| majdata_names().map(|(_, path)| path).collect()) {
        if path.eq_ignore_ascii_case(expected) {
            return Some("");
        }
        if name.eq_ignore_ascii_case(expected) {
            return Some(prefix);
        }
    }
    None
}

pub(super) fn majdata(names: &BTreeMap<&str, usize>, folder: &str) -> Pack {
    let mut pack = Pack::new(Format::Majdata, folder.to_owned(), String::new(), None);
    for (slot, expected) in majdata_names() {
        // No ambiguous case-only pairs survive the common archive index.
        let Some(path) = names.keys().find(|path| path.eq_ignore_ascii_case(&expected)) else {
            continue;
        };
        let mut asset = Asset::from(Look::image(path));
        if slot.part == Part::Hold {
            asset.borders = [58.0; 2];
        }
        pack.entries.insert(slot, Ok(asset));
    }
    pack
}

#[derive(Deserialize)]
struct Description {
    #[serde(default)]
    name: String,
    #[serde(default)]
    designer: String,
    #[serde(flatten)]
    properties: BTreeMap<String, serde_json::Value>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Sprite {
    path: Option<String>,
    ppu: Option<f64>,
    pivot_x: f64,
    pivot_y: f64,
    top: f64,
    bottom: f64,
}

impl Sprite {
    fn image(self, slot: Slot, default_path: String) -> Result<Asset, Problem> {
        let default_ppu = if slot.part == Part::Ring { 115.0 } else { 200.0 };
        let ppu = self.ppu.unwrap_or(default_ppu);
        if !ppu.is_finite()
            || ppu <= 0.0
            || !(0.0..=1.0).contains(&self.pivot_x)
            || !(0.0..=1.0).contains(&self.pivot_y)
            || self.top < 0.0
            || self.bottom < 0.0
        {
            return Err(Problem::Invalid);
        }
        let mut look = Look::image(&self.path.unwrap_or(default_path));
        // AstroDX pivots start at the lower left. URG anchors start at the upper left.
        look.anchor = [self.pivot_x, 1.0 - self.pivot_y];
        Ok(Asset {
            look,
            pixels_per_unit: Some(ppu),
            borders: [self.top, self.bottom],
        })
    }
}

pub(super) fn astro(names: &BTreeMap<&str, usize>, bytes: &[u8]) -> Result<Pack, Error> {
    let Description {
        name,
        designer,
        properties,
    } = serde_json::from_slice(bytes).map_err(|_| Error::Description)?;
    let mut pack = Pack::new(Format::AstroDx, name, designer, None);
    let notes = notes()
        .filter(|(slot, ..)| {
            slot.variant != Variant::BreakMine && !(slot.part == Part::SlidePath && slot.variant == Variant::Mine)
        })
        .map(|(slot, key, _, suffix)| (slot, format!("{key}{suffix}")))
        .chain(states(ASTRO_STATES))
        .chain(touch_holds(true));
    for (slot, key) in notes.chain([(Slot::normal(Part::Ring), String::from("ring"))]) {
        let default_path = format!("{key}.png");
        let sprite = match properties.get(&key).cloned() {
            Some(value) => serde_json::from_value::<Sprite>(value).map_err(|_| Problem::Invalid),
            None if names.contains_key(default_path.as_str()) => Ok(Sprite::default()),
            None => continue,
        };
        pack.entries
            .insert(slot, sprite.and_then(|sprite| sprite.image(slot, default_path)));
    }
    Ok(pack)
}
