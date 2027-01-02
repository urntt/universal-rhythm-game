import { Client } from "./client.mjs";
import { loopRange, loopSamples, pcmSamples, RATE } from "./pcm.mjs";

const WORKER_IDLE_MS = 5000;
const MAX_IDLE_WASM_BYTES = 8 * 1024 * 1024;

// Keep only the latest section. decodeAudioData cannot be cancelled, so wait
// for any obsolete decode to release its full-song buffer before starting another.
export class LoopAudio {
    #clip;
    #preparing = false;
    #idle;
    #voice;

    select(asset, state, pitch) {
        const [start, end] = state?.loop ?? [];
        const stop = Math.min(end, state?.end);
        const tempo = pitch ? state?.rate : 1;
        const previous = this.#clip;
        const analysis = asset?.analysis ?? asset?.early;
        if (!analysis || !asset.blob || !(stop <= asset.duration)) return this.clear();
        if (analysis.sectionOnly) {
            const { frames, overlap } = analysis.layout;
            if (Math.abs(Math.round(asset.duration * RATE) - frames) > overlap) return this.clear();
        }
        const sameCut = previous && previous.asset === asset && previous.raw.blob === asset.blob &&
            previous.start === start && previous.stop === stop;
        // The waveform can confirm the same layout while a crop is pending
        // or already playing. Preserve both the work and the current voice.
        const confirmed = sameCut && previous.raw.analysis.sectionOnly && !analysis.sectionOnly &&
            previous.raw.analysis.layout === analysis.layout;
        const same = sameCut && (previous.raw.analysis === analysis || confirmed);
        if (confirmed) previous.raw.analysis = analysis;
        if (same && previous.tempo === tempo && !(confirmed && previous.raw.missed)) return previous;
        const range = loopRange(start, stop, tempo);
        if (!range || (analysis.sectionOnly && range[1] > analysis.layout.frames)) return this.clear();
        if (same) previous.worker?.dispose();
        else this.clear();
        const raw = same ? previous.raw : { blob: asset.blob, pcm: asset.pcm, analysis, range };
        this.#clip = { asset, start, stop, raw, tempo, pending: true };
        this.#prepare();
        return this.#clip;
    }

    clear() {
        this.#clip?.worker?.dispose();
        this.#clip = undefined;
        this.releaseWorker();
    }

    releaseWorker() {
        // Preserve the selected audio. A job in progress may still finish for the next Play.
        if (this.#clip?.pending) this.#clip.retireWorker = true;
        this.#takeIdle()?.worker.dispose();
    }

    #takeIdle() {
        const idle = this.#idle;
        if (!idle) return;
        clearTimeout(idle.timer);
        this.#idle = undefined;
        return idle;
    }

