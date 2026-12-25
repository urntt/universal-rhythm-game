//! Mix music and preview cues at the output rate, including sub-buffer loops and silent lead-ins.

use std::num::NonZeroU32;
use std::sync::Arc;

use anyhow::{Result, ensure};
use urg_audio::speed::{Pitch, Speed};
use urg_audio::stretch::{Stereo, Stretch};
use urg_playback::Transport;

use super::Track;
use crate::{Cue, Player};

const TONE_SECONDS: f64 = 0.060;
const MAX_VOICES: usize = 64;

/// Live levels are linear gains in [0, 1].
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Controls {
    /// Gain of the song itself.
    pub music: f32,
    /// Gain of automatic hit sounds.
    pub hits: f32,
    /// Gain of the timing guide, independent of automatic play.
    pub guide: f32,
    /// Whether tempo also changes pitch.
    pub pitch: Pitch,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            music: 0.75,
            hits: 0.28,
            guide: 0.0,
            pitch: Pitch::Keep,
        }
    }
}

/// A snapshot of the transport, sound starts and mixer controls. Reuse between control changes.
#[derive(Clone, Debug)]
pub struct Plan {
    transport: Transport,
    cues: Arc<[Cue]>,
    controls: Controls,
}

impl Plan {
    /// Take a snapshot for this difficulty and view. No charts or media cross the real-time boundary.
    pub fn new(player: &Player, controls: Controls) -> Self {
        let mut cues = player.view().cues();
        // Keep each voice once per chord to avoid amplifying stacked notes.
        cues.dedup_by(|a, b| a.start == b.start && a.is_path == b.is_path);
        let mut plan = Self {
            transport: player.transport().clone(),
            cues: cues.into(),
            controls,
        };
        plan.update(player, controls);
        plan
    }

    /// Schedule a finite, chart-independent calibration beat on the normal output clock.
    ///
    /// # Errors
    ///
    /// Returns an error for a non-finite clock or a gain outside the inclusive range 0 to 1.
    pub fn calibration(now: f64, gain: f32) -> Result<Self> {
        ensure!(
            now.is_finite() && (0.0..=1.0).contains(&gain),
            "invalid calibration trigger"
        );
        let pattern = crate::calibration::pattern();
        let mut transport = Transport::new();
        transport.set_length(now, Some(pattern.duration))?;
        transport.play(now);
        let cues = pattern.beats.map(|start| Cue {
            start,
            judged: start,
            is_path: false,
        });
        Ok(Self {
            transport,
            cues: cues.into(),
            controls: Controls {
                music: 0.0,
                hits: 0.0,
                guide: gain,
                ..Controls::default()
            },
        })
    }

    /// Reuse the cue list when only transport, volume, pitch or auto play changed.
    pub fn update(&mut self, player: &Player, controls: Controls) {
        self.transport = player.transport().clone();
        self.controls = controls;
        if !player.is_auto() {
            self.controls.hits = 0.0;
        }
    }

    fn validate_gains(&self) -> Result<()> {
        let c = self.controls;
        ensure!(
            [c.music, c.hits, c.guide].iter().all(|g| (0.0..=1.0).contains(g)),
            "invalid volume"
        );
        Ok(())
    }

    pub(super) fn active(&self, now: f64) -> bool {
        self.transport.is_playing() && !self.transport.position(now).has_ended
    }
}

struct Tones {
    samples: Vec<[f32; 3]>,
}

impl Tones {
    fn new(rate: f64) -> Self {
        let samples = (0..(rate * TONE_SECONDS).ceil() as usize)
            .map(|index| {
                let t = index as f64 / rate;
                let envelope = (t / 0.0015).min(1.0) * (-100.0 * t).exp() * (1.0 - t / TONE_SECONDS);
                let tone = |frequency: f64| {
                    let phase = std::f64::consts::TAU * frequency * t * (1.25 - 6.0 * t);
                    (phase.sin() * 0.18 * envelope) as f32
                };
                [tone(470.0), tone(740.0), tone(1410.0)]
            })
            .collect();
        Self { samples }
    }

    fn at(&self, plan: &Plan, position: f64, floor: f64, rate: f64) -> f32 {
        let controls = plan.controls;
        if controls.guide == 0.0 && controls.hits == 0.0 {
            return 0.0;
        }
        let tempo = plan.transport.rate();
        let earliest = floor.max(position - TONE_SECONDS * tempo);
        let last = plan.cues.partition_point(|cue| cue.start <= position);
        let mut sum = 0.0;
        for cue in plan.cues[..last].iter().rev().take(MAX_VOICES) {
            if cue.start < earliest {
                break;
            }
            let index = ((position - cue.start) * rate / tempo).round() as usize;
            if let Some(tones) = self.samples.get(index) {
                sum += tones[usize::from(cue.is_path)] * controls.hits + tones[2] * controls.guide;
            }
        }
        sum
    }
}

