//! RPE easing type numbers.

use urg_urc::line::EasingCurve;

/// RPE easing types 1 to 29, in order.
const CURVES: [EasingCurve; 29] = [
    EasingCurve::Linear,
    EasingCurve::SineOut,
    EasingCurve::SineIn,
    EasingCurve::QuadOut,
    EasingCurve::QuadIn,
    EasingCurve::SineInOut,
    EasingCurve::QuadInOut,
    EasingCurve::CubicOut,
    EasingCurve::CubicIn,
    EasingCurve::QuartOut,
    EasingCurve::QuartIn,
    EasingCurve::CubicInOut,
    EasingCurve::QuartInOut,
    EasingCurve::QuintOut,
    EasingCurve::QuintIn,
    EasingCurve::ExpoOut,
    EasingCurve::ExpoIn,
    EasingCurve::CircOut,
    EasingCurve::CircIn,
    EasingCurve::BackOut,
    EasingCurve::BackIn,
    EasingCurve::CircInOut,
    EasingCurve::BackInOut,
    EasingCurve::ElasticOut,
    EasingCurve::ElasticIn,
    EasingCurve::BounceOut,
    EasingCurve::BounceIn,
    EasingCurve::BounceInOut,
    EasingCurve::ElasticInOut,
];

/// Returns the curve of an RPE easing type. Type 0 is read as linear, as RPE players do.
pub fn curve_from_id(id: i64) -> Option<EasingCurve> {
    let index = usize::try_from(id).ok()?.saturating_sub(1);
    CURVES.get(index).copied()
}

/// Returns the RPE easing type of a curve. Every curve has one.
pub fn curve_to_id(curve: EasingCurve) -> i64 {
    CURVES
        .iter()
        .position(|&c| c == curve)
        .map_or(1, |index| i64::try_from(index + 1).unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_curve_has_one_id() {
        for id in 1..=29 {
            assert_eq!(curve_to_id(curve_from_id(id).unwrap()), id);
        }
        assert_eq!(curve_from_id(0), Some(EasingCurve::Linear));
        assert_eq!(curve_from_id(30), None);
        assert_eq!(curve_from_id(-1), None);
        assert_eq!(curve_from_id(i64::MIN), None);
    }
}
