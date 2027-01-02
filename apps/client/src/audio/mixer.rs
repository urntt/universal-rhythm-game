//! Mix music and preview cues at the output rate, including sub-buffer loops and silent lead-ins.

use std::num::NonZeroU32;
use std::sync::Arc;

use anyhow::{Result, ensure};
use urg_audio::devices::{self, Profile};
use urg_audio::speed::{Pitch, Speed};
use urg_audio::stretch::{Stereo, Stretch};
use urg_library::local::{HitGroup, HitLevels};
use urg_playback::{Offsets, Playhead, Transport};

use super::{Loading, Track};
use crate::Player;

mod groups;
mod sustain;
use groups::{Fade, Gains};
use sustain::Bank;

const TONE_SECONDS: f64 = 0.060;

/// The longest part of a package's own hit sound that plays, in seconds (D816). Phira's sounds are short; a
/// longer file is cut so a voice can't hold the mix.
pub const MAX_CLIP_SECONDS: f64 = 2.0;

// A package's sound at full scale plays about as loud as the app's own at its peak, times this.
const CLIP_GAIN: f32 = 0.45;

// The columns of the app's own sounds follow `Sound::code`: Tap, slide path, Flick, Drag. The guide comes last.
const DRAG: usize = 3;
const GUIDE: usize = 4;
// The first code of a package's own sound.
const CUSTOM: u16 = 4;

/// A package's own hit sound, decoded and folded to mono, at most [`MAX_CLIP_SECONDS`] long (D816).
#[derive(Clone, Debug)]
pub struct Clip {
    rate: f64,
    samples: Arc<[f32]>,
}

impl Clip {
    /// Decode a sound file of the package.
    ///
    /// # Errors
    ///
    /// Reports an unsupported, damaged or empty file.
    pub fn decode(bytes: Arc<[u8]>) -> Result<Self> {
        Self::decode_with_gain(bytes, 1.0)
    }

    pub(crate) fn decode_with_gain(bytes: Arc<[u8]>, gain: f32) -> Result<Self> {
        let (rate, frames) = super::track::decode_short(bytes, MAX_CLIP_SECONDS)?;
        Ok(Self {
            rate: f64::from(rate.get()),
            samples: frames.iter().map(|[left, right]| (left + right) * 0.5 * gain).collect(),
        })
    }

    /// How long it plays, in seconds.
    pub fn seconds(&self) -> f64 {
        self.samples.len() as f64 / self.rate
    }

    /// The level at `seconds` from its start, between samples by a straight line, or none past its end.
    fn at(&self, seconds: f64) -> Option<f32> {
        if seconds < 0.0 {
            return None;
        }
        let place = seconds * self.rate;
        let index = place as usize;
        let first = *self.samples.get(index)?;
        let next = self.samples.get(index + 1).copied().unwrap_or(0.0);
        Some(first + (next - first) * (place - index as f64) as f32)
    }
}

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

// Keep the music and the two mono cue buses separate until delivery. Do not clamp
// before applying the three independent gains, even when many voices overlap.
#[derive(Clone, Copy, Default)]
pub(super) struct Layers {
    pub music: Stereo,
    pub hits: f32,
    pub guide: f32,
}

/// The non-padding prefix of the last output block and the exclusive end of its clock.
pub(super) struct Tail {
    pub frames: usize,
    pub through: f64,
}

impl Layers {
    pub fn mix(self, controls: Controls) -> Stereo {
        let tone = self.hits * controls.hits + self.guide * controls.guide;
        self.music
            .map(|sample| (sample * controls.music + tone).clamp(-1.0, 1.0))
    }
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

/// The timing guide follows the original onset even when the hit needs output compensation.
#[derive(Clone, Copy, Debug)]
struct Trigger {
    start: f64,
    // The app's four sounds, then the package's (D816). Keep the cue lists compact even on 64-bit hosts.
    hit: Option<u16>,
    // All actions sharing this resolved recording at the same time, one bit per HitGroup.
    groups: u8,
    guide: bool,
}

/// A snapshot of the transport, sound starts and mixer controls. Reuse between control changes.
#[derive(Clone, Debug)]
pub struct Plan {
    transport: Transport,
    cues: Arc<[Trigger]>,
    bank: Arc<Bank>,
    // The longest a voice rings, in song seconds at the normal speed.
    longest: f64,
    hitsound_offset: f64,
    max_voices: u16,
    levels: HitLevels,
    controls: Controls,
}

impl Plan {
    /// Take a snapshot for this difficulty and view. No charts or media cross the real-time boundary.
    pub fn new(player: &Player, controls: Controls) -> Self {
        Self::with_hit_sounds(player, controls, &crate::skins::HitSounds::default())
    }