struct Playing {
    plan: Plan,
    sampler: Stretch,
    since: f64,
    written: u64,
    first: f64,
    laps: u64,
}

/// The same sample renderer drives the system output and device-free playback tests.
pub struct Mixer {
    output: NonZeroU32,
    track: Option<Track>,
    tones: Tones,
    playing: Option<Playing>,
}

impl Mixer {
    /// Prepare a song and the synthesized preview tones. Missing music still allows cues.
    ///
    /// # Errors
    ///
    /// Rejects a device sample rate outside the supported range.
    pub fn new(track: Option<Track>, output: u32) -> Result<Self> {
        ensure!((1..=384000).contains(&output), "invalid output sample rate");
        let output = NonZeroU32::new(output).expect("positive output rate");
        Ok(Self {
            output,
            track,
            tones: Tones::new(f64::from(output.get())),
            playing: None,
        })
    }

    /// Start producing samples at the supplied transport time. A seek or rate change discards old grains.
    ///
    /// # Errors
    ///
    /// Rejects invalid clock times, gains, tempo and pitch settings.
    pub fn apply(&mut self, plan: Plan, now: f64) -> Result<()> {
        let controls = plan.controls;
        ensure!(now.is_finite(), "invalid audio clock");
        plan.validate_gains()?;
        let speed = Speed {
            rate: plan.transport.rate(),
            pitch: controls.pitch,
        };
        let input = self.track.as_ref().map_or(self.output, Track::rate);
        let sampler = Stretch::new(input, self.output, speed)?;
        let head = plan.transport.position(now);
        self.playing = plan.active(now).then_some(Playing {
            plan,
            sampler,
            since: now,
            written: 0,
            first: head.position,
            laps: head.laps,
        });
        Ok(())
    }

    /// Change gains, cues or pitch at the next unmixed sample. The supplied transport is ignored.
    /// Unlike a seek, switching views must not skip ahead by the device latency or replay a note.
    ///
    /// # Errors
    ///
    /// Rejects invalid volumes and pitch settings. A rejected update leaves the active mix intact.
    pub fn update_mix(&mut self, plan: Plan) -> Result<()> {
        plan.validate_gains()?;
        let Some(state) = &mut self.playing else { return Ok(()) };
        if plan.controls.pitch != state.plan.controls.pitch {
            let speed = Speed {
                rate: state.plan.transport.rate(),
                pitch: plan.controls.pitch,
            };
            let input = self.track.as_ref().map_or(self.output, Track::rate);
            state.sampler = Stretch::new(input, self.output, speed)?;
        }
        state.plan.controls = plan.controls;
        state.plan.cues = plan.cues;
        Ok(())
    }

    /// Transport timestamp of the next sample, if playback is active.
    pub fn next_time(&self) -> Option<f64> {
        let state = self.playing.as_ref()?;
        Some(state.since + state.written as f64 / f64::from(self.output.get()))
    }

    /// Fill a block, padding with silence at pause or the end. May decode and seek.
    ///
    /// # Errors
    ///
    /// Returns an error when part of the local music cannot be decoded.
    pub fn render(&mut self, data: &mut [Stereo]) -> Result<()> {
        data.fill([0.0; 2]);
        let Some(state) = &mut self.playing else { return Ok(()) };
        let output = f64::from(self.output.get());
        let plan = &state.plan;
        let volume = plan.controls.music;
        let transport = &plan.transport;
        let range = transport.loop_range();
        for frame in data {
            // Calculate from the first frame rather than repeatedly adding a fractional duration.
            let time = state.since + state.written as f64 / output;
            let head = transport.position(time);
            if head.has_ended {
                self.playing = None;
                break;
            }
            if state.laps != head.laps {
                state.laps = head.laps;
                state.first = range.map_or(head.position, |r| r.start());
                state.sampler.reset();
            }
            let position = head.position;
            let mut signal = [0.0; 2];
            if volume > 0.0
                && let Some(track) = &mut self.track
            {
                let mut bounds = 0.0..f64::INFINITY;
                if let Some(range) = range
                    && position < range.end()
                {
                    if position >= range.start() {
                        bounds.start = range.start().max(0.0);
                    }
                    bounds.end = range.end();
                }
                let window = track.window(position, bounds)?;
                signal = state.sampler.window(window.frames, window.first, position);
            }
            let tone = self.tones.at(plan, position, state.first, output);
            *frame = signal.map(|value| (value * volume + tone).clamp(-1.0, 1.0));
            state.written += 1;
        }
        Ok(())
    }
}
