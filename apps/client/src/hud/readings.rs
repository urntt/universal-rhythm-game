//! Formatting shared by both preview hosts. All readings use the same settled prefix, including after a seek.

use urg_gameplay::demo::{State, Value};
use urg_library::local::RingMeter;

use crate::grades::GradeStyle;

/// One compact caption and value. The web host styles the unit separately.
#[derive(Debug, serde::Serialize)]
pub struct Reading {
    /// Chinese caption.
    pub zh: &'static str,
    /// English caption.
    pub en: &'static str,
    /// Formatted number or a dash for a goal that can no longer be reached.
    pub number: String,
    /// Percentage sign or the empty string.
    pub unit: &'static str,
}

impl Reading {
    /// Number including its unit, for hosts that render a single run of text.
    pub fn text(&self) -> String {
        format!("{}{}", self.number, self.unit)
    }

    fn ring(state: State, meter: RingMeter) -> Self {
        use RingMeter::*;

        let details = state.ring;
        let rate = |zh, en, value: Option<f64>, digits| match value {
            Some(n) => Self {
                zh,
                en,
                number: format!("{n:.digits$}"),
                unit: "%",
            },
            None => Self {
                zh,
                en,
                number: "—".into(),
                unit: "",
            },
        };
        let count = |zh, en, number| Self {
            zh,
            en,
            number,
            unit: "",
        };
        match meter {
            Achievement => {
                let earned = match state.score {
                    Value::Achievement(n) => Some(n),
                    Value::Points(_) => None,
                };
                rate("达成率", "Achievement", earned, 4)
            }
            Maximum => rate("上限", "MAX", Some(state.progress), 4),
            FromBase => rate("基准", "BASE", details.map(|d| d.from_base), 4),
            Classic => rate("旧版", "CLASSIC", details.map(|d| d.classic), 2),
            ClassicBase => rate("旧基准", "OLD BASE", details.map(|d| d.classic_from_base), 2),
            DxLoss => {
                let loss = match details.map(|d| d.dx_loss) {
                    Some(0) => "0".to_owned(),
                    Some(n) => format!("-{n}"),
                    None => "—".to_owned(),
                };
                count("DX 失分", "DX LOSS", loss)
            }
            DxRank => {
                let Some(rank) = details.and_then(|d| d.dx_rank) else {
                    return count("DX 星级", "DX STARS", "—".into());
                };
                let (zh, en) = match rank.stars {
                    5 => ("DX 5星", "DX 5 STARS"),
                    4 => ("DX 4星", "DX 4 STARS"),
                    3 => ("DX 3星", "DX 3 STARS"),
                    2 => ("DX 2星", "DX 2 STARS"),
                    _ => ("DX 1星", "DX 1 STAR"),
                };
                count(zh, en, rank.margin.to_string())
            }
            SBorder | SsBorder | SssBorder => {
                let (name, target) = match meter {
                    SBorder => ("S", 97.0),
                    SsBorder => ("SS", 99.0),
                    _ => ("SSS", 100.0),
                };
                let margin = state.progress - target;
                rate(name, name, (margin >= 0.0).then_some(margin), 4)
            }
            // The preview only plays Critical Perfect hits. All three streaks coincide.
            Combo => count("COMBO", "COMBO", state.combo.to_string()),
            PerfectCombo => count("P 连击", "P COMBO", state.combo.to_string()),
            CriticalCombo => count("CP 连击", "CP COMBO", state.combo.to_string()),
        }
    }
}

// URG's own high-contrast palette. Keep thresholds on unrounded scores.
const INITIAL: u32 = 0xe2dcff;
const BRONZE: u32 = 0xffb685;
const SILVER: u32 = 0xc2e7ff;
const GOLD: u32 = 0xffdd84;
const DX: u32 = 0x87f3df;

fn achievement_color(percent: f64) -> u32 {
    if percent >= 100.0 {
        GOLD
    } else if percent >= 97.0 {
        SILVER
    } else if percent >= 80.0 {
        BRONZE
    } else {
        INITIAL
    }
}

fn ring_color(meter: RingMeter, state: State, earned: f64) -> u32 {
    use RingMeter::*;

    let details = state.ring;
    match meter {
        Achievement => achievement_color(earned),
        FromBase => details.map_or(INITIAL, |d| achievement_color(d.from_base)),
        Classic => details.map_or(INITIAL, |d| achievement_color(d.classic)),
        ClassicBase => details.map_or(INITIAL, |d| achievement_color(d.classic_from_base)),
        Maximum | SBorder | SsBorder | SssBorder => achievement_color(state.progress),
        DxRank => match details.and_then(|d| d.dx_rank) {
            Some(rank) if rank.stars >= 3 => GOLD,
            Some(_) => DX,
            None => INITIAL,
        },
        DxLoss => DX,
        Combo | PerfectCombo | CriticalCombo if state.combo > 0 => GOLD,
        _ => INITIAL,
    }
}