    /// Compose the chart and play-skin recordings without changing the music clock or cue times.
    pub fn with_hit_sounds(player: &Player, controls: Controls, sounds: &crate::skins::HitSounds) -> Self {
        let view = player.view();
        let mut clips = view.clips();
        let chart_count = clips.len();
        let mut extra = Vec::new();
        let mut bank = [None; CUSTOM as usize];
        for (role, _) in crate::skins::SKIN_SOUNDS {
            if let Some(Ok(sample)) = sounds.sample(role) {
                bank[usize::from(role.code())] = Some(CUSTOM + (chart_count + extra.len()) as u16);
                extra.push(Some(sample.clip.clone()));
            }
        }
        let bursts = view.firework_times();
        let firework = CUSTOM + (chart_count + extra.len()) as u16;
        if !bursts.is_empty() {
            extra.push(Some(Clip {
                rate: f64::from(crate::accents::RATE),
                samples: crate::accents::FIREWORK.clone(),
            }));
        }
        if !extra.is_empty() {
            clips = clips.iter().cloned().chain(extra).collect();
        }
        let playable = |index: usize| index < chart_count && clips[index].is_some();
        let resolve = |cue: crate::Cue| {
            let original = cue.code(playable);
            if sounds.source(cue.sound, original >= CUSTOM) == urg_resources::skin::Source::Player {
                bank[usize::from(cue.sound.code())].unwrap_or(original)
            } else {
                original
            }
        };
        // A missing chart clip can fall back to the same sample as another, non-adjacent note.
        // Keep the original onset order for voice limits while coalescing the resolved chord.
        let events = view.cues();
        let mut cues: Vec<Trigger> = Vec::with_capacity(events.len() + bursts.len());
        let mut seen = [usize::MAX; crate::MAX_HITSOUNDS + CUSTOM as usize + crate::skins::SKIN_SOUNDS.len()];
        for cue in events {
            let hit = resolve(cue);
            let last = &mut seen[usize::from(hit)];
            let groups = 1 << cue.group.index();
            if let Some(previous) = cues.get_mut(*last)
                && previous.start == cue.start
            {
                previous.groups |= groups;
                continue;
            }
            *last = cues.len();
            cues.push(Trigger {
                start: cue.start,
                hit: Some(hit),
                groups,
                guide: true,
            });
        }
        if !bursts.is_empty() {
            cues.extend(bursts.into_iter().map(|start| Trigger {
                start,
                hit: Some(firework),
                groups: 1 << HitGroup::Firework.index(),
                guide: false,
            }));
            // The newest voices win. Keep a note ahead of its decoration under a tight voice limit.
            cues.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.guide.cmp(&b.guide)));
        }
        let longest = clips.iter().flatten().map(Clip::seconds).fold(TONE_SECONDS, f64::max);
        let holds = view.touch_holds();
        if !holds.is_empty() {
            std::sync::LazyLock::force(&crate::accents::RISER);
        }
        let mut plan = Self {
            transport: player.transport().clone(),
            cues: cues.into(),
            bank: Arc::new(Bank { clips, holds }),
            longest,
            hitsound_offset: 0.0,
            max_voices: devices::DEFAULT_VOICES,
            levels: HitLevels::default(),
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
        let pattern = crate::calibration::pattern();
        Self::tones(now, gain, pattern.beats, pattern.duration)
    }

    /// Play just two calibration clicks to check a device. Returns the plan and its length in seconds.
    ///
    /// # Errors
    ///
    /// Returns an error for a non-finite clock or a gain outside the inclusive range 0 to 1.
    pub fn output_test(now: f64, gain: f32) -> Result<(Self, f64)> {
        let pattern = crate::calibration::pattern();
        let [first, second, ..] = pattern.beats;
        let duration = second + pattern.period;
        Ok((Self::tones(now, gain, [first, second], duration)?, duration))
    }

