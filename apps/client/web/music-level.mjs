// Measure the source, not a downsampled waveform or the temporary copy used for seeking.
import { Client } from "./client.mjs";
import options from "./options.mjs";

const SCAN_TIMEOUT_MS = 60_000;

// Shared only by difficulties reusing the same music in the same package.
export class MusicLevel {
    #source;
    #reading;
    #active;
    #deferred = false;

    constructor(length, read, name) {
        this.name = name;
        if (length > 0 && length <= options.previewAudioBytes) this.#source = read;
    }

    get state() {
        if (this.#deferred) return "onPause";
        if (this.#reading) return "ready";
        return this.#active ? "measuring" : "unavailable";
    }

    get reading() {
        return this.#deferred ? undefined : this.#reading;
    }

    enable(playing, changed) {
        if (!this.#source || this.#active || this.#reading !== undefined) return;
        const worker = new Client();
        const finish = result => {
            if (this.#active?.worker !== worker) return;
            this.#stop();
            this.#reading = result;
            if (result) {
                this.#source = undefined;
                this.#deferred = playing();
            }
            changed();
        };
        // A failed read should not leave the settings panel measuring forever.
        const timer = setTimeout(() => finish(null), SCAN_TIMEOUT_MS);
        this.#active = { worker, timer };
        this.#measure(worker).then(finish, () => finish(null));
    }

    async #measure(worker) {
        const bytes = await this.#source();
        if (this.#active?.worker !== worker || !(bytes instanceof Uint8Array) ||
            bytes.byteLength > options.previewAudioBytes) return null;
        return worker.call("musicLevel", { bytes }, [bytes.buffer]);
    }

    pause() {
        if (!this.#deferred) return false;
        this.#deferred = false;
        return true;
    }

    #stop() {
        if (!this.#active) return;
        const { timer, worker } = this.#active;
        this.#active = undefined;
        clearTimeout(timer);
        worker.dispose();
    }

    disable() {
        this.#stop();
        this.#deferred = false;
        // A new explicit request can retry a transient worker failure.
        if (!this.#reading) this.#reading = undefined;
    }
}
