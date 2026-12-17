//! When the host updates judgment (D217), by the three modes of VISION's judgment update modes and rates.
//!
//! Judgment never depends on when the host updates it, because every input carries the song time it happened at.
//! The mode only decides how long an input or a deadline waits before the judge settles it, so how soon a judgment
//! shows and how much the device works. [`Mode::next_wake`] tells the host when to update next.
//!
//! ```
//! use urg_gameplay::updates::{Mode, Wake};
//!
//! // Event-driven: inputs go to the judge at once, and the host sleeps until the judge's next deadline.
//! assert_eq!(Mode::Events.next_wake(10.0, Some(10.25)), Wake::At(10.25));
//! assert_eq!(Mode::Events.next_wake(10.0, None), Wake::OnInput);
//! // A fixed rate updates on a grid of song time, whatever is pending.
//! assert_eq!(Mode::Fixed { rate: 100.0 }.next_wake(10.004, None), Wake::At(10.01));
//! assert_eq!(Mode::Unlimited.next_wake(10.0, None), Wake::Now);
//! ```

use serde::{Deserialize, Serialize};

/// The rate a new fixed-rate setting starts at, in updates a second.
pub const DEFAULT_RATE: f64 = 1000.0;

/// The slowest fixed rate, so an input never waits more than a sixtieth of a second.
pub const MIN_RATE: f64 = 60.0;

/// The fastest fixed rate. Faster than this, the unlimited mode does the same with less bookkeeping.
pub const MAX_RATE: f64 = 8000.0;

/// How the host updates judgment.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Mode {
    /// Each input goes to the judge as it comes, and the host also updates at the judge's next deadline, such as a
    /// Miss or a Hold check, when no input comes before it.
    #[default]
    Events,
    /// The host updates `rate` times a second, giving the judge the inputs that came since the last update.
    Fixed {
        /// Updates a second, from [`MIN_RATE`] to [`MAX_RATE`].
        rate: f64,
    },
    /// The host updates again as soon as an update finishes, even with nothing new. An advanced setting: it keeps
    /// the processor busy and costs power and heat.
    Unlimited,
}

/// When the host should update next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wake {
    /// Once the song passes this time, in song seconds.
    At(f64),
    /// Right away.
    Now,
    /// Only when an input comes, since nothing else is pending.
    OnInput,
}

impl Mode {
    /// A fixed rate of `rate` updates a second, clamped to [`MIN_RATE`] to [`MAX_RATE`]; a rate that is not a
    /// number gives [`DEFAULT_RATE`].
    pub fn fixed(rate: f64) -> Self {
        Self::Fixed { rate: clamp_rate(rate) }
    }

    /// Whether the setting can be used as it is: a fixed rate must be from [`MIN_RATE`] to [`MAX_RATE`].
    pub fn is_valid(self) -> bool {
        match self {
            Self::Fixed { rate } => (MIN_RATE..=MAX_RATE).contains(&rate),
            Self::Events | Self::Unlimited => true,
        }
    }

    /// Whether an input goes to the judge as soon as it comes, rather than waiting for the next update.
    pub fn takes_input_at_once(self) -> bool {
        !matches!(self, Self::Fixed { .. })
    }

    /// When to update next, at song time `now`, given the judge's next deadline `next_event` (its `next_event`).
    ///
    /// A fixed rate updates on the multiples of its period counted from the start of the song, so the update times
    /// are the same on every run; an invalid rate counts as the nearest valid one. A deadline that has already
    /// passed means updating now. A `now` that is not a number means updating now too, since the clock can't be
    /// trusted.
    pub fn next_wake(self, now: f64, next_event: Option<f64>) -> Wake {
        if !now.is_finite() {
            return Wake::Now;
        }
        match self {
            Self::Events => match next_event {
                Some(at) if at > now => Wake::At(at),
                Some(_) => Wake::Now,
                None => Wake::OnInput,
            },
            Self::Fixed { rate } => {
                let rate = clamp_rate(rate);
                let tick = (now * rate).floor() + 1.0;
                let at = tick / rate;
                // Rounding can put the division at or before `now`; step on so the host never spins.
                Wake::At(if at > now { at } else { (tick + 1.0) / rate })
            }
            Self::Unlimited => Wake::Now,
        }
    }
}

fn clamp_rate(rate: f64) -> f64 {
    if rate.is_nan() {
        DEFAULT_RATE
    } else {
        rate.clamp(MIN_RATE, MAX_RATE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_wake_at_the_next_deadline_or_on_input() {
        assert_eq!(Mode::Events.next_wake(1.0, Some(1.5)), Wake::At(1.5));
        assert_eq!(Mode::Events.next_wake(1.0, Some(1.0)), Wake::Now);
        assert_eq!(Mode::Events.next_wake(1.0, Some(0.5)), Wake::Now);
        assert_eq!(Mode::Events.next_wake(1.0, None), Wake::OnInput);
        assert_eq!(Mode::Events.next_wake(f64::NAN, None), Wake::Now);
        assert!(Mode::Events.takes_input_at_once() && Mode::Unlimited.takes_input_at_once());
    }

    #[test]
    fn fixed_rates_tick_on_a_grid_from_the_song_start() {
        let mode = Mode::fixed(60.0);
        assert_eq!(mode.next_wake(0.0, Some(0.001)), Wake::At(1.0 / 60.0));
        assert_eq!(mode.next_wake(1.0 / 60.0, None), Wake::At(2.0 / 60.0));
        assert!(!mode.takes_input_at_once());
        // Before the song starts, too.
        assert_eq!(Mode::fixed(100.0).next_wake(-0.015, None), Wake::At(-0.01));
        for now in [0.1, 1.0 / 3.0, 12.345_678, 1e6] {
            let Wake::At(at) = Mode::fixed(1000.0).next_wake(now, None) else {
                panic!("a fixed rate waits")
            };
            assert!(at > now && at - now <= 0.001 + 1e-9, "{now} -> {at}");
        }
    }

    #[test]
    fn fixed_rates_are_kept_in_range() {
        assert_eq!(Mode::fixed(10.0), Mode::Fixed { rate: MIN_RATE });
        assert_eq!(Mode::fixed(1e9), Mode::Fixed { rate: MAX_RATE });
        assert_eq!(Mode::fixed(f64::NAN), Mode::Fixed { rate: DEFAULT_RATE });
        assert!(!Mode::Fixed { rate: 0.0 }.is_valid() && !Mode::Fixed { rate: f64::NAN }.is_valid());
        assert!(Mode::fixed(240.0).is_valid() && Mode::Events.is_valid() && Mode::Unlimited.is_valid());
        // An out-of-range setting read from a file still waits sensibly.
        assert_eq!(Mode::Fixed { rate: 0.0 }.next_wake(0.0, None), Wake::At(1.0 / MIN_RATE));
    }

    #[test]
    fn modes_read_and_write_json() {
        assert_eq!(serde_json::to_string(&Mode::default()).unwrap(), r#"{"kind":"events"}"#);
        let fixed: Mode = serde_json::from_str(r#"{"kind": "fixed", "rate": 240}"#).unwrap();
        assert_eq!(fixed, Mode::Fixed { rate: 240.0 });
        assert_eq!(
            serde_json::from_str::<Mode>(r#"{"kind": "unlimited"}"#).unwrap(),
            Mode::Unlimited
        );
    }
}