    /// Audition one skin recording on a separate output without scheduling the chart's music or guide.
    ///
    /// # Errors
    ///
    /// Returns an error if the time is not finite or the gain is outside zero to one.
    pub fn audition(now: f64, gain: f32, clip: Clip) -> Result<(Self, f64)> {
        let duration = clip.seconds();
        let mut plan = Self::tones(now, gain, [], duration)?;
        plan.controls.hits = gain;
        plan.controls.guide = 0.0;
        plan.cues = Arc::new([Trigger {
            start: 0.0,
            hit: Some(CUSTOM),
            groups: 1 << HitGroup::Tap.index(),
            guide: false,
        }]);
        Arc::make_mut(&mut plan.bank).clips = Arc::new([Some(clip)]);
        plan.longest = duration;
        Ok((plan, duration))
    }

    fn tones<const N: usize>(now: f64, gain: f32, beats: [f64; N], duration: f64) -> Result<Self> {
        ensure!(
            now.is_finite() && (0.0..=1.0).contains(&gain),
            "invalid calibration trigger"
        );
        let mut transport = Transport::new();
        transport.set_length(now, Some(duration))?;
        transport.play(now);
        let cues = beats.map(|start| Trigger {
            start,
            hit: None,
            groups: 0,
            guide: true,
        });
        Ok(Self {
            transport,
            cues: cues.into(),
            bank: Arc::default(),
            longest: TONE_SECONDS,
            hitsound_offset: 0.0,
            max_voices: devices::DEFAULT_VOICES,
            levels: HitLevels::default(),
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

    /// Apply per-action gains without changing sample selection, compensation or the master hit fader.
    pub fn set_hit_levels(&mut self, levels: HitLevels) {
        self.levels = levels;
    }

    /// Set hit sound compensation and voice count for the actual output. Positive offsets start hits
    /// earlier. The host handles the shared music delay on its presentation clock, not in the PCM.
    /// Apply a timing change at a transport restart to avoid moving already scheduled hits.
    ///
    /// # Errors
    ///
    /// An invalid device profile leaves this plan unchanged.
    pub fn set_output_profile(&mut self, profile: Profile) -> Result<(), devices::Invalid> {
        let profile = profile.check()?;
        self.hitsound_offset = profile.hitsound_offset;
        self.max_voices = profile.max_voices;
        Ok(())
    }

    /// Only schedule notes belonging to this seek or lap. If there is no room for compensation at
    /// either edge, keep the original onset instead of dropping it or leaking into another lap.
    fn schedule(&self, first: f64) -> Schedule {
        let mut end = self.transport.length().unwrap_or(f64::INFINITY);
        if let Some(region) = self.transport.loop_range()
            && first < region.end()
        {
            end = end.min(region.end());
        }
        let offsets = Offsets {
            hitsound: self.hitsound_offset,
            ..Offsets::default()
        };
        Schedule {
            hits: self.triggers(first, end, offsets),
            holds: self.bank.holds(first, end, offsets, self.transport.rate()),
        }
    }

    fn triggers(&self, first: f64, end: f64, offsets: Offsets) -> Arc<[Trigger]> {
        let guide = self.controls.guide > 0.0;
        let enabled = if self.controls.hits == 0.0 {
            0
        } else {
            Gains::from(self.levels).enabled()
        };
        if enabled == 0 && !guide {
            return Arc::new([]);
        }
        if self.hitsound_offset == 0.0 && enabled == u8::MAX {
            return self.cues.clone();
        }
        let begin = self.cues.partition_point(|cue| cue.start < first);
        let stop = self.cues.partition_point(|cue| cue.start < end);
        let mut events = Vec::new();
        for mut cue in self.cues[begin..stop].iter().copied() {
            // A silent voice must not steal the last channel from a simultaneous audible action.
            // The guide, when enabled, still follows just the note's original time.
            if cue.groups & enabled == 0 {
                if !cue.guide || !guide {
                    continue;
                }
                cue.hit = None;
            }
            if self.hitsound_offset == 0.0 || cue.hit.is_none() {
                events.push(cue);
                continue;
            }
            let start = offsets.hitsound_at(cue.start, self.transport.rate());
            if (first..end).contains(&start) && start != cue.start {
                events.push(Trigger {
                    start,
                    guide: false,
                    ..cue
                });
                if cue.guide && guide {
                    events.push(Trigger { hit: None, ..cue });
                }
            } else {
                events.push(cue);
            }
        }
        if self.hitsound_offset != 0.0 {
            events.sort_by(|a, b| a.start.total_cmp(&b.start));
        }
        events.into()
    }

    pub(super) fn controls(&self) -> Controls {
        self.controls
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
    samples: Vec<[f32; 5]>,
}

impl Tones {
    fn new(rate: f64) -> Self {
        let samples = (0..(rate * TONE_SECONDS).ceil() as usize)
            .map(|index| {
                let t = index as f64 / rate;
                let fade = (t / 0.0015).min(1.0) * (1.0 - t / TONE_SECONDS);
                let envelope = fade * (-100.0 * t).exp();
                // The pitch falls, or for a Flick rises, through the sound. A Drag is shorter and softer (D816).
                let tone = |frequency: f64, sweep: f64, level: f64| {
                    let phase = std::f64::consts::TAU * frequency * t * (1.25 + sweep * t);
                    (phase.sin() * 0.18 * level) as f32
                };
                [
                    tone(470.0, -6.0, envelope),
                    tone(740.0, -6.0, envelope),
                    tone(880.0, 9.0, envelope),
                    tone(620.0, -6.0, 0.6 * fade * (-170.0 * t).exp()),
                    tone(1410.0, -6.0, envelope),
                ]
            })
            .collect();
        Self { samples }
    }

    fn add_to(&self, layers: &mut Layers, state: &Playing, position: f64, rate: f64) {
        let plan = &state.plan;
        let controls = plan.controls;
        if controls.guide == 0.0 && controls.hits == 0.0 {
            return;
        }
        let tempo = plan.transport.rate();
        let gains = state.fade.at(state.written + 1);
        let mut voices = 0;
        for (cue, clip) in state.voices(position, true) {
            let mut active = false;
            let since = (position - cue.start) / tempo;
            let tones = self.samples.get((since * rate).round() as usize);
            // A muted layer may be absent from the compensated voice schedule. Do
            // not revive those cues at an incorrect time if it is enabled later.
            if controls.hits > 0.0
                && let Some(hit) = cue.hit
            {
                let gain = gains.loudest(cue.groups);
                if hit >= CUSTOM {
                    if let Some(level) = clip.and_then(|clip| clip.at(since)) {
                        layers.hits += level * CLIP_GAIN * gain;
                        active = true;
                    }
                } else if let Some(tones) = tones {
                    layers.hits += tones[usize::from(hit).min(DRAG)] * gain;
                    active = true;
                }
            }
            if controls.guide > 0.0
                && cue.guide
                && let Some(tones) = tones
            {
                layers.guide += tones[GUIDE];
                active = true;
            }
            voices += u16::from(active);
        }
        if voices < plan.max_voices && controls.hits > 0.0 && !state.schedule.holds.is_empty() {
            let gain = gains.loudest(1 << HitGroup::Touch.index());
            layers.hits += sustain::voice(&state.schedule.holds, position, tempo) * gain;
        }
    }
}

struct Schedule {
    hits: Arc<[Trigger]>,
    holds: Arc<[[f64; 2]]>,
}

struct Playing {
    plan: Plan,
    fade: Fade,
    schedule: Schedule,
    schedule_start: f64,
    // Only started voices retain a reference to their exact sample across bank changes.
    ringing: Vec<(Trigger, Option<Clip>)>,
    sampler: Stretch,
    since: f64,
    written: u64,
    first: f64,
    laps: u64,
    lap_frame: u64,
    lap_remainder: f64,
}

impl Playing {
    /// Newest first, across all layout and mute changes since the current seek or lap.
    fn voices(&self, position: f64, include_now: bool) -> impl Iterator<Item = (&Trigger, Option<&Clip>)> {
        let earliest = self
            .first
            .max(position - self.plan.longest * self.plan.transport.rate());
        let end = self.schedule.hits.partition_point(|cue| {
            if include_now {
                cue.start <= position
            } else {
                cue.start < position
            }
        });
        self.schedule.hits[..end]
            .iter()
            .rev()
            .take_while(|cue| cue.start >= self.schedule_start)
            .map(|cue| {
                let clip = cue
                    .hit
                    .and_then(|hit| hit.checked_sub(CUSTOM))
                    .and_then(|index| self.plan.bank.clips.get(usize::from(index)))
                    .and_then(Option::as_ref);
                (cue, clip)
            })
            .chain(self.ringing.iter().map(|(cue, clip)| (cue, clip.as_ref())))
            .take(usize::from(self.plan.max_voices))
            .take_while(move |(cue, _)| cue.start >= earliest)
    }

    fn carry_voices(&mut self, output: f64) {
        let head = self.sample_head(output);
        if head.has_ended || head.laps != self.laps {
            // The next render will discard all previous voices at the boundary.
            return;
        }
        // Voices that have started belong to the previous mix. Keep only their remaining
        // samples, even across rapid switches. The exact next onset belongs to the new mix.
        let old = self.plan.controls;
        let enabled = self.fade.target.enabled();
        self.ringing = self
            .voices(head.position, false)
            .filter_map(|(&trigger, clip)| {
                let mut cue = trigger;
                // A simultaneous gain increase cannot start a previously muted layer retroactively.
                cue.groups &= enabled;
                if old.hits == 0.0 || cue.groups == 0 {
                    cue.hit = None;
                }
                cue.guide &= old.guide > 0.0;
                (cue.hit.is_some() || cue.guide).then(|| (cue, clip.filter(|_| cue.hit.is_some()).cloned()))
            })
            .collect();
        self.schedule_start = head.position;
    }

    fn sample_time(&self, output: f64) -> f64 {
        // Calculate from the first frame rather than accumulating fractional durations.
        self.since + self.written as f64 / output
    }

    fn sample_head(&self, output: f64) -> Playhead {
        self.plan.transport.position(self.sample_time(output))
    }

    fn lap_progress(&self) -> f64 {
        // Stay in output-frame units until the final division. Subtracting absolute
        // timestamps can move the same grain across an integer source-frame boundary.
        self.lap_remainder + (self.written - self.lap_frame) as f64 * self.plan.transport.rate()
    }

    fn music_position(&self, output: f64, position: f64) -> f64 {
        let local = self.first + self.lap_progress() / output;
        if local == position {
            return position;
        }
        // A callback may precede the transport anchor by a real fraction of a frame.
        // As in Transport::position, only correct roundoff in the host clock and
        // repeated loop subtraction, never a displacement of half an output step.
        let rate = self.plan.transport.rate();
        let clock = (self.since.abs() + self.written as f64 / output) * rate + self.first.abs() + position.abs();
        let repeated = self.plan.transport.loop_range().map_or(0.0, |range| {
            self.laps as f64 * (range.start().abs() + range.end().abs())
        });
        let error = (local - position).abs();
        if error <= f64::EPSILON * (4.0 * clock + repeated) && error * output < rate * 0.5 {
            local
        } else {
            position
        }
    }

    fn begin_lap(&mut self, head: Playhead, output: f64) {
        let Some(range) = self.plan.transport.loop_range() else {
            return;
        };
        let first = range.start();
        // A non-integral lap leaves a fraction of the last output step after B.
        // Carry it through the next lap, resynchronizing on exact returns to A.
        // The transport remains authoritative even for several laps in one step.
        let remainder = self.lap_progress() - (range.end() - self.first) * output;
        self.lap_remainder = if head.position == first {
            0.0
        } else if head.laps.saturating_sub(self.laps) == 1 && (0.0..self.plan.transport.rate()).contains(&remainder) {
            remainder
        } else {
            (head.position - first) * output
        };
        self.lap_frame = self.written;
        self.laps = head.laps;
        self.schedule_start = first;
        self.ringing.clear();
        if self.first != first {
            self.first = first;
            self.schedule = self.plan.schedule(first);
        }
        self.sampler.reset();
    }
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
        ensure!(
            (1..=super::MAX_SAMPLE_RATE).contains(&output),
            "invalid output sample rate"
        );
        let output = NonZeroU32::new(output).expect("positive output rate");
        Ok(Self {
            output,
            track,
            tones: Tones::new(f64::from(output.get())),
            playing: None,
        })
    }

    pub(super) fn update_stream_loading(&mut self, loading: Loading) {
        if let Some(track) = &mut self.track {
            track.update_stream_loading(loading);
        }
    }

    // A buffer retry can reuse source-rate samples. Never carry the old
    // output rate, time stretcher, playing cues or transport into the new stream.
    pub(super) fn into_track(self) -> Option<Track> {
        self.track
    }

    /// Start producing samples at the supplied transport time. A seek or rate change discards old grains.
    ///
    /// # Errors
    ///
    /// Rejects invalid clock times, gains, tempo and pitch settings.
    pub fn apply(&mut self, mut plan: Plan, now: f64) -> Result<()> {
        let controls = plan.controls;
        ensure!(now.is_finite(), "invalid audio clock");
        plan.validate_gains()?;
        let speed = Speed {
            rate: plan.transport.rate(),
            pitch: controls.pitch,
        };
        let input = self.track.as_ref().map_or(self.output, Track::rate);
        let sampler = Stretch::new(input, self.output, speed)?;
        plan.transport.use_sample_clock(self.output);
        let head = plan.transport.position(now);
        self.playing = plan.active(now).then(|| Playing {
            schedule: plan.schedule(head.position),
            schedule_start: head.position,
            ringing: Vec::new(),
            fade: Fade::new(self.output.get(), plan.levels.into()),
            plan,
            sampler,
            since: now,
            written: 0,
            first: head.position,
            laps: head.laps,
            lap_frame: 0,
            lap_remainder: 0.0,
        });
        Ok(())
    }

    /// Change gains, cues, voice count or pitch at the next unmixed sample. Keep the active clock and hit offset.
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
        // Enabling a layer must not start a tone halfway through, even when the
        // view and cue list are unchanged. Ordinary fader steps keep all voices.
        let old = state.plan.controls;
        let gains = Gains::from(plan.levels);
        let cues_changed = !Arc::ptr_eq(&state.plan.cues, &plan.cues)
            || state.fade.target.enabled() != gains.enabled()
            || (old.hits == 0.0) != (plan.controls.hits == 0.0)
            || (old.guide == 0.0) != (plan.controls.guide == 0.0);
        if cues_changed {
            state.carry_voices(f64::from(self.output.get()));
        }
        if state.fade.target != gains {
            state.fade.begin(state.written, gains);
        }
        state.plan.levels = plan.levels;
        state.plan.controls = plan.controls;
        state.plan.max_voices = plan.max_voices;
        if cues_changed {
            state.plan.cues = plan.cues;
            state.plan.bank = plan.bank;
            state.plan.longest = state
                .ringing
                .iter()
                .filter_map(|(_, clip)| clip.as_ref())
                .map(Clip::seconds)
                .fold(plan.longest, f64::max);
            state.schedule = state.plan.schedule(state.first);
        }
        Ok(())
    }

    /// Transport timestamp of the next sample, if playback is active.
    pub fn next_time(&self) -> Option<f64> {
        Some(self.playing.as_ref()?.sample_time(f64::from(self.output.get())))
    }

    /// Fill a block, padding with silence at pause or the end. May decode and seek.
    ///
    /// # Errors
    ///
    /// Returns an error when part of the local music cannot be decoded.
    pub fn render(&mut self, data: &mut [Stereo]) -> Result<()> {
        self.render_into(data, Layers::mix).map(|_| ())
    }

    pub(super) fn render_layers(&mut self, data: &mut [Layers]) -> Result<Option<Tail>> {
        self.render_into(data, |layers, _| layers)
    }

    fn render_into<T: Default + Copy>(
        &mut self,
        data: &mut [T],
        finish: impl Fn(Layers, Controls) -> T,
    ) -> Result<Option<Tail>> {
        data.fill(T::default());
        let Some(state) = &mut self.playing else {
            return Ok(None);
        };
        let output = f64::from(self.output.get());
        let plan = &state.plan;
        let controls = plan.controls;
        let range = plan.transport.loop_range();
        let mut head = state.sample_head(output);
        for (index, frame) in data.iter_mut().enumerate() {
            if state.laps != head.laps {
                state.begin_lap(head, output);
            }
            let position = head.position;
            let mut layers = Layers::default();
            if controls.music > 0.0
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
                let clipped = bounds.start > 0.0;
                let input = f64::from(track.rate().get());
                let window = track.window(position, bounds)?;
                // A can fall between source samples. Extend the first in-range sample back
                // to A just as interpolation holds the last one up to B. Do not advance the
                // stretch grains during this fractional interval or move the sample grid.
                layers.music = if clipped
                    && position < window.first as f64 / input
                    && let Some(&first) = window.frames.first()
                {
                    state.sampler.reset();
                    first
                } else {
                    // A valid last sample must not round past the decoded endpoint.
                    let local = state.music_position(output, position);
                    let available = window.first as f64 / input..(window.first + window.frames.len()) as f64 / input;
                    let at = if available.contains(&local) { local } else { position };
                    state.sampler.window(window.frames, window.first, at)
                };
            }
            self.tones.add_to(&mut layers, state, position, output);
            *frame = finish(layers, controls);
            state.written += 1;
            // Check the next sample even on a block boundary. Carry its timestamp from the
            // original anchor: adding a partial block to a rounded time can stop short of EOF.
            head = state.sample_head(output);
            if head.has_ended {
                let tail = Tail {
                    frames: index + 1,
                    through: state.sample_time(output),
                };
                self.playing = None;
                return Ok(Some(tail));
            }
        }
        Ok(None)
    }
}
