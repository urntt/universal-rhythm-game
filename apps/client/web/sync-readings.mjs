// Bounded pairs from monitored submissions. Only the calibration worker computes statistics.
import options from "./options.mjs";
import { containsSpeed } from "./speed.mjs";

export class SyncReadings {
    #active = false;
    #rate;
    #offsetMs;
    #audio;
    #data;
    #clocks;
    #counters;
    #counted = 0;
    #length = 0;
    #next = 0;

    finish() {
        this.#active = false;
    }

    clear() {
        this.finish();
        this.#audio = this.#data = this.#clocks = this.#counters = undefined;
        this.#counted = 0;
        this.#length = this.#next = 0;
    }

    // Keep the counters in step with accepted audio pairs. A reset invalidates
    // only the counter interval until the affected pair leaves the retained window.
    #countUnderruns(stats) {
        if (!stats) {
            this.#counted = 0;
            return;
        }
        const { events, seconds } = stats;
        const data = this.#counters ??= new Float64Array(options.syncSamples * 2);
        if (!this.#length || events < data.at(this.#next - 2) || seconds < data.at(this.#next - 1)) {
            this.#counted = 0;
        }
        data[this.#next] = events;
        data[this.#next + 1] = seconds;
        this.#counted = Math.min(options.syncSamples, this.#counted + 1);
    }

    observe(at, hud, offset, audio) {
        const offsetMs = Math.round(offset * 1000);
        if (!(at >= 0 && Number.isFinite(at)) || !containsSpeed(options.rate, hud.rate) ||
            !Number.isSafeInteger(offsetMs)) return;
        const last = this.#length ? this.#data.at(this.#next - 2) : undefined;
        // A prepared loop may replace the media element at a boundary without any user command.
        // These clocks measure different points on the way to the speakers.
        const loopAudio = Boolean(audio?.loopAudio);
        const switched = this.#audio && this.#audio.loopAudio !== loopAudio;
        if (!this.#active || switched || this.#rate !== hud.rate || this.#offsetMs !== offsetMs || at < last) {
            this.#length = this.#next = 0;
            this.#audio = undefined;
            this.#rate = hud.rate;
            this.#offsetMs = offsetMs;
            this.#active = true;
        } else if (this.#length && at === last) {
            return;
        }
        if (hud.visualClipped || hud.resync || !Number.isFinite(audio?.leadMs)) return;
        const { leadMs, buffered, baseMs, outputMs, clockSeconds } = audio;
        // The loop clock advances in real seconds, including across A–B boundaries at any tempo.
        // Align its endpoints with the same retained samples even when the ring wraps.
        if (loopAudio) {
            this.#clocks ??= new Float64Array(options.syncSamples);
            if (this.#length && clockSeconds < this.#clocks.at(this.#next / 2 - 1)) {
                this.#length = this.#next = 0;
            }
            this.#clocks[this.#next / 2] = clockSeconds;
            this.#countUnderruns(audio.underruns);
        }
        this.#audio = { loopAudio, buffered, baseMs, outputMs };
        this.#data ??= new Float64Array(options.syncSamples * 2);
        this.#data[this.#next++] = at;
        this.#data[this.#next++] = leadMs;
        this.#length = Math.max(this.#length, this.#next);
        this.#next %= this.#data.length;
    }

    // A fresh snapshot allows the worker to own the buffer without detaching the live ring.
    snapshot() {
        if (!this.#length) return;
        const samples = new Float64Array(this.#length);
        const tail = this.#data.subarray(this.#next, this.#length);
        samples.set(tail);
        samples.set(this.#data.subarray(0, this.#next), tail.length);
        const audio = { ...this.#audio };
        if (audio.loopAudio && this.#length > 2) {
            const first = this.#next % this.#length;
            const span = this.#clocks.at(this.#next / 2 - 1) - this.#clocks[first / 2];
            if (Number.isFinite(span) && span >= 0) {
                audio.spanSeconds = span;
                if (this.#counted >= this.#length / 2) {
                    audio.underruns = {
                        events: this.#counters.at(this.#next - 2) - this.#counters[first],
                        seconds: this.#counters.at(this.#next - 1) - this.#counters[first + 1],
                    };
                }
            }
        }
        return { samples, rate: this.#rate, offsetMs: this.#offsetMs, audio };
    }
}