    #worker() {
        const idle = this.#takeIdle();
        // Background throttling can delay a queued timeout past the next tempo change.
        if (idle && performance.now() < idle.expires) return idle.worker;
        idle?.worker.dispose();
        return new Client();
    }

    // Keep one small, successfully initialized instance for consecutive
    // changes to this cut. In-flight, failed and large jobs never enter here.
    #keepIdle(worker) {
        const idle = { worker, expires: performance.now() + WORKER_IDLE_MS };
        idle.timer = setTimeout(() => {
            if (this.#idle === idle) this.#takeIdle().worker.dispose();
        }, WORKER_IDLE_MS);
        this.#idle = idle;
    }

    async #prepare() {
        const clip = this.#clip;
        if (!clip || this.#preparing) return;
        this.#preparing = true;
        const current = () => this.#clip === clip;
        const { raw, tempo } = clip;
        try {
            // Tempo changes can share an in-flight decode of the same cut.
            // Only the latest request may send those samples to a worker.
            if (!raw.samples && !raw.buffer) {
                const selected = () => this.#clip?.raw === raw;
                if (!raw.missed) {
                    const input = raw.analysis;
                    raw.samples = raw.pcm
                        ? await pcmSamples(raw.blob, input.channels, raw.range, selected)
                        : await loopSamples(raw.blob, input, raw.range, selected);
                    raw.missed = !raw.samples && input.sectionOnly;
                }
                if (raw.missed && selected() && !raw.analysis.sectionOnly) {
                    // Confirmation can arrive before or after an early read
                    // fails. Retry only the full track, once it is authorized.
                    const complete = { ...raw.analysis, layout: undefined };
                    raw.samples = await loopSamples(raw.blob, complete, raw.range, selected);
                }
            }
            if (!current() || (!raw.samples && !raw.buffer)) return;
            if (tempo === 1) {
                clip.samples = raw.samples;
                clip.buffer = raw.buffer;
                return;
            }
            // The worker takes ownership of its input. Keep the original crop for
            // further tempo changes, using its audio buffer once it has played.
            const samples = Array.from({ length: raw.analysis.channels }, (_, channel) => {
                if (raw.samples) return raw.samples[channel].slice();
                const track = new Float32Array(raw.buffer.length);
                raw.buffer.copyFromChannel(track, channel);
                return track;
            });
            const worker = clip.worker = this.#worker();
            const [left, right] = samples;
            const input = { left, right, rate: tempo };
            const result = await worker.call("stretchLoop", input, samples.map((s) => s.buffer));
            if (!current()) return;
            const length = result.samples.length / samples.length;
            clip.samples = samples.map((_, i) => result.samples.subarray(i * length, (i + 1) * length));
            if (!clip.retireWorker && result.wasmBytes > 0 && result.wasmBytes <= MAX_IDLE_WASM_BYTES) {
                this.#keepIdle(worker);
                clip.worker = undefined;
            }
        } catch (error) {
            if (current()) console.warn("Using native music for this loop", error?.name);
        } finally {
            // Superseded work was already terminated by select() or clear().
            if (current()) clip.worker?.dispose();
            clip.worker = undefined;
            clip.pending = false;
            this.#preparing = false;
            if (!current()) this.#prepare();
        }
    }

    get active() {
        return Boolean(this.#voice);
    }

    get time() {
        const voice = this.#voice;
        if (voice) return voice.now + (voice.audio.currentTime - voice.start);
    }

    set volume(level) {
        if (this.#voice) this.#voice.gain.gain.value = level;
    }

    matches(clip, rate) {
        return this.#voice?.clip === clip && this.#voice?.rate === rate;
    }

    get cues() {
        return this.#voice?.cues;
    }

    play(clip, audio, level, state, now, first) {
        const { position, rate } = state;
        if (clip !== this.#clip || (!clip.samples && !clip.buffer)) return false;
        let source, gain;
        try {
            if (!clip.buffer) {
                const buffer = audio.createBuffer(clip.samples.length, clip.samples[0].length, RATE);
                clip.samples.forEach((track, i) => buffer.copyToChannel(track, i));
                clip.buffer = buffer;
                clip.samples = undefined;
                if (clip.tempo === 1) {
                    clip.raw.buffer = buffer;
                    clip.raw.samples = undefined;
                }
            }
            gain = audio.createGain();
            gain.gain.value = level;
            source = audio.createBufferSource();
            source.buffer = clip.buffer;
            source.loop = true;
            // Cropping and stretching round to whole samples. Match the requested
            // period exactly so the fractional error doesn't accumulate per lap.
            const scale = clip.buffer.duration / (clip.stop - clip.start);
            source.playbackRate.value = rate * scale;
            source.connect(gain);
            gain.connect(audio.destination);
            const start = audio.currentTime;
            source.start(start, (position - clip.start) * scale);
            const cues = new LoopCues(clip, state, start, first);
            this.#voice = { audio, clip, source, gain, start, rate, now, cues };
            return true;
        } catch (error) {
            source?.disconnect();
            gain?.disconnect();
            clip.buffer = clip.samples = undefined;
            console.warn("Using native music after loop start failed", error?.name);
            return false;
        }
    }

    stop() {
        if (!this.#voice) return;
        const time = this.time;
        const { source, gain } = this.#voice;
        this.#voice = undefined;
        source.stop();
        source.disconnect();
        gain.disconnect();
        return time;
    }
}

// Both bounds use the same comparison as the final scheduling check. Converting
// a time back into a song position first can duplicate a cue at a refill edge.
function lowerBound(first, end, target, at) {
    while (first < end) {
        const mid = (first + end) >>> 1;
        if (at(mid) < target) first = mid + 1;
        else end = mid;
    }
    return first;
}

export function firstCue(sounds, position) {
    return lowerBound(0, sounds.length, position, (i) => sounds[i][0]);
}

// A sustained note can straddle a seek, zero or A without any onset inside the new window.
// Remember only the most recent scheduled span. The Rust timeline merges all overlapping contacts.
export class HoldCues {
    #spans;
    #lap = -1;
    #index = -1;
    #edge;

    constructor(spans) {
        this.#spans = spans;
    }

    cancel() {
        this.#lap = this.#index = -1;
        this.#edge = undefined;
    }

    // origin is the audio time of start. Only a real looping buffer repeats on that clock.
    fill({ origin, start, stop, rate, period }, now, until, limit, play) {
        // The lead-in is deliberately clipped at zero until the media clock starts. A body
        // crossing it must re-enter at its real age once the other side becomes available.
        if (this.#edge !== undefined && start >= this.#edge) this.cancel();
        this.#edge = period ? undefined : stop;
        const spans = this.#spans;
        const first = lowerBound(0, spans.length, start, i => spans[i][1]);
        const begin = spans[first]?.[1] === start ? first + 1 : first;
        const end = firstCue(spans, stop);
        if (begin >= end) return;
        const current = period ? Math.max(0, Math.floor((now - origin) / period)) : 0;
        let lap = Math.max(current, this.#lap);
        let count = 0;
        // Limit the work even for an extremely short repeating region.
        for (let pass = 0; pass <= limit; ++pass, ++lap) {
            const base = period ? origin + lap * period : origin;
            const position = start + Math.max(0, now - base) * rate;
            const next = this.#lap === lap ? Math.max(begin, this.#index + 1) : begin;
            let i = lowerBound(next, end, position, index => spans[index][1]);
            for (; i < end; ++i) {
                const [head, tail] = spans[i];
                const onset = base + (head - start) / rate;
                const when = Math.max(base, now, onset);
                const finish = base + (Math.min(tail, stop) - start) / rate;
                if (finish <= when) continue;
                if (when >= until) return when;
                if (count++ >= limit) return until;
                play(when, when - onset, finish);
                this.#lap = lap;
                this.#index = i;
            }
            if (!period) return;
        }
        return until;
    }
}

// Schedule against the source's own repeating period. The host may be waiting
// for a video seek or a lap number when the first note of the next lap sounds.
export class LoopCues {
    #start;
    #stop;
    #rate;
    #origin;
    #period;
    #through;

    constructor({ start, stop }, { position, rate }, now, first = position) {
        this.#start = start;
        this.#stop = stop;
        this.#rate = rate;
        this.#origin = now - (position - start) / rate;
        this.#period = (stop - start) / rate;
        this.#through = this.#origin + (Math.max(first, start) - start) / rate;
    }

    cancel() {
        this.#through = undefined;
    }

    holdClock() {
        return {
            origin: this.#origin, start: this.#start, stop: this.#stop, rate: this.#rate, period: this.#period,
        };
    }

    fill(sounds, now, lateness, until, limit, play) {
        const from = Math.max(this.#through ?? now, now - lateness);
        if (from >= until) return from;
        this.#through = until;
        const begin = firstCue(sounds, this.#start);
        const end = firstCue(sounds, this.#stop);
        if (begin >= end) return;
        // Jump directly to the relevant lap, even after a long main-thread stall.
        let lap = Math.max(0, Math.floor((from - this.#origin) / this.#period));
        const time = (i) => this.#origin + lap * this.#period + (sounds[i][0] - this.#start) / this.#rate;
        let index = lowerBound(begin, end, from, time);
        // Bound work even for a one-sample loop or a very dense chord.
        for (let count = 0; count < limit; ++count) {
            if (index === end) {
                ++lap;
                index = begin;
            }
            const when = time(index);
            if (when >= until) return when;
            const [at, , sound, custom, group] = sounds[index];
            const previous = index === begin ? undefined : sounds[index - 1];
            if (!previous || at !== previous[0] || sound !== previous[2] || custom !== previous[3] ||
                group !== previous[4]) {
                play(when, sound, custom, at, group);
            }
            ++index;
        }
        return until;
    }
}