impl GradeStyle {
    /// Individual primary and secondary foreground colors in 0xRRGGBB before any chart tint.
    /// The default leaves both slots in the host's normal text colors.
    pub fn score_colors(&self, state: State) -> Option<[u32; 2]> {
        if self.feedback.score_color != Some(true) {
            return None;
        }
        Some(match state.score {
            Value::Achievement(earned) => {
                [self.ring_primary, self.ring_secondary].map(|meter| ring_color(meter, state, earned))
            }
            Value::Points(points) => [
                achievement_color(f64::from(points) / 10_000.0),
                achievement_color(state.progress),
            ],
        })
    }

    /// Readings in the primary and secondary slots. Falling points and accuracy keep their native precision.
    pub fn scores(&self, state: State) -> [Reading; 2] {
        match state.score {
            Value::Achievement(_) => [
                Reading::ring(state, self.ring_primary),
                Reading::ring(state, self.ring_secondary),
            ],
            Value::Points(points) => [
                Reading {
                    zh: "分数",
                    en: "Score",
                    number: format!("{points:07}"),
                    unit: "",
                },
                Reading {
                    zh: "准确率",
                    en: "ACC",
                    number: format!("{:.2}", state.progress),
                    unit: "%",
                },
            ],
        }
    }

    fn center_meter(&self, state: State) -> RingMeter {
        match state.score {
            Value::Achievement(_) => self.ring_center,
            Value::Points(_) => RingMeter::Combo,
        }
    }

    /// Keep the combo hidden before the first hit. A zero loss or a full starting margin is meaningful.
    pub fn center_ready(&self, state: State) -> bool {
        state.combo > 0
            || !matches!(
                self.center_meter(state),
                RingMeter::Combo | RingMeter::CriticalCombo | RingMeter::PerfectCombo
            )
    }

    /// Center reading, also used in the layout editor.
    pub fn center(&self, state: State) -> Reading {
        Reading::ring(state, self.center_meter(state))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::choices::CHOICES;
    use urg_gameplay::{demo::RingDetails, ring::DxRank};

    #[test]
    fn each_stat_can_occupy_any_slot_and_has_a_localized_explanation() {
        let state = State {
            score: Value::Achievement(49.13267),
            combo: 35,
            progress: 99.125,
            last: None,
            ring: Some(RingDetails {
                from_base: 98.75,
                classic: 51.25,
                classic_from_base: 99.75,
                dx_loss: 4,
                dx_rank: DxRank::of(96, 100),
            }),
        };
        let expected = [
            "49.1327%", "99.1250%", "35", "98.7500%", "51.25%", "99.75%", "-4", "0", "2.1250%", "0.1250%", "—", "35",
            "35",
        ];
        assert_eq!(CHOICES.ring_meters.len(), expected.len());
        for (choice, value) in CHOICES.ring_meters.iter().zip(expected) {
            assert!(
                choice
                    .help
                    .as_ref()
                    .is_some_and(|pair| pair.iter().all(|s| !s.is_empty()))
            );
            let style = GradeStyle {
                ring_primary: choice.id,
                ring_secondary: choice.id,
                ring_center: choice.id,
                ..GradeStyle::default()
            };
            for reading in style.scores(state).into_iter().chain([style.center(state)]) {
                assert_eq!(reading.text(), value, "{:?}", choice.id);
                assert!(!reading.zh.is_empty() && !reading.en.is_empty());
            }
        }
    }

    #[test]
    fn the_two_stats_change_color_independently_at_unrounded_boundaries() {
        let mut style = GradeStyle::default();
        let mut state = State {
            score: Value::Points(0),
            progress: 100.0,
            combo: 0,
            last: None,
            ring: None,
        };
        assert_eq!(style.score_colors(state), None);
        style.feedback.score_color = Some(true);
        for (points, ink) in [
            (0, INITIAL),
            (799_999, INITIAL),
            (800_000, BRONZE),
            (969_999, BRONZE),
            (970_000, SILVER),
            (999_999, SILVER),
            (1_000_000, GOLD),
        ] {
            state.score = Value::Points(points);
            assert_eq!(style.score_colors(state), Some([ink, GOLD]));
            state.score = Value::Achievement(f64::from(points) / 10_000.0);
            assert_eq!(style.score_colors(state), Some([ink, GOLD]));
        }
        state.score = Value::Achievement(96.99999);
        assert_eq!(style.scores(state)[0].text(), "97.0000%");
        assert_eq!(style.score_colors(state), Some([BRONZE, GOLD]));
        state.score = Value::Achievement(101.0);
        state.progress = 99.0;
        assert_eq!(style.score_colors(state), Some([GOLD, SILVER]));
    }

    #[test]
    fn an_empty_chart_has_no_dx_star_or_class_margin() {
        let state = State {
            score: Value::Achievement(0.0),
            progress: 0.0,
            combo: 0,
            last: None,
            ring: None,
        };
        for meter in [
            RingMeter::DxRank,
            RingMeter::SBorder,
            RingMeter::SsBorder,
            RingMeter::SssBorder,
        ] {
            assert_eq!(Reading::ring(state, meter).text(), "—");
        }
        assert!(!GradeStyle::default().center_ready(state));
    }
}
