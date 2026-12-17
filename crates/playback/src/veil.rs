//! How visible a note is under the visual mods that hide part of its approach.

/// Which way a [`Veil`] hides the approach.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cover {
    /// Notes are seen at first and disappear on the way: Hidden, or fade out when the cut is gradual.
    Late,
    /// Notes are hidden at first and appear on the way: Sudden, or fade in when the cut is gradual.
    Early,
}

/// A visual mod that hides part of each note's approach, as VISION's Hidden, Sudden, fade out and fade in.
///
/// The approach runs from 0, when the note comes into view, to 1, when it reaches its judgment point; the host
/// works it out from its own note speed with [`approach`]. Between [`Veil::from`] and [`Veil::to`] the note's
/// opacity changes linearly; when the two are equal the note appears or disappears at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Veil {
    /// Which part is hidden.
    pub cover: Cover,
    /// Where along the approach the change starts.
    pub from: f64,
    /// Where along the approach the change ends.
    pub to: f64,
}

impl Veil {
    /// Hidden: notes disappear at once, past the middle of their approach.
    pub const HIDDEN: Self = Self {
        cover: Cover::Late,
        from: 0.6,
        to: 0.6,
    };
    /// Sudden: notes appear at once, before the middle of their approach.
    pub const SUDDEN: Self = Self {
        cover: Cover::Early,
        from: 0.4,
        to: 0.4,
    };
    /// Fade out: notes fade away over the second half of their approach.
    pub const FADE_OUT: Self = Self {
        cover: Cover::Late,
        from: 0.4,
        to: 0.8,
    };
    /// Fade in: notes fade in over the first half of their approach.
    pub const FADE_IN: Self = Self {
        cover: Cover::Early,
        from: 0.2,
        to: 0.6,
    };

    /// The opacity of a note at `approach`, from 0 (hidden) to 1 (fully seen). Ends given in the wrong order are
    /// taken in order, and an approach that is not a number gives a fully seen note.
    pub fn opacity(&self, approach: f64) -> f64 {
        let (from, to) = if self.from <= self.to {
            (self.from, self.to)
        } else {
            (self.to, self.from)
        };
        if approach.is_nan() {
            return 1.0;
        }
        // How far the change has gone.
        let done = if approach < from {
            0.0
        } else if approach >= to {
            1.0
        } else {
            (approach - from) / (to - from)
        };
        match self.cover {
            Cover::Late => 1.0 - done,
            Cover::Early => done,
        }
    }
}

/// How far along its approach a note is at `now`: 0 when it comes into view at `appear`, 1 when it reaches its
/// judgment point at `judge`, below 0 before and above 1 after. A note that appears no earlier than it is judged is
/// at 1 from its judgment on and at 0 before it.
pub fn approach(appear: f64, judge: f64, now: f64) -> f64 {
    if judge > appear {
        (now - appear) / (judge - appear)
    } else if now >= judge {
        1.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn veils_hide_the_part_of_the_approach_they_cover() {
        assert_eq!(Veil::HIDDEN.opacity(0.59), 1.0);
        assert_eq!(Veil::HIDDEN.opacity(0.6), 0.0);
        assert_eq!(Veil::SUDDEN.opacity(0.39), 0.0);
        assert_eq!(Veil::SUDDEN.opacity(0.4), 1.0);
        assert!((Veil::FADE_OUT.opacity(0.6) - 0.5).abs() < 1e-12);
        assert_eq!(Veil::FADE_OUT.opacity(-1.0), 1.0);
        assert_eq!(Veil::FADE_OUT.opacity(2.0), 0.0);
        assert!((Veil::FADE_IN.opacity(0.3) - 0.25).abs() < 1e-12);
        let backwards = Veil {
            from: 0.6,
            to: 0.2,
            ..Veil::FADE_IN
        };
        assert_eq!(backwards.opacity(0.4), Veil::FADE_IN.opacity(0.4));
        assert_eq!(Veil::SUDDEN.opacity(f64::NAN), 1.0);
    }

    #[test]
    fn approach_runs_from_appearing_to_the_judgment() {
        assert_eq!(approach(10.0, 12.0, 11.0), 0.5);
        assert_eq!(approach(10.0, 12.0, 9.0), -0.5);
        assert_eq!(approach(12.0, 12.0, 12.0), 1.0);
        assert_eq!(approach(12.0, 12.0, 11.0), 0.0);
    }
}
