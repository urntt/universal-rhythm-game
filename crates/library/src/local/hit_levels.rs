//! Shared relative levels for the hit sounds of one chart or the whole player.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A gain selected by the action being demonstrated, independently of its sample or skin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum HitGroup {
    /// Ordinary taps, hold starts and slide heads.
    Tap = 0,
    /// A slide path, including a retained path shown over falling notes.
    Slide = 1,
    /// A flick that has not been converted to another action.
    Flick = 2,
    /// A drag that has not been merged into a hold or slide.
    Drag = 3,
    /// A protected hit, unless it is also a Break.
    Ex = 4,
    /// A Break hit, including a head converted from a flick.
    Break = 5,
    /// A Touch or Touch Hold.
    Touch = 6,
    /// A firework at the end of a Touch or Touch Hold, independent of the note's attack.
    Firework = 7,
}

impl HitGroup {
    /// Stable order in the desktop mixer and the browser worker protocol.
    pub const ALL: [Self; 8] = [
        Self::Tap,
        Self::Slide,
        Self::Flick,
        Self::Drag,
        Self::Ex,
        Self::Break,
        Self::Touch,
        Self::Firework,
    ];

    /// Position in the live mix, unrelated to the recording's ID.
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// Relative percentages. Missing groups inherit separately, including when one group is muted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(try_from = "BTreeMap<HitGroup, u8>", into = "BTreeMap<HitGroup, u8>")]
pub struct HitLevels([Option<u8>; HitGroup::ALL.len()]);

impl HitLevels {
    /// Upper bound of a relative gain, in percent.
    pub const MAX: u8 = 200;

    /// Whether no group has a local value.
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }

    /// Explicit percentage, including zero for mute, or none to inherit.
    pub fn get(self, group: HitGroup) -> Option<u8> {
        self.0[group.index()]
    }

    /// Change one level, or clear it to resume inheritance.
    ///
    /// # Errors
    ///
    /// Rejects percentages above [`Self::MAX`] without changing the mix.
    pub fn set(&mut self, group: HitGroup, value: Option<u8>) -> Result<(), &'static str> {
        if value.is_some_and(|percent| percent > Self::MAX) {
            return Err("hit level must be between 0 and 200 percent");
        }
        self.0[group.index()] = value;
        Ok(())
    }

    /// The local choice wins over the parent for each group separately.
    #[must_use]
    pub fn over(self, parent: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i].or(parent.0[i])))
    }

    /// Linear gain with a neutral default.
    pub fn gain(self, group: HitGroup) -> f32 {
        f32::from(self.get(group).unwrap_or(100)) / 100.0
    }
}

impl TryFrom<BTreeMap<HitGroup, u8>> for HitLevels {
    type Error = &'static str;

    fn try_from(values: BTreeMap<HitGroup, u8>) -> Result<Self, Self::Error> {
        let mut levels = Self::default();
        for (group, level) in values {
            levels.set(group, Some(level))?;
        }
        Ok(levels)
    }
}

impl From<HitLevels> for BTreeMap<HitGroup, u8> {
    fn from(levels: HitLevels) -> Self {
        HitGroup::ALL
            .into_iter()
            .filter_map(|group| Some((group, levels.get(group)?)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::ViewOverrides;

    #[test]
    fn chart_levels_keep_explicit_neutral_and_mute_and_only_fill_missing_groups() {
        for (i, group) in HitGroup::ALL.into_iter().enumerate() {
            assert_eq!(group.index(), i);
        }
        let mut local: ViewOverrides = serde_json::from_str(r#"{"hit_levels":{"tap":100,"break":0}}"#).unwrap();
        let parent: ViewOverrides = serde_json::from_str(r#"{"hit_levels":{"tap":50,"break":70,"ex":200}}"#).unwrap();
        local.fill_missing(parent);
        assert_eq!(local.hit_levels.get(HitGroup::Tap), Some(100));
        assert_eq!(local.hit_levels.gain(HitGroup::Break), 0.0);
        assert_eq!(local.hit_levels.gain(HitGroup::Ex), 2.0);
        assert_eq!(local.hit_levels.gain(HitGroup::Slide), 1.0);
        local.hit_levels.set(HitGroup::Tap, None).unwrap();
        assert_eq!(local.hit_levels.over(parent.hit_levels).gain(HitGroup::Tap), 0.5);
        let copy: ViewOverrides = serde_json::from_value(serde_json::to_value(local).unwrap()).unwrap();
        assert_eq!(copy, local);
        assert!(local.hit_levels.set(HitGroup::Break, Some(201)).is_err());
        assert_eq!(local.hit_levels.get(HitGroup::Break), Some(0));
        for value in [r#"{"unknown":5}"#, r#"{"tap":-1}"#, r#"{"tap":201}"#, r#"{"tap":0.5}"#] {
            assert!(serde_json::from_str::<HitLevels>(value).is_err());
        }
        assert!(
            serde_json::to_value(ViewOverrides::default())
                .unwrap()
                .get("hit_levels")
                .is_none()
        );
    }
}
