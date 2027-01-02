//! Frame-driven Hold particles and their equivalent at an arbitrary seek position.

use super::{HIT_EFFECT_DURATION, HOLD_EFFECT_INTERVAL, HashMap, ObjectId};

/// The part of a hit that left a visible effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectPhase {
    /// One Tap, Drag or Flick.
    Hit,
    /// First particle after a Hold starts.
    Press,
    /// A later particle while the Hold is down.
    Pulse,
    /// The single judgment at the end of the Hold.
    Release,
}

/// Tracks the update order of one auto-play view. Reset after a seek or changing charts.
/// Repeated samples at the same song position never advance a Hold, even when it is behind.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EffectClock {
    previous: Option<f64>,
    duration: Option<f64>,
    history: f64,
    held: HashMap<ObjectId, Pending>,
    particles: Vec<Particle>,
}

#[derive(Debug, Clone, PartialEq)]
struct Pending {
    next: f64,
    first: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Particle {
    pub id: ObjectId,
    pub phase: EffectPhase,
    pub at: f64,
    pub age: f64,
}

impl EffectClock {
    /// Keep emission times for at least this many real seconds, including across skin changes.
    /// Set this to the longest selectable lifetime for a live preview. A single still frame
    /// needs only the current duration and can use the cheaper default clock.
    #[must_use]
    pub fn with_history(seconds: f64) -> Self {
        Self {
            history: if seconds.is_finite() { seconds.max(0.0) } else { 0.0 },
            ..Self::default()
        }
    }

    /// Duration of one particle, in real seconds. Changing the image lifetime must not reschedule
    /// the next press or pulse. Invalid values restore the default.
    pub fn set_duration(&mut self, duration: f64) {
        self.duration = (duration > 0.0 && duration.is_finite()).then_some(duration);
    }

    /// Real duration used to normalize the effect's progress, independently of the music rate.
    pub fn duration(&self) -> f64 {
        self.duration.unwrap_or(HIT_EFFECT_DURATION)
    }

    pub(super) fn retained(&self) -> f64 {
        self.history.max(self.duration())
    }

    pub(super) fn visible(&self) -> impl Iterator<Item = &Particle> {
        let duration = self.duration();
        self.particles.iter().filter(move |particle| particle.age < duration)
    }

    /// Forget a previous run, so the next sample reconstructs the target position.
    pub fn reset(&mut self) {
        self.previous = None;
        self.held.clear();
        self.particles.clear();
    }

    pub(super) fn begin(&mut self, at: f64, rate: f64) -> Option<f64> {
        if self.previous.is_some_and(|last| at < last) {
            self.reset();
        }
        let previous = self.previous.replace(at);
        let retained = self.retained();
        if let Some(last) = previous {
            let elapsed = (at - last) / rate;
            self.particles.retain_mut(|particle| {
                particle.age += elapsed;
                particle.age < retained
            });
        }
        previous
    }

    pub(super) fn update(&mut self, id: ObjectId, from: f64, to: f64, previous: Option<f64>, at: f64, rate: f64) {
        let Some(last) = previous else {
            let next = reconstruct(from, to, at, rate, self.retained(), |phase, time| {
                self.particles.push(Particle {
                    id,
                    phase,
                    at: time,
                    age: (at - time) / rate,
                });
            });
            if at < to {
                self.held.insert(
                    id,
                    Pending {
                        next,
                        first: at <= from,
                    },
                );
            }
            return;
        };
        if last == at || last >= to {
            return;
        }
        // Auto play marks the end before the per-note update. Never emit a repeat on release.
        let phase = if at >= to {
            self.held.remove(&id);
            EffectPhase::Release
        } else {
            // Phira starts its timer on the update which first detects the press. An unserved
            // deadline survives rate changes. Even after a stall only one pulse is emitted per update.
            let pending = self.held.entry(id).or_insert(Pending { next: at, first: true });
            if at <= pending.next {
                return;
            }
            pending.next += HOLD_EFFECT_INTERVAL / rate;
            if std::mem::take(&mut pending.first) {
                EffectPhase::Press
            } else {
                EffectPhase::Pulse
            }
        };
        self.particles.push(Particle {
            id,
            phase,
            at,
            age: 0.0,
        });
    }
}

/// Rebuild just the visible part of a steady-rate Hold, returning its first pending deadline.
/// Infinite `to` denotes an ongoing Hold. Only automatic settlements generate a release effect.
pub(super) fn reconstruct(
    from: f64,
    to: f64,
    at: f64,
    rate: f64,
    duration: f64,
    mut emit: impl FnMut(EffectPhase, f64),
) -> f64 {
    let interval = HOLD_EFFECT_INTERVAL / rate;
    let life = duration * rate;
    if at <= from || life == 0.0 {
        return from;
    }
    // Anchor to the press, avoiding drift and unbounded iteration for arbitrary public API rates.
    // A 20-second animation at 4x can show 2,134 pulses. Above the supported range keep
    // the most recent pulses and compute the correct next deadline even on an extreme seek.
    const MAX_SAMPLES: usize = 4096;
    let first = ((at - from - life) / interval)
        .floor()
        .max(((at - from) / interval).ceil() - MAX_SAMPLES as f64)
        .max(0.0);
    let count = ((life / interval).ceil() as usize).min(MAX_SAMPLES) + 2;
    let mut previous = f64::NEG_INFINITY;
    let mut next = from;
    for offset in 0..count {
        let index = first + offset as f64;
        next = if index == 0.0 { from } else { from + index * interval };
        if next >= at || next >= to || next <= previous {
            break;
        }
        if at - next < life {
            emit(
                if index == 0.0 {
                    EffectPhase::Press
                } else {
                    EffectPhase::Pulse
                },
                next,
            );
        }
        previous = next;
    }
    if to >= from && at >= to && at - to < life {
        emit(EffectPhase::Release, to);
    }
    next
}
