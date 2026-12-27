import { Client } from "./client.mjs";
import { loopRange, loopSamples, pcmSamples, RATE } from "./pcm.mjs";

// Keep only the latest section. decodeAudioData cannot be cancelled, so wait
// for any obsolete decode to release its full-song buffer before starting another.
export class LoopAudio {
    #clip;
    #preparing = false;
    #voice;

    select(asset, state, pitch) {
        const [start, end] = state?.loop ?? [];
        const stop = Math.min(end, state?.end);
        const tempo = pitch ? state?.rate : 1;
        const previous = this.#clip;
        if (!asset?.analysis || !asset.blob || !(stop <= asset.duration)) return this.clear();
        const same = previous && previous.asset === asset && previous.raw.blob === asset.blob &&
            previous.raw.analysis === asset.analysis && previous.start === start && previous.stop === stop;
        if (same && previous.tempo === tempo) return previous;
        this.clear();
        const range = loopRange(start, stop, tempo);
        if (!range) return;
        const raw = same ? previous.raw : { blob: asset.blob, pcm: asset.pcm, analysis: asset.analysis, range };
        this.#clip = { asset, start, stop, raw, tempo, pending: true };
        this.#prepare();
        return this.#clip;
    }

    clear() {
        this.#clip?.worker?.dispose();
        this.#clip = undefined;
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
                raw.samples = raw.pcm
                    ? await pcmSamples(raw.blob, raw.analysis.channels, raw.range, selected)
                    : await loopSamples(raw.blob, raw.analysis, raw.range, selected);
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
            const worker = clip.worker = new Client();
            const [left, right] = samples;
            const result = await worker.call("stretchLoop", { left, right, rate: tempo }, samples.map((s) => s.buffer));
            if (!current()) return;
            const length = result.length / samples.length;
            clip.samples = samples.map((_, i) => result.subarray(i * length, (i + 1) * length));
        } catch (error) {
            if (current()) console.warn("Using native music for this loop", error?.name);
        } finally {
            clip.worker?.dispose();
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
            const [at, , path] = sounds[index];
            const previous = index === begin ? undefined : sounds[index - 1];
            if (!previous || at !== previous[0] || path !== previous[2]) play(when, path);
            ++index;
        }
        return until;
    }
}
