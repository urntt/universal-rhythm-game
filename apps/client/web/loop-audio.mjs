import { Client } from "./client.mjs";
import { loopRange, loopSamples, RATE } from "./pcm.mjs";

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
        if (previous && previous.asset === asset && previous.start === start && previous.stop === stop &&
            previous.tempo === tempo) return previous;
        this.clear();
        const range = loopRange(start, stop, tempo);
        if (!range) return;
        this.#clip = { asset, start, stop, range, tempo, pending: true };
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
        const { asset, range, tempo } = clip;
        try {
            const samples = await loopSamples(asset.blob, asset.analysis, range, current);
            if (!samples || !current()) return;
            if (tempo === 1) {
                clip.samples = samples;
                return;
            }
            // Do not block chart controls or grow the main player's Wasm memory.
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

    play(clip, audio, level, { position, rate }, now) {
        if (clip !== this.#clip || (!clip.samples && !clip.buffer)) return false;
        let source, gain;
        try {
            if (!clip.buffer) {
                const buffer = audio.createBuffer(clip.samples.length, clip.samples[0].length, RATE);
                clip.samples.forEach((track, i) => buffer.copyToChannel(track, i));
                clip.buffer = buffer;
                clip.samples = undefined;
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
            this.#voice = { audio, clip, source, gain, start, rate, now };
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
